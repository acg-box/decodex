use decodex_protocol::{
	AgentDispatchStateDto, AgentSnapshotDto, AgentWorkItemDto, AgentWorkKindDto,
	AgentWorkStatusDto, NativeAgentDto,
};

pub(super) fn item(id: &str, parent: Option<&str>) -> AgentWorkItemDto {
	AgentWorkItemDto {
		id: id.into(),
		parent_goal_id: parent.map(str::to_owned),
		kind: AgentWorkKindDto::Task,
		title: id.into(),
		codex_thread_id: Some(format!("{id}-thread")),
		active_turn_id: None,
		status: AgentWorkStatusDto::Open,
		dispatch_state: AgentDispatchStateDto::Idle,
		next_check_at_micros: None,
		created_at_micros: 1,
		updated_at_micros: 1,
	}
}

pub(super) fn snapshot(work_items: Vec<AgentWorkItemDto>) -> AgentSnapshotDto {
	AgentSnapshotDto {
		work_items,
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
		projects: vec![],
		pending_events: vec![],
	}
}

pub(super) fn child(thread: &str, status: &str) -> NativeAgentDto {
	NativeAgentDto {
		thread_id: thread.into(),
		parent_thread_id: "event-thread".into(),
		title: "Planner".into(),
		task: "Check   transit".into(),
		status: status.into(),
		model: None,
		reasoning_effort: None,
	}
}
