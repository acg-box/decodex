//! Local navigation only. Native forms and the Work detail view still own every response.
use serde_json::Value;

use crate::{
	Client, requests,
	work::{self, overview, overview::plans, reply},
	workspace,
};
use decodex_core::work::WORK_PAGE_SIZE;
use decodex_protocol::{
	AgentDispatchStateDto, AgentPendingEventDto, AgentSnapshotDto, AgentWorkItemDto,
	AgentWorkStatusDto,
	work::{WorkNotice, WorkNoticeKind, WorkScope},
};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Request {
	Approval,
	Input,
	OptionalInput,
	Elicitation,
	Decision,
	Question,
}
impl Request {
	pub(crate) fn event(event: &AgentPendingEventDto) -> Option<Self> {
		match event.event_kind.as_str() {
			"permission_pending" => Some(Self::Approval),
			"user_input_pending" if event.is_blocking == Some(false) => Some(Self::OptionalInput),
			"user_input_pending" => Some(Self::Input),
			"server_request_pending" => Some(Self::Elicitation),
			_ => None,
		}
	}

	pub(crate) fn optional(self) -> bool {
		matches!(self, Self::OptionalInput | Self::Question)
	}

	pub(crate) fn reason(self) -> &'static str {
		match self {
			Self::Approval => "Permission needed",
			Self::Elicitation => "Request pending",
			Self::Decision => "Decision needed",
			Self::Input => "Answer needed",
			Self::OptionalInput | Self::Question => "Answer requested",
		}
	}

	pub(crate) fn verb(self) -> &'static str {
		match self {
			Self::Approval => "Review permission",
			Self::Input | Self::OptionalInput | Self::Question => "Answer question",
			Self::Elicitation => "Review request",
			Self::Decision => "Review conversation",
		}
	}
}

#[derive(Clone, PartialEq)]
pub(crate) struct Prompt {
	pub chat: String,
	pub scope: WorkScope,
	pub project: Option<String>,
	pub title: String,
	pub kind: Request,
	pub key: String,
	pub live: bool,
}
impl Prompt {
	fn new(
		item: &AgentWorkItemDto,
		s: &AgentSnapshotDto,
		kind: Request,
		id: Value,
		live: bool,
	) -> Self {
		let scope = overview::scope(s, Some(&item.id), None);

		Self {
			chat: item.id.clone(),
			project: scope
				.project_id()
				.and_then(|id| s.projects.iter().find(|p| p.id == id).map(|p| p.name.clone())),
			scope,
			title: work::actor_title(s, item).to_owned(),
			kind,
			live,
			key: key(&item.id, item.codex_thread_id.as_deref(), id),
		}
	}

	pub(crate) fn caption(&self, global: bool) -> String {
		if global
			&& let Some(project) = &self.project
			&& project != &self.title
		{
			return format!("{project} / {}", self.title);
		}

		self.title.clone()
	}

	pub(crate) fn open(&self, client: Client) {
		if client.connected.get_untracked()
			&& client.snapshot.with_untracked(|s| {
				s.as_ref().is_some_and(|s| prompts(client, s).iter().any(|p| p.key == self.key))
			}) {
			workspace::reveal_request(client, self.chat.clone());
		}
	}
}

// The original form and the list use the same target. Choose blocking
// requests first and preserve arrival order within each priority.
pub(crate) fn first<'a>(
	s: &'a AgentSnapshotDto,
	chat: &str,
) -> Option<(&'a AgentPendingEventDto, Request)> {
	s.pending_events
		.iter()
		.filter(|e| e.work_item_id == chat)
		.filter_map(|e| Some((e, Request::event(e)?)))
		.min_by_key(|(_, kind)| kind.optional())
}

pub(crate) fn question_key(chat: &str, thread: &str, id: &str) -> String {
	key(chat, Some(thread), serde_json::json!(id))
}

// Count current destinations before applying the user's interruption policy.
// A delivery is not a request for acknowledgement.
pub(crate) fn pending_count(prompts: &[Prompt], s: &AgentSnapshotDto) -> usize {
	prompts.len()
		+ s.work_status.notices.iter().filter(|w| w.kind != WorkNoticeKind::Delivery).count()
}

pub(crate) fn pending_label(label: &str, pending: usize) -> String {
	if pending >= WORK_PAGE_SIZE {
		format!("{label} (99+)")
	} else {
		format!("{label} ({pending})")
	}
}

pub(crate) fn prompts(client: Client, s: &AgentSnapshotDto) -> Vec<Prompt> {
	if s.connection_initializing || !client.connected.get() {
		return Vec::new();
	}

	let selected = client.selected.get();
	let mut items: Vec<_> = s
		.work_items
		.iter()
		.filter(|item| !s.archived_work_ids.contains(&item.id))
		.filter_map(|item| {
			if let Some((event, kind)) = first(s, &item.id) {
				return Some(Prompt::new(
					item,
					s,
					kind,
					serde_json::json!([event.event_kind, event.id, event.source_event_id]),
					true,
				));
			}
			if let Some(prompt) = question(client, s, item, selected.as_deref()) {
				return Some(prompt);
			}

			// A refused dispatch can leave an explicit decision in the original
			// chat. Only its existing recovery controls may offer another attempt.
			if item.status == AgentWorkStatusDto::UserDecision
				&& item.dispatch_state == AgentDispatchStateDto::Idle
			{
				return Some(Prompt::new(
					item,
					s,
					Request::Decision,
					serde_json::json!(["decision", item.updated_at_micros]),
					true,
				));
			}

			None
		})
		.collect();

	items.sort_by_key(|p| (p.kind.optional(), p.kind != Request::Approval));

	items
}

pub(crate) fn open_work(client: Client, notice: &WorkNotice) {
	if !client.connected.get_untracked()
		|| !client.snapshot.with_untracked(|s| {
			s.as_ref().is_some_and(|s| {
				!s.connection_initializing && s.work_status.notices.contains(notice)
			})
		}) {
		return;
	}
	if notice.kind == WorkNoticeKind::Plan {
		plans::open_notification(client, notice.target.clone());
	} else if notice.kind == WorkNoticeKind::Decision {
		reply::open(client, &notice.target);
	} else {
		overview::inspect(client, &notice.target);
	}
}

fn key(chat: &str, thread: Option<&str>, id: Value) -> String {
	serde_json::json!(["chat", chat, thread, id]).to_string()
}

fn question(
	client: Client,
	s: &AgentSnapshotDto,
	item: &AgentWorkItemDto,
	selected: Option<&str>,
) -> Option<Prompt> {
	let thread = item.codex_thread_id.as_ref()?;

	// The open conversation has the authoritative form, including local
	// submissions, recovery, expiry and a possible overriding review.
	if selected == Some(item.id.as_str())
		&& let Some(history) = client.history.get()
	{
		let q = requests::pending_question(client, &history, item)?;

		return Some(Prompt::new(
			item,
			s,
			Request::Question,
			serde_json::json!(q.id),
			q.arrived_live,
		));
	}
	if item.status == AgentWorkStatusDto::Resolved {
		return None;
	}

	let q = s.pending_questions.get(&item.id)?;

	if client
		.book
		.submitted
		.with(|submitted| submitted.contains(&(item.id.clone(), thread.clone(), q.id.clone())))
	{
		return None;
	}

	Some(Prompt::new(item, s, Request::Question, serde_json::json!(q.id), q.arrived_live))
}
