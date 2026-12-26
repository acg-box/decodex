//! Keep the sidebar and command search on the same conversation identities.
use std::{
	collections::{HashMap, HashSet},
	time::{SystemTime, UNIX_EPOCH},
};

use decodex_protocol::{
	AgentDispatchStateDto as Dispatch, AgentSnapshotDto, AgentWorkItemDto, AgentWorkKindDto,
	AgentWorkStatusDto as Status, NativeThreadCandidate, work::ThreadRegistration,
};
use unicode_segmentation::UnicodeSegmentation as _;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Chat {
	pub id: String,
	pub thread: Option<String>,
	pub title: String,
	pub assignment: Option<String>,
	pub project: Option<String>,
	pub updated: i64,
	pub status: &'static str,
	pub unread: bool,
	pub idle: bool,
	pub external: bool,
}

impl Chat {
	pub fn saved(s: &AgentSnapshotDto, w: &AgentWorkItemDto, agent: Option<&str>) -> Self {
		let thread = w.codex_thread_id.as_ref();
		let title = thread.and_then(|id| s.conversation_titles.get(id)).unwrap_or(&w.title);
		let assignment = thread.and_then(|id| s.assignment_previews.get(id)).and_then(|preview| {
			if let Some(name) = agent.filter(|name| *name != title.as_str()) {
				Some(if preview == title { name.into() } else { format!("{name} — {preview}") })
			} else {
				(preview != title).then(|| preview.clone())
			}
		});
		Self {
			id: w.id.clone(),
			thread: thread.cloned(),
			title: title.clone(),
			assignment,
			project: None,
			updated: w.updated_at_micros,
			unread: !s.connection_initializing
				&& s.runtime_source.is_some()
				&& thread.is_some_and(|id| s.unread_threads.contains_key(id)),
			status: crate::attention::first(s, &w.id)
				.map(|(_, kind)| kind)
				.or_else(|| {
					s.pending_questions
						.contains_key(&w.id)
						.then_some(crate::attention::Request::Question)
				})
				.map(|request| request.reason())
				.unwrap_or(match w.dispatch_state {
					Dispatch::Running => "Running",
					Dispatch::Dispatching => "Starting",
					Dispatch::Unknown => "Needs attention",
					Dispatch::Idle => match w.status {
						Status::UserDecision => "Needs you",
						Status::Wait => "Waiting",
						Status::Resolved => "Resolved",
						Status::FollowUp => "Follow-up",
						Status::Open => "Open",
					},
				}),
			idle: w.active_turn_id.is_none() && w.dispatch_state == Dispatch::Idle,
			external: false,
		}
	}

	pub fn native(candidate: &NativeThreadCandidate) -> Self {
		Self {
			id: candidate.thread_id.clone(),
			thread: Some(candidate.thread_id.clone()),
			title: candidate.title.clone(),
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

	pub fn sort(chats: &mut [Self], alphabetical: bool) {
		chats.sort_by_cached_key(|chat| {
			let age = std::cmp::Reverse(chat.updated);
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

pub(super) fn conversations(s: &AgentSnapshotDto) -> Vec<Chat> {
	let agents: HashMap<_, _> = s.agents.iter().map(|a| (a.id.as_str(), a.name.as_str())).collect();
	let projects: HashMap<_, _> =
		s.projects.iter().flat_map(|p| p.agent_ids.iter().map(|a| (a, &p.id))).collect();
	let pending: HashSet<_> = s
		.work_items
		.iter()
		.filter(|w| w.status != Status::Resolved || w.dispatch_state != Dispatch::Idle)
		.map(|w| &w.id)
		.collect();
	let blocked: HashSet<_> = s
		.dependencies
		.iter()
		.filter(|e| pending.contains(&e.depends_on_id))
		.map(|e| &e.work_item_id)
		.collect();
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
				|| s.assistant.agent_id.as_ref() == Some(&w.id)
			{
				return None;
			}
			let mut row = Chat::saved(s, w, name);
			row.project = projects.get(&w.id).copied().cloned();
			if row.idle
				&& !matches!(
					row.status,
					"Permission needed"
						| "Answer needed"
						| "Answer requested"
						| "Request pending"
						| "Needs you"
						| "Resolved"
				)
				&& blocked.contains(&w.id)
			{
				row.status = "Blocked";
			}
			Some(row)
		})
		.collect()
}

pub(super) fn can_register(
	s: &AgentSnapshotDto,
	thread: &str,
	relation: &ThreadRegistration,
) -> bool {
	!s.connection_initializing
		&& !s.work_items.iter().any(|item| item.codex_thread_id.as_deref() == Some(thread))
		&& match relation {
			ThreadRegistration::Assign { agent_id } =>
				!s.archived_work_ids.contains(agent_id)
					&& s.agents.iter().any(|agent| agent.id == *agent_id),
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
	use decodex_protocol::{AgentPendingEventDto, ProjectDto, work::Agent};

	use super::{
		AgentSnapshotDto, AgentWorkItemDto, AgentWorkKindDto, Chat, Dispatch, Status,
		conversations, initial, relative_time,
	};

	fn item(id: &str) -> AgentWorkItemDto {
		AgentWorkItemDto {
			id: id.into(),
			parent_goal_id: None,
			kind: AgentWorkKindDto::Goal,
			title: id.into(),
			codex_thread_id: Some(format!("thread-{id}")),
			active_turn_id: None,
			status: Status::Open,
			dispatch_state: Dispatch::Idle,
			next_check_at_micros: None,
			created_at_micros: 1,
			updated_at_micros: 1,
		}
	}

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
			dependencies: Vec::new(),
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

	#[test]
	fn permanent_adoption_rechecks_the_selected_thread_and_agent() {
		use super::{ThreadRegistration, can_register};
		let mut snapshot = fixture();
		let assign = ThreadRegistration::Assign { agent_id: "venue".into() };
		assert!(can_register(&snapshot, "invitation", &assign));
		assert!(!can_register(&snapshot, "thread-venue", &assign));
		snapshot.archived_work_ids.insert("venue".into());
		assert!(!can_register(&snapshot, "invitation", &assign));
		assert!(can_register(&snapshot, "invitation", &ThreadRegistration::Promote {}));
		snapshot.connection_initializing = true;
		assert!(!can_register(&snapshot, "invitation", &ThreadRegistration::Promote {}));
	}

	#[test]
	fn only_independent_visible_conversations_appear_in_the_directory() {
		let snapshot = fixture();
		let mut chats = conversations(&snapshot);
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
	fn an_open_request_takes_priority_over_running_dots() {
		let mut s = fixture();
		s.work_items[2].dispatch_state = Dispatch::Running;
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
		assert_eq!(initial("  发票"), "发");
		assert_eq!(initial("e\u{301}clair"), "e\u{301}");
		assert_eq!(initial("👩🏽‍🚀 Astronaut"), "👩🏽‍🚀");
	}

	#[test]
	fn sidebar_ages_distinguish_minutes_months_and_missing_dates() {
		assert_eq!(relative_time(0, 60_000_000), "—");
		assert_eq!(relative_time(1, 60_000_001), "1min");
		assert_eq!(relative_time(1, 2_592_000_000_001), "1m");
	}
}
