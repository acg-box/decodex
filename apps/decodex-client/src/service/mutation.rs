//! Dispatch exactly once. Only a positive, matching receipt can resolve a lost reply.
use crate::service::{Event, actor};
use decodex_protocol::{
	AgentActionDto, AgentArchiveResult, AgentClient, AgentCommandResponse, AgentSnapshotDto,
	AgentSteerIdentity, AgentSteerReceiptResult, AttachedBranchesResult, CommandError,
	DesktopMessage, EntityId, IdempotencyKey, PromptForkBoundary, PromptForkPhase, WireText,
};

pub(super) enum Receipt {
	Message(EntityId),
	Steer { identity: AgentSteerIdentity, may_queue: bool },
	Archive { work: EntityId, expected: AgentArchiveResult },
	SideChat { source: EntityId, thread: WireText, target: EntityId },
	None,
}
impl Receipt {
	pub(super) fn capture(
		action: &AgentActionDto,
		key: &IdempotencyKey,
		snapshot: &AgentSnapshotDto,
	) -> Self {
		match action {
			AgentActionDto::Send { root_id, .. }
			| AgentActionDto::SendConfigured { root_id, .. }
			| AgentActionDto::NewConversation { work_id: root_id, .. } => Self::Message(root_id.clone()),
			AgentActionDto::OpenSideChat { work_id, thread_id, target_work_id } => Self::SideChat {
				source: work_id.clone(),
				thread: thread_id.clone(),
				target: target_work_id.clone(),
			},
			AgentActionDto::ArchiveConversation { work_id, thread_id } => Self::Archive {
				work: work_id.clone(),
				expected: AgentArchiveResult::Archived { thread_id: thread_id.as_str().to_owned() },
			},
			AgentActionDto::RestoreArchivedThread { work_id, thread_id } => Self::Archive {
				work: work_id.clone(),
				expected: AgentArchiveResult::Active { thread_id: thread_id.as_str().to_owned() },
			},
			AgentActionDto::Steer { work_id, turn_id, next_turn_thread, .. } => {
				let Some(thread_id) = snapshot
					.work_items
					.iter()
					.find(|item| item.id == work_id.as_str())
					.and_then(|item| item.codex_thread_id.as_deref())
					.and_then(|thread| WireText::new(thread).ok())
					.filter(|thread| super::target_matches(action, Some(thread), snapshot))
				else {
					return Self::None;
				};

				Self::Steer {
					may_queue: next_turn_thread.as_ref() == Some(&thread_id),
					identity: AgentSteerIdentity {
						work_id: work_id.clone(),
						thread_id,
						turn_id: turn_id.clone(),
						submission_id: key.clone(),
					},
				}
			},
			_ => Self::None,
		}
	}

	// The active turn may have ended before we reconnect. Use the original thread and turn.
	pub(super) fn saved(message: &DesktopMessage, key: &IdempotencyKey) -> Self {
		match &message.action {
			AgentActionDto::SendConfigured { root_id, .. }
			| AgentActionDto::NewConversation { work_id: root_id, .. } => Self::Message(root_id.clone()),
			AgentActionDto::Steer { work_id, turn_id, next_turn_thread, .. } => {
				let Some(thread_id) = message.thread_id.clone() else { return Self::None };

				Self::Steer {
					may_queue: next_turn_thread.as_ref() == Some(&thread_id),
					identity: AgentSteerIdentity {
						work_id: work_id.clone(),
						thread_id,
						turn_id: turn_id.clone(),
						submission_id: key.clone(),
					},
				}
			},
			_ => Self::None,
		}
	}

	pub(super) async fn confirmed(
		self,
		client: &AgentClient,
		key: IdempotencyKey,
	) -> Option<EntityId> {
		match self {
			Self::Message(work) =>
				client.message_received(work.clone(), key).await.ok()?.then_some(work),
			Self::Steer { identity, may_queue } => {
				if may_queue
					&& client.message_received(identity.work_id.clone(), key).await.ok()
						== Some(true)
				{
					return Some(identity.work_id);
				}

				match client.steer_receipt(identity).await.ok()? {
					AgentSteerReceiptResult::Confirmed { identity } => Some(identity.work_id),
					_ => None,
				}
			},
			Self::SideChat { source, thread, target } => {
				let AttachedBranchesResult::Available { branches, .. } =
					client.attached_branches(source.clone()).await.ok()?
				else {
					return None;
				};

				branches
					.iter()
					.any(|b| {
						b.work_id == source
							&& b.thread_id == thread
							&& b.target_work_id == target
							&& b.boundary == PromptForkBoundary::TemporarySideChat
							&& b.phase == PromptForkPhase::Forked
							&& b.target_thread_id.as_ref().is_some_and(|id| !id.as_str().is_empty())
					})
					.then_some(target)
			},
			Self::Archive { work, expected } =>
				(client.archive_state(work.clone()).await.ok()? == expected).then_some(work),
			Self::None => None,
		}
	}
}

pub(super) async fn execute(
	client: &AgentClient,
	action: AgentActionDto,
	id: IdempotencyKey,
	receipt: Receipt,
) -> Event {
	let key = id.as_str().to_owned();

	match client.execute(action, id.clone()).await {
		Ok(AgentCommandResponse::Accepted { work_id }) =>
			Event::Accepted { key, work: work_id.as_str().to_owned() },
		Ok(
			AgentCommandResponse::PotentiallyDispatched { .. }
			| AgentCommandResponse::Rejected { error: CommandError::AcceptanceUnknown },
		) => {
			if let Some(work_id) = receipt.confirmed(client, id).await {
				return Event::Accepted { key, work: work_id.as_str().to_owned() };
			}

			Event::Unknown {
				key,
				message: "The service may have accepted the request. Check recent activity before trying again to avoid a duplicate.".into(),
			}
		},
		Ok(AgentCommandResponse::Rejected { error }) =>
			Event::Rejected { key, message: rejection(error) },
		Err(failure) => Event::Rejected {
			key,
			message: format!("The request was not sent. {}", actor::connection_error(failure)),
		},
	}
}

fn rejection(error: CommandError) -> String {
	match error {
		CommandError::ApplicationUnavailable { message } => message.as_str().into(),
		CommandError::ConversationUnavailable { .. } =>
			"Codex is unavailable. Check the connection and try again.".into(),
		CommandError::ConversationRecoveryRequired { .. }
		| CommandError::SharedLoginReplacementRequired { .. }
		| CommandError::AccountCommandRejected { .. } =>
			"Check the sign-in and account selection in Accounts.".into(),
		CommandError::IdempotencyConflict =>
			"The request conflicts with an earlier operation. Check recent activity.".into(),
		CommandError::IdempotencyCapacityExceeded { .. } =>
			"The service reached its request limit. Restart the service.".into(),
		CommandError::ExpectedRevisionMismatch { .. } =>
			"The item changed. Refresh and try again.".into(),
		CommandError::AcceptanceUnknown =>
			"Acceptance is unconfirmed. Check recent activity before trying again.".into(),
	}
}
