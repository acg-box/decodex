//! Shared native agent discovery and execution status.
use decodex_protocol::{
	AgentClient, AgentDispatchStateDto as Dispatch, AgentWorkStatusDto as Status, ClientProfile,
	EntityId, NativeAgentDto, NativeAgentsResult, WireText,
};

pub(super) fn ready(dispatch: Dispatch, status: Status) -> bool {
	dispatch == Dispatch::Idle && status == Status::Resolved
}

/// Return the native children of one exact conversation. The flag marks a partial tree.
pub(crate) async fn native_descendants(
	profile: ClientProfile,
	id: EntityId,
) -> Result<(Vec<NativeAgentDto>, bool), ()> {
	let client = AgentClient::new(profile);
	let mut list = Vec::new();
	let mut cursor = None;
	for _ in 0..10 {
		let Ok(NativeAgentsResult::Available { agents, next_cursor }) =
			client.native_agents(id.clone(), None, cursor).await
		else {
			return Err(());
		};
		list.extend(agents);
		let Some(next) = next_cursor else { return Ok((list, false)) };
		cursor = Some(WireText::new(next).map_err(|_| ())?);
	}
	Ok((list, true))
}

// Native activity links identify a child, not its exact response. A read returns
// the most recent public reply from the verified child without resuming the thread.
#[derive(Clone, PartialEq)]
pub(super) struct LatestReply {
	pub(super) work: String,
	pub(super) source: (String, WireText, WireText),
}

impl LatestReply {
	pub(super) fn for_event(
		work: &str,
		turn: &str,
		item: &str,
		call: &decodex_protocol::AgentCollaborationDto,
	) -> Option<Self> {
		if call.tool != "subAgentActivity/completed" || call.receiver_thread_ids.len() != 1 {
			return None;
		}
		Some(Self {
			work: work.to_string(),
			source: (
				call.sender_thread_id.clone(),
				WireText::new(turn).ok()?,
				WireText::new(item).ok()?,
			),
		})
	}

	pub(super) fn disclosure(
		self,
		client: crate::Client,
		open: nsh_core::prelude::Signal<bool>,
	) -> nsh_core::prelude::View {
		use nsh_core::prelude::{ParentElement, Styled, px, view, when};
		view()
			.gap(px(5.))
			.child(super::actions().child(super::action(
				move || if open.get() { "Hide latest reply" } else { "Show latest reply" },
				move || open.update(|v| *v = !*v),
			)))
			.child(when(
				move || open.get(),
				move || {
					view()
						.gap(px(4.))
						.child(super::note("This reply can come from a different turn."))
						.child(crate::timeline::read_output(
							client,
							Some(self.work.clone()),
							self.source.clone(),
							true,
						))
				},
			))
	}
}

#[derive(Clone, PartialEq)]
pub(super) struct EventSource {
	pub(super) text: String,
	pub(super) latest: Option<LatestReply>,
}

pub(crate) fn message_note(call: &decodex_protocol::AgentCollaborationDto) -> Option<&'static str> {
	(call.tool == "subAgentActivity/interacted" && call.prompt.is_empty())
		.then_some("Codex did not include the message text in this event.")
}

/// A creation event records resolved settings. A collaboration request can only
/// describe what the caller asked for. Neither is the child's current configuration.
pub(crate) fn creation_label(call: &decodex_protocol::AgentCollaborationDto) -> Option<String> {
	if call.model.is_none() && call.reasoning_effort.is_none() {
		return None;
	}
	let kind =
		if call.tool.starts_with("subAgentActivity/") { "Created with" } else { "Spawn requested" };
	let model = call.model.as_deref().unwrap_or("model unknown");
	let effort = call
		.reasoning_effort
		.as_deref()
		.map(|value| format!("{value} effort"))
		.unwrap_or_else(|| "effort unknown".into());
	Some(format!("{kind} {model} ({effort})"))
}

pub(super) fn child_detail(child: &NativeAgentDto) -> String {
	let model = child.model.as_deref().unwrap_or("Model unknown");
	let effort = child
		.reasoning_effort
		.as_deref()
		.map(|e| format!("{e} effort"))
		.unwrap_or_else(|| "effort unknown".into());
	let task = if child.task.is_empty() {
		"The initial task description is unavailable."
	} else {
		&child.task
	};
	format!("{task}\n\nLast reported model  {model} ({effort})")
}

#[cfg(test)]
mod tests {
	use super::{Dispatch, Status, ready};

	#[test]
	fn acknowledged_execution_and_resolved_dependencies_are_separate() {
		assert!(ready(Dispatch::Idle, Status::Resolved));
		assert!(!ready(Dispatch::Unknown, Status::Resolved));
		assert!(!ready(Dispatch::Idle, Status::Wait));
	}
}
