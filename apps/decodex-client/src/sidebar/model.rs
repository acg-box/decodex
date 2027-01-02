//! Keep the sidebar and command search on the same conversation identities.
use std::{
	cmp::Reverse,
	collections::HashMap,
	time::{SystemTime, UNIX_EPOCH},
};

use unicode_segmentation::UnicodeSegmentation as _;

use crate::attention::{self, Request};
use decodex_protocol::{
	AgentDispatchStateDto, AgentSnapshotDto, AgentWorkItemDto, AgentWorkKindDto,
	AgentWorkStatusDto, NativeThreadCandidate, work::ThreadRegistration,
};

#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) struct Chat {
	pub id: String,
	pub thread: Option<String>,
	pub title: String,
	pub title_slot: Option<u32>,
	pub assignment: Option<String>,
	pub project: Option<String>,
	pub updated: i64,
	pub status: &'static str,
	pub unread: bool,
	pub idle: bool,
	pub external: bool,
}
impl Chat {
	pub fn with_slot(mut self, slot: Option<u32>) -> Self {
		if slot.is_some() {
			self.title_slot = slot;
			self.title = distinguish(&self.title, slot);
		}

		self
	}

	pub fn saved(s: &AgentSnapshotDto, w: &AgentWorkItemDto, agent: Option<&str>) -> Self {
		let thread = w.codex_thread_id.as_ref();
		let awaiting_grok = s.assistant.awaiting_grok(w.codex_thread_id.as_deref());
		let title = chat_title(s, w);
		let assignment = thread.and_then(|id| s.assignment_previews.get(id)).and_then(|preview| {
			if let Some(name) =
				agent.filter(|name| *name != title && !(provisional(w) && *name == w.title))
			{
				Some(if preview == title { name.into() } else { format!("{name} — {preview}") })
			} else {
				(preview != title).then(|| preview.clone())
			}
		});

		Self {
			id: w.id.clone(),
			thread: thread.cloned(),
			title: title.to_owned(),
			title_slot: None,
			assignment,
			project: None,
			updated: w.updated_at_micros,
			unread: !s.connection_initializing
				&& s.runtime_source.is_some()
				&& thread.is_some_and(|id| s.unread_threads.contains_key(id)),
			status: attention::first(s, &w.id)
				.map(|(_, kind)| kind)
				.or_else(|| s.pending_questions.contains_key(&w.id).then_some(Request::Question))
				.map(|request| request.reason())
				.unwrap_or(match w.dispatch_state {
					AgentDispatchStateDto::Running => "Running",
					AgentDispatchStateDto::Dispatching => "Starting",
					AgentDispatchStateDto::Unknown => "Needs attention",
					AgentDispatchStateDto::Idle => match w.status {
						AgentWorkStatusDto::UserDecision => "Needs you",
						_ if awaiting_grok => "Running",
						AgentWorkStatusDto::Wait => "Waiting",
						AgentWorkStatusDto::Resolved => "Resolved",
						AgentWorkStatusDto::FollowUp => "Follow-up",
						AgentWorkStatusDto::Open => "Open",
					},
				}),
			idle: !awaiting_grok
				&& w.active_turn_id.is_none()
				&& w.dispatch_state == AgentDispatchStateDto::Idle,
			external: false,
		}
	}

	pub fn native(candidate: &NativeThreadCandidate) -> Self {
		Self {
			id: candidate.thread_id.clone(),
			thread: Some(candidate.thread_id.clone()),
			title: candidate.title.clone(),
			title_slot: None,
			assignment: candidate.preview.clone(),
			project: None,
			updated: candidate.updated_at_micros,
			status: "Codex conversation",
			unread: false,
			idle: true,
			external: true,
		}
	}

	// A pending decision, running turn or local handoff keeps its existing indicator.
	pub fn indicator(&self) -> &'static str {
		match self.status {
			"Open" | "Waiting" | "Follow-up" | "Resolved" if self.unread => "Unread",
			status => status,
		}
	}

	// Reuse the time slot. The whole row opens the original form.
	pub fn request_label(&self) -> Option<&'static str> {
		match self.status {
			"Answer requested" | "Answer needed" => Some("Reply"),
			"Permission needed" | "Request pending" | "Needs you" => Some("Review"),
			_ => None,
		}
	}

	pub fn sort(chats: &mut [Self], alphabetical: bool) {
		chats.sort_by_cached_key(|chat| {
			let age = Reverse(chat.updated);

			(
				chat.thread.is_some(),
				(!alphabetical).then_some(age),
				chat.title.to_lowercase(),
				age,
				chat.id.clone(),
			)
		});
	}
}

// New conversations can have an Agent record before Codex supplies a title.
// The placeholder belongs to the record, not to a user-named collaborator.
pub(crate) fn provisional(work: &AgentWorkItemDto) -> bool {
	work.title == "New Agent" && work.parent_goal_id.is_none()
}

pub(crate) fn chat_title<'a>(s: &'a AgentSnapshotDto, work: &'a AgentWorkItemDto) -> &'a str {
	let thread = work.codex_thread_id.as_deref();
	let saved = thread.and_then(|id| s.conversation_titles.get(id)).map(|t| t.trim());
	let title = saved.filter(|t| !t.is_empty()).unwrap_or(work.title.trim());

	if saved.is_none_or(str::is_empty)
		&& (provisional(work) || s.assistant.is_conversation(&work.id))
	{
		"New chat"
	} else if title.is_empty() || title == work.id || Some(title) == thread {
		"Untitled chat"
	} else {
		title
	}
}

// Reuse the numbers already visible in the Dock. Never rename a native thread
// or put a display number in a reference just to distinguish identical titles.
pub(crate) fn duplicate_slots(s: &AgentSnapshotDto) -> HashMap<&str, u32> {
	let mut first = HashMap::new();
	let mut slots = HashMap::new();

	for item in &s.work_items {
		let Some(thread) = item.codex_thread_id.as_deref().filter(|id| !id.is_empty()) else {
			continue;
		};

		if s.archived_work_ids.contains(&item.id)
			|| s.assistant.temporary_side_chat_ids.contains(&item.id)
		{
			continue;
		}

		let Some(&n) = s.agent_slots.get(&item.id) else { continue };

		if let Some((other, slot)) = first.insert(chat_title(s, item), (thread, n))
			&& other != thread
		{
			slots.insert(other, slot);
			slots.insert(thread, n);
		}
	}

	slots
}

pub(crate) fn distinguish(title: &str, slot: Option<u32>) -> String {
	slot.map_or_else(|| title.to_owned(), |n| format!("A{n} {title}"))
}

pub(crate) fn unread_chats(s: &AgentSnapshotDto) -> impl Iterator<Item = (String, String)> {
	let mut rows = conversations(s);

	rows.retain(|chat| chat.idle && chat.indicator() == "Unread");

	Chat::sort(&mut rows, false);

	rows.into_iter().map(|chat| (chat.id, chat.title))
}

pub(super) fn conversations(s: &AgentSnapshotDto) -> Vec<Chat> {
	let duplicates = duplicate_slots(s);
	let agents: HashMap<_, _> = s.agents.iter().map(|a| (a.id.as_str(), a.name.as_str())).collect();
	let projects: HashMap<_, _> =
		s.projects.iter().flat_map(|p| p.agent_ids.iter().map(|a| (a, &p.id))).collect();

	s.work_items
		.iter()
		.filter_map(|w| {
			let name = agents.get(w.id.as_str()).copied();
			let root = w.kind == AgentWorkKindDto::Goal
				&& w.parent_goal_id.is_none()
				&& w.codex_thread_id.is_some();

			if (!root && name.is_none())
				|| s.archived_work_ids.contains(&w.id)
				|| s.side_chat_sources.contains_key(&w.id)
				|| (!root && s.assistant.is_conversation(&w.id))
			{
				return None;
			}

			let slot = w.codex_thread_id.as_deref().and_then(|id| duplicates.get(id)).copied();
			let mut row = Chat::saved(s, w, name).with_slot(slot);

			row.project = projects.get(&w.id).copied().cloned();

			Some(row)
		})
		.collect()
}

// Personal history remains searchable. It has one fixed destination in navigation.
pub(super) fn directory(s: &AgentSnapshotDto) -> Vec<Chat> {
	let mut rows = conversations(s);

	rows.retain(|chat| !s.assistant.is_conversation(&chat.id));

	rows
}

pub(super) fn can_register(
	s: &AgentSnapshotDto,
	thread: &str,
	relation: &ThreadRegistration,
) -> bool {
	!s.connection_initializing
		&& !s.work_items.iter().any(|item| item.codex_thread_id.as_deref() == Some(thread))
		&& match relation {
			ThreadRegistration::Assign { agent_id } => super::can_adopt(s, agent_id),
			ThreadRegistration::Promote {} => true,
		}
}

pub(super) fn initial(title: &str) -> String {
	title.trim().graphemes(true).next().unwrap_or("?").to_owned()
}

pub(super) fn now() -> i64 {
	SystemTime::now()
		.duration_since(UNIX_EPOCH)
		.map_or(0, |d| d.as_micros().min(i64::MAX as u128) as i64)
}

pub(super) fn relative_time(micros: i64, now: i64) -> String {
	if micros <= 0 {
		return "—".into();
	}

	let seconds = now.saturating_sub(micros) / 1_000_000;

	for (unit, suffix) in [
		(31_536_000, "y"),
		(2_592_000, "m"),
		(604_800, "w"),
		(86_400, "d"),
		(3_600, "h"),
		(60, "min"),
	] {
		if seconds >= unit {
			return format!("{}{suffix}", seconds / unit);
		}
	}
	"now".into()
}

#[cfg(test)]
pub(super) mod tests {
	use crate::sidebar::model::{
		self, AgentDispatchStateDto, AgentSnapshotDto, AgentWorkItemDto, AgentWorkKindDto,
		AgentWorkStatusDto, Chat, ThreadRegistration,
	};
	use decodex_protocol::{AgentPendingEventDto, ProjectDto, work::Agent};

	pub(in crate::sidebar) fn fixture() -> AgentSnapshotDto {
		let mut snapshot = AgentSnapshotDto {
			assistant: Default::default(),
			agents: Default::default(),
			guardian: Default::default(),
			work_status: Default::default(),
			pending_questions: Default::default(),
			archived_work_ids: Default::default(),
			side_chat_sources: Default::default(),
			agent_slots: Default::default(),
			conversation_titles: Default::default(),
			assignment_previews: Default::default(),
			active_chat_requests: Default::default(),
			unread_threads: Default::default(),
			context_references: Default::default(),
			connection_initializing: false,
			runtime_source: None,
			model_catalog_revision: None,
			projects: vec![ProjectDto {
				native_project_id: None,
				lead_agent_id: None,
				id: "meeting".into(),
				name: "Annual meeting".into(),
				directory: "/meeting".into(),
				agent_ids: vec!["venue".into()],
			}],
			work_items: ["personal", "side", "venue", "past", "note"].map(item).into(),
			pending_events: Vec::new(),
		};

		snapshot.assistant.agent_id = Some("personal".into());

		snapshot.side_chat_sources.insert("side".into(), "venue".into());
		snapshot.archived_work_ids.insert("past".into());
		snapshot.conversation_titles.insert("thread-venue".into(), "Venue options".into());
		snapshot
			.assignment_previews
			.insert("thread-venue".into(), "Find room for 80 people".into());
		snapshot.agents.push(Agent {
			id: "venue".into(),
			name: "Planner".into(),
			native_thread_id: Some("thread-venue".into()),
			managed_conversation_ids: vec![],
			assistant: false,
			scheduled_wakes: vec![],
		});

		snapshot
	}

	fn item(id: &str) -> AgentWorkItemDto {
		AgentWorkItemDto {
			id: id.into(),
			parent_goal_id: None,
			kind: AgentWorkKindDto::Goal,
			title: id.into(),
			codex_thread_id: Some(format!("thread-{id}")),
			active_turn_id: None,
			status: AgentWorkStatusDto::Open,
			dispatch_state: AgentDispatchStateDto::Idle,
			next_check_at_micros: None,
			created_at_micros: 1,
			updated_at_micros: 1,
		}
	}

	#[test]
	fn permanent_adoption_rechecks_the_selected_thread_and_agent() {
		let mut snapshot = fixture();
		let assign = ThreadRegistration::Assign { agent_id: "venue".into() };

		assert!(model::can_register(&snapshot, "invitation", &assign));
		assert!(!model::can_register(&snapshot, "thread-venue", &assign));

		snapshot.assistant.agent_id = Some("venue".into());

		assert!(!model::can_register(&snapshot, "invitation", &assign));

		snapshot.assistant.agent_id = Some("personal".into());

		snapshot.archived_work_ids.insert("venue".into());

		assert!(!model::can_register(&snapshot, "invitation", &assign));
		assert!(model::can_register(&snapshot, "invitation", &ThreadRegistration::Promote {}));

		snapshot.connection_initializing = true;

		assert!(!model::can_register(&snapshot, "invitation", &ThreadRegistration::Promote {}));
	}

	#[test]
	fn only_independent_visible_conversations_appear_in_the_directory() {
		let mut snapshot = fixture();
		let rows = model::conversations(&snapshot);

		assert_eq!(rows.iter().filter(|chat| chat.id == "personal").count(), 1);
		assert!(!model::directory(&snapshot).iter().any(|chat| chat.id == "personal"));

		snapshot.work_items.iter_mut().find(|w| w.id == "personal").unwrap().codex_thread_id = None;

		let mut chats = model::conversations(&snapshot);

		Chat::sort(&mut chats, true);

		assert_eq!(chats.len(), 2);
		assert_eq!(chats[0].id, "note");
		assert!(chats[0].project.is_none());
		assert_eq!(chats[1].id, "venue");
		assert_eq!(chats[1].project.as_deref(), Some("meeting"));
		assert_eq!(chats[1].title, "Venue options");
		assert_eq!(chats[1].assignment.as_deref(), Some("Planner — Find room for 80 people"));
	}

	#[test]
	fn only_live_namesakes_show_the_existing_agent_numbers() {
		let mut s = fixture();

		s.work_items[0].codex_thread_id = None;

		s.agent_slots.insert("note".into(), 4);
		s.agent_slots.insert("venue".into(), 9);
		s.agent_slots.insert("past".into(), 2);
		s.agent_slots.insert("side".into(), 7);

		for id in ["venue", "note", "past", "side"] {
			s.conversation_titles.insert(format!("thread-{id}"), "青贝壳".into());
		}

		s.assistant.temporary_side_chat_ids.push("side".into());

		let results = |s: &AgentSnapshotDto| {
			let mut rows = model::conversations(s);

			rows.sort_by(|a, b| a.id.cmp(&b.id));

			rows.into_iter().map(|c| c.title).collect::<Vec<_>>()
		};

		assert_eq!(results(&s), ["A4 青贝壳", "A9 青贝壳"]);
		assert_eq!(s.conversation_titles["thread-note"], "青贝壳");

		s.archived_work_ids.insert("note".into());

		assert_eq!(results(&s), ["青贝壳"]);

		s.conversation_titles.remove("thread-venue");

		s.work_items[2].title = "New Agent".into();

		assert_eq!(results(&s), ["New chat"]);

		s.conversation_titles.insert("thread-venue".into(), "New Agent".into());

		assert_eq!(results(&s), ["New Agent"]);
	}

	#[test]
	fn the_overview_separates_idle_unread_chats_from_live_work_and_questions() {
		let mut s = fixture();

		s.runtime_source = Some(decodex_protocol::EntityId::new("runtime").unwrap());

		for w in &s.work_items {
			s.unread_threads.insert(w.codex_thread_id.clone().unwrap(), "revision".into());
		}

		s.work_items[2].dispatch_state = AgentDispatchStateDto::Running;

		assert_eq!(
			super::unread_chats(&s).map(|(id, _)| id).collect::<Vec<_>>(),
			["personal", "note"]
		);

		s.unread_threads.remove("thread-personal");
		s.pending_questions.insert(
			"note".into(),
			decodex_protocol::AgentQuestionTargetDto { id: "q".into(), arrived_live: true },
		);

		let chat = Chat::saved(&s, &s.work_items[4], None);

		assert_eq!(chat.request_label(), Some("Reply"));
		assert!(super::unread_chats(&s).next().is_none());
	}

	#[test]
	fn an_open_request_takes_priority_over_running_dots() {
		let mut s = fixture();

		s.work_items[2].dispatch_state = AgentDispatchStateDto::Running;

		s.pending_events.push(AgentPendingEventDto {
			id: 1,
			source_event_id: "request".into(),
			work_item_id: "venue".into(),
			event_kind: "permission_pending".into(),
			created_at_micros: 1,
			is_blocking: None,
			delivery_claimed: true,
		});

		let status = |s: &AgentSnapshotDto| Chat::saved(s, &s.work_items[2], None).status;

		assert_eq!(status(&s), "Permission needed");

		s.pending_events[0].event_kind = "user_input_pending".into();

		assert_eq!(status(&s), "Answer needed");

		s.pending_events[0].is_blocking = Some(false);

		assert_eq!(status(&s), "Answer requested");

		s.pending_events.clear();

		assert_eq!(status(&s), "Running");
	}

	#[test]
	fn collapsed_navigation_keeps_whole_graphemes() {
		assert_eq!(model::initial("  发票"), "发");
		assert_eq!(model::initial("e\u{301}clair"), "e\u{301}");
		assert_eq!(model::initial("👩🏽‍🚀 Astronaut"), "👩🏽‍🚀");
	}

	#[test]
	fn sidebar_ages_distinguish_minutes_months_and_missing_dates() {
		assert_eq!(model::relative_time(0, 60_000_000), "—");
		assert_eq!(model::relative_time(1, 60_000_001), "1min");
		assert_eq!(model::relative_time(1, 2_592_000_000_001), "1m");
	}
}
