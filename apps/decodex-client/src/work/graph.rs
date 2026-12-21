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
