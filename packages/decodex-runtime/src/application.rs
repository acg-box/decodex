//! Application-service seam used by the transport without exposing infrastructure.

#[path = "application_collaboration.rs"] mod collaboration;
#[path = "application_conversation_receipts.rs"] mod conversation_receipts;
#[path = "application_deliveries.rs"] mod deliveries;
#[cfg(all(test, target_os = "macos"))]
#[path = "application_model_review_native_tests.rs"]
mod model_review;
#[path = "application_turn_outcomes.rs"] mod turn_outcomes;
#[path = "application_usage_evidence.rs"] mod usage_evidence;
#[path = "application_workspace.rs"] mod workspace;

use std::{
	borrow::Cow,
	collections::{BTreeSet, HashMap},
	future::{self, Future},
	mem,
	num::NonZeroU32,
	pin::Pin,
	sync::{
		Arc,
		atomic::{AtomicU64, Ordering},
	},
	time::{SystemTime, UNIX_EPOCH},
};

use serde::{Deserialize, Serialize};
use sha2::{Digest as _, Sha256};
use tokio::{
	runtime::Handle,
	sync::watch::{self, Receiver, Sender},
};

use crate::{
	CredentialRefreshError, CredentialStoreError, ProcessGenerationControl, ProviderAttemptControl,
	account_launch::{
		ApiResetCardRuntime, ResetCardFailureCode, ResetCardInventoryObservation,
		ResetCardOperationStatus, ResetCardServiceError,
	},
	account_login::{self, AccountLoginManager},
	account_observation::AccountObservationService,
	account_profile::{
		AccountProfileClaimsView, AccountProfileRuntimeError, AccountProfileRuntimeResult,
		AccountProfileView,
	},
	account_service::{
		AccountLifecycleError, AccountManualRecoveryAction, AccountManualRecoveryOutcome,
		AccountService, CodexAccountSwitchFailure, CodexAccountSwitchResult,
		CodexAuthProjectionInspection,
	},
	agent::{self, AgentCoordinator, timeline::metrics},
	agent_app_ui_receipt, agent_detail, agent_guardian,
	agent_host::AgentHostError,
	agent_live_settings,
	agent_recap::Recaps,
	agent_voice, bootstrap,
	conversation::{
		ControlConversation, ConversationCapability, ConversationControlOutcome,
		ConversationLocalState, ConversationManualRecovery, ConversationOutcome,
		ConversationProjection, ConversationReadback, ConversationRuntime,
		ConversationTerminalState, CreateConversation, RecoverConversation, SubmitConversationTurn,
	},
	dictation, mcp_login, native_diagnostics,
	native_preparation::NativePreparation,
	routing_orchestration::{ExecutionCoordinator, RoutingSuccessorExecutionCommand},
	work_portfolio,
};
use decodex_codex::ThreadTokenUsage;
use decodex_core::{
	AccountId, AccountLifecycleReadiness, AccountOperationId, AccountOperationKind,
	AccountOperationPhase, AccountQuotaDisposition, AccountQuotaObservationError,
	AccountQuotaWindowObservation, AccountRecord, AccountRoutingControl, AccountSelectionMode,
	AccountSelectionRecovery, AccountState, Availability, BlobHash, BlobStore, ConversationId,
	HistoryItemKind, ItemStatus, PossibleSideEffects, ProductState, ResetCardConsumeOutcome,
	ResetCardDescriptor, ResetCardTimestamp, RuntimeSessionState, TurnId, TurnRole,
	work::WorkNoticeKind,
};
use decodex_database::{
	AccountAdministrationOutcome, AccountCommandKind, AccountCommandReceiptClaim,
	AccountCommandReceiptLease, AccountLifecycleRejection, AgentCapacityRetry, AgentDispatchState,
	AgentDisposition, AgentInboxEvent, AgentLiveOutput, AgentStoreSnapshot, AgentWorkItem,
	AgentWorkKind, AgentWorkStatus, CommandIdentity, ConversationNativeSettingsObservation,
	ConversationRequest, DatabaseError, DesktopSettings, HistoryCursor, HistoryEntry,
	InitialModelReviewOutcome, OrdinaryTaskConversationCursor, OrdinaryTaskConversationProjection,
	OrdinaryTaskConversationReadback, OrdinaryTaskPreSessionState, Project,
	ReviewInitialModelSettings, RoutingControlOutcome, SqliteStore, StoreError,
};
use decodex_protocol::{
	AccountCommandRejectionDto, AccountCredentialBindingDto, AccountCreditsDto, AccountDto,
	AccountInitialSelectionResult, AccountInspectResult, AccountLifecycleReadinessDto,
	AccountLoginRequest, AccountLoginStatus, AccountManualRecoveryActionDto,
	AccountManualRecoveryOutcomeDto, AccountObservedStateDto, AccountOperationKindDto,
	AccountOperationPhaseDto, AccountProfileDailyUsageDto, AccountProfileDto,
	AccountProfileEmailDto, AccountProfileErrorDto, AccountProfileResult, AccountProviderDto,
	AccountQuotaErrorDto, AccountQuotaStateDto, AccountQuotaWindowDto, AccountRecoveryAction,
	AccountRecoveryPreparation, AccountRecoveryState, AccountResetCardOperationResult,
	AccountRoutingControlDto, AccountSelectionModeDto, AccountSelectionRecoveryDto,
	AccountUnsettledOperationDto, AccountsResult, AgentActivityDetailCursor,
	AgentAppExposureResult, AgentAppUiCallReview, AgentAppUiReceiptResult, AgentAppUiResult,
	AgentArchiveResult, AgentAsyncQuestionDto, AgentAttachmentDto, AgentAutomationHistoryResult,
	AgentCapabilitiesResult, AgentContextSettingsResult, AgentDispatchStateDto,
	AgentGuardianDetailResult, AgentHookSettingsState, AgentInputReceiptsResult, AgentInstallState,
	AgentIntegrationsResult, AgentLiveMessageKind, AgentLiveReviewerState, AgentMediaRequest,
	AgentMediaResult, AgentMemoryResult, AgentMisalignmentDto, AgentModelSelectionState,
	AgentModelSettingsResult, AgentNativeGoalResult, AgentOutputResult, AgentPendingAppUiCall,
	AgentPendingEventDto, AgentPermissionState, AgentQuestionTargetDto, AgentReadStateResult,
	AgentRequestText, AgentResourcesResult, AgentSampleStatus, AgentScheduledFollowupResult,
	AgentSearchSettingsResult, AgentSkillsResult, AgentSkillsTarget, AgentSnapshotDto,
	AgentSteerIdentity, AgentSteerReceiptResult, AgentTaskReferenceDto, AgentTimelineResult,
	AgentTranscriptRequest, AgentTranscriptResult, AgentTurnUsageDto, AgentUsageDto,
	AgentUsageEstimateResult, AgentVoiceRequest, AgentVoiceSettingsResult, AgentWorkItemDto,
	AgentWorkKindDto, AgentWorkStatusDto, AttachedBranchesResult, CausationId, Channel,
	CodexAuthProjectionResult, CommandEnvelope, CommandError, CommandPayload,
	ConversationHistoryPage, ConversationHistoryResult, ConversationListCursor,
	ConversationListPage, ConversationListResult, ConversationModel, ConversationModelReviewResult,
	ConversationModelSettingsResult, ConversationReadError, ConversationReasoningEffort,
	ConversationRecoveryAction, ConversationResult, ConversationState, ConversationSummary,
	ConversationTitle, ConversationTurnOutcome, ConversationWorkingDirectory, CorrelationId,
	DESKTOP_SETTINGS_ENTITY_ID, DesktopSettingsDto, DesktopSettingsResult, DictationRequest,
	DoctorCheck, DoctorComponent, DoctorIssue, DoctorReport, DoctorStatus, EntityRevision,
	EventPayload, HistoryArtifactId, HistoryArtifactReference, HistoryArtifactRevision,
	HistoryBlobLength, HistoryBlobReference, HistoryCursorToken, HistoryItemDto,
	HistoryItemKindDto, HistoryItemStatusDto, HistoryPayloadDto, HistoryQueryError,
	HistorySideEffectState, HistoryText, HistoryTurnRole, IdempotencyKey,
	InitialModelCatalogRequest, InitialModelCatalogResult, ItemContextResult,
	MAX_AGENT_PENDING_EVENTS, MAX_AGENT_SNAPSHOT_BYTES, MAX_AGENT_WORK_ITEMS,
	MAX_HISTORY_INLINE_BYTES, MAX_HISTORY_PAGE_SIZE, McpLoginPhase, McpLoginRequest,
	McpLoginStatus, ModelCatalogPurpose, NativeAgentsResult, PrivateReviewDetailsResult,
	ProjectDto, PromptEditPhase, PromptEditStatus, PromptForkResult, PromptInputSendStatus,
	PromptInputUploadStatus, ProviderThreadId, QueryEnvelope, QueryPayload, QueryResultPayload,
	ResetCardDescriptorDto, ResetCardError, ResetCardInventoryResult, ResetCardObservationDto,
	ResetCardOperationResult, ResetCardOperationView, ResetCardOutcome, ResourceOwnersResult,
	ResultPayload, Sha256Digest, SnapshotItem, WireText, WorkDetailResult,
};

const ACCOUNT_COMMAND_RECEIPT_SCHEMA: &str = "decodex/account-command-result/1";

/// The only mutation/observation seam reachable from the WebSocket server.
///
/// Product services implement this async owner without moving command execution into transport.
pub trait Application: Send + Sync + 'static {
	/// Maximum application publications that the transport may defer behind one command result.
	const EVENT_CAPACITY: usize = 64;

	/// Synchronously close application work admission at the start of server shutdown.
	fn begin_shutdown(&self) {}

	/// Wait until cancellable wrappers and non-cancellable application work have both settled.
	fn wait_for_shutdown(&self) -> impl Future<Output = ()> + Send {
		future::ready(())
	}

	/// Return daemon-local background services for direct ownership by the server lifecycle.
	///
	/// Each future must finish after `stop` changes to `true`. The lifecycle drains all returned
	/// futures before it drops the application or releases local transport authority.
	fn daemon_service_tasks(
		&self,
		_stop: Receiver<bool>,
	) -> Vec<Pin<Box<dyn Future<Output = ()> + Send + 'static>>> {
		Vec::new()
	}

	/// Report whether this application owns one lifetime-stable publication source.
	fn has_publication_source(&self) -> bool {
		false
	}

	/// Return a bounded, read-only small-state snapshot. Artifact bytes are not representable.
	///
	/// The future performs no mutation and is cancellation-safe before the transport commits the
	/// returned snapshot to a session.
	fn snapshot(&self) -> impl Future<Output = Vec<SnapshotItem>> + Send;

	/// Return a static snapshot that does not depend on mutable command state.
	/// Only applications with command-independent snapshot contents may opt in.
	fn command_independent_snapshot(&self) -> Option<Vec<SnapshotItem>> {
		None
	}

	/// Execute one typed command under the application's revision policy.
	fn execute<'a>(
		&'a self,
		command: &'a CommandEnvelope,
	) -> impl Future<Output = Result<ApplicationPublication, CommandError>> + Send + 'a;

	/// Execute one Query capability under the explicit authority of its owning domain.
	///
	/// Generic transport grants no Query effect authority, retry, receipt, replay, event, or
	/// command promotion. Each payload defines whether its value is freshly computed or
	/// daemon-observed, follows its explicit owning-domain authority, and must tolerate session
	/// cancellation or response loss under that authority.
	/// `GetConversationHistory` may leave its bounded authorized cursor residue.
	/// `GetAccountProfile` and `GetResetCards` may leave authorized provider observations.
	fn query<'a>(
		&'a self,
		query: &'a QueryEnvelope,
	) -> impl Future<Output = QueryResultPayload> + Send + 'a;

	/// Execute one transient account-login operation without publication or retained state.
	fn account_login<'a>(
		&'a self,
		request: &'a AccountLoginRequest,
	) -> impl Future<Output = AccountLoginStatus> + Send + 'a {
		future::ready(account_login::unavailable_status(request))
	}

	/// Wait for one application-owned publication that completes after its initiating command.
	fn next_publication(&self) -> impl Future<Output = Option<ApplicationEventPublication>> + Send {
		future::ready(None)
	}
}

/// A successful application execution ready for result and event publication.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ApplicationPublication {
	/// Logical channel for the resulting event.
	pub channel: Channel,
	/// Stable identity of the changed entity.
	pub entity_id: decodex_protocol::EntityId,
	/// Entity revision after execution.
	pub entity_revision: EntityRevision,
	/// Typed success result returned to the caller.
	pub result: ResultPayload,
	/// Typed event published to connected sessions.
	pub event: EventPayload,
}
impl ApplicationPublication {
	/// Whether this successful command also produces an asynchronous publication.
	pub(crate) fn publishes_event(&self) -> bool {
		match &self.result {
			// Active execution publishes its progress separately. Settled command results
			// must also notify observers when no later runtime event is expected.
			ResultPayload::ConversationAccepted { conversation } => !matches!(
				conversation.state,
				ConversationState::Establishing | ConversationState::Running
			),
			ResultPayload::ConversationInterruptAccepted { .. } => false,
			_ => true,
		}
	}
}

/// One asynchronous application event ready for ordered WebSocket publication.
pub struct ApplicationEventPublication {
	/// Correlation identity retained from the initiating command.
	pub correlation_id: CorrelationId,
	/// Optional direct cause retained from the initiating command.
	pub causation_id: Option<CausationId>,
	/// Logical channel for this event.
	pub channel: Channel,
	/// Stable identity of the changed or appended entity.
	pub entity_id: decodex_protocol::EntityId,
	/// Positive entity revision after persistence.
	pub entity_revision: EntityRevision,
	/// Typed event payload.
	pub event: EventPayload,
}

/// Runtime-owned application service retaining the selected adapter and doctor report.
pub(crate) struct ServiceApplication {
	agent_publication_revision: AtomicU64,
	agent: Option<crate::agent_host::AgentHost>,
	store: ProductStore,
	process_generations: Option<ProcessGenerationControl>,
	provider_attempts: Option<ProviderAttemptControl>,
	blob_store: Option<BlobStore>,
	accounts: Option<Arc<AccountService>>,
	publication_stop: Sender<bool>,
	reset_cards: Option<ApiResetCardRuntime>,
	native_preparation: Option<NativePreparation>,
	account_observations: Option<AccountObservationService>,
	account_login: Option<Arc<AccountLoginManager>>,
	conversations: ConversationCapability,
	doctor: DoctorReport,
	simulations: native_diagnostics::Simulations,
}
impl ServiceApplication {
	async fn query_native_inspection(&self, payload: &QueryPayload) -> QueryResultPayload {
		match payload {
			QueryPayload::GetAgentMemory { work_id, thread_id, digest, offset } =>
				self.query_memory(
					work_id.as_str(),
					thread_id.as_str(),
					digest.as_ref().map(|d| d.as_str()),
					*offset,
				)
				.await,
			QueryPayload::GetUsageEvidence { scope } => self.query_usage_evidence(scope).await,
			QueryPayload::GetAgentReadState { work_id, thread_id } =>
				self.query_read_state(work_id.as_str(), thread_id.as_str()).await,
			QueryPayload::GetAgentNativeGoal { work_id, thread_id } =>
				self.query_native_goal(work_id.as_str(), thread_id.as_str()).await,
			QueryPayload::GetAgentPromptFork { work_id, review_token } =>
				QueryResultPayload::AgentPromptFork(match &self.agent {
					Some(agent) => agent.prompt_fork_status(work_id, review_token).await,
					None => PromptForkResult::Unavailable,
				}),
			QueryPayload::GetAttachedBranches { work_id } =>
				QueryResultPayload::AttachedBranches(match &self.agent {
					Some(agent) => agent.attached_branches(work_id).await,
					None => AttachedBranchesResult::Unavailable,
				}),
			_ => unreachable!("native inspection route"),
		}
	}

	async fn query_guardian(&self, query: &QueryPayload) -> QueryResultPayload {
		match query {
			QueryPayload::GetAgentGuardianReviews { work_id, before } =>
				QueryResultPayload::AgentGuardianReviews(
					query_guardian_reviews(
						&self.store,
						self.agent.as_ref(),
						work_id.as_str(),
						*before,
					)
					.await,
				),
			QueryPayload::GetAgentGuardianDetail { work_id, review_row, review_digest, offset } =>
				QueryResultPayload::AgentGuardianDetail(match &self.store {
					ProductStore::Available(store) =>
						agent_guardian::detail(
							store,
							work_id.as_str(),
							*review_row,
							review_digest.as_str(),
							*offset,
						)
						.await,
					ProductStore::Unavailable(_) => AgentGuardianDetailResult::Unavailable,
				}),
			_ => unreachable!("only Guardian queries reach this owner"),
		}
	}

	async fn query_read_state(&self, work: &str, thread: &str) -> QueryResultPayload {
		QueryResultPayload::AgentReadState(match &self.agent {
			Some(agent) => agent.read_state(work, thread).await,
			None => AgentReadStateResult::Unavailable,
		})
	}

	async fn query_native_goal(&self, work: &str, thread: &str) -> QueryResultPayload {
		QueryResultPayload::AgentNativeGoal(match &self.agent {
			Some(agent) => agent.native_goal(work, thread).await,
			None => AgentNativeGoalResult::Unavailable,
		})
	}

	async fn query_app_exposure(&self, work: &str, connector: &str) -> QueryResultPayload {
		QueryResultPayload::AgentAppExposure(match &self.agent {
			Some(agent) => agent.app_tool_exposure(work, connector).await,
			None => AgentAppExposureResult::Unavailable,
		})
	}

	async fn query_integrations(&self, work: &str) -> QueryResultPayload {
		QueryResultPayload::AgentIntegrations(match &self.agent {
			Some(agent) => agent.integrations(work).await,
			None => AgentIntegrationsResult::Unavailable,
		})
	}

	async fn query_hook_settings(&self, work: &str) -> QueryResultPayload {
		QueryResultPayload::AgentHookSettings(match &self.agent {
			Some(agent) => agent.hook_settings(work).await,
			None => AgentHookSettingsState::Unavailable,
		})
	}

	async fn query_model_selection(&self, work: &str) -> QueryResultPayload {
		QueryResultPayload::AgentModelSelection(match &self.agent {
			Some(agent) => agent.model_selection(work).await,
			None => AgentModelSelectionState::Unavailable,
		})
	}

	async fn query_permission_profiles(&self, work: &str) -> QueryResultPayload {
		QueryResultPayload::AgentPermissionProfiles(match &self.agent {
			Some(agent) => agent.permission_profiles(work).await,
			None => AgentPermissionState::Unavailable,
		})
	}

	async fn query_live_reviewer(&self, work: &str, include_models: bool) -> QueryResultPayload {
		QueryResultPayload::AgentLiveReviewer(match &self.agent {
			Some(agent) => agent.live_reviewer(work, include_models).await,
			None => AgentLiveReviewerState::Unavailable,
		})
	}

	async fn query_dictation(&self, request: &DictationRequest) -> QueryResultPayload {
		QueryResultPayload::Dictation(match &self.agent {
			Some(agent) => agent.dictation(request).await,
			None => dictation::failed(request.session_id().clone(), "Agent is not connected."),
		})
	}

	fn query_voice(&self, request: &AgentVoiceRequest) -> QueryResultPayload {
		QueryResultPayload::AgentVoice(match &self.agent {
			Some(agent) => agent.voice(request),
			None => agent_voice::failed(request.session_id().clone(), "Agent is not connected."),
		})
	}

	async fn query_output(
		&self,
		work_id: &decodex_protocol::EntityId,
		after_revision: Option<u64>,
	) -> QueryResultPayload {
		let result = match &self.store {
			ProductStore::Available(store) => match store
				.wait_agent_output(work_id.as_str().into(), after_revision)
				.await
			{
				Ok((revision, output)) => {
					let messages = query_agent_live(output);

					AgentOutputResult::Available { revision, work_id: work_id.clone(), messages }
				},
				Err(_) => AgentOutputResult::Unavailable,
			},
			_ => AgentOutputResult::Unavailable,
		};

		QueryResultPayload::AgentOutput(result)
	}

	async fn query_native_agents(
		&self,
		work: &decodex_protocol::EntityId,
		thread: Option<&WireText>,
		cursor: Option<&WireText>,
	) -> QueryResultPayload {
		QueryResultPayload::NativeAgents(match &self.agent {
			Some(agent) =>
				agent
					.native_agents(
						work.as_str(),
						thread.map(WireText::as_str),
						cursor.map(WireText::as_str),
					)
					.await,
			None => NativeAgentsResult::Unavailable,
		})
	}

	async fn query_history(&self, work: &str, before: Option<i64>) -> QueryResultPayload {
		let mut history =
			query_agent_history_page(&self.store, work, before, self.agent.as_ref()).await;

		if let Some(agent) = &self.agent {
			agent.enrich_weather(work, &mut history).await;
			agent.enrich_voice_history(work, &mut history).await;
			agent.enrich_history_spend(work, &mut history).await;
		}

		QueryResultPayload::AgentHistory(history)
	}

	async fn query_activity_detail(
		&self,
		work: &decodex_protocol::EntityId,
		turn: &WireText,
		item: &WireText,
		cursor: Option<&AgentActivityDetailCursor>,
	) -> QueryResultPayload {
		QueryResultPayload::AgentActivityDetail(match &self.agent {
			Some(agent) =>
				agent.activity_detail(work.as_str(), turn.as_str(), item.as_str(), cursor).await,
			None => decodex_protocol::AgentActivityDetailResult::Unavailable,
		})
	}

	async fn query_skills(
		&self,
		query_id: &str,
		target: &AgentSkillsTarget,
		filter: &str,
	) -> QueryResultPayload {
		QueryResultPayload::AgentSkills(match target {
			AgentSkillsTarget::Existing { work_id } => match &self.agent {
				Some(agent) => agent.skills(work_id.as_str(), filter).await,
				None => AgentSkillsResult::Unavailable,
			},
			AgentSkillsTarget::New { request } => match (
				self.conversations.runtime(),
				self.agent.as_ref().and_then(|agent| agent.skill_roots()),
			) {
				(Some(runtime), Some(roots)) =>
					runtime.initial_skills(query_id, request.clone(), filter.into(), roots).await,
				_ => AgentSkillsResult::Unavailable,
			},
		})
	}

	async fn query_product_state(&self, payload: &QueryPayload) -> QueryResultPayload {
		match payload {
			QueryPayload::GetDesktopSettings =>
				QueryResultPayload::DesktopSettings(self.desktop_settings().await),
			QueryPayload::ListConversations { after, page_size } =>
				QueryResultPayload::Conversations(
					self.conversation_list(after.as_ref(), page_size.get()).await,
				),
			QueryPayload::GetConversation { conversation_id } =>
				QueryResultPayload::Conversation(self.conversation_get(conversation_id).await),
			QueryPayload::GetDoctorStatus =>
				QueryResultPayload::DoctorStatus(self.refreshed_doctor().await),
			QueryPayload::GetConversationHistory { conversation_id, after, page_size } =>
				QueryResultPayload::ConversationHistory(
					self.conversation_history(conversation_id, after.as_ref(), *page_size).await,
				),
			QueryPayload::GetResetCards { account_id } =>
				QueryResultPayload::ResetCards(self.reset_card_inventory(account_id).await),
			QueryPayload::GetAccountResetCardOperation { account_id } =>
				QueryResultPayload::AccountResetCardOperation(
					self.account_reset_card_operation(account_id).await,
				),
			QueryPayload::GetResetCardOperation { idempotency_key } =>
				QueryResultPayload::ResetCardOperation(
					self.reset_card_operation(idempotency_key.as_str()).await,
				),
			QueryPayload::ListAccounts
			| QueryPayload::InspectAccount { .. }
			| QueryPayload::PrepareAccountRecovery { .. }
			| QueryPayload::GetAccountRecovery { .. }
			| QueryPayload::GetAccountProfile { .. }
			| QueryPayload::GetInitialAccountSelection
			| QueryPayload::GetCodexAuthProjection
			| QueryPayload::GetDeferredCodexAccountSwitch
			| QueryPayload::WaitForAccountObservation { .. } => self.query_accounts(payload).await,
			QueryPayload::GetWorkMap(query) => QueryResultPayload::WorkMap(match &self.store {
				ProductStore::Available(store) => store.work_map(query.clone()).await.ok(),
				ProductStore::Unavailable(_) => None,
			}),
			QueryPayload::ListWorkMethods { owner_id, project_id } =>
				QueryResultPayload::WorkMethods(match &self.store {
					ProductStore::Available(store) => store
						.retained_methods(
							owner_id.as_str().into(),
							project_id.as_ref().map(|id| id.as_str().into()),
						)
						.await
						.ok(),
					ProductStore::Unavailable(_) => None,
				}),
			QueryPayload::ListWork(query) => QueryResultPayload::WorkPage(match &self.store {
				ProductStore::Available(store) => store.work_page(query.clone()).await.ok(),
				ProductStore::Unavailable(_) => None,
			}),
			QueryPayload::GetWorkDetail { work_id, digest, offset } => {
				let result = match &self.store {
					ProductStore::Available(store) =>
						work_portfolio::read(
							store,
							work_id.as_str(),
							digest.as_ref().map(|d| d.as_str()),
							*offset,
						)
						.await,
					ProductStore::Unavailable(_) => WorkDetailResult::Unavailable,
				};

				QueryResultPayload::WorkDetail(result)
			},
			QueryPayload::GetPrivateReviewDetails {
				reviewer_thread_id,
				reviewer_turn_id,
				item_id,
				offset,
			} => {
				let result = match &self.store {
					ProductStore::Available(store) =>
						agent_guardian::private_detail(
							store,
							reviewer_thread_id.as_str(),
							reviewer_turn_id.as_str(),
							item_id.as_str(),
							*offset,
						)
						.await,
					ProductStore::Unavailable(_) => PrivateReviewDetailsResult::Unavailable,
				};

				QueryResultPayload::PrivateReviewDetails(result)
			},
			_ => unreachable!("product-state dispatch accepts only product-state queries"),
		}
	}

	async fn query_input_receipts(&self, work: &str, after: Option<i64>) -> QueryResultPayload {
		QueryResultPayload::AgentInputReceipts(
			query_agent_input_receipts(&self.store, work, after).await,
		)
	}

	async fn query_message_receipt(&self, work: &str, key: &str) -> QueryResultPayload {
		let received = match &self.store {
			ProductStore::Available(store) =>
				store.agent_message_received(work.into(), key.into()).await.unwrap_or(false),
			_ => false,
		};

		QueryResultPayload::AgentMessageReceived(received)
	}

	async fn query_agent_snapshot(&self, archived: bool) -> QueryResultPayload {
		let initializing = self.agent.as_ref().is_some_and(|agent| agent.connection_initializing());
		let before = match &self.agent {
			Some(agent) => agent.runtime_source().await,
			None => None,
		};
		let result = query_agent_snapshot(&self.store).await;
		let mut result = result;

		if let decodex_protocol::AgentSnapshotResult::Available(snapshot) = &mut result {
			if let Some(agent) = &self.agent {
				// A failed restore cannot confirm which retained threads are active.
				// Report failure instead of presenting the archive gate as endless startup.
				if !agent.connection_initializing() && agent.guardian_generation().is_none() {
					if let Some(recovery) = agent.account_quota_recovery() {
						return QueryResultPayload::AgentSnapshot(
							decodex_protocol::AgentSnapshotResult::AccountQuotaRecovery(recovery),
						);
					}

					if snapshot.work_items.iter().any(|work| work.codex_thread_id.is_some()) {
						return QueryResultPayload::AgentSnapshot(
							decodex_protocol::AgentSnapshotResult::Unavailable,
						);
					}
				}

				agent.project_work(snapshot, archived).await;

				if archived && let ProductStore::Available(store) = &self.store {
					match store.pending_agent_deletions().await {
						Ok(pending) => snapshot.archived_work_ids.extend(pending),
						Err(_) =>
							return QueryResultPayload::AgentSnapshot(
								decodex_protocol::AgentSnapshotResult::Unavailable,
							),
					}
				}
			}
			if let Some(agent) = &self.agent
				&& let Some((source, revision)) = agent.snapshot_source().await
				&& before.as_ref() == Some(&source)
			{
				snapshot.runtime_source = Some(source);
				snapshot.model_catalog_revision = NonZeroU32::new(revision);
			}

			snapshot.connection_initializing |= initializing
				|| self.agent.as_ref().is_some_and(|agent| agent.connection_initializing());

			if snapshot.runtime_source.is_none() || snapshot.connection_initializing {
				snapshot.unread_threads.clear();
			}
			if !valid_agent_snapshot(snapshot) {
				result = decodex_protocol::AgentSnapshotResult::Unavailable;
			}
		}

		QueryResultPayload::AgentSnapshot(result)
	}

	async fn query_model_settings(&self, work: &str) -> QueryResultPayload {
		QueryResultPayload::AgentModelSettings(match &self.agent {
			Some(agent) => agent.model_settings(work).await,
			None => AgentModelSettingsResult::Unavailable,
		})
	}

	async fn query_prompt_edit(&self, query: &QueryPayload) -> QueryResultPayload {
		let QueryPayload::GetAgentPromptEdit { work_id, thread_id, review_token, offset } = query
		else {
			unreachable!("prompt edit query")
		};
		let (work, thread) = (work_id.clone(), thread_id.clone());

		QueryResultPayload::AgentPromptEdit(match &self.agent {
			Some(agent) =>
				agent.prompt_edit_status(work, thread, review_token.as_ref(), *offset).await,
			None => PromptEditStatus {
				work_id: work,
				thread_id: thread,
				phase: PromptEditPhase::Unavailable,
				evidence: None,
			},
		})
	}

	async fn query_sample(&self, work: &decodex_protocol::EntityId) -> QueryResultPayload {
		QueryResultPayload::AgentSample(match &self.agent {
			Some(agent) => agent.sample_status(work.clone()).await,
			None => AgentSampleStatus::idle(work.clone()),
		})
	}

	async fn query_recap(&self, work: decodex_protocol::EntityId) -> QueryResultPayload {
		QueryResultPayload::AgentRecap(match &self.agent {
			Some(agent) => agent.recap_status(work).await,
			None => Recaps::default().status(work, None),
		})
	}

	async fn query_native_preferences(&self, query: &QueryPayload) -> QueryResultPayload {
		match query {
			QueryPayload::GetAgentVoiceSettings { work_id } =>
				QueryResultPayload::AgentVoiceSettings(match &self.agent {
					Some(agent) => agent.voice_settings(work_id.as_str()).await,
					None => AgentVoiceSettingsResult::Unavailable,
				}),
			QueryPayload::GetAgentSearchSettings { work_id } =>
				QueryResultPayload::AgentSearchSettings(match &self.agent {
					Some(agent) => agent.search_settings(work_id.as_str()).await,
					None => AgentSearchSettingsResult::Unavailable,
				}),
			QueryPayload::GetAgentContextSettings { work_id } =>
				QueryResultPayload::AgentContextSettings(match &self.agent {
					Some(agent) => agent.context_settings(work_id.as_str()).await,
					None => AgentContextSettingsResult::Unavailable,
				}),
			_ => unreachable!("native preference query routing"),
		}
	}

	async fn query_memory(
		&self,
		work: &str,
		thread: &str,
		digest: Option<&str>,
		offset: usize,
	) -> QueryResultPayload {
		QueryResultPayload::AgentMemory(match &self.agent {
			Some(agent) => agent.memory_summary(work, thread, digest, offset).await,
			None => AgentMemoryResult::Unavailable,
		})
	}

	async fn query_usage_estimate(&self, work: &str) -> QueryResultPayload {
		QueryResultPayload::AgentUsageEstimate(match &self.agent {
			Some(agent) => agent.usage_estimate(work).await,
			None => AgentUsageEstimateResult::Unavailable,
		})
	}

	async fn query_steer_receipt(&self, identity: &AgentSteerIdentity) -> QueryResultPayload {
		let result = match &self.store {
			ProductStore::Available(store) => match store
				.agent_steer_confirmed(
					identity.work_id.as_str().into(),
					identity.thread_id.as_str().into(),
					identity.turn_id.as_str().into(),
					identity.submission_id.as_str().into(),
				)
				.await
			{
				Ok(true) => AgentSteerReceiptResult::Confirmed { identity: identity.clone() },
				Ok(false) => AgentSteerReceiptResult::Unconfirmed,
				Err(_) => AgentSteerReceiptResult::Unavailable,
			},
			_ => AgentSteerReceiptResult::Unavailable,
		};

		QueryResultPayload::AgentSteerReceipt(result)
	}

	async fn query_media(&self, request: &AgentMediaRequest) -> QueryResultPayload {
		QueryResultPayload::AgentMedia(match &self.agent {
			Some(agent) => agent.media(request).await,
			None => AgentMediaResult::Unavailable,
		})
	}

	async fn query_transcript(&self, request: &AgentTranscriptRequest) -> QueryResultPayload {
		QueryResultPayload::AgentTranscript(match &self.agent {
			Some(agent) => agent.transcript(request).await,
			None => AgentTranscriptResult::Unavailable,
		})
	}

	async fn query_scheduled_followup(
		&self,
		work: &decodex_protocol::EntityId,
		thread: &decodex_protocol::EntityId,
		turn: &decodex_protocol::EntityId,
		after: Option<i64>,
	) -> QueryResultPayload {
		QueryResultPayload::AgentScheduledFollowup(match &self.agent {
			Some(agent) => agent.scheduled_followup(work, thread, turn, after).await,
			None => AgentScheduledFollowupResult::Unavailable,
		})
	}

	async fn query_automation_history(&self, query: &QueryPayload) -> QueryResultPayload {
		let (schedule, before) = match query {
			QueryPayload::GetAgentAutomationHistory { before } => (None, *before),
			QueryPayload::GetAgentAutomationScheduleHistory { schedule, before } =>
				(Some(schedule), *before),
			_ => unreachable!("automation history requires a history query"),
		};
		let history = match (&self.store, schedule) {
			(ProductStore::Available(store), Some(schedule)) =>
				crate::agent_host::AgentHost::automation_schedule_history(store, schedule, before)
					.await,
			(ProductStore::Available(store), None) =>
				crate::agent_host::AgentHost::automation_history(store, before).await,
			_ => AgentAutomationHistoryResult::Unavailable,
		};

		QueryResultPayload::AgentAutomationHistory(history)
	}

	async fn query_timeline(
		&self,
		work: &decodex_protocol::EntityId,
		thread: &decodex_protocol::EntityId,
		cursor: Option<&WireText>,
	) -> QueryResultPayload {
		QueryResultPayload::AgentTimeline(match &self.agent {
			Some(agent) =>
				agent.timeline(work.as_str(), thread.as_str(), cursor.map(WireText::as_str)).await,
			None => AgentTimelineResult::Unavailable,
		})
	}

	pub(crate) fn new(
		store: ProductStore,
		process_generations: Option<ProcessGenerationControl>,
		provider_attempts: Option<ProviderAttemptControl>,
		blob_store: Option<BlobStore>,
		conversations: ConversationCapability,
		doctor: DoctorReport,
	) -> Self {
		let (publication_stop, _) = watch::channel(false);
		let agent = match (&store, conversations.runtime()) {
			(ProductStore::Available(store), Some(runtime)) =>
				Some(crate::agent_host::AgentHost::new(store.clone(), runtime.clone())),
			_ => None,
		};

		Self {
			agent_publication_revision: AtomicU64::new(0),
			agent,
			store,
			process_generations,
			provider_attempts,
			blob_store,
			accounts: None,
			publication_stop,
			reset_cards: None,
			native_preparation: None,
			account_observations: None,
			account_login: None,
			conversations,
			doctor,
			simulations: native_diagnostics::Simulations::default(),
		}
	}

	pub(crate) fn with_accounts(mut self, accounts: Option<Arc<AccountService>>) -> Self {
		self.accounts = accounts;

		self
	}

	pub(crate) fn with_reset_cards(mut self, reset_cards: Option<ApiResetCardRuntime>) -> Self {
		self.reset_cards = reset_cards;

		self
	}

	pub(crate) fn with_native_preparation(
		mut self,
		preparation: Option<NativePreparation>,
	) -> Self {
		self.native_preparation = preparation;

		self
	}

	pub(crate) fn with_account_observations(
		mut self,
		account_observations: Option<AccountObservationService>,
	) -> Self {
		self.agent =
			self.agent.take().map(|agent| agent.with_observations(account_observations.clone()));
		self.account_observations = account_observations;

		self
	}

	pub(crate) fn with_account_login(
		mut self,
		account_login: Option<Arc<AccountLoginManager>>,
	) -> Self {
		self.account_login = account_login;

		self
	}

	fn request_account_observation_refresh(&self) {
		if let Some(observations) = &self.account_observations {
			observations.request_refresh();
		}
	}

	async fn invalidate_account_observation(&self, entity_id: &decodex_protocol::EntityId) {
		let Some(observations) = &self.account_observations else {
			return;
		};
		let Ok(account_id) = AccountId::new(entity_id.as_str()) else {
			return;
		};

		observations.invalidate_account(&account_id).await;
	}

	async fn refreshed_doctor(&self) -> DoctorReport {
		let previous_database = self
			.doctor
			.check(DoctorComponent::ProductStore)
			.expect("the closed doctor report includes the product store")
			.status;
		let preparation = self.native_preparation.as_ref().map(NativePreparation::state);
		let (database, native, tests) = tokio::join!(
			self.store.database_status(previous_database),
			native_diagnostics::read(
				|| self.conversations.runtime().and_then(ConversationRuntime::agent_catalog_client),
				preparation.as_ref(),
			),
			self.simulations.run(preparation.as_ref(), self.blob_store.is_some()),
		);
		let checks = self
			.doctor
			.checks()
			.iter()
			.map(|check| match check.component {
				DoctorComponent::ProductStore => DoctorCheck::new(check.component, database),
				DoctorComponent::Conversation => DoctorCheck::new(
					check.component,
					bootstrap::conversation_doctor(&self.conversations),
				),
				DoctorComponent::PluginReadiness => native.plugins,
				DoctorComponent::BlobIntegrity => tests.storage.unwrap_or(*check),
				DoctorComponent::AppServerCapability(capability) =>
					tests.result(native.capability(capability)),
				_ => *check,
			})
			.collect();

		DoctorReport::new(self.doctor.server_id().clone(), self.doctor.version(), checks)
			.expect("refresh preserves the bounded closed doctor shape")
			.with_native_process(native.process)
	}
}

impl ServiceApplication {
	async fn desktop_settings(&self) -> DesktopSettingsResult {
		let ProductStore::Available(store) = &self.store else {
			return DesktopSettingsResult::Unavailable;
		};

		store
			.read_desktop_settings()
			.await
			.ok()
			.and_then(|settings| desktop_settings_dto(settings).ok())
			.map_or(DesktopSettingsResult::Unavailable, DesktopSettingsResult::Available)
	}

	async fn execute_desktop_settings(
		&self,
		command: &CommandEnvelope,
	) -> Result<ApplicationPublication, CommandError> {
		let CommandPayload::SetDesktopSettings { auto_activate_quota } = &command.payload else {
			return Err(application_unavailable("desktop settings command is invalid"));
		};
		let expected = command.expected_revision.ok_or_else(|| {
			application_unavailable("desktop settings expected revision is required")
		})?;
		let expected_revision = i64::try_from(expected.0)
			.map_err(|_| application_unavailable("desktop settings revision is invalid"))?;
		let ProductStore::Available(store) = &self.store else {
			return Err(application_unavailable("desktop settings store is unavailable"));
		};
		let settings = store
			.set_desktop_settings(expected_revision, *auto_activate_quota)
			.await
			.map_err(desktop_settings_command_error)?;

		self.request_account_observation_refresh();

		let settings = desktop_settings_dto(settings)
			.map_err(|_| application_unavailable("desktop settings projection is invalid"))?;
		let entity_id = decodex_protocol::EntityId::new(DESKTOP_SETTINGS_ENTITY_ID)
			.expect("desktop settings entity identity is bounded");

		Ok(ApplicationPublication {
			channel: Channel::Control,
			entity_id,
			entity_revision: settings.revision,
			result: ResultPayload::DesktopSettingsChanged { settings },
			event: EventPayload::DesktopSettingsChanged { settings },
		})
	}

	async fn account_list(&self) -> AccountsResult {
		let Some(service) = &self.accounts else {
			return AccountsResult::Unavailable;
		};
		// Account rows and routing are independent capabilities. The row read must not acquire
		// routing's all-account lock, and a transient routing read conflict must not erase fresh
		// account observations from the panel.
		let Ok(accounts) = service.list().await else {
			return AccountsResult::Unavailable;
		};
		let mut rows = Vec::with_capacity(accounts.len());

		for inspection in accounts {
			let Ok(account) = self.observed_account_dto(inspection.account).await else {
				return AccountsResult::Unavailable;
			};

			rows.push(account);
		}

		let routing =
			service.routing_control().await.ok().and_then(|routing| routing_dto(routing).ok());

		AccountsResult::Available { accounts: rows, routing }
	}

	async fn observed_account_dto(&self, account: AccountRecord) -> Result<AccountDto, ()> {
		let credits = match &self.account_observations {
			Some(observations) =>
				observations.credit_balance(&account.account_id, account.revision).await,
			None => None,
		};
		let mut row = account_dto(account)?;

		row.credits = credits.map(|balance| AccountCreditsDto {
			has_credits: balance.has_credits,
			unlimited: balance.unlimited,
			balance_micros: balance.balance_micros,
			balance_decimal: balance.balance_decimal,
		});

		Ok(row)
	}

	async fn account_inspect(
		&self,
		account_id: &decodex_protocol::EntityId,
	) -> AccountInspectResult {
		let Some(service) = &self.accounts else {
			return AccountInspectResult::Unavailable;
		};
		let Ok(account_id) = AccountId::new(account_id.as_str()) else {
			return AccountInspectResult::NotFound;
		};

		match service.inspect(&account_id).await {
			Ok(inspection) if inspection.account.tombstoned => AccountInspectResult::NotFound,
			Ok(inspection) => self
				.observed_account_dto(inspection.account)
				.await
				.map(Box::new)
				.map(AccountInspectResult::Available)
				.unwrap_or(AccountInspectResult::Unavailable),
			Err(AccountLifecycleError::AccountMissing) => AccountInspectResult::NotFound,
			Err(_) => AccountInspectResult::Unavailable,
		}
	}

	async fn codex_auth_projection(&self) -> CodexAuthProjectionResult {
		let Some(service) = &self.accounts else {
			return CodexAuthProjectionResult::Unavailable;
		};

		match service.codex_auth_projection().await {
			CodexAuthProjectionInspection::Current {
				account_id,
				account_revision,
				projection_digest,
			} => {
				let result = (
					decodex_protocol::EntityId::new(account_id.as_str().to_owned()),
					u64::try_from(account_revision).map(EntityRevision),
					Sha256Digest::new(projection_digest),
				);

				match result {
					(Ok(account_id), Ok(account_revision), Ok(projection_digest))
						if account_revision.0 > 0 =>
						CodexAuthProjectionResult::Current {
							account_id,
							account_revision,
							projection_digest,
						},
					_ => CodexAuthProjectionResult::Unavailable,
				}
			},
			CodexAuthProjectionInspection::Unmanaged => CodexAuthProjectionResult::Unmanaged,
			CodexAuthProjectionInspection::Unavailable => CodexAuthProjectionResult::Unavailable,
		}
	}

	async fn query_accounts(&self, payload: &QueryPayload) -> QueryResultPayload {
		match payload {
			QueryPayload::ListAccounts => QueryResultPayload::Accounts(self.account_list().await),
			QueryPayload::InspectAccount { account_id } =>
				QueryResultPayload::Account(self.account_inspect(account_id).await),
			QueryPayload::PrepareAccountRecovery { source, action } =>
				self.prepare_account_recovery(source, *action).await,
			QueryPayload::GetAccountRecovery { account_id, account_revision } =>
				self.account_recovery(account_id, *account_revision).await,
			QueryPayload::GetAccountProfile { account_id, include_email } =>
				QueryResultPayload::AccountProfile(
					self.account_profile(account_id, *include_email).await,
				),
			QueryPayload::GetInitialAccountSelection =>
				QueryResultPayload::InitialAccountSelection(self.initial_account_selection().await),
			QueryPayload::GetCodexAuthProjection =>
				QueryResultPayload::CodexAuthProjection(self.codex_auth_projection().await),
			QueryPayload::GetDeferredCodexAccountSwitch =>
				QueryResultPayload::DeferredCodexAccountSwitch(self.accounts.as_ref().and_then(
					|service| service.deferred_codex_account_switch(self.doctor.server_id()),
				)),
			QueryPayload::WaitForAccountObservation { after_generation, request_refresh } =>
				self.query_account_observation(*after_generation, *request_refresh == Some(true))
					.await,
			_ => unreachable!("account query dispatch"),
		}
	}

	async fn prepare_account_recovery(
		&self,
		source: &decodex_protocol::AccountRecoveryResult,
		action: AccountRecoveryAction,
	) -> QueryResultPayload {
		QueryResultPayload::AccountRecoveryPreparation(match &self.account_observations {
			Some(observations) => observations.prepare_recovery(source, action).await,
			None => AccountRecoveryPreparation::Unavailable,
		})
	}

	async fn account_recovery(
		&self,
		account_id: &decodex_protocol::EntityId,
		account_revision: EntityRevision,
	) -> QueryResultPayload {
		QueryResultPayload::AccountRecovery(match &self.account_observations {
			Some(observations) => observations.recovery(account_id, account_revision).await,
			None => decodex_protocol::AccountRecoveryResult {
				account_id: account_id.clone(),
				account_revision,
				observed_at_unix_micros: None,
				state: AccountRecoveryState::Unavailable,
			},
		})
	}

	async fn account_profile(
		&self,
		account_id: &decodex_protocol::EntityId,
		include_email: bool,
	) -> AccountProfileResult {
		let Ok(account_id) = AccountId::new(account_id.as_str()) else {
			return unavailable_account_profile(AccountProfileErrorDto::InvalidRequest);
		};
		let Some(observations) = &self.account_observations else {
			return unavailable_account_profile(AccountProfileErrorDto::ProductStateUnavailable);
		};
		let Some(profile) = observations.account_profile(&account_id, include_email).await else {
			return unavailable_account_profile(AccountProfileErrorDto::ProductStateUnavailable);
		};

		match profile {
			AccountProfileRuntimeResult::Current(profile) => account_profile_dto(profile)
				.map(Box::new)
				.map(AccountProfileResult::Current)
				.unwrap_or_else(|()| {
					unavailable_account_profile(AccountProfileErrorDto::ProductStateUnavailable)
				}),
			AccountProfileRuntimeResult::Cached { profile, refresh_error } =>
				match account_profile_dto(profile) {
					Ok(profile) => AccountProfileResult::Cached {
						profile: Box::new(profile),
						refresh_error: account_profile_error_dto(refresh_error),
					},
					Err(()) =>
						unavailable_account_profile(AccountProfileErrorDto::ProductStateUnavailable),
				},
			AccountProfileRuntimeResult::Unavailable { claims, error } =>
				account_profile_unavailable_dto(claims, error).unwrap_or_else(|()| {
					unavailable_account_profile(AccountProfileErrorDto::ProductStateUnavailable)
				}),
		}
	}

	async fn initial_account_selection(&self) -> AccountInitialSelectionResult {
		let Some(service) = &self.accounts else {
			return AccountInitialSelectionResult::Unavailable;
		};
		let Some(now_unix_micros) = application_unix_micros() else {
			return AccountInitialSelectionResult::Unavailable;
		};

		match service.select_initial(now_unix_micros).await {
			Ok(selected) => match (
				decodex_protocol::EntityId::new(selected.account.account_id.as_str().to_owned()),
				u64::try_from(selected.account.revision).map(EntityRevision),
			) {
				(Ok(account_id), Ok(account_revision)) =>
					AccountInitialSelectionResult::Selected { account_id, account_revision },
				_ => AccountInitialSelectionResult::Unavailable,
			},
			Err(failure) => {
				let account_id = failure
					.account_id
					.map(|account_id| {
						decodex_protocol::EntityId::new(account_id.as_str().to_owned())
					})
					.transpose();

				match account_id {
					Ok(account_id) => AccountInitialSelectionResult::RecoveryRequired {
						account_id,
						action: selection_recovery_dto(failure.recovery),
					},
					Err(_) => AccountInitialSelectionResult::Unavailable,
				}
			},
		}
	}

	async fn execute_account_command(
		&self,
		command: &CommandEnvelope,
	) -> Result<ApplicationPublication, CommandError> {
		validate_account_command_envelope(command)?;

		if self.accounts.is_none() {
			return Err(application_unavailable("account service is unavailable"));
		}

		let (kind, entity_id, expected_revision) = account_command_descriptor(command)?;
		let ProductStore::Available(store) = &self.store else {
			return Err(application_unavailable("account product state is unavailable"));
		};
		let request = serde_json::to_vec(&command.payload)
			.map_err(|_| account_rejection(AccountCommandRejectionDto::InvalidRequest, None))?;
		let identity = CommandIdentity::new(command.idempotency_key.as_str(), &request)
			.map_err(map_account_store_command_error)?;
		let claim =
			store.reserve_account_command(&identity, kind, &entity_id, expected_revision).await;
		let reserved = match claim.map_err(map_account_store_command_error)? {
			AccountCommandReceiptClaim::Owned(lease) => ReservedAccountCommand::Owned(lease),
			AccountCommandReceiptClaim::Pending(_)
				if kind == AccountCommandKind::ChangeDeferredCodexAccountSwitch =>
				return Err(CommandError::AcceptanceUnknown),
			AccountCommandReceiptClaim::Pending(value)
			| AccountCommandReceiptClaim::Replayed(value) => ReservedAccountCommand::Replayed(Box::new(
				decode_account_command_receipt(value).map_err(|_| {
					application_unavailable("account command receipt is incompatible")
				})?,
			)),
		};
		let lease = match reserved {
			ReservedAccountCommand::Owned(lease) => lease,
			ReservedAccountCommand::Replayed(result) => return *result,
		};

		self.execute_atomic_account_command(command, lease).await
	}

	async fn execute_atomic_account_command(
		&self,
		command: &CommandEnvelope,
		lease: AccountCommandReceiptLease,
	) -> Result<ApplicationPublication, CommandError> {
		let Some(service) = &self.accounts else {
			return Err(CommandError::AcceptanceUnknown);
		};
		let value = match &command.payload {
			CommandPayload::EnrollAccountFromSharedCodex { .. }
			| CommandPayload::ImportAccountCredentialFile { .. } => {
				return execute_account_enrollment(service, command, lease).await;
			},
			CommandPayload::LogoutAccount { operation_id, account_id } => {
				let operation_id = operation_id_from_wire(operation_id)?;
				let account_id = account_id_from_wire(account_id)?;
				let expected = required_expected_revision(command)?;

				service
					.logout_command(lease, operation_id, &account_id, expected, |result| {
						encode_account_command_receipt(
							&result
								.map_err(account_lifecycle_command_error)
								.and_then(|account| account_logout_publication(account.clone())),
						)
					})
					.await
			},
			CommandPayload::RefreshAccount { operation_id, account_id } => {
				let operation_id = operation_id_from_wire(operation_id)?;
				let account_id = account_id_from_wire(account_id)?;
				let expected = required_expected_revision(command)?;

				service
					.refresh_command(lease, operation_id, &account_id, expected, |result| {
						encode_account_command_receipt(
							&result
								.map_err(account_lifecycle_command_error)
								.and_then(|account| account_changed_publication(account.clone())),
						)
					})
					.await
			},
			CommandPayload::SwitchCodexAccount { account_id, replace_shared_login } => {
				let account_id = account_id_from_wire(account_id)?;

				service
					.switch_codex_account_command(
						lease,
						&account_id,
						replace_shared_login.as_ref().map(Sha256Digest::as_str),
						|result| {
							encode_account_command_receipt(&codex_account_switch_result(result))
						},
					)
					.await
			},
			CommandPayload::DeferCodexAccountSwitch { account_id }
			| CommandPayload::CancelDeferredCodexAccountSwitch { account_id, .. } => {
				return self.execute_deferred_switch(service, command, lease, account_id).await;
			},

			CommandPayload::RouteAccount { .. } => return self.reject_routing_command(lease).await,
			CommandPayload::RecoverAccountOperation { operation_id, action } => {
				return Self::execute_recovery_command(
					service,
					command,
					lease,
					operation_id,
					action,
				)
				.await;
			},
			CommandPayload::SetAccountEnabled { account_id, enabled } => {
				let account_id = account_id_from_wire(account_id)?;
				let expected = required_expected_revision(command)?;

				service
					.set_account_enabled_command(
						lease,
						&account_id,
						expected,
						*enabled,
						encode_account_enablement_receipt,
					)
					.await
			},
			CommandPayload::SetBalancedAccountSelection => {
				let expected_routing_revision = required_expected_revision(command)?;

				service
					.set_balanced_selection_command(lease, expected_routing_revision, |outcome| {
						encode_account_command_receipt(&routing_command_result(outcome))
					})
					.await
			},
			CommandPayload::SetAccountOrder { order } => {
				let expected_routing_revision = required_expected_revision(command)?;
				let order =
					order.iter().map(account_id_from_wire).collect::<Result<Vec<_>, _>>()?;

				service
					.set_account_order_command(
						lease,
						expected_routing_revision,
						&order,
						|outcome| encode_account_command_receipt(&routing_command_result(outcome)),
					)
					.await
			},
			_ => unreachable!("account command validation accepts only account mutations"),
		};

		decode_completed_account_command(value)
	}

	async fn reject_routing_command(
		&self,
		lease: AccountCommandReceiptLease,
	) -> Result<ApplicationPublication, CommandError> {
		let rejection = account_rejection(AccountCommandRejectionDto::InvalidRequest, None);
		let ProductStore::Available(store) = &self.store else {
			return Err(CommandError::AcceptanceUnknown);
		};
		let response = encode_account_command_receipt(&Err(rejection))
			.map_err(map_account_store_command_error)?;

		store
			.complete_account_command(lease, &response)
			.await
			.map_err(map_account_store_command_error)?;

		decode_completed_account_command(Ok(response))
	}

	async fn execute_deferred_switch(
		&self,
		service: &AccountService,
		command: &CommandEnvelope,
		lease: AccountCommandReceiptLease,
		account_id: &decodex_protocol::EntityId,
	) -> Result<ApplicationPublication, CommandError> {
		let canonical = account_id_from_wire(account_id)?;
		let pending = match &command.payload {
			CommandPayload::CancelDeferredCodexAccountSwitch { request_id, .. } => service
				.cancel_deferred_codex_account_switch(
					self.doctor.server_id(),
					request_id,
					&canonical,
				)
				.map(|()| None),
			_ => service
				.defer_codex_account_switch(
					self.doctor.server_id(),
					&command.idempotency_key,
					&canonical,
				)
				.await
				.map(Some),
		};
		let publication = pending.map_err(codex_account_switch_failure).and_then(|pending| {
			let digest = BlobHash::digest(command.idempotency_key.as_str().as_bytes()).to_hex();
			let entity_id =
				decodex_protocol::EntityId::new(format!("deferred-codex-switch/{digest}"))
					.map_err(|_| application_unavailable("invalid deferred sign-in change"))?;

			Ok(ApplicationPublication {
				channel: Channel::AccountsHealth,
				entity_id,
				entity_revision: EntityRevision(1),
				result: ResultPayload::DeferredCodexAccountSwitchChanged { pending },
				event: EventPayload::DeferredCodexAccountSwitchChanged {
					account_id: account_id.clone(),
				},
			})
		});
		let value = encode_account_command_receipt(&publication)
			.map_err(map_account_store_command_error)?;
		let ProductStore::Available(store) = &self.store else {
			return Err(CommandError::AcceptanceUnknown);
		};

		store
			.complete_account_command(lease, &value)
			.await
			.map_err(map_account_store_command_error)?;

		publication
	}

	async fn execute_recovery_command(
		service: &AccountService,
		command: &CommandEnvelope,
		lease: AccountCommandReceiptLease,
		operation_id: &decodex_protocol::EntityId,
		action: &AccountManualRecoveryActionDto,
	) -> Result<ApplicationPublication, CommandError> {
		let operation_id = operation_id_from_wire(operation_id)?;
		let expected = required_expected_revision(command)?;
		let action = account_manual_recovery_action(action);
		let publication_operation_id = operation_id.clone();
		let value = service
			.recover_operation_command(lease, &operation_id, expected, action, move |result| {
				encode_account_command_receipt(
					&result.map_err(account_lifecycle_command_error).and_then(
						|(outcome, account)| {
							account_recovery_publication(
								publication_operation_id,
								outcome,
								account.clone(),
							)
						},
					),
				)
			})
			.await;

		decode_completed_account_command(value)
	}

	async fn reset_card_inventory(
		&self,
		account_id: &decodex_protocol::EntityId,
	) -> ResetCardInventoryResult {
		let Some(observations) = &self.account_observations else {
			return ResetCardInventoryResult::Unavailable {
				error: ResetCardError::ProductStateUnavailable,
			};
		};
		let Ok(account_id) = AccountId::new(account_id.as_str()) else {
			return ResetCardInventoryResult::Unavailable { error: ResetCardError::InvalidRequest };
		};

		match observations.reset_card_inventory(&account_id).await {
			Ok(ResetCardInventoryObservation::Available(inventory)) => {
				let account_id =
					decodex_protocol::EntityId::new(inventory.account_id.as_str().to_owned())
						.map_err(|_| ());
				let account_revision =
					u64::try_from(inventory.account_revision).map(EntityRevision).map_err(|_| ());
				let cards = inventory
					.cards
					.into_iter()
					.map(|descriptor| {
						ResetCardDescriptorDto::new(
							descriptor.granted_at().unix_seconds(),
							descriptor.expires_at().map(ResetCardTimestamp::unix_seconds),
						)
						.map(|descriptor| ResetCardObservationDto { descriptor })
						.map_err(|_| ())
					})
					.collect::<Result<Vec<_>, _>>();
				let five_hour_quota = quota_dto(inventory.five_hour_quota);
				let seven_day_quota = quota_dto(inventory.seven_day_quota);

				match (account_id, account_revision, cards, five_hour_quota, seven_day_quota) {
					(
						Ok(account_id),
						Ok(account_revision),
						Ok(cards),
						Ok(five_hour_quota),
						Ok(seven_day_quota),
					) => ResetCardInventoryResult::Available {
						account_id,
						account_revision,
						reported_available_count: inventory.reported_available_count,
						details_complete: inventory.details_complete,
						cards,
						five_hour_quota,
						seven_day_quota,
					},
					_ => ResetCardInventoryResult::Unavailable {
						error: ResetCardError::InventoryIncomplete,
					},
				}
			},
			Ok(ResetCardInventoryObservation::ObservationFailed(failure)) => {
				let account_id =
					decodex_protocol::EntityId::new(failure.account_id.as_str().to_owned());
				let account_revision = u64::try_from(failure.account_revision).map(EntityRevision);
				let five_hour_quota = quota_dto(failure.five_hour_quota);
				let seven_day_quota = quota_dto(failure.seven_day_quota);

				match (account_id, account_revision, five_hour_quota, seven_day_quota) {
					(
						Ok(account_id),
						Ok(account_revision),
						Ok(five_hour_quota),
						Ok(seven_day_quota),
					) => ResetCardInventoryResult::ObservationFailed {
						account_id,
						account_revision,
						five_hour_quota,
						seven_day_quota,
						error: protocol_reset_error(failure.error),
					},
					_ => ResetCardInventoryResult::Unavailable {
						error: ResetCardError::InventoryIncomplete,
					},
				}
			},
			Err(error) =>
				ResetCardInventoryResult::Unavailable { error: protocol_reset_error(error) },
		}
	}

	async fn reset_card_operation(&self, key: &str) -> ResetCardOperationResult {
		let Some(runtime) = &self.reset_cards else {
			return ResetCardOperationResult::Unavailable {
				error: ResetCardError::ProductStateUnavailable,
			};
		};

		operation_query_result(runtime.operation_status(key).await)
	}

	async fn account_reset_card_operation(
		&self,
		account_id: &decodex_protocol::EntityId,
	) -> AccountResetCardOperationResult {
		let Some(runtime) = &self.reset_cards else {
			return AccountResetCardOperationResult::Unavailable {
				error: ResetCardError::ProductStateUnavailable,
			};
		};
		let Ok(account) = AccountId::new(account_id.as_str()) else {
			return AccountResetCardOperationResult::Unavailable {
				error: ResetCardError::InvalidRequest,
			};
		};
		let operation = match runtime.latest_operation(&account).await {
			Ok(Some(operation)) => operation,
			Ok(None) => return AccountResetCardOperationResult::NotFound,
			Err(error) =>
				return AccountResetCardOperationResult::Unavailable {
					error: protocol_reset_error(error),
				},
		};
		let (Ok(key), Ok(descriptor), Ok(revision)) = (
			IdempotencyKey::new(operation.key.clone()),
			ResetCardDescriptorDto::new(operation.granted_at, operation.expires_at),
			u64::try_from(operation.account_revision),
		) else {
			return AccountResetCardOperationResult::Unavailable {
				error: ResetCardError::ProductStateUnavailable,
			};
		};

		AccountResetCardOperationResult::Found(ResetCardOperationView {
			account_id: account_id.clone(),
			account_revision: EntityRevision(revision),
			idempotency_key: key,
			descriptor,
			state: operation_query_result(runtime.operation_status(&operation.key).await),
		})
	}

	async fn conversation_history(
		&self,
		conversation_id: &decodex_protocol::EntityId,
		after: Option<&HistoryCursorToken>,
		page_size: u16,
	) -> ConversationHistoryResult {
		if page_size == 0 || page_size > MAX_HISTORY_PAGE_SIZE {
			return ConversationHistoryResult::Unavailable {
				error: HistoryQueryError::InvalidRequest,
			};
		}

		let Ok(conversation_id) = ConversationId::new(conversation_id.as_str()) else {
			return ConversationHistoryResult::Unavailable {
				error: HistoryQueryError::InvalidRequest,
			};
		};
		let after = match after.map(|cursor| HistoryCursor::parse(cursor.as_str())).transpose() {
			Ok(cursor) => cursor,
			Err(_) => {
				return ConversationHistoryResult::Unavailable {
					error: HistoryQueryError::InvalidRequest,
				};
			},
		};
		let (ProductStore::Available(store), Some(blob_store)) = (&self.store, &self.blob_store)
		else {
			return ConversationHistoryResult::Unavailable {
				error: HistoryQueryError::ProductStateUnavailable,
			};
		};

		match store
			.conversation_history(blob_store, &conversation_id, after.as_ref(), page_size)
			.await
		{
			Ok(page) => {
				let items =
					page.entries.into_iter().map(history_dto).collect::<Result<Vec<_>, _>>();
				let next_cursor = page
					.next_cursor
					.map(|cursor| HistoryCursorToken::new(cursor.encode()))
					.transpose();

				match (items, next_cursor) {
					(Ok(items), Ok(next_cursor)) =>
						ConversationHistoryResult::Page(ConversationHistoryPage {
							items,
							next_cursor,
						}),
					_ => ConversationHistoryResult::Unavailable {
						error: HistoryQueryError::IntegrityUnavailable,
					},
				}
			},
			Err(StoreError::InvalidInput(_)) =>
				ConversationHistoryResult::Unavailable { error: HistoryQueryError::InvalidRequest },
			Err(StoreError::CapacityExhausted(_)) => ConversationHistoryResult::Unavailable {
				error: HistoryQueryError::ResourceExhausted,
			},
			Err(StoreError::Blob(_) | StoreError::Incompatible(_)) =>
				ConversationHistoryResult::Unavailable {
					error: HistoryQueryError::IntegrityUnavailable,
				},
			Err(_) => ConversationHistoryResult::Unavailable {
				error: HistoryQueryError::ProductStateUnavailable,
			},
		}
	}

	async fn conversation_row(
		&self,
		conversation_id: &ConversationId,
	) -> Result<Option<OrdinaryTaskConversationProjection>, ConversationReadError> {
		let ProductStore::Available(store) = &self.store else {
			return Err(ConversationReadError::ProductStateUnavailable);
		};
		let mut rows = store
			.read_ordinary_task_conversations(Some(conversation_id), None, 2)
			.await
			.map_err(|error| conversation_read_error(&error))?;

		if rows.len() > 1 {
			return Err(ConversationReadError::IntegrityUnavailable);
		}

		Ok(rows.pop())
	}

	async fn conversation_list(
		&self,
		after: Option<&ConversationListCursor>,
		page_size: u16,
	) -> ConversationListResult {
		let ProductStore::Available(store) = &self.store else {
			return ConversationListResult::Unavailable {
				error: ConversationReadError::ProductStateUnavailable,
			};
		};
		let after = match after
			.map(|cursor| {
				Ok(OrdinaryTaskConversationCursor {
					updated_at_micros: cursor.updated_at_micros(),
					conversation_id: ConversationId::new(cursor.conversation_id().as_str())
						.map_err(|_| ())?,
				})
			})
			.transpose()
		{
			Ok(after) => after,
			Err(()) => {
				return ConversationListResult::Unavailable {
					error: ConversationReadError::InvalidRequest,
				};
			},
		};
		let requested = usize::from(page_size);
		let Some(limit) = requested.checked_add(1) else {
			return ConversationListResult::Unavailable {
				error: ConversationReadError::InvalidRequest,
			};
		};
		let rows = match store.read_ordinary_task_conversations(None, after.as_ref(), limit).await {
			Ok(rows) => rows,
			Err(error) => {
				return ConversationListResult::Unavailable {
					error: conversation_read_error(&error),
				};
			},
		};
		let mut rows = match rows
			.into_iter()
			.map(|projection| match projection {
				OrdinaryTaskConversationProjection::Current(row) => Ok(row),
				OrdinaryTaskConversationProjection::Archived { .. }
				| OrdinaryTaskConversationProjection::RoutingSuccessorRedirect { .. } => Err(()),
			})
			.collect::<Result<Vec<_>, _>>()
		{
			Ok(rows) => rows,
			Err(()) => {
				return ConversationListResult::Unavailable {
					error: ConversationReadError::IntegrityUnavailable,
				};
			},
		};
		let has_more = rows.len() > requested;

		if has_more {
			rows.pop();
		}

		let next_cursor = if has_more {
			rows.last().and_then(|row| {
				ConversationListCursor::new(
					row.updated_at_micros,
					decodex_protocol::EntityId::new(row.conversation_id.as_str()).ok()?,
				)
				.ok()
			})
		} else {
			None
		};

		if has_more && next_cursor.is_none() {
			return ConversationListResult::Unavailable {
				error: ConversationReadError::IntegrityUnavailable,
			};
		}

		let conversations = rows
			.into_iter()
			.map(|row| {
				let projection = self
					.conversations
					.runtime()
					.and_then(|runtime| runtime.projection(&row.conversation_id));

				conversation_summary_from_row(row, projection)
			})
			.collect::<Result<Vec<_>, _>>();

		match conversations.and_then(|conversations| {
			ConversationListPage::new(conversations, next_cursor).map_err(|_| ())
		}) {
			Ok(page) => ConversationListResult::Available(page),
			Err(()) => ConversationListResult::Unavailable {
				error: ConversationReadError::IntegrityUnavailable,
			},
		}
	}

	async fn conversation_get(
		&self,
		conversation_id: &decodex_protocol::EntityId,
	) -> ConversationResult {
		let Ok(conversation_id) = ConversationId::new(conversation_id.as_str()) else {
			return ConversationResult::Unavailable {
				error: ConversationReadError::InvalidRequest,
			};
		};
		let projection = match self.conversation_row(&conversation_id).await {
			Ok(Some(projection)) => projection,
			Ok(None) => return ConversationResult::NotFound,
			Err(error) => return ConversationResult::Unavailable { error },
		};

		match projection {
			OrdinaryTaskConversationProjection::Current(row) => {
				let local = self
					.conversations
					.runtime()
					.and_then(|runtime| runtime.projection(&conversation_id));

				match conversation_summary_from_row(row, local) {
					Ok(summary) => ConversationResult::Available(summary),
					Err(()) => ConversationResult::Unavailable {
						error: ConversationReadError::IntegrityUnavailable,
					},
				}
			},
			OrdinaryTaskConversationProjection::RoutingSuccessorRedirect {
				source_conversation_id,
				source_revision,
				successor_conversation_id,
				successor_conversation_revision,
			} => match (
				decodex_protocol::EntityId::new(source_conversation_id.as_str()),
				u64::try_from(source_revision),
				decodex_protocol::EntityId::new(successor_conversation_id.as_str()),
				u64::try_from(successor_conversation_revision),
			) {
				(Ok(source), Ok(source_revision), Ok(successor), Ok(successor_revision)) =>
					ConversationResult::RoutingSuccessorRedirect {
						source_conversation_id: source,
						source_conversation_revision: EntityRevision(source_revision),
						successor_conversation_id: successor,
						successor_conversation_revision: EntityRevision(successor_revision),
					},
				_ => ConversationResult::Unavailable {
					error: ConversationReadError::IntegrityUnavailable,
				},
			},
			OrdinaryTaskConversationProjection::Archived {
				conversation_id,
				conversation_revision,
			} => {
				match (
					decodex_protocol::EntityId::new(conversation_id.as_str()),
					u64::try_from(conversation_revision),
				) {
					(Ok(conversation_id), Ok(revision)) if revision > 0 =>
						ConversationResult::Archived {
							conversation_id,
							conversation_revision: EntityRevision(revision),
						},
					_ => ConversationResult::Unavailable {
						error: ConversationReadError::IntegrityUnavailable,
					},
				}
			},
		}
	}

	async fn publish_conversation_routing_successor(
		&self,
		source_conversation_id: &ConversationId,
		source_revision: i64,
		successor_conversation_id: &ConversationId,
		successor_revision: i64,
	) -> Result<ApplicationPublication, CommandError> {
		let successor_id =
			decodex_protocol::EntityId::new(successor_conversation_id.as_str().to_owned())
				.map_err(|_| {
					application_unavailable("Conversation successor identity is incompatible")
				})?;
		let ConversationResult::Available(successor) = self.conversation_get(&successor_id).await
		else {
			return Err(application_unavailable("Conversation successor readback is unavailable"));
		};

		conversation_routing_successor_publication(
			source_conversation_id,
			source_revision,
			successor_conversation_id,
			successor_revision,
			successor,
		)
	}

	async fn conversation_command_row(
		&self,
		conversation_id: &ConversationId,
		expected: Option<EntityRevision>,
	) -> Result<OrdinaryTaskConversationReadback, CommandError> {
		let projection = self
			.conversation_row(conversation_id)
			.await
			.map_err(|_| application_unavailable("Conversation readback is unavailable"))?
			.ok_or_else(conversation_conflict)?;
		let OrdinaryTaskConversationProjection::Current(row) = projection else {
			return Err(conversation_conflict());
		};
		let actual = EntityRevision(
			u64::try_from(row.conversation_revision).map_err(|_| conversation_conflict())?,
		);
		let expected = expected.ok_or_else(conversation_conflict)?;

		if expected != actual {
			return Err(CommandError::ExpectedRevisionMismatch { expected, actual });
		}

		Ok(row)
	}

	async fn execute_create_conversation(
		&self,
		runtime: &ConversationRuntime,
		command: &CommandEnvelope,
	) -> Result<ConversationOutcome, CommandError> {
		let CommandPayload::CreateConversation {
			conversation_id,
			message,
			working_directory,
			execution,
			initial_model_source,
		} = &command.payload
		else {
			return Err(conversation_conflict());
		};

		if command.expected_revision.is_some() || message.as_str().trim().is_empty() {
			return Err(conversation_conflict());
		}

		let conversation_id =
			ConversationId::new(conversation_id.as_str()).map_err(|_| conversation_conflict())?;

		Ok(runtime
			.create(CreateConversation {
				initial_model_source: runtime_initial_model_source(initial_model_source.as_deref())
					.map_err(|()| conversation_conflict())?,
				operation_key: command.idempotency_key.as_str().to_owned(),
				correlation_id: command.correlation_id.as_str().to_owned(),
				causation_id: command.causation_id.as_ref().map(|id| id.as_str().to_owned()),
				conversation_id,
				message: message.as_str().to_owned(),
				working_directory: working_directory.as_str().to_owned(),
				execution: runtime_execution_settings(execution),
			})
			.await)
	}

	async fn execute_model_settings_review(
		&self,
		runtime: &ConversationRuntime,
		command: &CommandEnvelope,
	) -> Result<ApplicationPublication, CommandError> {
		let CommandPayload::ReviewConversationModelSettings { conversation_id, execution, source } =
			&command.payload
		else {
			return Err(conversation_conflict());
		};
		let ProductStore::Available(store) = &self.store else {
			return Err(application_unavailable("Conversation store is unavailable"));
		};
		let id =
			ConversationId::new(conversation_id.as_str()).map_err(|_| conversation_conflict())?;
		let expected_revision = command
			.expected_revision
			.and_then(|value| i64::try_from(value.0).ok())
			.ok_or_else(conversation_conflict)?;
		let outcome = store
			.review_initial_model_settings(
				command.idempotency_key.as_str(),
				&ReviewInitialModelSettings {
					conversation_id: id.clone(),
					expected_revision,
					model: execution.model.as_str().to_owned(),
					reasoning_effort: execution
						.reasoning_effort
						.as_ref()
						.map(|effort| effort.as_str().to_owned()),
					service_tier: execution.service_tier.clone(),
					source: decodex_database::InitialModelSource {
						account_id: AccountId::new(source.account_id.as_str())
							.map_err(|_| conversation_conflict())?,
						account_revision: source.account_revision,
					},
				},
			)
			.await
			.map_err(|_| conversation_conflict())?;
		let InitialModelReviewOutcome::Applied { revision, .. } = outcome else {
			return Err(conversation_conflict());
		};
		let ConversationResult::Available(current) = self.conversation_get(conversation_id).await
		else {
			return Err(application_unavailable("Conversation projection is unavailable"));
		};

		if current.state == ConversationState::RoutingPending
			&& current.conversation_revision.0 == revision as u64
		{
			let outcome = runtime
				.resume_routing(RecoverConversation {
					operation_key: command.idempotency_key.as_str().to_owned(),
					correlation_id: command.correlation_id.as_str().to_owned(),
					causation_id: command
						.causation_id
						.as_ref()
						.map(|value| value.as_str().to_owned()),
					conversation_id: id,
					expected_conversation_revision: revision,
				})
				.await;

			conversation_command_projection(outcome)?;
		}

		let ConversationResult::Available(current) = self.conversation_get(conversation_id).await
		else {
			return Err(application_unavailable("Conversation projection is unavailable"));
		};

		conversation_command_publication(current, false)
	}

	async fn execute_conversation_recovery(
		&self,
		runtime: &ConversationRuntime,
		command: &CommandEnvelope,
	) -> Result<ConversationOutcome, CommandError> {
		let conversation_id = match &command.payload {
			CommandPayload::ResumeConversationRouting { conversation_id } => conversation_id,
			CommandPayload::ResumeConversationEstablishment { conversation_id } => conversation_id,
			_ => return Err(conversation_conflict()),
		};
		let conversation_id =
			ConversationId::new(conversation_id.as_str()).map_err(|_| conversation_conflict())?;
		let row =
			self.conversation_command_row(&conversation_id, command.expected_revision).await?;
		let recoverable = match &command.payload {
			CommandPayload::ResumeConversationRouting { .. } =>
				row.runtime_session_id.is_none()
					&& row.pre_session_state == Some(OrdinaryTaskPreSessionState::RoutingPending),
			CommandPayload::ResumeConversationEstablishment { .. } =>
				(row.runtime_session_id.is_none()
					&& row.pre_session_state
						== Some(OrdinaryTaskPreSessionState::EstablishmentPending))
					|| (row.runtime_session_id.is_some()
						&& row.pre_session_state.is_none()
						&& row.runtime_session_state == Some(RuntimeSessionState::Starting)
						&& !row.has_acknowledged_turn
						&& !row.has_active_provider_attempt
						&& !row.has_unknown_provider_attempt
						&& (!row.has_admitted_user_turn || row.active_turn_id.is_some())),
			_ => false,
		};

		if !recoverable {
			return Err(conversation_conflict());
		}

		let recovery = RecoverConversation {
			operation_key: command.idempotency_key.as_str().to_owned(),
			correlation_id: command.correlation_id.as_str().to_owned(),
			causation_id: command.causation_id.as_ref().map(|id| id.as_str().to_owned()),
			conversation_id,
			expected_conversation_revision: row.conversation_revision,
		};

		Ok(match &command.payload {
			CommandPayload::ResumeConversationRouting { .. } =>
				runtime.resume_routing(recovery).await,
			CommandPayload::ResumeConversationEstablishment { .. } =>
				runtime.resume_establishment(recovery).await,
			_ => return Err(conversation_conflict()),
		})
	}

	async fn execute_conversation_routing_successor(
		&self,
		command: &CommandEnvelope,
	) -> Result<ApplicationPublication, CommandError> {
		let CommandPayload::CreateConversationRoutingSuccessor { conversation_id } =
			&command.payload
		else {
			return Err(conversation_conflict());
		};
		let source_conversation_id =
			ConversationId::new(conversation_id.as_str()).map_err(|_| conversation_conflict())?;
		let projection = self
			.conversation_row(&source_conversation_id)
			.await
			.map_err(|_| application_unavailable("Conversation readback is unavailable"))?
			.ok_or_else(conversation_conflict)?;

		match projection {
			OrdinaryTaskConversationProjection::Archived { .. } => Err(conversation_conflict()),
			OrdinaryTaskConversationProjection::RoutingSuccessorRedirect {
				source_conversation_id: redirected_source,
				source_revision,
				successor_conversation_id,
				successor_conversation_revision,
			} => {
				let expected = command.expected_revision.ok_or_else(conversation_conflict)?;
				let source_revision_wire =
					u64::try_from(source_revision).map_err(|_| conversation_conflict())?;

				if redirected_source != source_conversation_id
					|| expected.0.checked_add(1) != Some(source_revision_wire)
				{
					return Err(conversation_conflict());
				}

				self.publish_conversation_routing_successor(
					&redirected_source,
					source_revision,
					&successor_conversation_id,
					successor_conversation_revision,
				)
				.await
			},
			OrdinaryTaskConversationProjection::Current(row) => {
				let actual = EntityRevision(
					u64::try_from(row.conversation_revision)
						.map_err(|_| conversation_conflict())?,
				);
				let expected = command.expected_revision.ok_or_else(conversation_conflict)?;

				if expected != actual {
					return Err(CommandError::ExpectedRevisionMismatch { expected, actual });
				}
				if row.runtime_session_id.is_some()
					|| !matches!(
						row.pre_session_state,
						Some(
							OrdinaryTaskPreSessionState::QuotaExhausted
								| OrdinaryTaskPreSessionState::NoRoute
						)
					) {
					return Err(conversation_conflict());
				}

				let ProductStore::Available(store) = &self.store else {
					return Err(application_unavailable(
						"Conversation successor persistence is unavailable",
					));
				};
				let operation_key = command.idempotency_key.as_str().to_owned();
				let execution = RoutingSuccessorExecutionCommand::new(
					&operation_key,
					source_conversation_id,
					row.conversation_revision,
				);
				let result = ExecutionCoordinator
					.successor_to_route(store, &execution)
					.await
					.map_err(|_| conversation_conflict())?;
				let relation = result.successor;

				if let ConversationCapability::Ready(runtime) = &self.conversations {
					runtime
						.start_preplanned_initial(
							RecoverConversation {
								operation_key,
								correlation_id: command.correlation_id.as_str().to_owned(),
								causation_id: command
									.causation_id
									.as_ref()
									.map(|id| id.as_str().to_owned()),
								conversation_id: relation.successor_conversation_id.clone(),
								expected_conversation_revision: relation.successor_revision,
							},
							result.routing,
						)
						.await;
				}

				self.publish_conversation_routing_successor(
					&relation.source_conversation_id,
					relation.source_revision,
					&relation.successor_conversation_id,
					relation.successor_revision,
				)
				.await
			},
		}
	}

	async fn execute_submit_conversation_turn(
		&self,
		runtime: &ConversationRuntime,
		command: &CommandEnvelope,
	) -> Result<ConversationOutcome, CommandError> {
		let CommandPayload::SubmitConversationTurn {
			conversation_id,
			turn_id,
			message,
			working_directory,
			execution,
			overrides,
		} = &command.payload
		else {
			return Err(conversation_conflict());
		};

		if message.as_str().trim().is_empty() {
			return Err(conversation_conflict());
		}

		let conversation_id =
			ConversationId::new(conversation_id.as_str()).map_err(|_| conversation_conflict())?;
		let turn_id = TurnId::new(turn_id.as_str()).map_err(|_| conversation_conflict())?;

		self.conversation_command_row(&conversation_id, command.expected_revision).await?;

		Ok(runtime
			.submit_turn(SubmitConversationTurn {
				operation_key: command.idempotency_key.as_str().to_owned(),
				correlation_id: command.correlation_id.as_str().to_owned(),
				causation_id: command.causation_id.as_ref().map(|id| id.as_str().to_owned()),
				conversation_id,
				turn_id,
				message: message.as_str().to_owned(),
				working_directory: working_directory.as_str().to_owned(),
				execution: runtime_execution_settings(execution),
				overrides: *overrides,
			})
			.await)
	}

	async fn execute_interrupt_conversation(
		&self,
		runtime: &ConversationRuntime,
		command: &CommandEnvelope,
	) -> Result<ConversationOutcome, CommandError> {
		let CommandPayload::InterruptConversation { conversation_id, turn_id } = &command.payload
		else {
			return Err(conversation_conflict());
		};
		let conversation_id =
			ConversationId::new(conversation_id.as_str()).map_err(|_| conversation_conflict())?;
		let turn_id = TurnId::new(turn_id.as_str()).map_err(|_| conversation_conflict())?;
		let row =
			self.conversation_command_row(&conversation_id, command.expected_revision).await?;
		let Some(projection) = runtime.projection(&conversation_id) else {
			return Err(CommandError::ConversationRecoveryRequired {
				action: if row.active_turn_id.as_ref() == Some(&turn_id) {
					ConversationRecoveryAction::ResolvePriorActiveTurn
				} else {
					ConversationRecoveryAction::StartNewConversation
				},
			});
		};

		if projection.readback.active_turn_id.as_ref() != Some(&turn_id) {
			return Err(conversation_conflict());
		}

		Ok(runtime.interrupt(&conversation_id))
	}

	async fn execute_control_conversation(
		&self,
		runtime: &ConversationRuntime,
		command: &CommandEnvelope,
	) -> Result<ApplicationPublication, CommandError> {
		let (conversation_id, archive) = match &command.payload {
			CommandPayload::RefreshConversation { conversation_id } => (conversation_id, false),
			CommandPayload::ArchiveConversation { conversation_id } => (conversation_id, true),
			_ => return Err(conversation_conflict()),
		};
		let core_id =
			ConversationId::new(conversation_id.as_str()).map_err(|_| conversation_conflict())?;
		let row = self.conversation_command_row(&core_id, command.expected_revision).await?;

		if row.has_active_provider_attempt {
			return Err(conversation_busy());
		}
		if row.active_turn_id.is_some() != row.active_turn_revision.is_some() {
			return Err(conversation_conflict());
		}

		let runtime_session_id = row.runtime_session_id.ok_or_else(conversation_conflict)?;
		let runtime_session_revision =
			row.runtime_session_revision.ok_or_else(conversation_conflict)?;

		match runtime
			.control_thread(ControlConversation {
				operation_key: command.idempotency_key.as_str().to_owned(),
				conversation_id: core_id,
				expected_conversation_revision: row.conversation_revision,
				runtime_session_id,
				expected_runtime_session_revision: runtime_session_revision,
				active_turn_id: row.active_turn_id,
				active_turn_revision: row.active_turn_revision,
				archive,
			})
			.await
		{
			ConversationControlOutcome::Current => {
				let ConversationResult::Available(conversation) =
					self.conversation_get(conversation_id).await
				else {
					return Err(application_unavailable(
						"Conversation refresh readback is unavailable",
					));
				};

				conversation_command_publication(conversation, false)
			},
			ConversationControlOutcome::Archived { conversation_revision } => {
				let revision = EntityRevision(
					u64::try_from(conversation_revision).map_err(|_| conversation_conflict())?,
				);

				Ok(ApplicationPublication {
					channel: Channel::ConversationStream,
					entity_id: conversation_id.clone(),
					entity_revision: revision,
					result: ResultPayload::ConversationArchived {
						conversation_id: conversation_id.clone(),
						conversation_revision: revision,
					},
					event: EventPayload::ConversationArchived {
						conversation_id: conversation_id.clone(),
						conversation_revision: revision,
					},
				})
			},
			ConversationControlOutcome::Busy => Err(conversation_busy()),
			ConversationControlOutcome::Conflict => Err(conversation_conflict()),
			ConversationControlOutcome::OutcomeUnknown => Err(CommandError::AcceptanceUnknown),
			ConversationControlOutcome::Unavailable =>
				Err(application_unavailable("Conversation thread control is unavailable")),
		}
	}

	async fn execute_conversation(
		&self,
		command: &CommandEnvelope,
	) -> Result<ApplicationPublication, CommandError> {
		self.prepare_conversation_execution(command).await
	}
}

impl ServiceApplication {
	// Select the operation before polling it so inactive command futures do not
	// reserve stack space throughout native startup and dispatch.
	fn prepare_conversation_execution<'a>(
		&'a self,
		command: &'a CommandEnvelope,
	) -> Pin<Box<dyn Future<Output = Result<ApplicationPublication, CommandError>> + Send + 'a>>
	{
		if matches!(&command.payload, CommandPayload::CreateConversationRoutingSuccessor { .. }) {
			return Box::pin(self.execute_conversation_routing_successor(command));
		}

		let runtime = match &self.conversations {
			ConversationCapability::Ready(runtime) => runtime,
			ConversationCapability::Unavailable(reason) => {
				return Box::pin(future::ready(Err(CommandError::ConversationUnavailable {
					unavailable_reason: *reason,
				})));
			},
		};

		if matches!(&command.payload, CommandPayload::ReviewConversationModelSettings { .. }) {
			return Box::pin(self.execute_model_settings_review(runtime, command));
		}
		if matches!(
			&command.payload,
			CommandPayload::RefreshConversation { .. } | CommandPayload::ArchiveConversation { .. }
		) {
			return Box::pin(self.execute_control_conversation(runtime, command));
		}

		Box::pin(self.execute_projected_conversation(runtime, command))
	}

	async fn execute_projected_conversation(
		&self,
		runtime: &ConversationRuntime,
		command: &CommandEnvelope,
	) -> Result<ApplicationPublication, CommandError> {
		let outcome = match &command.payload {
			CommandPayload::CreateConversation { .. } =>
				self.execute_create_conversation(runtime, command).await?,
			CommandPayload::ResumeConversationRouting { .. }
			| CommandPayload::ResumeConversationEstablishment { .. } =>
				self.execute_conversation_recovery(runtime, command).await?,
			CommandPayload::SubmitConversationTurn { .. } =>
				self.execute_submit_conversation_turn(runtime, command).await?,
			CommandPayload::InterruptConversation { .. } =>
				self.execute_interrupt_conversation(runtime, command).await?,
			_ => return Err(conversation_conflict()),
		};
		let (conversation_id, interrupt) = conversation_command_projection(outcome)?;
		let conversation_id = decodex_protocol::EntityId::new(conversation_id.as_str().to_owned())
			.map_err(|_| application_unavailable("Conversation projection is unavailable"))?;
		let ConversationResult::Available(conversation) =
			self.conversation_get(&conversation_id).await
		else {
			return Err(application_unavailable("Conversation projection is unavailable"));
		};

		conversation_command_publication(conversation, interrupt)
	}
}

impl ServiceApplication {
	async fn conversation_event_publication(
		&self,
		outcome: ConversationOutcome,
	) -> Option<ApplicationEventPublication> {
		match outcome {
			ConversationOutcome::HistoryChanged { readback, history_item_id } =>
				Some(ApplicationEventPublication {
					correlation_id: CorrelationId::new(readback.correlation_id.as_deref()?).ok()?,
					causation_id: readback
						.causation_id
						.as_deref()
						.map(CausationId::new)
						.transpose()
						.ok()?,
					channel: Channel::ConversationStream,
					entity_id: decodex_protocol::EntityId::new(history_item_id.as_str()).ok()?,
					entity_revision: EntityRevision(1),
					event: EventPayload::ConversationHistoryChanged {
						conversation_id: decodex_protocol::EntityId::new(
							readback.conversation_id.as_str(),
						)
						.ok()?,
					},
				}),
			ConversationOutcome::Streaming { readback, history_item_id, text } => {
				let correlation_id =
					CorrelationId::new(readback.correlation_id.as_deref()?).ok()?;
				let causation_id =
					readback.causation_id.as_deref().map(CausationId::new).transpose().ok()?;
				let conversation_id =
					decodex_protocol::EntityId::new(readback.conversation_id.as_str().to_owned())
						.ok()?;
				let turn_id =
					decodex_protocol::EntityId::new(readback.active_turn_id?.as_str().to_owned())
						.ok()?;
				let entity_id =
					decodex_protocol::EntityId::new(history_item_id.as_str().to_owned()).ok()?;

				Some(ApplicationEventPublication {
					correlation_id,
					causation_id,
					channel: Channel::ConversationStream,
					entity_id,
					entity_revision: EntityRevision(1),
					event: EventPayload::ConversationMessageDelta {
						conversation_id,
						turn_id,
						delta: text,
					},
				})
			},
			ConversationOutcome::Terminal { readback, turn_id, state, .. } => {
				let conversation = self.conversation_event_summary(&readback).await?;

				conversation_terminal_publication(readback, turn_id, state, conversation)
			},
			ConversationOutcome::Unknown { readback, .. } => {
				let conversation = self.conversation_event_summary(&readback).await?;

				conversation_summary_publication(readback, conversation, "unknown")
			},
			ConversationOutcome::ManualRecovery { readback, .. } => {
				let conversation = self.conversation_event_summary(&readback).await?;

				conversation_summary_publication(readback, conversation, "recovery")
			},
			ConversationOutcome::PreSession(_)
			| ConversationOutcome::Started { .. }
			| ConversationOutcome::Busy(_)
			| ConversationOutcome::Conflict
			| ConversationOutcome::InterruptRequested(_)
			| ConversationOutcome::Unavailable => None,
		}
	}

	async fn conversation_event_summary(
		&self,
		readback: &ConversationReadback,
	) -> Option<ConversationSummary> {
		let conversation_id =
			decodex_protocol::EntityId::new(readback.conversation_id.as_str().to_owned()).ok()?;

		match self.conversation_get(&conversation_id).await {
			ConversationResult::Available(summary) => Some(summary),
			_ => None,
		}
	}
}

impl ServiceApplication {
	async fn query_ordinary_recovery(&self, query: &QueryPayload) -> QueryResultPayload {
		match query {
			QueryPayload::GetConversationTurnOutcome { request } =>
				QueryResultPayload::ConversationTurnOutcome(
					turn_outcomes::query_turn_outcome(&self.store, request).await,
				),
			QueryPayload::GetConversationCreationReceipt { request } =>
				QueryResultPayload::ConversationCreationReceipt(
					conversation_receipts::query_creation_receipt(&self.store, request).await,
				),
			_ => unreachable!("ordinary recovery query dispatched above"),
		}
	}

	async fn query_native_lookup(&self, query: &QueryPayload) -> QueryResultPayload {
		match query {
			QueryPayload::GetNativeBoard { work_id, root, after } => {
				let page = match &self.agent {
					Some(agent) =>
						agent.native_board(work_id.as_str(), root.as_str(), *after).await,
					None => None,
				};

				QueryResultPayload::NativeBoard(page)
			},
			QueryPayload::SearchConversation { work_id, thread_id, term, options, cursor } =>
				QueryResultPayload::ConversationMatches(match &self.agent {
					Some(host) =>
						host.search_conversation(
							work_id.as_str(),
							thread_id.as_str(),
							term.as_str(),
							*options,
							cursor.as_ref().map(|c| c.as_str()),
						)
						.await,
					None => None,
				}),
			QueryPayload::GetItemContext { request } =>
				QueryResultPayload::ItemContext(match &self.agent {
					Some(agent) => agent.item_context(request).await,
					None => ItemContextResult::Unavailable,
				}),
			QueryPayload::GetResourceOwners { request } =>
				QueryResultPayload::ResourceOwners(match &self.agent {
					Some(agent) => agent.resource_owners(request).await,
					None => ResourceOwnersResult::Unavailable,
				}),
			QueryPayload::ListPinnedThreads { cursor } =>
				QueryResultPayload::NativeThreads(match &self.agent {
					Some(host) => host.pinned_threads(cursor.as_ref().map(|c| c.as_str())).await,
					None => None,
				}),
			QueryPayload::ListNativeThreads { cursor, search } =>
				QueryResultPayload::NativeThreads(match &self.agent {
					Some(host) =>
						host.native_threads(
							cursor.as_ref().map(|c| c.as_str()),
							search.as_ref().map(|s| s.as_str()),
						)
						.await,
					None => None,
				}),
			_ => unreachable!("native lookup routing"),
		}
	}

	async fn query_resources(&self, work_id: &str) -> QueryResultPayload {
		QueryResultPayload::AgentResources(match &self.agent {
			Some(agent) => agent.resources(work_id).await,
			None => AgentResourcesResult::Unavailable,
		})
	}

	async fn query_native_lifecycle(&self, payload: &QueryPayload) -> QueryResultPayload {
		match payload {
			QueryPayload::GetAgentArchiveState { work_id } =>
				QueryResultPayload::AgentArchiveState(match &self.agent {
					Some(agent) => agent.archive_state(work_id.as_str()).await,
					None => AgentArchiveResult::Unavailable,
				}),
			QueryPayload::GetAgentInstallState { .. } =>
				QueryResultPayload::AgentInstallState(AgentInstallState::Unavailable),
			_ => unreachable!("native lifecycle query dispatched above"),
		}
	}

	async fn query_prompt_input(&self, payload: &QueryPayload) -> QueryResultPayload {
		match payload {
			QueryPayload::GetAgentPromptInputDirectory { work_id, thread_id } =>
				QueryResultPayload::AgentPromptInputDirectory {
					work_id: work_id.clone(),
					thread_id: thread_id.clone(),
					directory: match &self.agent {
						Some(agent) =>
							agent.prompt_input_directory(work_id.as_str(), thread_id.as_str()).await,
						None => None,
					},
				},
			QueryPayload::GetAgentPromptInputSend { identity } =>
				QueryResultPayload::AgentPromptInputSend(match &self.agent {
					Some(agent) => agent.prompt_send_status(identity.clone()).await,
					None => PromptInputSendStatus {
						identity: identity.clone(),
						accepted_event_id: None,
					},
				}),
			QueryPayload::GetAgentPromptInputUpload { upload } =>
				QueryResultPayload::AgentPromptInputUpload(match &self.agent {
					Some(agent) => agent.prompt_upload_status(upload.clone()).await,
					None => PromptInputUploadStatus::Unavailable { upload: upload.clone() },
				}),
			_ => unreachable!("query_prompt_input dispatched above"),
		}
	}

	async fn query_app_ui(&self, payload: &QueryPayload) -> QueryResultPayload {
		match payload {
			QueryPayload::GetAgentPendingAppUiCall { work_id } =>
				QueryResultPayload::AgentPendingAppUiCall(match &self.store {
					ProductStore::Available(store) =>
						agent_app_ui_receipt::pending(store, work_id).await,
					ProductStore::Unavailable(_) => AgentPendingAppUiCall::Unavailable,
				}),
			QueryPayload::GetAgentAppUiReceipt { request } =>
				QueryResultPayload::AgentAppUiReceipt(match &self.store {
					ProductStore::Available(store) =>
						agent_app_ui_receipt::read(store, request).await,
					ProductStore::Unavailable(_) => AgentAppUiReceiptResult::Unavailable,
				}),
			QueryPayload::ReviewAgentAppUiCall { .. } =>
				QueryResultPayload::AgentAppUiCallReview(AgentAppUiCallReview::Unavailable),
			QueryPayload::GetAgentAppUiSource { .. } => QueryResultPayload::AgentAppUiSource(false),
			QueryPayload::GetAgentAppUi { .. } =>
				QueryResultPayload::AgentAppUi(AgentAppUiResult::Unsupported),
			_ => unreachable!("query_app_ui dispatched above"),
		}
	}

	async fn saved_model_review_request(
		&self,
		id: &ConversationId,
		revision: EntityRevision,
	) -> Option<ConversationRequest> {
		let row = self.conversation_command_row(id, Some(revision)).await.ok()?;

		if row.pre_session_state != Some(OrdinaryTaskPreSessionState::ModelSettingsReviewRequired)
			|| row.runtime_session_id.is_some()
			|| row.has_admitted_user_turn
		{
			return None;
		}

		let ProductStore::Available(store) = &self.store else {
			return None;
		};

		store.read_conversation_request(id).await.ok()?
	}

	async fn conversation_model_review(
		&self,
		key: &str,
		conversation_id: &decodex_protocol::EntityId,
		revision: EntityRevision,
	) -> Option<Box<decodex_protocol::ConversationModelReview>> {
		let id = ConversationId::new(conversation_id.as_str()).ok()?;
		let saved = self.saved_model_review_request(&id, revision).await?;
		let execution = decodex_protocol::ConversationExecutionSettings {
			model: ConversationModel::new(saved.model.clone()).ok()?,
			reasoning_effort: saved
				.reasoning_effort
				.clone()
				.map(ConversationReasoningEffort::new)
				.transpose()
				.ok()?,
			service_tier: saved.service_tier.clone(),
		};
		let working_directory =
			ConversationWorkingDirectory::new(saved.working_directory.clone()).ok()?;
		let catalog = self
			.conversations
			.runtime()?
			.initial_model_catalog(
				key,
				InitialModelCatalogRequest {
					working_directory,
					purpose: ModelCatalogPurpose::Conversation,
					account_id: None,
				},
			)
			.await;

		if !matches!(&catalog, InitialModelCatalogResult::Available { .. })
			|| self.saved_model_review_request(&id, revision).await.as_ref() != Some(&saved)
		{
			return None;
		}

		Some(Box::new(decodex_protocol::ConversationModelReview {
			conversation_id: conversation_id.clone(),
			conversation_revision: revision,
			message: HistoryText::new(saved.message).ok()?,
			execution,
			catalog,
		}))
	}

	async fn query_model_catalog(&self, query: &QueryEnvelope) -> QueryResultPayload {
		let mut result = match &query.payload {
			QueryPayload::GetConversationModelReview { conversation_id, expected_revision } =>
				QueryResultPayload::ConversationModelReview(
					self.conversation_model_review(
						query.query_id.as_str(),
						conversation_id,
						*expected_revision,
					)
					.await
					.map_or(
						ConversationModelReviewResult::Unavailable,
						ConversationModelReviewResult::Available,
					),
				),
			QueryPayload::GetGrokCatalog => {
				#[cfg(target_os = "macos")]
				let catalog = crate::agent::grok::catalog().await.map_err(str::to_owned);
				#[cfg(not(target_os = "macos"))]
				let catalog = Err("Grok Build requires macOS.".to_owned());

				QueryResultPayload::GrokCatalog(catalog)
			},
			QueryPayload::ExchangeGrokAccount { sign_in } => {
				#[cfg(target_os = "macos")]
				let quota = crate::agent::grok::account(*sign_in).await.map_err(str::to_owned);
				#[cfg(not(target_os = "macos"))]
				let quota = {
					let _ = sign_in;

					Err("Grok Build requires macOS.".to_owned())
				};

				QueryResultPayload::GrokQuota(quota)
			},
			QueryPayload::GetAgentModelSelection { work_id } =>
				self.query_model_selection(work_id.as_str()).await,
			QueryPayload::GetAgentModelSettings { work_id } =>
				self.query_model_settings(work_id.as_str()).await,
			QueryPayload::GetInitialModelCatalog { request } =>
				QueryResultPayload::InitialModelCatalog(match self.conversations.runtime() {
					Some(runtime) =>
						runtime
							.initial_model_catalog(query.query_id.as_str(), request.clone())
							.await,
					None => InitialModelCatalogResult::Unavailable,
				}),
			QueryPayload::GetAgentCapabilities =>
				QueryResultPayload::AgentCapabilities(match &self.agent {
					Some(agent) => agent.capabilities().await,
					None => AgentCapabilitiesResult::Unavailable,
				}),
			QueryPayload::GetConversationModelSettings { conversation_id } =>
				QueryResultPayload::ConversationModelSettings(match self.conversations.runtime() {
					Some(runtime) =>
						runtime
							.model_settings(query.query_id.as_str(), conversation_id.as_str())
							.await,
					None => ConversationModelSettingsResult::Unavailable,
				}),
			QueryPayload::GetConversationCapabilities { conversation_id } =>
				QueryResultPayload::ConversationCapabilities(match self.conversations.runtime() {
					Some(runtime) => runtime.model_capabilities(conversation_id.as_str()).await,
					None => AgentCapabilitiesResult::Unavailable,
				}),
			_ => unreachable!("model catalog query dispatched above"),
		};

		// Decorate only a completed read. Pricing metadata never enters native settings or a turn.
		if let Some(agent) = &self.agent
			&& let QueryResultPayload::InitialModelCatalog(InitialModelCatalogResult::Available {
				models,
				..
			})
			| QueryResultPayload::AgentCapabilities(AgentCapabilitiesResult::Available {
				models,
				..
			}) = &mut result
		{
			agent.speed_rates.snapshot().await.annotate(models);
		}

		result
	}

	async fn query_account_observation(
		&self,
		after_generation: u64,
		request_refresh: bool,
	) -> QueryResultPayload {
		if request_refresh {
			self.request_account_observation_refresh();
		}

		QueryResultPayload::AccountObservation(match self.account_observations.as_ref() {
			Some(observations) => observations.wait_for_change(after_generation).await,
			None => AccountObservationService::heartbeat(after_generation).await,
		})
	}
}

impl ServiceApplication {
	async fn query_request(
		&self,
		event_id: i64,
		continuation: Option<(&str, usize)>,
	) -> QueryResultPayload {
		let request =
			query_agent_request_with_details(&self.store, event_id, self.agent.as_ref()).await;
		let (digest, offset) =
			continuation.map(|(digest, offset)| (Some(digest), offset)).unwrap_or((None, 0));

		QueryResultPayload::AgentRequest(page_agent_request(request, digest, offset))
	}
}

impl Application for ServiceApplication {
	fn has_publication_source(&self) -> bool {
		self.conversations.runtime().is_some()
	}

	fn begin_shutdown(&self) {
		self.publication_stop.send_replace(true);

		if let Some(manager) = &self.account_login {
			manager.begin_shutdown();
		}
		if let Some(runtime) = self.conversations.runtime() {
			runtime.begin_shutdown();
		}
		if let Some(runtime) = &self.reset_cards {
			runtime.begin_shutdown();
		}
	}

	async fn wait_for_shutdown(&self) {
		if let Some(manager) = &self.account_login {
			manager.wait_for_shutdown().await;
		}
		if let Some(runtime) = self.conversations.runtime() {
			runtime.wait_for_shutdown().await;
		}
		if let Some(runtime) = &self.reset_cards {
			runtime.wait_for_shutdown().await;
		}
	}

	fn daemon_service_tasks(
		&self,
		stop: Receiver<bool>,
	) -> Vec<Pin<Box<dyn Future<Output = ()> + Send + 'static>>> {
		let mut tasks: Vec<Pin<Box<dyn Future<Output = ()> + Send + 'static>>> = Vec::new();

		if let Some(preparation) = &self.native_preparation {
			tasks.push(Box::pin(preparation.clone().daemon_service(stop.clone())));
		}
		if let Some(agent) = &self.agent {
			tasks.push(Box::pin(agent.clone().serve(stop.clone())));
		}
		if let Some(control) = &self.process_generations {
			tasks.push(Box::pin(control.reconciliation_task(stop.clone())));
		}
		if let Some(control) = &self.provider_attempts {
			tasks.push(Box::pin(control.reconciliation_task(stop.clone())));
		}
		if let Some(runtime) = &self.reset_cards {
			tasks.push(Box::pin(runtime.clone().daemon_service(stop.clone())));
		}
		if let Some(observations) = &self.account_observations {
			tasks.push(Box::pin(observations.clone().daemon_service(stop.clone())));
		}
		if let Some(accounts) = &self.accounts {
			tasks.push(Box::pin(
				accounts
					.clone()
					.deferred_codex_switch_service(self.doctor.server_id().clone(), stop),
			));
		}

		tasks
	}

	fn snapshot(&self) -> impl Future<Output = Vec<SnapshotItem>> + Send {
		future::ready(self.command_independent_snapshot().unwrap_or_default())
	}

	fn command_independent_snapshot(&self) -> Option<Vec<SnapshotItem>> {
		Some(vec![SnapshotItem::SystemState {
			entity_id: decodex_protocol::EntityId::new("decodex-service")
				.expect("service entity ID is bounded"),
			revision: EntityRevision(0),
			status: WireText::new("typed doctor/status is available through the daemon protocol")
				.expect("service status is bounded"),
		}])
	}

	async fn account_login<'a>(&'a self, request: &'a AccountLoginRequest) -> AccountLoginStatus {
		let Some(manager) = &self.account_login else {
			return account_login::unavailable_status(request);
		};
		let Ok(runtime) = Handle::try_current() else {
			return account_login::unavailable_status(request);
		};

		manager.handle(request, runtime).await
	}

	async fn execute<'a>(
		&'a self,
		command: &'a CommandEnvelope,
	) -> Result<ApplicationPublication, CommandError> {
		match &command.payload {
			CommandPayload::DeferCodexAccountSwitch { .. }
			| CommandPayload::CancelDeferredCodexAccountSwitch { .. } =>
				self.execute_account_command(command).await,
			CommandPayload::Agent { action } => {
				let id = self
					.submit_agent_action(command.idempotency_key.as_str().into(), *action.clone())
					.await
					.map_err(|error| match error {
						AgentHostError::Rejected(reason) => application_unavailable(reason),
						AgentHostError::Registration(reason) => WireText::new(reason)
							.map(|message| CommandError::ApplicationUnavailable { message })
							.unwrap_or_else(|_| {
								application_unavailable("Conversation registration failed.")
							}),
						AgentHostError::Unknown(_) => CommandError::AcceptanceUnknown,
					})?;
				let work_id = decodex_protocol::EntityId::new(id)
					.map_err(|_| application_unavailable("invalid Agent identity"))?;

				agent_command_publication(&self.agent_publication_revision, work_id)
			},
			CommandPayload::SetDesktopSettings { .. } =>
				self.execute_desktop_settings(command).await,
			CommandPayload::ReviewConversationModelSettings { .. }
			| CommandPayload::CreateConversation { .. }
			| CommandPayload::ResumeConversationRouting { .. }
			| CommandPayload::CreateConversationRoutingSuccessor { .. }
			| CommandPayload::ResumeConversationEstablishment { .. }
			| CommandPayload::SubmitConversationTurn { .. }
			| CommandPayload::RefreshConversation { .. }
			| CommandPayload::ArchiveConversation { .. }
			| CommandPayload::InterruptConversation { .. } => self.execute_conversation(command).await,
			CommandPayload::EnrollAccountFromSharedCodex { .. }
			| CommandPayload::ImportAccountCredentialFile { .. }
			| CommandPayload::SetAccountEnabled { .. }
			| CommandPayload::LogoutAccount { .. }
			| CommandPayload::RouteAccount { .. }
			| CommandPayload::SwitchCodexAccount { .. }
			| CommandPayload::SetBalancedAccountSelection
			| CommandPayload::SetAccountOrder { .. }
			| CommandPayload::RefreshAccount { .. }
			| CommandPayload::RecoverAccountOperation { .. } => {
				let publication = self.execute_account_command(command).await?;

				self.invalidate_account_observation(&publication.entity_id).await;
				self.request_account_observation_refresh();

				Ok(publication)
			},
			CommandPayload::RefreshSystemObservation { .. } =>
				Err(CommandError::ApplicationUnavailable {
					message: WireText::new(
						"foundation refresh is superseded by typed doctor/status",
					)
					.expect("service message is bounded"),
				}),
			CommandPayload::ConsumeResetCard { account_id, descriptor } => {
				let Some(runtime) = &self.reset_cards else {
					return Err(application_unavailable(
						"manual reset-card service is unavailable",
					));
				};
				let account_id = AccountId::new(account_id.as_str())
					.map_err(|_| application_unavailable("reset-card account is invalid"))?;
				let expected = command.expected_revision.ok_or_else(|| {
					application_unavailable("reset-card expected revision is required")
				})?;
				let expected_revision = i64::try_from(expected.0).map_err(|_| {
					application_unavailable("reset-card expected revision is invalid")
				})?;
				let descriptor = core_reset_descriptor(*descriptor)
					.map_err(|_| application_unavailable("reset-card descriptor is invalid"))?;
				let prepared = runtime
					.prepare(
						command.idempotency_key.as_str(),
						&account_id,
						expected_revision,
						descriptor,
					)
					.await
					.map_err(|error| command_reset_error(error, expected))?;
				let entity_id =
					decodex_protocol::EntityId::new(prepared.account_id.as_str().to_owned())
						.expect("canonical account UUID is bounded");
				let entity_revision = EntityRevision(
					u64::try_from(prepared.account_revision)
						.expect("stored account revision is positive"),
				);
				let descriptor = reset_descriptor_dto(prepared.descriptor);
				let state = ResetCardOperationResult::Prepared;

				self.invalidate_account_observation(&entity_id).await;
				self.request_account_observation_refresh();

				Ok(ApplicationPublication {
					channel: Channel::AccountsHealth,
					entity_id: entity_id.clone(),
					entity_revision,
					result: ResultPayload::ResetCardOperationAccepted {
						account_id: entity_id.clone(),
						descriptor,
						state,
					},
					event: EventPayload::ResetCardOperationAccepted {
						account_id: entity_id,
						descriptor,
						state,
					},
				})
			},
		}
	}

	async fn query<'a>(&'a self, query: &'a QueryEnvelope) -> QueryResultPayload {
		match &query.payload {
			QueryPayload::GetConversationTurnOutcome { .. }
			| QueryPayload::GetConversationCreationReceipt { .. } =>
				self.query_ordinary_recovery(&query.payload).await,
			QueryPayload::GetConversationModelReview { .. }
			| QueryPayload::GetAgentModelSelection { .. }
			| QueryPayload::GetAgentModelSettings { .. }
			| QueryPayload::GetGrokCatalog
			| QueryPayload::ExchangeGrokAccount { .. }
			| QueryPayload::GetInitialModelCatalog { .. }
			| QueryPayload::GetAgentCapabilities
			| QueryPayload::GetConversationModelSettings { .. }
			| QueryPayload::GetConversationCapabilities { .. } => self.query_model_catalog(query).await,
			QueryPayload::ExchangeDictation { request } => self.query_dictation(request).await,
			QueryPayload::ExchangeAgentVoice { request } => self.query_voice(request),
			lookup @ (QueryPayload::ListPinnedThreads { .. }
			| QueryPayload::GetNativeBoard { .. }
			| QueryPayload::ListNativeThreads { .. }
			| QueryPayload::SearchConversation { .. }
			| QueryPayload::GetItemContext { .. }
			| QueryPayload::GetResourceOwners { .. }) => self.query_native_lookup(lookup).await,
			QueryPayload::GetAgentResources { work_id } =>
				self.query_resources(work_id.as_str()).await,
			QueryPayload::ExchangeMcpLogin { request } =>
				QueryResultPayload::McpLogin(query_mcp_login(self.agent.as_ref(), request).await),
			QueryPayload::GetAgentHookSettings { work_id } =>
				self.query_hook_settings(work_id.as_str()).await,
			QueryPayload::GetAgentPermissionProfiles { work_id } =>
				self.query_permission_profiles(work_id.as_str()).await,
			QueryPayload::GetAgentLiveReviewer { work_id, include_models } =>
				self.query_live_reviewer(work_id.as_str(), *include_models).await,
			edit @ QueryPayload::GetAgentPromptEdit { .. } => self.query_prompt_edit(edit).await,
			QueryPayload::GetAgentPromptInputDirectory { .. }
			| QueryPayload::GetAgentPromptInputSend { .. }
			| QueryPayload::GetAgentPromptInputUpload { .. } =>
				self.query_prompt_input(&query.payload).await,
			QueryPayload::GetAgentSample { work_id } => self.query_sample(work_id).await,
			QueryPayload::GetAgentRecap { work_id } => self.query_recap(work_id.clone()).await,
			settings @ (QueryPayload::GetAgentVoiceSettings { .. }
			| QueryPayload::GetAgentSearchSettings { .. }
			| QueryPayload::GetAgentContextSettings { .. }) => self.query_native_preferences(settings).await,
			QueryPayload::GetAgentSkills { target, filter } =>
				self.query_skills(query.query_id.as_str(), target, filter.as_str()).await,
			QueryPayload::GetAgentPromptFork { .. }
			| QueryPayload::GetAttachedBranches { .. }
			| QueryPayload::GetAgentMemory { .. }
			| QueryPayload::GetUsageEvidence { .. }
			| QueryPayload::GetAgentReadState { .. }
			| QueryPayload::GetAgentNativeGoal { .. } => self.query_native_inspection(&query.payload).await,
			QueryPayload::GetAgentUsageEstimate { work_id } =>
				self.query_usage_estimate(work_id.as_str()).await,
			QueryPayload::GetAgentInputReceipts { work_id, after } =>
				self.query_input_receipts(work_id.as_str(), *after).await,
			QueryPayload::GetAgentMessageReceipt { work_id, key } =>
				self.query_message_receipt(work_id.as_str(), key.as_str()).await,
			QueryPayload::GetAgentSteerReceipt { identity } =>
				self.query_steer_receipt(identity).await,
			QueryPayload::GetAgentPendingAppUiCall { .. }
			| QueryPayload::GetAgentAppUiReceipt { .. }
			| QueryPayload::ReviewAgentAppUiCall { .. }
			| QueryPayload::GetAgentAppUiSource { .. }
			| QueryPayload::GetAgentAppUi { .. } => self.query_app_ui(&query.payload).await,
			QueryPayload::GetAgentTranscript { request } => self.query_transcript(request).await,
			QueryPayload::GetAgentMedia { request } => self.query_media(request).await,
			QueryPayload::GetAgentTimeline { work_id, thread_id, cursor } =>
				self.query_timeline(work_id, thread_id, cursor.as_ref()).await,
			QueryPayload::GetAgentScheduledFollowup { work_id, thread_id, turn_id, after } =>
				self.query_scheduled_followup(work_id, thread_id, turn_id, *after).await,
			history @ (QueryPayload::GetAgentAutomationHistory { .. }
			| QueryPayload::GetAgentAutomationScheduleHistory { .. }) =>
				self.query_automation_history(history).await,
			QueryPayload::GetAgentHistory { work_id, before } =>
				self.query_history(work_id.as_str(), *before).await,
			QueryPayload::GetAgentExchanges { before } => self.query_exchanges(*before).await,
			QueryPayload::GetAgentDeliveries { query } => self.query_deliveries(query).await,
			QueryPayload::GetAgentAppExposure { work_id, connector_id } =>
				self.query_app_exposure(work_id.as_str(), connector_id.as_str()).await,
			QueryPayload::GetAgentIntegrations { work_id } =>
				self.query_integrations(work_id.as_str()).await,
			QueryPayload::GetAgentActivityDetail { work_id, turn_id, item_id, cursor } =>
				self.query_activity_detail(work_id, turn_id, item_id, cursor.as_ref()).await,
			QueryPayload::GetAgentRequest { event_id } => self.query_request(*event_id, None).await,
			QueryPayload::GetAgentRequestPage { event_id, digest, offset } =>
				self.query_request(*event_id, Some((digest.as_str(), *offset))).await,
			QueryPayload::WaitForAgentOutput { work_id, after_revision } =>
				self.query_output(work_id, *after_revision).await,
			QueryPayload::GetNativeAgents { work_id, thread_id, cursor } =>
				self.query_native_agents(work_id, thread_id.as_ref(), cursor.as_ref()).await,
			QueryPayload::GetAgentArchiveState { .. }
			| QueryPayload::GetAgentInstallState { .. } => self.query_native_lifecycle(&query.payload).await,
			QueryPayload::GetAgentGuardianReviews { .. }
			| QueryPayload::GetAgentGuardianDetail { .. } => self.query_guardian(&query.payload).await,
			QueryPayload::GetAgentSnapshot => self.query_agent_snapshot(false).await,
			QueryPayload::GetAgentArchiveCatalog => self.query_agent_snapshot(true).await,
			QueryPayload::ListWork(_)
			| QueryPayload::ListWorkMethods { .. }
			| QueryPayload::GetWorkMap(_)
			| QueryPayload::GetWorkDetail { .. }
			| QueryPayload::GetPrivateReviewDetails { .. }
			| QueryPayload::GetDesktopSettings
			| QueryPayload::ListConversations { .. }
			| QueryPayload::GetConversation { .. }
			| QueryPayload::GetDoctorStatus
			| QueryPayload::GetConversationHistory { .. }
			| QueryPayload::GetResetCards { .. }
			| QueryPayload::GetAccountResetCardOperation { .. }
			| QueryPayload::GetResetCardOperation { .. }
			| QueryPayload::ListAccounts
			| QueryPayload::InspectAccount { .. }
			| QueryPayload::PrepareAccountRecovery { .. }
			| QueryPayload::GetAccountRecovery { .. }
			| QueryPayload::GetAccountProfile { .. }
			| QueryPayload::GetInitialAccountSelection
			| QueryPayload::GetCodexAuthProjection
			| QueryPayload::GetDeferredCodexAccountSwitch
			| QueryPayload::WaitForAccountObservation { .. } =>
				self.query_product_state(&query.payload).await,
		}
	}

	async fn next_publication(&self) -> Option<ApplicationEventPublication> {
		let runtime = self.conversations.runtime()?;

		loop {
			let outcome = runtime.next_event().await?;

			if let Some(publication) = self.conversation_event_publication(outcome).await {
				return Some(publication);
			}
		}
	}
}

struct RenderedAgentHistory {
	entries: Vec<decodex_protocol::AgentHistoryEntryDto>,
	has_more: bool,
	next_before: Option<i64>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum ProductStoreUnavailableReason {
	Configuration,
	Unreachable,
	Incompatible,
	UnsafeAuthority,
	UnsafeHostPath,
}
impl ProductStoreUnavailableReason {
	const fn description(self) -> &'static str {
		match self {
			Self::Configuration => "local product database configuration is unavailable",
			Self::Unreachable => "local product database is unavailable",
			Self::Incompatible => "local product database schema is incompatible",
			Self::UnsafeAuthority => "local product database authority is unsafe",
			Self::UnsafeHostPath => "local product database path is unsafe",
		}
	}
}

#[derive(Clone)]
pub(crate) enum ProductStore {
	Available(SqliteStore),
	Unavailable(ProductStoreUnavailableReason),
}
impl ProductStore {
	async fn database_status(&self, unavailable: DoctorStatus) -> DoctorStatus {
		let Self::Available(store) = self else {
			return unavailable;
		};

		match store.revalidate().await {
			Ok(()) => DoctorStatus::Ready,
			Err(error) => DoctorStatus::Unavailable(match error {
				DatabaseError::Incompatible | DatabaseError::Corrupt =>
					DoctorIssue::DatabaseIncompatible,
				DatabaseError::UnsafePath => DoctorIssue::UnsafeHostPath,
				DatabaseError::Unavailable | DatabaseError::Closed =>
					DoctorIssue::DatabaseUnreachable,
				DatabaseError::Conflict
				| DatabaseError::NotFound
				| DatabaseError::AlreadyExists => DoctorIssue::Integrity,
			}),
		}
	}
}

impl ProductState for ProductStore {
	fn availability(&self) -> Availability {
		match self {
			Self::Available(store) => store.availability(),
			Self::Unavailable(reason) => Availability::Unavailable { reason: reason.description() },
		}
	}
}

#[derive(Deserialize, Serialize)]
#[serde(tag = "outcome", content = "data", rename_all = "snake_case", deny_unknown_fields)]
enum StoredAccountCommandOutcome {
	Succeeded {
		schema: String,
		entity_id: decodex_protocol::EntityId,
		entity_revision: EntityRevision,
		result: Box<ResultPayload>,
		event: Box<EventPayload>,
	},
	Rejected {
		schema: String,
		error: CommandError,
	},
}

enum ReservedAccountCommand {
	Owned(AccountCommandReceiptLease),
	Replayed(Box<Result<ApplicationPublication, CommandError>>),
}

pub(crate) fn account_changed_publication(
	account: AccountRecord,
) -> Result<ApplicationPublication, CommandError> {
	let account = account_dto(account)
		.map_err(|_| application_unavailable("account result is incompatible"))?;

	Ok(ApplicationPublication {
		channel: Channel::AccountsHealth,
		entity_id: account.account_id.clone(),
		entity_revision: account.account_revision,
		result: ResultPayload::AccountChanged { account: Box::new(account.clone()) },
		event: EventPayload::AccountChanged { account: Box::new(account) },
	})
}

pub(crate) fn account_enrollment_publication(
	requested_account_id: &AccountId,
	account: AccountRecord,
) -> Result<ApplicationPublication, CommandError> {
	if &account.account_id == requested_account_id {
		return account_changed_publication(account);
	}

	let requested_account_id =
		decodex_protocol::EntityId::new(requested_account_id.as_str().to_owned())
			.map_err(|_| application_unavailable("account enrollment result is incompatible"))?;
	let account = account_dto(account)
		.map_err(|_| application_unavailable("account enrollment result is incompatible"))?;

	Ok(ApplicationPublication {
		channel: Channel::AccountsHealth,
		entity_id: account.account_id.clone(),
		entity_revision: account.account_revision,
		result: ResultPayload::AccountRestored {
			requested_account_id,
			account: Box::new(account.clone()),
		},
		event: EventPayload::AccountChanged { account: Box::new(account) },
	})
}

pub(crate) fn account_lifecycle_command_error(error: AccountLifecycleError) -> CommandError {
	match error {
		AccountLifecycleError::OperationRejected(rejection) => lifecycle_rejection(rejection, 0),
		AccountLifecycleError::AccountMissing =>
			account_rejection(AccountCommandRejectionDto::AccountNotFound, None),
		AccountLifecycleError::CredentialAbsent =>
			account_rejection(AccountCommandRejectionDto::CredentialMissing, None),
		AccountLifecycleError::ProviderMismatch =>
			account_rejection(AccountCommandRejectionDto::ProviderMismatch, None),
		AccountLifecycleError::StaleAccount =>
			account_rejection(AccountCommandRejectionDto::StaleAccount, None),
		AccountLifecycleError::InvalidOperation =>
			account_rejection(AccountCommandRejectionDto::InvalidRequest, None),
		AccountLifecycleError::NotReady(AccountLifecycleReadiness::OperationUnsettled) =>
			account_rejection(AccountCommandRejectionDto::OperationUnsettled, None),
		AccountLifecycleError::NotReady(AccountLifecycleReadiness::CredentialAbsent) =>
			account_rejection(AccountCommandRejectionDto::CredentialMissing, None),
		AccountLifecycleError::NotReady(AccountLifecycleReadiness::ProviderMismatch) =>
			account_rejection(AccountCommandRejectionDto::ProviderMismatch, None),
		AccountLifecycleError::NotReady(_) =>
			account_rejection(AccountCommandRejectionDto::LifecycleUnready, None),
		AccountLifecycleError::AccountDisabled =>
			account_rejection(AccountCommandRejectionDto::AccountDisabled, None),
		AccountLifecycleError::CredentialStore(CredentialStoreError::DuplicateProvider) =>
			account_rejection(AccountCommandRejectionDto::ProviderAlreadyEnrolled, None),
		AccountLifecycleError::CredentialStore(_) =>
			account_rejection(AccountCommandRejectionDto::CredentialStoreUnavailable, None),
		AccountLifecycleError::CredentialImport =>
			account_rejection(AccountCommandRejectionDto::InvalidRequest, None),
		AccountLifecycleError::CodexIsRunning =>
			account_rejection(AccountCommandRejectionDto::CodexIsRunning, None),
		AccountLifecycleError::AuthSourceAccountUnknown =>
			account_rejection(AccountCommandRejectionDto::AuthSourceAccountUnknown, None),
		AccountLifecycleError::AuthCredentialConflict =>
			account_rejection(AccountCommandRejectionDto::AuthCredentialConflict, None),
		AccountLifecycleError::AuthFileUnreadable =>
			account_rejection(AccountCommandRejectionDto::AuthFileUnreadable, None),
		AccountLifecycleError::AuthFileChanged =>
			account_rejection(AccountCommandRejectionDto::AuthFileChanged, None),
		AccountLifecycleError::AuthWriteFailed =>
			account_rejection(AccountCommandRejectionDto::AuthWriteFailed, None),
		AccountLifecycleError::AuthReadbackMismatch =>
			account_rejection(AccountCommandRejectionDto::AuthReadbackMismatch, None),
		AccountLifecycleError::Refresh(CredentialRefreshError::OwnerBusy) =>
			account_rejection(AccountCommandRejectionDto::CodexIsRunning, None),
		AccountLifecycleError::Refresh(CredentialRefreshError::Rejected) =>
			account_rejection(AccountCommandRejectionDto::CredentialRefreshRejected, None),
		AccountLifecycleError::Refresh(CredentialRefreshError::Unavailable) =>
			account_rejection(AccountCommandRejectionDto::CredentialRefreshUnavailable, None),
		AccountLifecycleError::Refresh(CredentialRefreshError::Ambiguous) =>
			account_rejection(AccountCommandRejectionDto::CredentialNeedsLogin, None),
		AccountLifecycleError::Persistence(_) | AccountLifecycleError::CoordinatorUnavailable =>
			application_unavailable("account service is unavailable"),
	}
}

pub(crate) fn map_account_store_command_error(error: StoreError) -> CommandError {
	match error {
		StoreError::IdempotencyConflict => CommandError::IdempotencyConflict,
		StoreError::InvalidInput(_) | StoreError::CredentialRejected =>
			account_rejection(AccountCommandRejectionDto::InvalidRequest, None),
		StoreError::CapacityExhausted(_) =>
			application_unavailable("account command receipt capacity is unavailable"),
		StoreError::Database(_) | StoreError::OwnershipLost(_) => CommandError::AcceptanceUnknown,
		_ => application_unavailable("account command receipt store is unavailable"),
	}
}

pub(crate) fn encode_account_command_receipt(
	result: &Result<ApplicationPublication, CommandError>,
) -> Result<serde_json::Value, StoreError> {
	serde_json::to_value(stored_account_command_outcome(result))
		.map_err(|_| StoreError::Incompatible("account command result is incompatible".into()))
}

pub(crate) fn decode_account_command_receipt(
	value: serde_json::Value,
) -> Result<Result<ApplicationPublication, CommandError>, ()> {
	match serde_json::from_value(value).map_err(|_| ())? {
		StoredAccountCommandOutcome::Succeeded {
			schema,
			entity_id,
			entity_revision,
			result,
			event,
		} if schema == ACCOUNT_COMMAND_RECEIPT_SCHEMA && entity_revision.0 > 0 =>
			Ok(Ok(ApplicationPublication {
				channel: Channel::AccountsHealth,
				entity_id,
				entity_revision,
				result: *result,
				event: *event,
			})),
		StoredAccountCommandOutcome::Rejected { schema, error }
			if schema == ACCOUNT_COMMAND_RECEIPT_SCHEMA =>
			Ok(Err(error)),
		_ => Err(()),
	}
}

#[cfg(test)]
pub(crate) fn render_agent_history_for_test(
	events: Vec<AgentInboxEvent>,
) -> Vec<decodex_protocol::AgentHistoryEntryDto> {
	render_agent_history(events, 0, None).entries
}

pub(crate) fn codex_account_switch_command_error(error: AccountLifecycleError) -> CommandError {
	match error {
		AccountLifecycleError::NotReady(AccountLifecycleReadiness::CredentialAbsent)
		| AccountLifecycleError::NotReady(AccountLifecycleReadiness::Tombstoned)
		| AccountLifecycleError::CredentialAbsent =>
			account_rejection(AccountCommandRejectionDto::CredentialMissing, None),
		AccountLifecycleError::NotReady(AccountLifecycleReadiness::StoreMismatch)
		| AccountLifecycleError::NotReady(AccountLifecycleReadiness::ProviderMismatch)
		| AccountLifecycleError::NotReady(AccountLifecycleReadiness::OperationUnsettled) =>
			account_rejection(AccountCommandRejectionDto::CredentialNeedsLogin, None),
		AccountLifecycleError::NotReady(AccountLifecycleReadiness::StoreUnavailable)
		| AccountLifecycleError::NotReady(AccountLifecycleReadiness::CallbackCapabilityUnready)
		| AccountLifecycleError::NotReady(AccountLifecycleReadiness::Ready) =>
			account_rejection(AccountCommandRejectionDto::CredentialRefreshUnavailable, None),
		other => account_lifecycle_command_error(other),
	}
}

fn encode_account_enablement_receipt(
	outcome: &AccountAdministrationOutcome,
	account: Option<&AccountRecord>,
) -> Result<serde_json::Value, StoreError> {
	let result = match outcome {
		AccountAdministrationOutcome::Updated { .. } => account
			.cloned()
			.ok_or_else(|| application_unavailable("account command result is unavailable"))
			.and_then(account_changed_publication),
		AccountAdministrationOutcome::Rejected { rejection, revision } =>
			Err(lifecycle_rejection(*rejection, *revision)),
	};

	encode_account_command_receipt(&result)
}

fn decode_completed_account_command(
	value: Result<serde_json::Value, AccountLifecycleError>,
) -> Result<ApplicationPublication, CommandError> {
	let value = value.map_err(account_operation_command_error)?;

	decode_account_command_receipt(value)
		.map_err(|_| application_unavailable("account command receipt is incompatible"))?
}

fn conversation_read_error(error: &StoreError) -> ConversationReadError {
	match error {
		StoreError::InvalidInput(_) => ConversationReadError::InvalidRequest,
		StoreError::Incompatible(_) | StoreError::CredentialRejected =>
			ConversationReadError::IntegrityUnavailable,
		_ => ConversationReadError::ProductStateUnavailable,
	}
}

fn pre_session_presentation(
	pre_session_state: OrdinaryTaskPreSessionState,
) -> (ConversationState, ConversationRecoveryAction) {
	match pre_session_state {
		OrdinaryTaskPreSessionState::ModelSettingsReviewRequired => (
			ConversationState::ModelSettingsReviewRequired,
			ConversationRecoveryAction::ReviewModelSettings,
		),
		OrdinaryTaskPreSessionState::RoutingPending =>
			(ConversationState::RoutingPending, ConversationRecoveryAction::ResumeRouting),
		OrdinaryTaskPreSessionState::EstablishmentPending => (
			ConversationState::EstablishmentPending,
			ConversationRecoveryAction::ResumeEstablishment,
		),
		OrdinaryTaskPreSessionState::QuotaExhausted =>
			(ConversationState::QuotaExhausted, ConversationRecoveryAction::CreateRoutingSuccessor),
		OrdinaryTaskPreSessionState::NoRoute =>
			(ConversationState::NoRoute, ConversationRecoveryAction::CreateRoutingSuccessor),
	}
}

fn native_conversation_settings(
	observed: ConversationNativeSettingsObservation,
) -> Result<decodex_protocol::ConversationNativeSettings, ()> {
	decodex_protocol::ConversationNativeSettings {
		model: ConversationModel::new(observed.settings.model).map_err(|_| ())?,
		model_provider: observed.settings.model_provider,
		cwd: observed.settings.cwd,
		reasoning_effort: observed
			.settings
			.reasoning_effort
			.map(ConversationReasoningEffort::new)
			.transpose()
			.map_err(|_| ())?,
		observed_at_micros: observed.observed_at_micros,
		source_account_id: decodex_protocol::EntityId::new(observed.account_id).map_err(|_| ())?,
		source_account_revision: EntityRevision(
			u64::try_from(observed.account_revision).map_err(|_| ())?,
		),
		source_process_generation_id: decodex_protocol::EntityId::new(
			observed.process_generation_id,
		)
		.map_err(|_| ())?,
	}
	.validate()
	.map_err(|_| ())
}

fn conversation_summary_from_row(
	row: OrdinaryTaskConversationReadback,
	projection: Option<ConversationProjection>,
) -> Result<ConversationSummary, ()> {
	let native_settings = row
		.native_settings
		.clone()
		.map(|observation| native_conversation_settings(*observation))
		.transpose()?;
	let directory = ConversationWorkingDirectory::new(row.original_working_directory.clone())
		.map_err(|_| ())?;
	let mut summary = conversation_summary_without_original_directory(row, projection)?;

	summary.original_working_directory = Some(directory);

	summary.with_native_settings(native_settings).map_err(|_| ())
}

fn conversation_summary_without_original_directory(
	row: OrdinaryTaskConversationReadback,
	projection: Option<ConversationProjection>,
) -> Result<ConversationSummary, ()> {
	let projection_updated_at_micros = row.updated_at_micros;
	let (title, codex_thread_id) = conversation_presentation(&row)?;

	if let Some(projection) = projection {
		let readback = &projection.readback;

		if readback.conversation_id != row.conversation_id
			|| readback.conversation_revision != Some(row.conversation_revision)
			|| readback.runtime_session_id.as_ref() != row.runtime_session_id.as_ref()
			|| readback.runtime_session_revision != row.runtime_session_revision
			|| readback.codex_thread_id.as_deref() != row.codex_thread_id.as_deref()
		{
			return Err(());
		}

		return conversation_summary_from_readback(
			projection.readback,
			projection.recovery,
			projection_updated_at_micros,
			title,
			codex_thread_id,
		);
	}
	if let Some(pre_session_state) = row.pre_session_state {
		let (state, recovery_action) = pre_session_presentation(pre_session_state);

		return ConversationSummary::new(
			decodex_protocol::EntityId::new(row.conversation_id.as_str().to_owned())
				.map_err(|_| ())?,
			title,
			codex_thread_id,
			EntityRevision(u64::try_from(row.conversation_revision).map_err(|_| ())?),
			projection_updated_at_micros,
			None,
			None,
			state,
			None,
			Some(recovery_action),
		)
		.map_err(|_| ());
	}

	let runtime_session_id = row.runtime_session_id.ok_or(())?;
	let runtime_session_revision = row.runtime_session_revision.ok_or(())?;
	let runtime_session_state = row.runtime_session_state.ok_or(())?;
	let (state, active_turn_id, recovery_action) = if runtime_session_state
		== RuntimeSessionState::Starting
		&& !row.has_active_provider_attempt
		&& !row.has_unknown_provider_attempt
		&& (!row.has_admitted_user_turn || row.active_turn_id.is_some())
	{
		(
			ConversationState::Establishing,
			row.active_turn_id,
			Some(ConversationRecoveryAction::ResumeEstablishment),
		)
	} else if row.has_unknown_provider_attempt {
		(ConversationState::OutcomeUnknown, row.active_turn_id, None)
	} else if row.has_active_provider_attempt {
		(
			ConversationState::ManualRecovery,
			row.active_turn_id,
			Some(ConversationRecoveryAction::ResolvePriorAttempt),
		)
	} else if row.active_turn_id.is_some() {
		(
			ConversationState::ManualRecovery,
			row.active_turn_id,
			Some(ConversationRecoveryAction::ResolvePriorActiveTurn),
		)
	} else {
		match runtime_session_state {
			RuntimeSessionState::Starting => (
				ConversationState::ManualRecovery,
				None,
				Some(ConversationRecoveryAction::StartNewConversation),
			),
			RuntimeSessionState::Active if row.has_acknowledged_turn =>
				(ConversationState::Ready, None, None),
			RuntimeSessionState::Active => (
				ConversationState::ManualRecovery,
				None,
				Some(ConversationRecoveryAction::StartNewConversation),
			),
			RuntimeSessionState::Ended | RuntimeSessionState::Diverged => (
				ConversationState::ManualRecovery,
				None,
				Some(ConversationRecoveryAction::StartNewConversation),
			),
		}
	};

	ConversationSummary::new(
		decodex_protocol::EntityId::new(row.conversation_id.as_str().to_owned()).map_err(|_| ())?,
		title,
		codex_thread_id,
		EntityRevision(u64::try_from(row.conversation_revision).map_err(|_| ())?),
		projection_updated_at_micros,
		Some(
			decodex_protocol::EntityId::new(runtime_session_id.as_str().to_owned())
				.map_err(|_| ())?,
		),
		Some(EntityRevision(u64::try_from(runtime_session_revision).map_err(|_| ())?)),
		state,
		active_turn_id
			.map(|turn_id| decodex_protocol::EntityId::new(turn_id.as_str().to_owned()))
			.transpose()
			.map_err(|_| ())?,
		recovery_action,
	)
	.map_err(|_| ())
}

fn conversation_summary_from_readback(
	readback: ConversationReadback,
	recovery: Option<ConversationManualRecovery>,
	projection_updated_at_micros: i64,
	title: ConversationTitle,
	codex_thread_id: Option<ProviderThreadId>,
) -> Result<ConversationSummary, ()> {
	let conversation_revision = readback.conversation_revision.ok_or(())?;
	let runtime_session_id = readback
		.runtime_session_id
		.map(|id| decodex_protocol::EntityId::new(id.as_str().to_owned()))
		.transpose()
		.map_err(|_| ())?;
	let runtime_session_revision = readback
		.runtime_session_revision
		.map(|revision| u64::try_from(revision).map(EntityRevision))
		.transpose()
		.map_err(|_| ())?;
	let state = match readback.state {
		ConversationLocalState::ModelSettingsReviewRequired =>
			ConversationState::ModelSettingsReviewRequired,
		ConversationLocalState::RoutingPending => ConversationState::RoutingPending,
		ConversationLocalState::EstablishmentPending => ConversationState::EstablishmentPending,
		ConversationLocalState::QuotaExhausted => ConversationState::QuotaExhausted,
		ConversationLocalState::NoRoute => ConversationState::NoRoute,
		ConversationLocalState::Establishing => ConversationState::Establishing,
		ConversationLocalState::Ready => ConversationState::Ready,
		ConversationLocalState::Running => ConversationState::Running,
		ConversationLocalState::ManualRecovery => ConversationState::ManualRecovery,
		ConversationLocalState::OutcomeUnknown => ConversationState::OutcomeUnknown,
	};

	ConversationSummary::new(
		decodex_protocol::EntityId::new(readback.conversation_id.as_str().to_owned())
			.map_err(|_| ())?,
		title,
		codex_thread_id,
		EntityRevision(u64::try_from(conversation_revision).map_err(|_| ())?),
		projection_updated_at_micros,
		runtime_session_id,
		runtime_session_revision,
		state,
		readback
			.active_turn_id
			.map(|turn_id| decodex_protocol::EntityId::new(turn_id.as_str().to_owned()))
			.transpose()
			.map_err(|_| ())?,
		match state {
			ConversationState::ModelSettingsReviewRequired =>
				Some(ConversationRecoveryAction::ReviewModelSettings),
			ConversationState::RoutingPending => Some(ConversationRecoveryAction::ResumeRouting),
			ConversationState::EstablishmentPending =>
				Some(ConversationRecoveryAction::ResumeEstablishment),
			ConversationState::QuotaExhausted | ConversationState::NoRoute =>
				Some(ConversationRecoveryAction::CreateRoutingSuccessor),
			_ => recovery.map(conversation_recovery_action),
		},
	)
	.map_err(|_| ())
}

fn conversation_presentation(
	row: &OrdinaryTaskConversationReadback,
) -> Result<(ConversationTitle, Option<ProviderThreadId>), ()> {
	Ok((
		ConversationTitle::new(row.title.clone()).map_err(|_| ())?,
		row.codex_thread_id.clone().map(ProviderThreadId::new).transpose().map_err(|_| ())?,
	))
}

const fn conversation_recovery_action(
	action: ConversationManualRecovery,
) -> ConversationRecoveryAction {
	match action {
		ConversationManualRecovery::WaitForThreadClose =>
			ConversationRecoveryAction::WaitForThreadClose,
		ConversationManualRecovery::RestoreArchivedThread =>
			ConversationRecoveryAction::RestoreArchivedThread,
		ConversationManualRecovery::ReviewSandboxConfiguration =>
			ConversationRecoveryAction::ReviewSandboxConfiguration,
		ConversationManualRecovery::ReviewCodexConfiguration =>
			ConversationRecoveryAction::ReviewCodexConfiguration,
		ConversationManualRecovery::EnableAccount => ConversationRecoveryAction::EnableAccount,
		ConversationManualRecovery::EnrollCredentials =>
			ConversationRecoveryAction::EnrollCredentials,
		ConversationManualRecovery::ResolveAccountOperation =>
			ConversationRecoveryAction::ResolveAccountOperation,
		ConversationManualRecovery::RepairCredentialStore =>
			ConversationRecoveryAction::RepairCredentialStore,
		ConversationManualRecovery::RestoreProviderAgreement =>
			ConversationRecoveryAction::RestoreProviderAgreement,
		ConversationManualRecovery::RefreshQuota => ConversationRecoveryAction::RefreshQuota,
		ConversationManualRecovery::SelectedAccountDrift =>
			ConversationRecoveryAction::StartNewConversation,
		ConversationManualRecovery::SelectedAccountReadiness =>
			ConversationRecoveryAction::ConfigureAccount,
		ConversationManualRecovery::UpgradeCodex => ConversationRecoveryAction::UpgradeCodex,
		ConversationManualRecovery::SelectWorkingDirectory =>
			ConversationRecoveryAction::SelectWorkingDirectory,
		ConversationManualRecovery::PriorActiveTurn =>
			ConversationRecoveryAction::ResolvePriorActiveTurn,
		ConversationManualRecovery::PriorAttemptUnresolved =>
			ConversationRecoveryAction::ResolvePriorAttempt,
		ConversationManualRecovery::ProcessUnavailable =>
			ConversationRecoveryAction::RestoreProcessReadiness,
		ConversationManualRecovery::MissingLocalProcess
		| ConversationManualRecovery::MissingThread
		| ConversationManualRecovery::IncompatibleThread =>
			ConversationRecoveryAction::StartNewConversation,
	}
}

const fn account_manual_recovery_action(
	action: &AccountManualRecoveryActionDto,
) -> AccountManualRecoveryAction {
	match action {
		AccountManualRecoveryActionDto::ReconcileExactStoreState =>
			AccountManualRecoveryAction::ReconcileExactStoreState,
		AccountManualRecoveryActionDto::CancelBeforeEffect =>
			AccountManualRecoveryAction::CancelBeforeEffect,
	}
}

const fn conversation_conflict() -> CommandError {
	CommandError::ConversationRecoveryRequired {
		action: ConversationRecoveryAction::RefreshConversation,
	}
}

const fn conversation_busy() -> CommandError {
	CommandError::ConversationRecoveryRequired {
		action: ConversationRecoveryAction::WaitForCurrentCommand,
	}
}

fn conversation_command_projection(
	outcome: ConversationOutcome,
) -> Result<(ConversationId, bool), CommandError> {
	let (readback, interrupt) = match outcome {
		ConversationOutcome::PreSession(readback)
		| ConversationOutcome::Started { readback, .. }
		| ConversationOutcome::Terminal { readback, .. } => (readback, false),
		ConversationOutcome::InterruptRequested(readback) => (readback, true),
		ConversationOutcome::ManualRecovery { action, .. } => {
			return Err(CommandError::ConversationRecoveryRequired {
				action: conversation_recovery_action(action),
			});
		},
		ConversationOutcome::Unknown { .. } => return Err(CommandError::AcceptanceUnknown),
		ConversationOutcome::Busy(_) => return Err(conversation_busy()),
		ConversationOutcome::Conflict => return Err(conversation_conflict()),
		ConversationOutcome::HistoryChanged { .. }
		| ConversationOutcome::Streaming { .. }
		| ConversationOutcome::Unavailable => {
			return Err(application_unavailable("Conversation execution is unavailable"));
		},
	};

	Ok((readback.conversation_id, interrupt))
}

fn conversation_command_publication(
	conversation: ConversationSummary,
	interrupt: bool,
) -> Result<ApplicationPublication, CommandError> {
	let entity_id = conversation.conversation_id.clone();
	let entity_revision = conversation.conversation_revision;
	let result = if interrupt {
		ResultPayload::ConversationInterruptAccepted { conversation: conversation.clone() }
	} else {
		ResultPayload::ConversationAccepted { conversation: conversation.clone() }
	};

	Ok(ApplicationPublication {
		channel: Channel::ConversationStream,
		entity_id,
		entity_revision,
		result,
		event: EventPayload::ConversationChanged { conversation },
	})
}

fn runtime_execution_settings(
	settings: &decodex_protocol::ConversationExecutionSettings,
) -> crate::conversation::ConversationExecutionSettings {
	crate::conversation::ConversationExecutionSettings {
		model: settings.model.as_str().to_owned(),
		reasoning_effort: settings
			.reasoning_effort
			.as_ref()
			.map(|effort| effort.as_str().to_owned()),
		service_tier: settings.effective_service_tier(),
	}
}

fn conversation_routing_successor_publication(
	source_conversation_id: &ConversationId,
	source_revision: i64,
	successor_conversation_id: &ConversationId,
	successor_revision: i64,
	successor: ConversationSummary,
) -> Result<ApplicationPublication, CommandError> {
	let successor_revision =
		EntityRevision(u64::try_from(successor_revision).map_err(|_| conversation_conflict())?);

	if successor.conversation_id.as_str() != successor_conversation_id.as_str()
		|| successor.conversation_revision != successor_revision
	{
		return Err(conversation_conflict());
	}

	let source_conversation_id =
		decodex_protocol::EntityId::new(source_conversation_id.as_str().to_owned())
			.map_err(|_| conversation_conflict())?;
	let source_conversation_revision =
		EntityRevision(u64::try_from(source_revision).map_err(|_| conversation_conflict())?);

	Ok(ApplicationPublication {
		channel: Channel::ConversationStream,
		entity_id: successor.conversation_id.clone(),
		entity_revision: successor.conversation_revision,
		result: ResultPayload::ConversationRoutingSuccessorAccepted {
			source_conversation_id,
			source_conversation_revision,
			successor: successor.clone(),
		},
		event: EventPayload::ConversationChanged { conversation: successor },
	})
}

fn conversation_terminal_publication(
	readback: ConversationReadback,
	turn_id: TurnId,
	state: ConversationTerminalState,
	conversation: ConversationSummary,
) -> Option<ApplicationEventPublication> {
	let mut publication = conversation_summary_publication(readback, conversation, "terminal")?;
	let EventPayload::ConversationChanged { conversation } = publication.event else {
		return None;
	};

	publication.event = EventPayload::ConversationTurnFinished {
		conversation,
		turn_id: decodex_protocol::EntityId::new(turn_id.as_str().to_owned()).ok()?,
		outcome: match state {
			ConversationTerminalState::Succeeded => ConversationTurnOutcome::Succeeded,
			ConversationTerminalState::Failed => ConversationTurnOutcome::Failed,
		},
	};

	Some(publication)
}

fn conversation_summary_publication(
	readback: ConversationReadback,
	conversation: ConversationSummary,
	phase: &'static str,
) -> Option<ApplicationEventPublication> {
	let correlation_id = CorrelationId::new(readback.correlation_id.as_deref()?).ok()?;
	let entity_id = decodex_protocol::EntityId::new(format!(
		"conversation-event/{}/{phase}",
		readback.operation_key.as_deref()?
	))
	.ok()?;
	let causation_id = readback.causation_id.as_deref().map(CausationId::new).transpose().ok()?;

	Some(ApplicationEventPublication {
		correlation_id,
		causation_id,
		channel: Channel::ConversationStream,
		entity_id,
		entity_revision: EntityRevision(1),
		event: EventPayload::ConversationChanged { conversation },
	})
}

fn core_reset_descriptor(descriptor: ResetCardDescriptorDto) -> Result<ResetCardDescriptor, ()> {
	let granted = ResetCardTimestamp::from_unix_seconds(descriptor.granted_at_unix_seconds())
		.map_err(|_| ())?;
	let expires = descriptor
		.expires_at_unix_seconds()
		.map(ResetCardTimestamp::from_unix_seconds)
		.transpose()
		.map_err(|_| ())?;

	ResetCardDescriptor::new(granted, expires).map_err(|_| ())
}

fn reset_descriptor_dto(descriptor: ResetCardDescriptor) -> ResetCardDescriptorDto {
	ResetCardDescriptorDto::new(
		descriptor.granted_at().unix_seconds(),
		descriptor.expires_at().map(ResetCardTimestamp::unix_seconds),
	)
	.expect("validated core reset-card descriptor maps to the wire contract")
}

fn account_profile_dto(profile: AccountProfileView) -> Result<AccountProfileDto, ()> {
	let snapshot = profile.snapshot;
	let (email, plan_type) = account_profile_claims_fields(profile.email, profile.plan_type)?;
	let daily_usage = snapshot
		.daily_usage
		.into_iter()
		.map(|fact| {
			Ok(AccountProfileDailyUsageDto {
				start_date: profile_wire_text(fact.start_date, 10)?,
				tokens: u64::try_from(fact.tokens).map_err(|_| ())?,
			})
		})
		.collect::<Result<Vec<_>, ()>>()?;

	Ok(AccountProfileDto {
		account_id: decodex_protocol::EntityId::new(snapshot.account_id.as_str().to_owned())
			.map_err(|_| ())?,
		account_revision: EntityRevision(u64::try_from(snapshot.account_revision).map_err(|_| ())?),
		observed_at_unix_micros: snapshot.observed_at_unix_micros,
		email,
		plan_type,
		display_name: snapshot
			.display_name
			.map(|value| profile_wire_text(value, 256))
			.transpose()?,
		username: snapshot.username.map(|value| profile_wire_text(value, 256)).transpose()?,
		lifetime_tokens: snapshot.lifetime_tokens.map(u64::try_from).transpose().map_err(|_| ())?,
		peak_daily_tokens: snapshot
			.peak_daily_tokens
			.map(u64::try_from)
			.transpose()
			.map_err(|_| ())?,
		longest_task_seconds: snapshot
			.longest_task_seconds
			.map(u64::try_from)
			.transpose()
			.map_err(|_| ())?,
		current_streak_days: snapshot
			.current_streak_days
			.map(u32::try_from)
			.transpose()
			.map_err(|_| ())?,
		longest_streak_days: snapshot
			.longest_streak_days
			.map(u32::try_from)
			.transpose()
			.map_err(|_| ())?,
		daily_usage,
	})
}

fn account_profile_unavailable_dto(
	claims: AccountProfileClaimsView,
	error: AccountProfileRuntimeError,
) -> Result<AccountProfileResult, ()> {
	let (email, plan_type) = account_profile_claims_fields(claims.email, claims.plan_type)?;

	Ok(AccountProfileResult::Unavailable {
		error: account_profile_error_dto(error),
		email,
		plan_type,
	})
}

fn unavailable_account_profile(error: AccountProfileErrorDto) -> AccountProfileResult {
	AccountProfileResult::Unavailable {
		error,
		email: AccountProfileEmailDto::Redacted,
		plan_type: None,
	}
}

fn account_profile_claims_fields(
	email: Option<String>,
	plan_type: Option<String>,
) -> Result<(AccountProfileEmailDto, Option<WireText>), ()> {
	let email = match email {
		Some(value) => AccountProfileEmailDto::Visible(profile_wire_text(value, 320)?),
		None => AccountProfileEmailDto::Redacted,
	};
	let plan_type = plan_type.map(|value| profile_wire_text(value, 128)).transpose()?;

	Ok((email, plan_type))
}

fn profile_wire_text(value: String, maximum: usize) -> Result<WireText, ()> {
	if value.is_empty() || value.len() > maximum || value.chars().any(char::is_control) {
		return Err(());
	}

	WireText::new(value).map_err(|_| ())
}

const fn account_profile_error_dto(error: AccountProfileRuntimeError) -> AccountProfileErrorDto {
	match error {
		AccountProfileRuntimeError::AccountUnavailable =>
			AccountProfileErrorDto::AccountUnavailable,
		AccountProfileRuntimeError::ProductStateUnavailable =>
			AccountProfileErrorDto::ProductStateUnavailable,
		AccountProfileRuntimeError::CredentialUnavailable =>
			AccountProfileErrorDto::CredentialUnavailable,
		AccountProfileRuntimeError::CredentialBusy => AccountProfileErrorDto::CredentialBusy,
		AccountProfileRuntimeError::RefreshRejected => AccountProfileErrorDto::RefreshRejected,
		AccountProfileRuntimeError::RefreshAmbiguous => AccountProfileErrorDto::RefreshAmbiguous,
		AccountProfileRuntimeError::AccessRejectedAfterRefresh =>
			AccountProfileErrorDto::AccessRejectedAfterRefresh,
		AccountProfileRuntimeError::Unauthorized => AccountProfileErrorDto::Unauthorized,
		AccountProfileRuntimeError::ObservationPending =>
			AccountProfileErrorDto::ObservationPending,
		AccountProfileRuntimeError::ProviderUnavailable =>
			AccountProfileErrorDto::ProviderUnavailable,
		AccountProfileRuntimeError::ProtocolUnavailable =>
			AccountProfileErrorDto::ProtocolUnavailable,
		AccountProfileRuntimeError::AccountChanged => AccountProfileErrorDto::AccountChanged,
	}
}

fn account_dto(account: AccountRecord) -> Result<AccountDto, ()> {
	if account.tombstoned {
		return Err(());
	}

	let alias = account.label.clone();
	let credential = account
		.credential
		.map(|binding| {
			Ok::<AccountCredentialBindingDto, ()>(AccountCredentialBindingDto {
				schema_version: binding.schema_version.get(),
				version: binding.version.get(),
				fingerprint_sha256: Sha256Digest::new(binding.fingerprint.as_str().to_owned())
					.map_err(|_| ())?,
				provider: AccountProviderDto::Chatgpt,
				provider_account_id: WireText::new(binding.provider.account_id().to_owned())
					.map_err(|_| ())?,
			})
		})
		.transpose()?;
	let unsettled_operation = account
		.unsettled_operation
		.map(|operation| {
			Ok(AccountUnsettledOperationDto {
				operation_id: decodex_protocol::EntityId::new(
					operation.operation_id.as_str().to_owned(),
				)
				.map_err(|_| ())?,
				kind: match operation.kind {
					AccountOperationKind::Enroll => AccountOperationKindDto::Enroll,
					AccountOperationKind::Import => AccountOperationKindDto::Import,
					AccountOperationKind::Refresh => AccountOperationKindDto::Refresh,
					AccountOperationKind::Logout => AccountOperationKindDto::Logout,
				},
				phase: match operation.phase {
					AccountOperationPhase::Prepared => AccountOperationPhaseDto::Prepared,
					AccountOperationPhase::ProviderEffectPending =>
						AccountOperationPhaseDto::ProviderEffectPending,
					AccountOperationPhase::StoreApplied => AccountOperationPhaseDto::StoreApplied,
					AccountOperationPhase::RecoveryRequired =>
						AccountOperationPhaseDto::RecoveryRequired,
					AccountOperationPhase::Committed | AccountOperationPhase::Cancelled => {
						return Err(());
					},
				},
				recovery_code: operation
					.recovery_code
					.map(WireText::new)
					.transpose()
					.map_err(|_| ())?,
			})
		})
		.transpose()?;

	Ok(AccountDto {
		account_id: decodex_protocol::EntityId::new(account.account_id.as_str().to_owned())
			.map_err(|_| ())?,
		alias: WireText::new(alias).map_err(|_| ())?,
		enabled: account.enabled,
		account_revision: EntityRevision(u64::try_from(account.revision).map_err(|_| ())?),
		observed_state: match account.observed_state {
			AccountState::Unavailable => AccountObservedStateDto::Unavailable,
			AccountState::Unknown => AccountObservedStateDto::Unknown,
			AccountState::Available => AccountObservedStateDto::Available,
			AccountState::Depleted => AccountObservedStateDto::Depleted,
			AccountState::AuthFailed => AccountObservedStateDto::AuthFailed,
			AccountState::PluginUnready => AccountObservedStateDto::PluginUnready,
		},
		lifecycle_readiness: lifecycle_readiness_dto(account.lifecycle_readiness),
		credential_binding: credential,
		unsettled_operation,
		five_hour_quota: quota_dto(account.five_hour_quota)?,
		seven_day_quota: quota_dto(account.seven_day_quota)?,
		credits: None,
	})
}

fn routing_dto(routing: AccountRoutingControl) -> Result<AccountRoutingControlDto, ()> {
	Ok(AccountRoutingControlDto {
		revision: EntityRevision(u64::try_from(routing.revision).map_err(|_| ())?),
		mode: match routing.mode {
			AccountSelectionMode::Fixed(account_id) => AccountSelectionModeDto::Fixed(
				decodex_protocol::EntityId::new(account_id.as_str().to_owned()).map_err(|_| ())?,
			),
			AccountSelectionMode::Balanced => AccountSelectionModeDto::Balanced,
		},
		order: routing
			.order
			.into_iter()
			.map(|account_id| {
				decodex_protocol::EntityId::new(account_id.as_str().to_owned()).map_err(|_| ())
			})
			.collect::<Result<Vec<_>, _>>()?,
	})
}

const fn lifecycle_readiness_dto(
	readiness: AccountLifecycleReadiness,
) -> AccountLifecycleReadinessDto {
	match readiness {
		AccountLifecycleReadiness::Ready => AccountLifecycleReadinessDto::Ready,
		AccountLifecycleReadiness::CredentialAbsent =>
			AccountLifecycleReadinessDto::CredentialAbsent,
		AccountLifecycleReadiness::StoreUnavailable =>
			AccountLifecycleReadinessDto::StoreUnavailable,
		AccountLifecycleReadiness::StoreMismatch => AccountLifecycleReadinessDto::StoreMismatch,
		AccountLifecycleReadiness::ProviderMismatch =>
			AccountLifecycleReadinessDto::ProviderMismatch,
		AccountLifecycleReadiness::OperationUnsettled =>
			AccountLifecycleReadinessDto::OperationUnsettled,
		AccountLifecycleReadiness::CallbackCapabilityUnready =>
			AccountLifecycleReadinessDto::CallbackCapabilityUnready,
		AccountLifecycleReadiness::Tombstoned => AccountLifecycleReadinessDto::Tombstoned,
	}
}

const fn selection_recovery_dto(recovery: AccountSelectionRecovery) -> AccountSelectionRecoveryDto {
	match recovery {
		AccountSelectionRecovery::EnableAccount => AccountSelectionRecoveryDto::EnableAccount,
		AccountSelectionRecovery::EnrollCredentials =>
			AccountSelectionRecoveryDto::EnrollCredentials,
		AccountSelectionRecovery::ResolveCredentialOperation =>
			AccountSelectionRecoveryDto::ResolveCredentialOperation,
		AccountSelectionRecovery::RepairCredentialStore =>
			AccountSelectionRecoveryDto::RepairCredentialStore,
		AccountSelectionRecovery::RestoreProviderAgreement =>
			AccountSelectionRecoveryDto::RestoreProviderAgreement,
		AccountSelectionRecovery::RefreshQuota => AccountSelectionRecoveryDto::RefreshQuota,
		AccountSelectionRecovery::UpgradeCodex => AccountSelectionRecoveryDto::UpgradeCodex,
	}
}

fn application_unix_micros() -> Option<i64> {
	SystemTime::now()
		.duration_since(UNIX_EPOCH)
		.ok()
		.and_then(|duration| i64::try_from(duration.as_micros()).ok())
}

fn account_command_descriptor(
	command: &CommandEnvelope,
) -> Result<(AccountCommandKind, String, Option<i64>), CommandError> {
	let expected = command
		.expected_revision
		.map(|revision| {
			i64::try_from(revision.0)
				.map_err(|_| account_rejection(AccountCommandRejectionDto::InvalidRequest, None))
		})
		.transpose()?;
	let descriptor = match &command.payload {
		CommandPayload::EnrollAccountFromSharedCodex { account_id, .. } =>
			(AccountCommandKind::Enroll, account_id.as_str()),
		CommandPayload::ImportAccountCredentialFile { account_id, .. } =>
			(AccountCommandKind::Import, account_id.as_str()),
		CommandPayload::SetAccountEnabled { account_id, .. } =>
			(AccountCommandKind::SetEnabled, account_id.as_str()),
		CommandPayload::LogoutAccount { account_id, .. } =>
			(AccountCommandKind::Logout, account_id.as_str()),
		CommandPayload::RouteAccount { .. } => (AccountCommandKind::Route, "account-routing"),
		CommandPayload::SwitchCodexAccount { account_id, .. } =>
			(AccountCommandKind::SwitchCodexAccount, account_id.as_str()),
		CommandPayload::DeferCodexAccountSwitch { account_id }
		| CommandPayload::CancelDeferredCodexAccountSwitch { account_id, .. } =>
			(AccountCommandKind::ChangeDeferredCodexAccountSwitch, account_id.as_str()),
		CommandPayload::SetBalancedAccountSelection =>
			(AccountCommandKind::SetBalancedSelection, "account-routing"),
		CommandPayload::SetAccountOrder { .. } =>
			(AccountCommandKind::SetAccountOrder, "account-routing"),
		CommandPayload::RefreshAccount { account_id, .. } =>
			(AccountCommandKind::Refresh, account_id.as_str()),
		CommandPayload::RecoverAccountOperation { operation_id, .. } =>
			(AccountCommandKind::Recover, operation_id.as_str()),
		_ => return Err(account_rejection(AccountCommandRejectionDto::InvalidRequest, None)),
	};

	Ok((descriptor.0, descriptor.1.to_owned(), expected))
}

fn validate_account_command_envelope(command: &CommandEnvelope) -> Result<(), CommandError> {
	match &command.payload {
		CommandPayload::EnrollAccountFromSharedCodex { operation_id, account_id, .. } => {
			let _ = operation_id_from_wire(operation_id)?;
			let _ = account_id_from_wire(account_id)?;
		},
		CommandPayload::ImportAccountCredentialFile {
			operation_id,
			account_id,
			source_descriptor,
			..
		} => {
			let _ = operation_id_from_wire(operation_id)?;
			let _ = account_id_from_wire(account_id)?;
			let source = source_descriptor.as_str();

			if source.is_empty() || source.len() > 4_096 || source.chars().any(char::is_control) {
				return Err(account_rejection(AccountCommandRejectionDto::InvalidRequest, None));
			}
		},
		CommandPayload::SetAccountEnabled { account_id, .. } => {
			let _ = account_id_from_wire(account_id)?;
			let _ = required_expected_revision(command)?;
		},
		CommandPayload::LogoutAccount { operation_id, account_id }
		| CommandPayload::RefreshAccount { operation_id, account_id } => {
			let _ = operation_id_from_wire(operation_id)?;
			let _ = account_id_from_wire(account_id)?;
			let _ = required_expected_revision(command)?;
		},
		CommandPayload::SwitchCodexAccount { account_id, .. }
		| CommandPayload::DeferCodexAccountSwitch { account_id }
		| CommandPayload::CancelDeferredCodexAccountSwitch { account_id, .. }
		| CommandPayload::RouteAccount { account_id, .. } => {
			let _ = account_id_from_wire(account_id)?;

			if command.expected_revision.is_some() {
				return Err(account_rejection(AccountCommandRejectionDto::InvalidRequest, None));
			}
		},
		CommandPayload::SetBalancedAccountSelection => {
			let _ = required_expected_revision(command)?;
		},
		CommandPayload::SetAccountOrder { order } => {
			let _ = required_expected_revision(command)?;

			for account_id in order {
				let _ = account_id_from_wire(account_id)?;
			}
		},
		CommandPayload::RecoverAccountOperation { operation_id, .. } => {
			let _ = operation_id_from_wire(operation_id)?;
			let _ = required_expected_revision(command)?;
		},
		_ => return Err(account_rejection(AccountCommandRejectionDto::InvalidRequest, None)),
	}

	Ok(())
}

fn account_id_from_wire(
	account_id: &decodex_protocol::EntityId,
) -> Result<AccountId, CommandError> {
	AccountId::new(account_id.as_str())
		.map_err(|_| account_rejection(AccountCommandRejectionDto::InvalidRequest, None))
}

fn operation_id_from_wire(
	operation_id: &decodex_protocol::EntityId,
) -> Result<AccountOperationId, CommandError> {
	AccountOperationId::new(operation_id.as_str())
		.map_err(|_| account_rejection(AccountCommandRejectionDto::InvalidRequest, None))
}

fn required_expected_revision(command: &CommandEnvelope) -> Result<i64, CommandError> {
	command
		.expected_revision
		.and_then(|revision| i64::try_from(revision.0).ok())
		.filter(|revision| *revision > 0)
		.ok_or_else(|| account_rejection(AccountCommandRejectionDto::InvalidRequest, None))
}

fn account_logout_publication(
	account: AccountRecord,
) -> Result<ApplicationPublication, CommandError> {
	if !account.tombstoned {
		return Err(application_unavailable("account logout result is incompatible"));
	}

	let account_id = decodex_protocol::EntityId::new(account.account_id.as_str().to_owned())
		.map_err(|_| application_unavailable("account logout result is incompatible"))?;
	let tombstone_revision = EntityRevision(
		u64::try_from(account.revision)
			.map_err(|_| application_unavailable("account logout result is incompatible"))?,
	);

	Ok(ApplicationPublication {
		channel: Channel::AccountsHealth,
		entity_id: account_id.clone(),
		entity_revision: tombstone_revision,
		result: ResultPayload::AccountLoggedOut {
			account_id: account_id.clone(),
			tombstone_revision,
		},
		event: EventPayload::AccountLoggedOut { account_id, tombstone_revision },
	})
}

fn account_routing_publication(
	routing: AccountRoutingControlDto,
) -> Result<ApplicationPublication, CommandError> {
	let entity_id = decodex_protocol::EntityId::new("account-routing")
		.expect("account routing entity is bounded");

	Ok(ApplicationPublication {
		channel: Channel::AccountsHealth,
		entity_id,
		entity_revision: routing.revision,
		result: ResultPayload::AccountRoutingChanged { routing: routing.clone() },
		event: EventPayload::AccountRoutingChanged { routing },
	})
}

fn codex_account_switched_publication(
	switch: CodexAccountSwitchResult,
) -> Result<ApplicationPublication, CommandError> {
	let account = account_dto(switch.account)
		.map_err(|_| application_unavailable("Codex sign-in result is incompatible"))?;
	let projection_digest = Sha256Digest::new(switch.projection_digest)
		.map_err(|_| application_unavailable("Codex sign-in result is incompatible"))?;

	Ok(ApplicationPublication {
		channel: Channel::AccountsHealth,
		entity_id: account.account_id.clone(),
		entity_revision: account.account_revision,
		result: ResultPayload::CodexAccountSwitched {
			account: Box::new(account.clone()),
			projection_digest: projection_digest.clone(),
		},
		event: EventPayload::CodexAccountSwitched { account: Box::new(account), projection_digest },
	})
}

fn codex_account_switch_result(
	result: Result<CodexAccountSwitchResult, CodexAccountSwitchFailure>,
) -> Result<ApplicationPublication, CommandError> {
	result.map_err(codex_account_switch_failure).and_then(codex_account_switched_publication)
}

fn codex_account_switch_failure(failure: CodexAccountSwitchFailure) -> CommandError {
	match failure {
		CodexAccountSwitchFailure::Lifecycle(error) => codex_account_switch_command_error(error),
		CodexAccountSwitchFailure::ReplaceSharedLogin { source_label, confirmation } => {
			let Ok(source_label) = WireText::new(source_label) else {
				return application_unavailable("invalid shared sign-in label");
			};

			CommandError::SharedLoginReplacementRequired {
				source_label,
				confirmation: Sha256Digest::new(confirmation)
					.expect("sign-in confirmation is a SHA-256 digest"),
			}
		},
	}
}

fn routing_command_result(
	outcome: &RoutingControlOutcome,
) -> Result<ApplicationPublication, CommandError> {
	match outcome {
		RoutingControlOutcome::Updated { routing } => routing_dto(routing.clone())
			.map_err(|_| application_unavailable("account routing result is incompatible"))
			.and_then(account_routing_publication),
		RoutingControlOutcome::StaleRoutingControl { revision } => Err(account_rejection(
			AccountCommandRejectionDto::StaleRoutingControl,
			u64::try_from(*revision).ok().map(EntityRevision),
		)),
		RoutingControlOutcome::StaleAccount { revision } => Err(account_rejection(
			AccountCommandRejectionDto::StaleAccount,
			u64::try_from(*revision).ok().map(EntityRevision),
		)),
		RoutingControlOutcome::AccountMissing =>
			Err(account_rejection(AccountCommandRejectionDto::AccountNotFound, None)),
		RoutingControlOutcome::InvalidOrder { revision } => Err(account_rejection(
			AccountCommandRejectionDto::RoutingOrderInvalid,
			u64::try_from(*revision).ok().map(EntityRevision),
		)),
		RoutingControlOutcome::InvalidRequest =>
			Err(account_rejection(AccountCommandRejectionDto::InvalidRequest, None)),
	}
}

fn account_recovery_publication(
	operation_id: AccountOperationId,
	outcome: AccountManualRecoveryOutcome,
	account: AccountRecord,
) -> Result<ApplicationPublication, CommandError> {
	let operation_id = decodex_protocol::EntityId::new(operation_id.as_str().to_owned())
		.map_err(|_| application_unavailable("account recovery result is incompatible"))?;
	let entity_id = decodex_protocol::EntityId::new(account.account_id.as_str().to_owned())
		.map_err(|_| application_unavailable("account recovery result is incompatible"))?;
	let entity_revision = EntityRevision(
		u64::try_from(account.revision)
			.map_err(|_| application_unavailable("account recovery result is incompatible"))?,
	);
	let outcome = match outcome {
		AccountManualRecoveryOutcome::Committed => AccountManualRecoveryOutcomeDto::Committed,
		AccountManualRecoveryOutcome::Cancelled => AccountManualRecoveryOutcomeDto::Cancelled,
		AccountManualRecoveryOutcome::StillRequiresRecovery =>
			AccountManualRecoveryOutcomeDto::StillRequiresRecovery,
	};

	Ok(ApplicationPublication {
		channel: Channel::AccountsHealth,
		entity_id,
		entity_revision,
		result: ResultPayload::AccountOperationRecovered {
			operation_id: operation_id.clone(),
			outcome,
		},
		event: EventPayload::AccountOperationRecovered { operation_id, outcome },
	})
}

fn account_rejection(
	reason: AccountCommandRejectionDto,
	actual_revision: Option<EntityRevision>,
) -> CommandError {
	CommandError::AccountCommandRejected { rejection: reason, actual_revision }
}

fn lifecycle_rejection(rejection: AccountLifecycleRejection, revision: i64) -> CommandError {
	let reason = match rejection {
		AccountLifecycleRejection::IdentityConflict => AccountCommandRejectionDto::ProviderMismatch,
		AccountLifecycleRejection::OperationUnsettled =>
			AccountCommandRejectionDto::OperationUnsettled,
		AccountLifecycleRejection::InvalidRequest => AccountCommandRejectionDto::InvalidRequest,
		AccountLifecycleRejection::AccountMissing => AccountCommandRejectionDto::AccountNotFound,
		AccountLifecycleRejection::StaleAccount => AccountCommandRejectionDto::StaleAccount,
		AccountLifecycleRejection::AccountInUse => AccountCommandRejectionDto::AccountInUse,
		AccountLifecycleRejection::OperationMissing =>
			AccountCommandRejectionDto::OperationNotFound,
		AccountLifecycleRejection::StaleOperation =>
			AccountCommandRejectionDto::ManualRecoveryRequired,
	};

	account_rejection(
		reason,
		u64::try_from(revision).ok().filter(|value| *value > 0).map(EntityRevision),
	)
}

fn account_operation_command_error(_error: AccountLifecycleError) -> CommandError {
	// Every deterministic account rejection after reservation is encoded into the durable receipt.
	// An escaped error therefore means that the atomic operation/receipt boundary did not finish.
	CommandError::AcceptanceUnknown
}

fn stored_account_command_outcome(
	result: &Result<ApplicationPublication, CommandError>,
) -> StoredAccountCommandOutcome {
	match result {
		Ok(publication) => StoredAccountCommandOutcome::Succeeded {
			schema: ACCOUNT_COMMAND_RECEIPT_SCHEMA.to_owned(),
			entity_id: publication.entity_id.clone(),
			entity_revision: publication.entity_revision,
			result: Box::new(publication.result.clone()),
			event: Box::new(publication.event.clone()),
		},
		Err(error) => StoredAccountCommandOutcome::Rejected {
			schema: ACCOUNT_COMMAND_RECEIPT_SCHEMA.to_owned(),
			error: error.clone(),
		},
	}
}

fn quota_dto(observation: AccountQuotaWindowObservation) -> Result<AccountQuotaWindowDto, ()> {
	let (observed_at_unix_micros, result) = match observation.disposition {
		AccountQuotaDisposition::Unknown => (None, AccountQuotaStateDto::Unknown),
		AccountQuotaDisposition::NotApplicable =>
			(observation.observed_at_unix_micros, AccountQuotaStateDto::NotApplicable),
		AccountQuotaDisposition::Current(fact) => (
			observation.observed_at_unix_micros,
			AccountQuotaStateDto::Current {
				used_percent: fact.used_percent,
				resets_at_unix_micros: fact.resets_at_unix_micros,
			},
		),
		AccountQuotaDisposition::Stale(_) => (None, AccountQuotaStateDto::Unknown),
		AccountQuotaDisposition::Error(error) => (
			observation.observed_at_unix_micros,
			AccountQuotaStateDto::Error {
				error: match error {
					AccountQuotaObservationError::ProviderUnavailable =>
						AccountQuotaErrorDto::ProviderUnavailable,
					AccountQuotaObservationError::ProtocolUnavailable =>
						AccountQuotaErrorDto::ProtocolUnavailable,
					AccountQuotaObservationError::AccountMismatch =>
						AccountQuotaErrorDto::AccountMismatch,
					AccountQuotaObservationError::UnsupportedWindow =>
						AccountQuotaErrorDto::UnsupportedWindow,
				},
			},
		),
	};

	if !matches!(observation.duration_minutes, 300 | 10_080) {
		return Err(());
	}

	Ok(AccountQuotaWindowDto {
		duration_minutes: observation.duration_minutes,
		observed_at_unix_micros,
		result,
	})
}

fn command_reset_error(error: ResetCardServiceError, expected: EntityRevision) -> CommandError {
	match error {
		ResetCardServiceError::ExpectedRevisionMismatch { actual } if actual >= 0 =>
			CommandError::ExpectedRevisionMismatch {
				expected,
				actual: EntityRevision(u64::try_from(actual).unwrap_or(0)),
			},
		ResetCardServiceError::IdempotencyConflict => CommandError::IdempotencyConflict,
		ResetCardServiceError::AcceptanceUnknown => CommandError::AcceptanceUnknown,
		_ => application_unavailable(reset_error_message(error)),
	}
}

fn attach_file_approval_detail(
	mut request: decodex_protocol::AgentRequestResult,
	detail: decodex_protocol::AgentActivityDetailResult,
) -> decodex_protocol::AgentRequestResult {
	if let decodex_protocol::AgentRequestResult::Available { method, request_json, .. } =
		&mut request
		&& method == "item/fileChange/requestApproval"
		&& let decodex_protocol::AgentActivityDetailResult::Available { text, truncated, .. } =
			detail
		&& let Ok(mut fields) = serde_json::from_str::<serde_json::Value>(request_json.as_str())
	{
		fields["changeDetails"] = serde_json::json!(text);
		fields["changeDetailsTruncated"] = serde_json::json!(truncated);

		if let Ok(updated) = AgentRequestText::new(fields.to_string()) {
			*request_json = updated;
		} else {
			return decodex_protocol::AgentRequestResult::Unavailable;
		}
	}

	request
}

fn agent_request_metadata(value: &serde_json::Value) -> Option<serde_json::Value> {
	let meta = value.as_object()?;
	let selected_meta: serde_json::Map<String, serde_json::Value> = meta
		.iter()
		.filter(|(key, _)| {
			[
				"codex_approval_kind",
				"persist",
				"connector_name",
				"connector_id",
				"link_id",
				"link_is_implicit",
				"tool_name",
				"tool_title",
				"tool_description",
				"tool_params",
				"tool_params_display",
				"tool_type",
				"suggest_type",
				"tool_id",
				"suggestion_id",
				"install_url",
				"remote_plugin_id",
				"app_connector_ids",
			]
			.contains(&key.as_str())
		})
		.map(|(key, value)| (key.clone(), value.clone()))
		.collect();

	Some(serde_json::Value::Object(selected_meta))
}

fn request_belongs_to_work(
	payload: &serde_json::Value,
	work: &AgentWorkItem,
	native_live: bool,
) -> bool {
	let Some(params) = payload["params"].as_object() else { return false };
	let standalone_elicitation = payload["method"] == "mcpServer/elicitation/request"
		&& params.get("turnId").is_none_or(serde_json::Value::is_null);
	// The coordinator resolved native ancestry when it persisted this envelope.
	// Its child's active turn can outlive the parent's turn. Service queries also
	// require the exact request guard on the currently retained native connection.
	let native_child = payload["ownerThreadId"].as_str() == work.codex_thread_id.as_deref()
		&& params.get("threadId").and_then(serde_json::Value::as_str).is_some_and(|thread| {
			!thread.is_empty() && Some(thread) != work.codex_thread_id.as_deref()
		});

	!(work.codex_thread_id.is_none()
		|| (!native_child
			&& params.get("threadId").and_then(serde_json::Value::as_str)
				!= work.codex_thread_id.as_deref())
		|| (!native_live
			&& !native_child
			&& !standalone_elicitation
			&& (work.dispatch_state != AgentDispatchState::Running
				|| work.active_turn_id.is_none()
				|| params.get("turnId").and_then(serde_json::Value::as_str)
					!= work.active_turn_id.as_deref())))
}

fn page_agent_request(
	request: decodex_protocol::AgentRequestResult,
	expected_digest: Option<&str>,
	offset: usize,
) -> decodex_protocol::AgentRequestResult {
	let decodex_protocol::AgentRequestResult::Available { event_id, work_id, method, request_json } =
		&request
	else {
		return decodex_protocol::AgentRequestResult::Unavailable;
	};
	let content = request_json.as_str();

	if content.len() <= MAX_HISTORY_INLINE_BYTES {
		return if expected_digest.is_none() && offset == 0 {
			request
		} else {
			decodex_protocol::AgentRequestResult::Unavailable
		};
	}

	let digest: String = Sha256::digest(
		serde_json::to_vec(&(event_id, work_id, method, content)).expect("request identity"),
	)
	.iter()
	.map(|byte| format!("{byte:02x}"))
	.collect();

	if expected_digest.is_some_and(|expected| expected != digest)
		|| (offset != 0 && expected_digest.is_none())
		|| offset >= content.len()
		|| !content.is_char_boundary(offset)
	{
		return decodex_protocol::AgentRequestResult::Unavailable;
	}

	let mut end = offset.saturating_add(8_192).min(content.len());

	while !content.is_char_boundary(end) {
		end -= 1;
	}

	decodex_protocol::AgentRequestResult::Page {
		event_id: *event_id,
		work_id: work_id.clone(),
		method: method.clone(),
		digest,
		offset,
		total_bytes: content.len(),
		text: HistoryText::new(content[offset..end].to_owned()).expect("bounded page"),
		next_offset: (end < content.len()).then_some(end),
	}
}

fn agent_user_message_text(value: &serde_json::Value) -> String {
	let raw = value["text"].as_str().unwrap_or("");
	let mut text = decodex_protocol::render_agent_async_question_history(raw);

	if let Some(files) = value.pointer("/options/attachments").and_then(serde_json::Value::as_array)
	{
		for file in files.iter().take(16) {
			if let Ok(file) = serde_json::from_value::<AgentAttachmentDto>(file.clone()) {
				if !text.is_empty() {
					text.push_str("\n\n");
				}

				text.push_str("Attached: ");
				text.push_str(&file.display_name());
			}
		}
	}

	append_task_reference_labels(&mut text, value);

	text
}

fn agent_history_notice(kind: &str, value: &serde_json::Value) -> String {
	if kind == "steer_pending" {
		return "Steer delivery is unconfirmed. Inspect the current response before sending again."
			.into();
	}

	let detail = value["recovery"].as_str().unwrap_or("Inspect persisted work before retrying.");

	if kind == "reconnection_needs_attention" {
		detail.to_owned()
	} else {
		format!("{kind}: {detail}")
	}
}

fn agent_assistant_history(
	value: &serde_json::Value,
	has_more: &mut bool,
) -> (&'static str, String) {
	let messages = value.pointer("/threadReadback/assistantMessages");
	let text = messages
		.and_then(serde_json::Value::as_array)
		.map(|items| {
			items.iter().filter_map(|item| item["text"].as_str()).collect::<Vec<_>>().join("\n\n")
		})
		.unwrap_or_default();
	let status = value.pointer("/terminal/turn/status").and_then(serde_json::Value::as_str);

	if text.trim().is_empty() {
		if status == Some("completed")
			&& value
				.pointer("/threadReadback/exactTurnReadback")
				.and_then(serde_json::Value::as_bool)
				== Some(true)
			&& value.pointer("/threadReadback/truncated").and_then(serde_json::Value::as_bool)
				== Some(false)
			&& messages.is_some_and(|messages| {
				messages.as_array().is_some_and(|items| {
					items.iter().all(|item| {
						item["text"].as_str().is_some_and(|text| text.trim().is_empty())
					})
				})
			})
			&& value.pointer("/terminal/turn/error").is_none_or(serde_json::Value::is_null)
		{
			return ("system", "Completed without a text response.".into());
		}
		if status == Some("interrupted") {
			return ("stopped", "Stopped".into());
		}

		return (
			"execution_notice",
			match status {
				Some("failed") => "Execution failed before a response was produced.",
				_ => "Execution ended without a recoverable response.",
			}
			.into(),
		);
	}

	let mut text = text;

	if matches!(status, Some("interrupted" | "failed")) {
		text.push_str(if status == Some("interrupted") {
			"\n\n*Stopped.*"
		} else {
			"\n\n*Execution failed.*"
		});
	}
	if value.pointer("/threadReadback/truncated").and_then(serde_json::Value::as_bool) == Some(true)
	{
		*has_more = true;

		text.insert_str(0, "[Assistant output truncated in saved history.]\n\n");
	}

	("assistant", text)
}

fn completed_agent_history(
	value: &serde_json::Value,
	has_more: &mut bool,
	pending_retry: Option<&AgentCapacityRetry>,
	event_id: i64,
	completed_message_ids: &mut Vec<(String, String)>,
) -> (&'static str, String) {
	let messages = value.pointer("/threadReadback/assistantMessages");
	let turn =
		value.pointer("/threadReadback/turnId").and_then(serde_json::Value::as_str).unwrap_or("");

	if let Some(items) = messages.and_then(serde_json::Value::as_array) {
		completed_message_ids.extend(
			items
				.iter()
				.filter_map(|item| Some((turn.to_owned(), item["id"].as_str()?.to_owned()))),
		);
	}

	let (message_kind, mut text) = agent_assistant_history(value, has_more);

	// Capacity handling is process state, not an assistant response. Keep the
	// original provider error in the persisted event rather than stacking it
	// with a contradictory instruction to change models during an active retry.
	if message_kind == "execution_notice" && value.get("capacityRetry").is_some() {
		if let Some(retry) = pending_retry.filter(|retry| retry.event_id == event_id) {
			return (
				"capacity_retry_pending",
				format!("Model busy. Retry {}/3 scheduled automatically.", retry.attempt),
			);
		}

		let notice = if value.pointer("/capacityRetry/cancelled") == Some(&serde_json::json!(true))
		{
			"Model busy. Automatic retry cancelled."
		} else if value.pointer("/capacityRetry/exhausted") == Some(&serde_json::json!(true)) {
			"Model still busy after 3 retries. Try again later or choose another model."
		} else {
			"Model was busy. Automatic retry requested."
		};

		return ("execution_notice", notice.into());
	}

	for path in
		["/terminal/turn/error/message", "/terminal/turn/error/misalignment/detailedExplanation"]
	{
		if let Some(detail) = value
			.pointer(path)
			.and_then(serde_json::Value::as_str)
			.filter(|text| !text.trim().is_empty())
		{
			text.push_str("\n\n");
			text.push_str(detail);
		}
	}

	if value.pointer("/capacityRetry/cancelled") == Some(&serde_json::json!(true)) {
		text.insert_str(0, "Automatic capacity retry cancelled.\n\n");
	}
	if value.pointer("/capacityRetry/exhausted") == Some(&serde_json::json!(true)) {
		text.insert_str(0, "Automatic capacity retries exhausted (3/3).\n\n");
	}

	if let Some(retry) = pending_retry.filter(|retry| retry.event_id == event_id) {
		text.insert_str(
			0,
			&format!("Model capacity retry {}/3 is pending on the same model.\n\n", retry.attempt),
		);

		("capacity_retry_pending", text)
	} else {
		(message_kind, text)
	}
}

fn agent_request_field_names(method: &str) -> Option<&'static [&'static str]> {
	let keys: &[&str] = match method {
		"item/commandExecution/requestApproval" => &[
			"kind",
			"command",
			"cwd",
			"environmentId",
			"reason",
			"availableDecisions",
			"additionalPermissions",
			"networkApprovalContext",
			"proposedExecpolicyAmendment",
			"proposedNetworkPolicyAmendments",
		],
		"item/fileChange/requestApproval" => &["reason", "grantRoot"],
		"item/permissions/requestApproval" => &["cwd", "reason", "permissions", "environmentId"],
		"item/tool/requestUserInput" => &["questions", "isBlocking"],
		"mcpServer/elicitation/request" => &[
			"serverName",
			"mode",
			"message",
			"requestedSchema",
			"url",
			"elicitationId",
			"title",
			"description",
			"_meta",
		],
		_ => return None,
	};

	Some(keys)
}

fn agent_history_shows_disposition(event_kind: &str) -> bool {
	!matches!(
		event_kind,
		"agent_turn_completed"
			| "worker_turn_completed"
			| "assistant_result"
			| "user_message"
			| "voice_user"
			| "voice_assistant"
			| "activity_started"
			| "activity_completed"
			| "assistant_message"
			| "context_compacted"
			| "auth_recovery_started"
			| "auth_recovery_completed"
			| "strict_review_notice"
			| "config_warning"
			| "native_warning"
			| "partial_output"
			| "plan_updated"
	)
}

fn agent_history_event_display(
	event: &AgentInboxEvent,
	value: &serde_json::Value,
	rendered_messages: &std::collections::HashSet<(String, String)>,
	rendered_sources: &std::collections::HashSet<(String, String, String)>,
	has_more: &mut bool,
	pending_retry: Option<&AgentCapacityRetry>,
	completed_message_ids: &mut Vec<(String, String)>,
) -> Option<(&'static str, String)> {
	Some(match event.event_kind.as_str() {
			"reasoning_voice_handoff" | "plan_updated" | "collaboration_refused" | "grok_result" => return None,
			"auth_recovery_started" | "auth_recovery_completed" => ("auth_recovery", format!("{}\n\n{}: {}\n\nSaved event; current sign-in status is not confirmed by this record.", if event.event_kind == "auth_recovery_started" { "Codex reported that provider sign-in recovery started." } else { "Codex reported that provider sign-in recovery succeeded." }, value["provider"].as_str().unwrap_or("Provider"), value["message"].as_str().unwrap_or(""))),
			"partial_output" => partial_history_text(event, value, rendered_sources)?,
			"native_warning" => ("execution_notice", value["text"].as_str().unwrap_or("Codex reported a warning.").to_owned()),
			"config_warning" => ("execution_notice", value["text"].as_str().unwrap_or("Codex reported a configuration warning.").to_owned()),
			"strict_review_notice" => ("execution_notice", "Codex requested additional safety checks for this turn. Tool calls may take longer; no action is required for this notice.".into()),
			"activity_started" | "activity_completed" => ("activity", String::new()),
            "user_message" if event.disposition == Some(AgentDisposition::UserDecision) && event.delivered_turn_id.is_none() =>
                ("unsent_input", agent_user_message_text(value)),
			"user_message" | "async_question_answer" | "voice_user" =>
				("user", agent_user_message_text(value)),
			"voice_assistant" => ("assistant", agent_user_message_text(value)),

			"followup_due" => {
				let goal = work_portfolio::assigned_goal(event, value)?;

				if event.disposition.is_some() || event.delivered_turn_id.is_some() {
					return None;
				}

				("work_assignment", goal.to_owned())
			},
			"work_instruction" => ("instruction", value["text"].as_str().unwrap_or("").to_owned()),
			"assistant_message" => {
				if let (Some(turn), Some(item)) =
					(value["turnId"].as_str(), value["item"]["id"].as_str())
					&& rendered_messages.contains(&(turn.to_owned(), item.to_owned()))
				{
					return None;
				}

				*has_more |= value["truncated"] == true;

				("assistant", value["item"]["text"].as_str().unwrap_or("").to_owned())
			},
			"context_compacted" => ("system", "Codex compacted the thread context.".into()),
			"agent_turn_completed" | "worker_turn_completed" | "capacity_retry" =>
				completed_agent_history(
					value,
					has_more,
					pending_retry,
					event.id,
					completed_message_ids,
				),
			"automation_result" =>
				("automation", value.as_str().unwrap_or(&event.payload).to_owned()),
			"steer_pending"
			| "configuration_needs_attention"
			| "reconnection_needs_attention"
			| "recovery_needs_attention"
			| "wake_failed"
			| "event_processing_failed"
			| "followup_processing_failed"
			| "connection_needs_attention" => ("system", agent_history_notice(&event.event_kind, value)),
			_ => ("system", event.event_kind.clone()),
		})
}

fn render_agent_history(
	events: Vec<AgentInboxEvent>,
	question_bytes: usize,
	pending_retry: Option<AgentCapacityRetry>,
) -> RenderedAgentHistory {
	let older_available = events.len() > 32;
	let mut has_more = older_available;
	let mut rendered_messages = std::collections::HashSet::<(String, String)>::new();
	let mut rendered_sources = std::collections::HashSet::<(String, String, String)>::new();
	let mut entries = Vec::new();
	let mut remaining = 64 * 1_024 - question_bytes;
	let mut page_full = false;

	for event in events.into_iter().rev().take(32) {
		let value: serde_json::Value = serde_json::from_str(&event.payload).unwrap_or_default();
		let mut completed_message_ids = Vec::new();
		let Some((kind, mut text)) = agent_history_event_display(
			&event,
			&value,
			&rendered_messages,
			&rendered_sources,
			&mut has_more,
			pending_retry.as_ref(),
			&mut completed_message_ids,
		) else {
			continue;
		};

		if let Some(note) = event
			.disposition_note
			.as_ref()
			.filter(|_| agent_history_shows_disposition(&event.event_kind))
		{
			text.push_str("\n\nDisposition: ");
			text.push_str(note);
		}

		let activity_cost = if kind == "activity" { event.payload.len() } else { 0 }
			+ serde_json::to_vec(&(
				agent_history_receipt(&event),
				partial_history_source(&event, &value),
			))
			.map_or(remaining, |v| v.len());

		if serde_json::to_vec(&text).map_or(usize::MAX, |encoded| encoded.len())
			+ 160
			+ activity_cost
			> remaining
			&& !entries.is_empty()
		{
			page_full = true;
			has_more = true;

			break;
		}

		let (bounded, shortened) =
			bound_agent_text(text, remaining.saturating_sub(160 + activity_cost));

		has_more |= shortened;
		text = bounded;
		remaining = remaining.saturating_sub(
			serde_json::to_vec(&text).map_or(remaining, |encoded| encoded.len())
				+ 160
				+ activity_cost,
		);

		if !shortened
			&& value.pointer("/threadReadback/truncated") != Some(&serde_json::json!(true))
		{
			rendered_sources.extend(completed_partial_sources(&value));
			rendered_messages.extend(completed_message_ids);
		}

		let mut entry = agent_history_entry(&event, &value, kind, text);

		if kind == "user"
			&& !shortened
			&& let Some(raw) = value["text"].as_str()
		{
			let pairs = decodex_protocol::agent_answer_pairs(raw, &entry.text);

			if !pairs.is_empty()
				&& let Ok(bytes) = serde_json::to_vec(&pairs)
				&& bytes.len() + 16 <= remaining
			{
				remaining -= bytes.len() + 16;
				entry.answers = pairs;
			}
		}

		entries.push(entry);

		if remaining == 0 {
			has_more = true;

			break;
		}
	}

	entries.reverse();

	let next_before = if older_available || remaining == 0 || page_full {
		entries.first().map(|entry| entry.id)
	} else {
		None
	};

	RenderedAgentHistory { entries, has_more, next_before }
}

fn append_task_reference_labels(text: &mut String, value: &serde_json::Value) {
	let Ok(references) = serde_json::from_value::<Vec<AgentTaskReferenceDto>>(
		value.pointer("/options/taskReferences").cloned().unwrap_or(serde_json::Value::Null),
	) else {
		return;
	};

	if references.is_empty() {
		return;
	}
	if !text.is_empty() {
		text.push_str("\n\n");
	}

	for (index, reference) in references.iter().take(16).enumerate() {
		if index > 0 {
			text.push_str(", ");
		}

		text.push('@');

		for character in reference.title.as_str().chars().take(160) {
			if character.is_ascii_punctuation() {
				text.push('\\');
			}

			text.push(if character.is_control() { ' ' } else { character });
		}
	}
}

fn partial_history_text(
	event: &AgentInboxEvent,
	value: &serde_json::Value,
	rendered: &std::collections::HashSet<(String, String, String)>,
) -> Option<(&'static str, String)> {
	if let Some(source) = partial_history_source(event, value)
		&& rendered.contains(&(source.thread_id, source.turn_id, source.item_id))
	{
		return None;
	}

	let kind = if value["kind"] == "plan" { "partial_plan" } else { "partial_answer" };
	let mut text = value["text"].as_str().unwrap_or_default().to_owned();

	if value["truncated"] == true {
		text.push_str("\n\n[Saved output shortened.]");
	}

	Some((kind, text))
}

fn completed_partial_sources(value: &serde_json::Value) -> Vec<(String, String, String)> {
	let Some(thread) =
		value.pointer("/threadReadback/threadId").and_then(serde_json::Value::as_str)
	else {
		return Vec::new();
	};
	let Some(turn) = value.pointer("/threadReadback/turnId").and_then(serde_json::Value::as_str)
	else {
		return Vec::new();
	};
	let messages = value.pointer("/threadReadback/assistantMessages");
	let parsed = messages
		.and_then(serde_json::Value::as_str)
		.and_then(|text| serde_json::from_str::<serde_json::Value>(text).ok());

	parsed
		.as_ref()
		.or(messages)
		.and_then(serde_json::Value::as_array)
		.into_iter()
		.flatten()
		.filter(|item| {
			item["text"].as_str().is_some_and(|text| !text.is_empty()) && item["truncated"] != true
		})
		.filter_map(|item| Some((thread.into(), turn.into(), item["id"].as_str()?.into())))
		.collect()
}

fn partial_history_source(
	event: &AgentInboxEvent,
	value: &serde_json::Value,
) -> Option<decodex_protocol::AgentHistorySourceDto> {
	(event.event_kind == "partial_output").then_some(())?;

	Some(decodex_protocol::AgentHistorySourceDto {
		thread_id: value["threadId"].as_str()?.into(),
		turn_id: value["turnId"].as_str()?.into(),
		item_id: value["itemId"].as_str()?.into(),
	})
}

fn agent_history_entry(
	event: &AgentInboxEvent,
	value: &serde_json::Value,
	kind: &str,
	text: String,
) -> decodex_protocol::AgentHistoryEntryDto {
	decodex_protocol::AgentHistoryEntryDto {
		answers: Vec::new(),
		native_source: partial_history_source(event, value),
		turn_id: value
			.pointer("/threadReadback/turnId")
			.or_else(|| (event.event_kind == "partial_output").then(|| &value["turnId"]))
			.and_then(serde_json::Value::as_str)
			.map(str::to_owned),
		weather: Vec::new(),
		receipt: agent_history_receipt(event),
		activity: if event.event_kind.starts_with("activity_") {
			agent::stored_activity(value.clone())
		} else {
			None
		},
		usage: agent_history_usage(value),
		duration_ms: value.pointer("/terminal/turn/durationMs").and_then(serde_json::Value::as_u64),
		id: event.id,
		kind: kind.into(),
		text,
		created_at_micros: event.created_at_micros,
	}
}

fn agent_history_usage(value: &serde_json::Value) -> Option<AgentTurnUsageDto> {
	// A last-response observation cannot establish the delta for the entire turn.
	let mut usage =
		serde_json::from_value::<AgentTurnUsageDto>(value.get("usage")?.clone())
			.ok()
			.filter(|u| u.input_tokens <= i64::MAX as u64 && u.output_tokens <= i64::MAX as u64)?;

	if let Some(observation) = value
		.pointer("/threadReadback/tokenUsage")
		.and_then(|usage| serde_json::from_value(usage.clone()).ok())
		.filter(ThreadTokenUsage::is_valid)
	{
		metrics::add_observation(usage.details.get_or_insert_default(), &observation);
	}

	Some(usage)
}

fn agent_history_receipt(
	event: &AgentInboxEvent,
) -> Option<decodex_protocol::AgentHistoryReceiptDto> {
	if event.event_kind.is_empty()
		|| event.event_kind.len() > 80
		|| event.delivered_turn_id.as_ref().is_some_and(|id| id.len() > 512)
	{
		return None;
	}

	Some(decodex_protocol::AgentHistoryReceiptDto {
		voice: None,
		unsent_reason: event.disposition_note.clone().filter(|_| {
			event.event_kind == "user_message"
				&& event.disposition == Some(AgentDisposition::UserDecision)
				&& event.delivered_turn_id.is_none()
		}),
		voice_session_id: agent_voice_receipt_session(event),
		event_kind: event.event_kind.clone(),
		delivered_turn_id: event.delivered_turn_id.clone().filter(|id| !id.is_empty()),
		disposed: event.disposition.is_some(),
	})
}

fn agent_voice_receipt_session(event: &AgentInboxEvent) -> Option<String> {
	if !matches!(event.event_kind.as_str(), "voice_user" | "voice_assistant") {
		return None;
	}

	let (kind, session, _sequence): (String, String, u64) =
		serde_json::from_str(&event.source_event_id).ok()?;

	(kind == "voice_transcript" && !session.is_empty() && session.len() <= 512).then_some(session)
}

fn bound_agent_text(mut text: String, encoded_budget: usize) -> (String, bool) {
	if serde_json::to_vec(&text).is_ok_and(|encoded| encoded.len() <= encoded_budget) {
		return (text, false);
	}

	let mut low = 0;
	let mut high = text.len();

	while low < high {
		let middle = low + (high - low).div_ceil(2);
		let mut end = middle;

		while !text.is_char_boundary(end) {
			end -= 1;
		}

		if serde_json::to_vec(&text[..end]).is_ok_and(|encoded| encoded.len() <= encoded_budget) {
			low = middle;
		} else {
			high = middle - 1;
		}
	}
	while !text.is_char_boundary(low) {
		low -= 1;
	}

	text.truncate(low);

	(text, true)
}

fn query_agent_live(partial: Vec<AgentLiveOutput>) -> Vec<decodex_protocol::AgentLiveMessageDto> {
	let mut live = Vec::new();
	let mut budget = 65_536_usize;

	for mut output in partial {
		let kind = match output.kind.as_str() {
			"agentMessage" => AgentLiveMessageKind::AgentMessage,
			"plan" => AgentLiveMessageKind::Plan,
			"reasoningSummary" => AgentLiveMessageKind::ReasoningSummary,
			_ => continue,
		};

		if kind == AgentLiveMessageKind::ReasoningSummary
			&& decodex_core::contains_credential_material(&output.text)
		{
			output.text = "Sensitive details omitted".into();
			output.truncated = true;
		}
		if budget == 0 {
			break;
		}

		let metadata = serde_json::to_vec(&(&output.turn_id, &output.item_id))
			.map_or(budget, |encoded| encoded.len())
			+ 160;

		if metadata >= budget {
			break;
		}

		let (text, shortened) = bound_agent_text(output.text, budget - metadata);
		let truncated = output.truncated || shortened;

		budget = budget.saturating_sub(
			serde_json::to_vec(&text).map_or(budget, |encoded| encoded.len()) + metadata,
		);

		live.push(decodex_protocol::AgentLiveMessageDto {
			kind,
			turn_id: output.turn_id,
			item_id: output.item_id,
			text,
			truncated,
		});
	}

	live
}

fn desktop_settings_dto(settings: DesktopSettings) -> Result<DesktopSettingsDto, ()> {
	let revision = u64::try_from(settings.revision).map(EntityRevision).map_err(|_| ())?;

	DesktopSettingsDto::new(settings.auto_activate_quota, revision).map_err(|_| ())
}

fn desktop_settings_command_error(error: StoreError) -> CommandError {
	match error {
		StoreError::RevisionConflict { expected: Some(expected), actual: Some(actual), .. } =>
			match (u64::try_from(expected), u64::try_from(actual)) {
				(Ok(expected), Ok(actual)) => CommandError::ExpectedRevisionMismatch {
					expected: EntityRevision(expected),
					actual: EntityRevision(actual),
				},
				_ => application_unavailable("desktop settings revision is invalid"),
			},
		_ => application_unavailable("desktop settings store is unavailable"),
	}
}

// Agent notifications have no durable row revision. This counter belongs to the
// service publication lifetime; reconnecting to another publication requires a snapshot.
fn agent_command_publication(
	revision: &AtomicU64,
	work_id: decodex_protocol::EntityId,
) -> Result<ApplicationPublication, CommandError> {
	let previous = revision
		.try_update(Ordering::Relaxed, Ordering::Relaxed, |value| value.checked_add(1))
		.map_err(|_| CommandError::AcceptanceUnknown)?;

	Ok(ApplicationPublication {
		channel: Channel::ProjectWork,
		entity_id: work_id.clone(),
		entity_revision: EntityRevision(previous + 1),
		result: ResultPayload::AgentAccepted { work_id: work_id.clone() },
		event: EventPayload::AgentChanged { work_id },
	})
}

fn application_unavailable(message: &'static str) -> CommandError {
	CommandError::ApplicationUnavailable {
		message: WireText::new(message).expect("static application message is bounded"),
	}
}

const fn reset_error_message(error: ResetCardServiceError) -> &'static str {
	match error {
		ResetCardServiceError::InvalidRequest => "reset-card request is invalid",
		ResetCardServiceError::AccountNotFound => "reset-card account is not configured",
		ResetCardServiceError::AccountStateRejected =>
			"reset-card account state rejects manual use",
		ResetCardServiceError::AccountChanged
		| ResetCardServiceError::ExpectedRevisionMismatch { .. } => "reset-card account revision changed",
		ResetCardServiceError::VaultUnavailable => "reset-card credential vault is unavailable",
		ResetCardServiceError::ProviderUnavailable => "reset-card provider is unavailable",
		ResetCardServiceError::InventoryIncomplete => "reset-card inventory is incomplete",
		ResetCardServiceError::InventoryChanged => "selected reset card changed",
		ResetCardServiceError::ProductStateUnavailable => "reset-card product state is unavailable",
		ResetCardServiceError::IdempotencyConflict => "reset-card idempotency key conflicts",
		ResetCardServiceError::AcceptanceUnknown =>
			"reset-card durable acceptance could not be established",
	}
}

const fn protocol_reset_error(error: ResetCardServiceError) -> ResetCardError {
	match error {
		ResetCardServiceError::InvalidRequest
		| ResetCardServiceError::IdempotencyConflict
		| ResetCardServiceError::ExpectedRevisionMismatch { .. } => ResetCardError::InvalidRequest,
		ResetCardServiceError::AccountNotFound => ResetCardError::AccountNotFound,
		ResetCardServiceError::AccountStateRejected => ResetCardError::AccountStateRejected,
		ResetCardServiceError::AccountChanged => ResetCardError::InventoryChanged,
		ResetCardServiceError::VaultUnavailable => ResetCardError::VaultUnavailable,
		ResetCardServiceError::ProviderUnavailable => ResetCardError::ProviderUnavailable,
		ResetCardServiceError::InventoryIncomplete => ResetCardError::InventoryIncomplete,
		ResetCardServiceError::InventoryChanged => ResetCardError::InventoryChanged,
		ResetCardServiceError::ProductStateUnavailable => ResetCardError::ProductStateUnavailable,
		ResetCardServiceError::AcceptanceUnknown => ResetCardError::ProductStateUnavailable,
	}
}

fn operation_query_result(
	result: Result<ResetCardOperationStatus, ResetCardServiceError>,
) -> ResetCardOperationResult {
	match result {
		Ok(status) => operation_result(status),
		Err(error) => ResetCardOperationResult::Unavailable { error: protocol_reset_error(error) },
	}
}

const fn operation_result(status: ResetCardOperationStatus) -> ResetCardOperationResult {
	match status {
		ResetCardOperationStatus::NotFound => ResetCardOperationResult::NotFound,
		ResetCardOperationStatus::Prepared => ResetCardOperationResult::Prepared,
		ResetCardOperationStatus::EffectAmbiguous => ResetCardOperationResult::EffectAmbiguous,
		ResetCardOperationStatus::Completed(outcome) =>
			ResetCardOperationResult::Completed { outcome: protocol_outcome(outcome) },
		ResetCardOperationStatus::FailedBeforeEffect(error) =>
			ResetCardOperationResult::FailedBeforeEffect { error: failure_reset_error(error) },
	}
}

const fn protocol_outcome(outcome: ResetCardConsumeOutcome) -> ResetCardOutcome {
	match outcome {
		ResetCardConsumeOutcome::Reset => ResetCardOutcome::Reset,
		ResetCardConsumeOutcome::NothingToReset => ResetCardOutcome::NothingToReset,
		ResetCardConsumeOutcome::NoCredit => ResetCardOutcome::NoCredit,
		ResetCardConsumeOutcome::AlreadyRedeemed => ResetCardOutcome::AlreadyRedeemed,
	}
}

const fn failure_reset_error(failure: ResetCardFailureCode) -> ResetCardError {
	match failure {
		ResetCardFailureCode::AccountChanged => ResetCardError::InventoryChanged,
		ResetCardFailureCode::InventoryChanged => ResetCardError::InventoryChanged,
		ResetCardFailureCode::ProviderUnavailable => ResetCardError::ProviderUnavailable,
	}
}

fn history_dto(entry: HistoryEntry) -> Result<HistoryItemDto, ()> {
	let artifact = entry
		.artifact
		.map(|(id, revision)| {
			Ok::<HistoryArtifactReference, ()>(HistoryArtifactReference {
				artifact_id: HistoryArtifactId::new(id.as_str().to_owned()).ok_or(())?,
				revision: HistoryArtifactRevision::new(revision).ok_or(())?,
			})
		})
		.transpose()?;
	let payload = match (entry.inline_text, entry.blob_hash, entry.blob_byte_length) {
		(Some(text), None, None) =>
			HistoryPayloadDto::Inline { text: HistoryText::new(text).map_err(|_| ())? },
		(None, Some(hash), Some(byte_length)) => HistoryPayloadDto::Blob(HistoryBlobReference {
			sha256: Sha256Digest::new(hash.to_hex()).map_err(|_| ())?,
			byte_length: HistoryBlobLength::new(byte_length).map_err(|_| ())?,
		}),
		_ => return Err(()),
	};

	Ok(HistoryItemDto {
		history_item_id: decodex_protocol::EntityId::new(entry.history_item_id).map_err(|_| ())?,
		turn_id: decodex_protocol::EntityId::new(entry.turn_id).map_err(|_| ())?,
		runtime_session_id: decodex_protocol::EntityId::new(entry.runtime_session_id)
			.map_err(|_| ())?,
		turn_role: match entry.turn_role {
			TurnRole::User => HistoryTurnRole::User,
			TurnRole::Assistant => HistoryTurnRole::Assistant,
			TurnRole::System => HistoryTurnRole::System,
			TurnRole::Tool => HistoryTurnRole::Tool,
		},
		possible_side_effects: match entry.possible_side_effects {
			PossibleSideEffects::None => HistorySideEffectState::None,
			PossibleSideEffects::Possible => HistorySideEffectState::Possible,
			PossibleSideEffects::Unknown => HistorySideEffectState::Unknown,
		},
		kind: match entry.kind {
			HistoryItemKind::Message => HistoryItemKindDto::Message,
			HistoryItemKind::Reasoning => HistoryItemKindDto::Reasoning,
			HistoryItemKind::ToolCall => HistoryItemKindDto::ToolCall,
			HistoryItemKind::ToolResult => HistoryItemKindDto::ToolResult,
			HistoryItemKind::Artifact => HistoryItemKindDto::Artifact,
			HistoryItemKind::Status => HistoryItemKindDto::Status,
		},
		status: match entry.status {
			ItemStatus::Streaming => HistoryItemStatusDto::Streaming,
			ItemStatus::Completed => HistoryItemStatusDto::Completed,
			ItemStatus::Failed => HistoryItemStatusDto::Failed,
		},
		payload,
		media_type: entry.media_type,
		metadata: entry.metadata,
		artifact,
		revision: EntityRevision(u64::try_from(entry.revision).map_err(|_| ())?),
	})
}

fn runtime_initial_model_source(
	source: Option<&decodex_protocol::InitialModelSource>,
) -> Result<Option<decodex_database::InitialModelSource>, ()> {
	source
		.map(|source| {
			if source.account_revision <= 0 {
				return Err(());
			}

			Ok(decodex_database::InitialModelSource {
				account_id: AccountId::new(source.account_id.as_str()).map_err(|_| ())?,
				account_revision: source.account_revision,
			})
		})
		.transpose()
}

fn project_dto(w: Project) -> ProjectDto {
	ProjectDto {
		native_project_id: w.native_project_id,
		lead_agent_id: w.lead_agent_id,
		id: w.id,
		name: w.name,
		directory: w.directory,
		agent_ids: w.agent_ids,
	}
}

// Keep the primary conversation and request projection intact even if optional
// navigation hints do not fit. Full records remain available in Work or history.
fn valid_agent_snapshot(snapshot: &mut AgentSnapshotDto) -> bool {
	if snapshot.is_valid() {
		return true;
	}
	if !snapshot.unread_threads.is_empty() {
		snapshot.unread_threads.clear();

		if snapshot.is_valid() {
			return true;
		}
	}
	if !snapshot.assignment_previews.is_empty() || !snapshot.active_chat_requests.is_empty() {
		snapshot.assignment_previews.clear();
		snapshot.active_chat_requests.clear();

		if snapshot.is_valid() {
			return true;
		}
	}

	let notices = &mut snapshot.work_status.notices;

	if let Some(delivery) = notices.iter().position(|n| n.kind == WorkNoticeKind::Delivery) {
		notices.truncate(delivery);

		if snapshot.is_valid() {
			return true;
		}
	}

	if !snapshot.pending_questions.is_empty() {
		snapshot.pending_questions.clear();

		if snapshot.is_valid() {
			return true;
		}
	}
	if snapshot.work_status.notices.is_empty() {
		return false;
	}

	snapshot.work_status.notices.clear();

	snapshot.is_valid()
}

fn add_side_chat_titles(snapshot: &mut AgentSnapshotDto, temporary_side_chats: &BTreeSet<String>) {
	// The store supplies creation order. Count archived siblings and number saved
	// ones first so neither archiving nor closing a temporary tab renames a saved chat.
	let mut sibling_counts = HashMap::new();
	let (temporary, saved): (Vec<_>, Vec<_>) = snapshot
		.work_items
		.iter()
		.filter_map(|work| {
			Some((
				snapshot.side_chat_sources.get(&work.id)?,
				work.codex_thread_id.as_ref()?,
				temporary_side_chats.contains(&work.id),
			))
		})
		.partition(|(_, _, temporary)| *temporary);

	for (source, thread, _) in saved.into_iter().chain(temporary) {
		let number = sibling_counts.entry(source).or_insert(0);

		*number += 1;

		snapshot
			.conversation_titles
			.entry(thread.clone())
			.or_insert_with(|| format!("Side chat {number}"));
	}
}

fn snapshot_work_item(item: AgentWorkItem, managers: &[String]) -> AgentWorkItemDto {
	AgentWorkItemDto {
		id: item.id.clone(),
		parent_goal_id: item.parent_goal_id.clone(),
		kind: match item.kind {
			AgentWorkKind::Goal =>
				if item.parent_goal_id.is_some() && managers.contains(&item.id) {
					AgentWorkKindDto::Manager
				} else {
					AgentWorkKindDto::Goal
				},
			AgentWorkKind::Task => AgentWorkKindDto::Task,
		},
		title: item.title,
		codex_thread_id: item.codex_thread_id,
		active_turn_id: item.active_turn_id,
		dispatch_state: match item.dispatch_state {
			AgentDispatchState::Idle => AgentDispatchStateDto::Idle,
			AgentDispatchState::Dispatching => AgentDispatchStateDto::Dispatching,
			AgentDispatchState::Running => AgentDispatchStateDto::Running,
			AgentDispatchState::Unknown => AgentDispatchStateDto::Unknown,
		},
		status: match item.status {
			AgentWorkStatus::Open => AgentWorkStatusDto::Open,
			AgentWorkStatus::Resolved => AgentWorkStatusDto::Resolved,
			AgentWorkStatus::FollowUp => AgentWorkStatusDto::FollowUp,
			AgentWorkStatus::Wait => AgentWorkStatusDto::Wait,
			AgentWorkStatus::UserDecision => AgentWorkStatusDto::UserDecision,
		},
		next_check_at_micros: item.next_check_at_micros,
		created_at_micros: item.created_at_micros,
		updated_at_micros: item.updated_at_micros,
	}
}

fn snapshot_pending_event(event: AgentInboxEvent) -> AgentPendingEventDto {
	// Forward only Codex's own scheduling flag. A missing or malformed flag
	// must not suppress a request, and no prompt belongs in the snapshot.
	let is_blocking = if event.event_kind == "user_input_pending" {
		serde_json::from_str::<serde_json::Value>(&event.payload)
			.ok()
			.filter(|p| p["method"] == "item/tool/requestUserInput")
			.and_then(|p| p["params"]["isBlocking"].as_bool())
	} else {
		None
	};

	AgentPendingEventDto {
		is_blocking,
		id: event.id,
		source_event_id: event.source_event_id,
		work_item_id: event.work_item_id,
		event_kind: event.event_kind,
		created_at_micros: event.created_at_micros,
		delivery_claimed: event.delivered_turn_id.is_some(),
	}
}

async fn query_agent_request_with_details(
	store: &ProductStore,
	event_id: i64,
	agent: Option<&crate::agent_host::AgentHost>,
) -> decodex_protocol::AgentRequestResult {
	let (Some(agent), ProductStore::Available(database)) = (agent, store) else {
		return decodex_protocol::AgentRequestResult::Unavailable;
	};
	let Ok(event) = database.get_agent_inbox_event(event_id).await else {
		return decodex_protocol::AgentRequestResult::Unavailable;
	};
	let Ok(payload) = serde_json::from_str::<serde_json::Value>(&event.payload) else {
		return decodex_protocol::AgentRequestResult::Unavailable;
	};

	if !agent.request_is_live(&payload) {
		return decodex_protocol::AgentRequestResult::Unavailable;
	}

	let request = query_agent_request_scoped(store, event_id, true).await;

	if !agent.request_is_live(&payload) {
		return decodex_protocol::AgentRequestResult::Unavailable;
	}
	if !matches!(&request, decodex_protocol::AgentRequestResult::Available { method, .. } if method == "item/fileChange/requestApproval")
	{
		return request;
	}
	if agent_detail::saved_file_changes(&payload).is_some() {
		return request;
	}

	let params = &payload["params"];
	let (Some(thread), Some(turn), Some(item)) =
		(params["threadId"].as_str(), params["turnId"].as_str(), params["itemId"].as_str())
	else {
		return request;
	};
	let detail = agent.file_approval_detail(thread, turn, item).await;
	// A native read can overlap connection replacement or request resolution.
	let current = query_agent_request_scoped(store, event_id, true).await;

	if current != request || !agent.request_is_live(&payload) {
		return decodex_protocol::AgentRequestResult::Unavailable;
	}

	attach_file_approval_detail(request, detail)
}

async fn query_mcp_login(
	agent: Option<&crate::agent_host::AgentHost>,
	request: &McpLoginRequest,
) -> McpLoginStatus {
	match agent {
		Some(agent) => agent.mcp_login(request).await,
		None => mcp_login::status(request, McpLoginPhase::Disconnected, "Agent is not connected."),
	}
}

async fn query_guardian_reviews(
	store: &ProductStore,
	agent: Option<&crate::agent_host::AgentHost>,
	work: &str,
	before: Option<i64>,
) -> decodex_protocol::AgentGuardianReviewsResult {
	match store {
		ProductStore::Available(store) =>
			agent_guardian::read(
				store,
				work,
				before,
				agent.and_then(|host| host.guardian_generation()),
			)
			.await,
		ProductStore::Unavailable(_) => decodex_protocol::AgentGuardianReviewsResult::Unavailable,
	}
}

#[cfg(test)]
async fn query_agent_request(
	store: &ProductStore,
	event_id: i64,
) -> decodex_protocol::AgentRequestResult {
	query_agent_request_scoped(store, event_id, false).await
}

async fn execute_account_enrollment(
	service: &AccountService,
	command: &CommandEnvelope,
	lease: AccountCommandReceiptLease,
) -> Result<ApplicationPublication, CommandError> {
	let value = match &command.payload {
		CommandPayload::EnrollAccountFromSharedCodex { operation_id, account_id, enabled } => {
			let operation_id = operation_id_from_wire(operation_id)?;
			let account_id = account_id_from_wire(account_id)?;
			let requested_account_id = account_id.clone();

			service
				.enroll_from_shared_codex_command(
					lease,
					operation_id,
					account_id,
					*enabled,
					move |result| {
						encode_account_command_receipt(
							&result.map_err(account_lifecycle_command_error).and_then(|account| {
								account_enrollment_publication(
									&requested_account_id,
									account.clone(),
								)
							}),
						)
					},
				)
				.await
		},
		CommandPayload::ImportAccountCredentialFile {
			operation_id,
			account_id,
			enabled,
			source_descriptor,
		} => {
			let operation_id = operation_id_from_wire(operation_id)?;
			let account_id = account_id_from_wire(account_id)?;
			let requested_account_id = account_id.clone();

			service
				.import_credential_file_command(
					lease,
					operation_id,
					account_id,
					*enabled,
					source_descriptor.as_str(),
					move |result| {
						encode_account_command_receipt(
							&result.map_err(account_lifecycle_command_error).and_then(|account| {
								account_enrollment_publication(
									&requested_account_id,
									account.clone(),
								)
							}),
						)
					},
				)
				.await
		},
		_ => unreachable!("enrollment dispatch accepts only enrollment commands"),
	};

	decode_completed_account_command(value)
}

async fn query_agent_request_scoped(
	store: &ProductStore,
	event_id: i64,
	native_live: bool,
) -> decodex_protocol::AgentRequestResult {
	let ProductStore::Available(store) = store else {
		return decodex_protocol::AgentRequestResult::Unavailable;
	};
	let Ok(event) = store.get_agent_inbox_event(event_id).await else {
		return decodex_protocol::AgentRequestResult::Unavailable;
	};

	if event.disposition.is_some()
		|| !matches!(
			event.event_kind.as_str(),
			"permission_pending" | "user_input_pending" | "server_request_pending"
		) {
		return decodex_protocol::AgentRequestResult::Unavailable;
	}

	let Ok(payload) = serde_json::from_str::<serde_json::Value>(&event.payload) else {
		return decodex_protocol::AgentRequestResult::Unavailable;
	};
	let Some(params) = payload["params"].as_object() else {
		return decodex_protocol::AgentRequestResult::Unavailable;
	};
	let Ok(work) = store.get_agent_work_item(event.work_item_id.clone()).await else {
		return decodex_protocol::AgentRequestResult::Unavailable;
	};

	if !request_belongs_to_work(&payload, &work, native_live) {
		return decodex_protocol::AgentRequestResult::Unavailable;
	}

	let Some(method) = payload["method"].as_str() else {
		return decodex_protocol::AgentRequestResult::Unavailable;
	};
	let Some(keys) = agent_request_field_names(method) else {
		return decodex_protocol::AgentRequestResult::Unavailable;
	};
	let mut selected = serde_json::Map::new();

	for key in keys {
		if let Some(value) = params.get(*key) {
			if *key == "_meta" {
				if let Some(meta) = agent_request_metadata(value) {
					selected.insert("_meta".into(), meta);
				}

				continue;
			}

			let valid = match *key {
				"kind" => matches!(value.as_str(), Some("command" | "writeStdin")),
				"command" | "cwd" | "reason" | "grantRoot" | "environmentId" =>
					value.is_null() || value.is_string(),
				"serverName" | "mode" | "message" | "url" | "elicitationId" | "title"
				| "description" => value.is_string(),
				// OpenAI form schemas are opaque JSON. Preserve unsupported shapes so
				// the client can offer decline/cancel instead of hiding the request.
				"requestedSchema" => true,
				"questions" => value.is_array(),
				"isBlocking" => value.is_boolean(),
				"availableDecisions"
				| "proposedExecpolicyAmendment"
				| "proposedNetworkPolicyAmendments" => value.is_null() || value.is_array(),
				"additionalPermissions" | "networkApprovalContext" =>
					value.is_null() || value.is_object(),
				"permissions" => value.is_object(),
				_ => false,
			};

			if !valid {
				return decodex_protocol::AgentRequestResult::Unavailable;
			}

			selected.insert((*key).into(), value.clone());
		}
	}

	if method == "item/commandExecution/requestApproval" && !selected.contains_key("kind") {
		selected.insert("kind".into(), serde_json::json!("command"));
	}

	if let Some(text) = agent_detail::saved_file_changes(&payload) {
		selected.insert("changeDetails".into(), serde_json::json!(text));
		selected.insert("changeDetailsTruncated".into(), serde_json::json!(false));
	}

	let params = serde_json::Value::Object(selected);
	let params = if method == "mcpServer/elicitation/request" {
		agent_live_settings::session_settings_approval(&params)
	} else {
		Cow::Borrowed(&params)
	};
	let Ok(request_json) = AgentRequestText::new(params.to_string()) else {
		return decodex_protocol::AgentRequestResult::Unavailable;
	};

	decodex_protocol::AgentRequestResult::Available {
		event_id,
		work_id: event.work_item_id,
		method: method.into(),
		request_json,
	}
}

#[cfg(test)]
async fn query_agent_history(
	store: &ProductStore,
	id: &str,
) -> decodex_protocol::AgentHistoryResult {
	query_agent_history_page(store, id, None, None).await
}

async fn query_agent_input_receipts(
	store: &ProductStore,
	work: &str,
	after: Option<i64>,
) -> AgentInputReceiptsResult {
	let ProductStore::Available(store) = store else {
		return AgentInputReceiptsResult::Unavailable;
	};
	let Ok(events) = store.read_agent_unconfirmed_inputs(work.into(), after, 33).await else {
		return AgentInputReceiptsResult::Unavailable;
	};
	let Ok(work_id) = decodex_protocol::EntityId::new(work) else {
		return AgentInputReceiptsResult::Unavailable;
	};
	let total = events.len();
	let mut entries = Vec::new();
	let mut remaining = 60 * 1_024_usize;
	let mut shortened = false;

	for event in events.into_iter().take(32) {
		let Ok(value) = serde_json::from_str::<serde_json::Value>(&event.payload) else {
			return AgentInputReceiptsResult::Unavailable;
		};
		let (kind, text) = if event.event_kind == "work_instruction" {
			("instruction", value["text"].as_str().unwrap_or_default().to_owned())
		} else {
			("user", agent_user_message_text(&value))
		};
		let mut entry = agent_history_entry(&event, &value, kind, String::new());
		let Ok(metadata) = serde_json::to_vec(&entry) else {
			return AgentInputReceiptsResult::Unavailable;
		};

		if metadata.len() + 4 >= remaining {
			break;
		}

		let (text, trimmed) = bound_agent_text(text, (remaining - metadata.len() - 4).min(8_192));

		shortened |= trimmed;
		entry.text = text;

		let Ok(encoded) = serde_json::to_vec(&entry) else {
			return AgentInputReceiptsResult::Unavailable;
		};

		remaining = remaining.saturating_sub(encoded.len() + 1);

		entries.push(entry);
	}

	let next_after =
		(entries.len() < total).then(|| entries.last().map(|entry| entry.id)).flatten();

	AgentInputReceiptsResult::Available { work_id, entries, next_after, shortened }
}

async fn query_agent_history_page(
	store: &ProductStore,
	id: &str,
	before: Option<i64>,
	agent: Option<&crate::agent_host::AgentHost>,
) -> decodex_protocol::AgentHistoryResult {
	let ProductStore::Available(store) = store else {
		return decodex_protocol::AgentHistoryResult::Unavailable;
	};
	let Ok((events, partial)) = store.read_agent_transcript(id.into(), before, 33).await else {
		return decodex_protocol::AgentHistoryResult::Unavailable;
	};
	let Ok(precaution) = store.agent_misalignment(id.into()).await else {
		return decodex_protocol::AgentHistoryResult::Unavailable;
	};
	let misalignment = precaution
		.map(|saved| {
			let live_token = agent.and_then(|agent| agent.misalignment_review_token(&saved));
			let details: serde_json::Value = saved
				.details_json
				.as_deref()
				.and_then(|value| serde_json::from_str(value).ok())
				.unwrap_or_default();

			AgentMisalignmentDto {
				review_id: live_token.clone().unwrap_or_else(|| saved.review_id()),
				explanation: details["detailedExplanation"]
					.as_str()
					.filter(|text| !text.trim().is_empty() && text.len() <= 65_536)
					.map(str::to_owned),
				continuation: details
					.pointer("/steer/message")
					.and_then(serde_json::Value::as_str)
					.filter(|_| live_token.is_some())
					.filter(|text| !text.trim().is_empty() && text.len() <= 1_024)
					.map(str::to_owned),
			}
		})
		.map(Box::new);
	let Ok(questions_recovering) = store.agent_async_questions_recovering(id.into()).await else {
		return decodex_protocol::AgentHistoryResult::Unavailable;
	};
	let Ok(pending_questions) = store.read_agent_async_questions(id.into()).await else {
		return decodex_protocol::AgentHistoryResult::Unavailable;
	};
	let Ok(expired) = store.expired_agent_async_question_ids(id.into()).await else {
		return decodex_protocol::AgentHistoryResult::Unavailable;
	};
	let mut expired_question_ids = Vec::new();
	let mut expired_bytes = 0;
	let mut expired_truncated = false;

	for id in expired {
		let cost = serde_json::to_vec(&id).expect("serializable identity").len() + 1;

		if expired_question_ids.len() >= 1_024
			|| expired_bytes + cost > MAX_HISTORY_INLINE_BYTES / 4
		{
			expired_truncated = true;

			break;
		}

		expired_bytes += cost;

		expired_question_ids.push(id);
	}

	let mut questions = Vec::new();
	let mut questions_truncated = expired_truncated;
	let mut question_bytes = 2 + expired_bytes;

	for pending in pending_questions {
		let Ok(mut question) =
			serde_json::from_str::<AgentAsyncQuestionDto>(&pending.question_json)
		else {
			return decodex_protocol::AgentHistoryResult::Unavailable;
		};

		question.arrived_live = pending.arrived_live;

		let cost = serde_json::to_vec(&question).expect("serializable question").len() + 1;

		if questions.len() >= 32 || question_bytes + cost > MAX_HISTORY_INLINE_BYTES {
			questions_truncated = true;

			break;
		}

		question_bytes += cost;

		questions.push(question);
	}

	let pending_retry = store.pending_agent_capacity_retry(id.into()).await.ok().flatten();
	let RenderedAgentHistory { entries, has_more, next_before } =
		render_agent_history(events, question_bytes, pending_retry);
	let live = query_agent_live(partial);

	decodex_protocol::AgentHistoryResult::Available {
		missing_folder: match (before, agent) {
			(None, Some(agent)) => agent.missing_chat_folder(id).await.map(Box::new),
			_ => None,
		},
		questions,
		expired_question_ids,
		questions_truncated,
		questions_recovering,
		misalignment,
		entries,
		has_more,
		next_before,
		live,
		usage: query_agent_usage(store, id).await,
	}
}

// Retained observations are presentation facts, not a valid per-turn billing baseline.
async fn query_agent_usage(store: &SqliteStore, id: &str) -> Option<AgentUsageDto> {
	if let Some(json) = store.read_agent_usage(id.into()).await.ok().flatten()
		&& let Ok(usage) = serde_json::from_str(&json)
	{
		return Some(usage);
	}

	let observation = store.read_agent_context_observation(id.into()).await.ok().flatten()?;
	let params = serde_json::from_str(&observation.payload).ok()?;
	let usage = agent::observed_usage(&params)?;

	serde_json::from_value(usage).ok()
}

async fn query_agent_snapshot(store: &ProductStore) -> decodex_protocol::AgentSnapshotResult {
	let ProductStore::Available(store) = store else {
		return decodex_protocol::AgentSnapshotResult::Unavailable;
	};
	let Ok(records) =
		store.read_agent_snapshot(MAX_AGENT_WORK_ITEMS, MAX_AGENT_PENDING_EVENTS).await
	else {
		return decodex_protocol::AgentSnapshotResult::Unavailable;
	};
	let (
		work_items,
		pending_events,
		managers,
		projects,
		conversation_titles,
		assignment_previews,
		active_chat_requests,
		side_chat_sources,
		temporary_side_chats,
		pending_questions,
	) = match records {
		AgentStoreSnapshot::CapacityExceeded { work_items, pending_events } => {
			return decodex_protocol::AgentSnapshotResult::CapacityExceeded {
				work_items,
				pending_events,
			};
		},
		AgentStoreSnapshot::Complete {
			work_items,
			pending_events,
			managers,
			projects,
			conversation_titles,
			assignment_previews,
			active_chat_requests,
			side_chat_sources,
			temporary_side_chats,
			pending_questions,
		} => (
			work_items,
			pending_events,
			managers,
			projects,
			conversation_titles,
			assignment_previews,
			active_chat_requests,
			side_chat_sources,
			temporary_side_chats,
			pending_questions,
		),
	};
	let counts = (work_items.len() as u64, pending_events.len() as u64);
	let Some(context_references) = query_agent_context_references(store).await else {
		return decodex_protocol::AgentSnapshotResult::Unavailable;
	};
	let (Ok(agents), Ok(guardian), Ok(mut work_status)) =
		(store.agents().await, store.guardian_state().await, store.work_status().await)
	else {
		return decodex_protocol::AgentSnapshotResult::Unavailable;
	};

	work_status.draft_revision = AgentCoordinator::draft_revision();

	let notices = mem::take(&mut work_status.notices);
	let mut snapshot = AgentSnapshotDto {
		agents: Box::new(agents),
		assistant: match store.assistant_state().await {
			Ok(state) => Box::new(state),
			Err(_) => return decodex_protocol::AgentSnapshotResult::Unavailable,
		},
		guardian: Box::new(guardian),
		work_status: Box::new(work_status),
		pending_questions: Default::default(),
		archived_work_ids: Default::default(),
		side_chat_sources: Box::new(side_chat_sources),
		agent_slots: Default::default(),
		conversation_titles: Box::new(conversation_titles),
		assignment_previews: Default::default(),
		active_chat_requests: Default::default(),
		unread_threads: Default::default(),
		context_references: context_references.into_boxed_slice(),
		connection_initializing: false,
		runtime_source: None,
		model_catalog_revision: None,
		projects: projects.into_iter().map(project_dto).collect(),
		work_items: work_items
			.into_iter()
			.map(|item| snapshot_work_item(item, &managers))
			.collect(),
		pending_events: pending_events.into_iter().map(snapshot_pending_event).collect(),
	};

	add_side_chat_titles(&mut snapshot, &temporary_side_chats);

	if serde_json::to_vec(&snapshot).is_ok_and(|bytes| bytes.len() > MAX_AGENT_SNAPSHOT_BYTES) {
		return decodex_protocol::AgentSnapshotResult::CapacityExceeded {
			work_items: counts.0,
			pending_events: counts.1,
		};
	}

	snapshot.work_status.notices = notices;
	*snapshot.assignment_previews = assignment_previews;
	snapshot.active_chat_requests = active_chat_requests;
	*snapshot.pending_questions = (*pending_questions)
		.into_iter()
		.map(|(work, (id, arrived_live))| (work, AgentQuestionTargetDto { id, arrived_live }))
		.collect();

	project_started_conversations(store, snapshot).await
}

async fn project_started_conversations(
	store: &SqliteStore,
	mut snapshot: AgentSnapshotDto,
) -> decodex_protocol::AgentSnapshotResult {
	let Ok(drafts) = store.unpublished_agent_conversation_drafts().await else {
		return decodex_protocol::AgentSnapshotResult::Unavailable;
	};

	snapshot.work_items.retain(|work| !drafts.contains(&work.id));
	snapshot.pending_events.retain(|event| !drafts.contains(&event.work_item_id));
	snapshot.retain_conversation_labels();
	snapshot.agents.retain(|agent| !drafts.contains(&agent.id));

	for project in &mut snapshot.projects {
		project.agent_ids.retain(|id| !drafts.contains(id));
	}

	if valid_agent_snapshot(&mut snapshot) {
		decodex_protocol::AgentSnapshotResult::Available(Box::new(snapshot))
	} else {
		decodex_protocol::AgentSnapshotResult::Unavailable
	}
}

async fn query_agent_context_references(
	store: &SqliteStore,
) -> Option<Vec<decodex_protocol::AgentContextReferenceDto>> {
	Some(
		store
			.agent_context_references()
			.await
			.ok()?
			.into_iter()
			.map(|reference| decodex_protocol::AgentContextReferenceDto {
				event_id: reference.event_id,
				recipient_work_id: reference.recipient_work_id,
				source_work_id: reference.source_work_id,
				source_thread_id: reference.source_thread_id,
				delivery_turn_id: reference.delivery_turn_id,
			})
			.collect(),
	)
}
#[cfg(test)]
mod task_reference_display_tests {
	#[test]
	fn pending_and_failed_inputs_use_selected_names_without_private_paths_or_receipt_ids() {
		let payload = serde_json::json!({"text":"","options":{
			"attachments":[{"path":"/private/.decodex/attachments/12345678-1234-4321-8123-123456789abc-roadmap.png","image":true}],
			"taskReferences":[{"workId":"hidden","threadId":"topic","title":"Summer travel"}]
		}});

		assert_eq!(
			super::agent_user_message_text(&payload),
			"Attached: roadmap.png\n\n@Summer travel"
		);
	}

	#[test]
	fn referenced_titles_are_literal_history_data_and_empty_options_leave_text_alone() {
		let mut text = "Prompt".to_owned();

		super::append_task_reference_labels(
			&mut text,
			&serde_json::json!({"options":{"taskReferences":[
				{"workId":"target","threadId":"thread","title":"[Title](https://example.test)\nnext"}
			]}}),
		);

		assert!(text.starts_with("Prompt\n\n@"));
		assert!(text.contains("\\[Title\\]"));
		assert!(!text.contains(")\nnext"));

		let before = text.clone();

		super::append_task_reference_labels(&mut text, &serde_json::json!({}));

		assert_eq!(text, before);
	}
}
#[cfg(test)]
mod history_receipt_tests {

	#[test]
	fn live_summary_projection_redacts_credentials_and_ignores_unknown_kinds() {
		let output = |kind: &str, text: &str| decodex_database::AgentLiveOutput {
			id: 1,
			turn_id: "turn".into(),
			item_id: kind.into(),
			kind: kind.into(),
			text: text.into(),
			truncated: false,
		};
		let synthetic = "Bearer abcdefghijklmnop";
		let messages = super::query_agent_live(vec![
			output("reasoningSummary", synthetic),
			output("unsupported", "Internal only"),
			output("plan", "Public plan"),
			output("agentMessage", "Public answer"),
		]);

		assert!(!messages.iter().any(|m| m.text.contains(synthetic)));
		assert_eq!(messages.len(), 3);
		assert_eq!(messages[0].text, "Sensitive details omitted");
		assert!(messages[0].truncated);
		assert_eq!(messages[1].text, "Public plan");
		assert_eq!(messages[2].text, "Public answer");
	}
	#[test]
	fn native_warning_is_a_notice_without_submission_receipt() {
		let event = decodex_database::AgentInboxEvent {
			id: 1,
			source_event_id: "warning-source".into(),
			work_item_id: "work".into(),
			event_kind: "native_warning".into(),
			payload: serde_json::json!({"text":"Codex warning: Previous instructions retained"})
				.to_string(),
			created_at_micros: 1,
			disposition: Some(decodex_database::AgentDisposition::Resolved),
			disposition_note: Some("Observed native warning".into()),
			disposed_at_micros: Some(1),
			delivered_turn_id: None,
		};
		let mut provenance = event.clone();

		provenance.id = 2;
		provenance.event_kind = "reasoning_voice_handoff".into();

		let result = super::render_agent_history(vec![event, provenance], 0, None);

		assert_eq!(result.entries.len(), 1);
		assert_eq!(result.entries[0].kind, "execution_notice");
		assert_eq!(result.entries[0].text, "Codex warning: Previous instructions retained");
		assert!(result.entries[0].receipt.as_ref().unwrap().delivered_turn_id.is_none());
	}
	#[test]
	fn refused_input_stays_visible_with_attachments_without_calling_unknown_input_unsent() {
		let mut event = decodex_database::AgentInboxEvent {
            id: 1, source_event_id: "input".into(), work_item_id: "work".into(), event_kind: "user_message".into(),
            payload: serde_json::json!({"text":"Keep this input","options":{"attachments":[{"path":"/tmp/retained.txt","image":false}]}}).to_string(),
            created_at_micros: 1, disposition: Some(decodex_database::AgentDisposition::UserDecision),
            disposition_note: Some("Not sent: the local connection queue is full.".into()), disposed_at_micros: Some(2), delivered_turn_id: None,
        };
		let rows = super::render_agent_history(vec![event.clone()], 0, None).entries;

		assert_eq!(rows[0].kind, "unsent_input");
		assert!(rows[0].text.contains("Keep this input"));
		assert!(rows[0].text.contains("Attached: retained.txt"));
		assert!(!rows[0].text.contains("/tmp/"));
		assert!(!rows[0].text.contains("Not sent:"));
		assert_eq!(
			rows[0].receipt.as_ref().unwrap().unsent_reason.as_deref(),
			Some("Not sent: the local connection queue is full.")
		);

		for turn in ["", "acknowledged"] {
			event.delivered_turn_id = Some(turn.into());

			let rows = super::render_agent_history(vec![event.clone()], 0, None).entries;

			assert_eq!(rows[0].kind, "user", "a claimed or acknowledged turn is not known-unsent");
			assert!(!rows[0].text.contains("Not sent:"));
			assert!(rows[0].receipt.as_ref().unwrap().unsent_reason.is_none());
		}
	}

	#[test]
	fn native_plan_updates_do_not_create_chat_messages() {
		let event = decodex_database::AgentInboxEvent {
			id: 1,
			source_event_id: "source".into(),
			work_item_id: "work".into(),
			event_kind: "plan_updated".into(),
			payload: serde_json::json!({"text":"- **Pending**: Verify"}).to_string(),
			created_at_micros: 1,
			disposition: Some(decodex_database::AgentDisposition::Resolved),
			disposition_note: Some("Observed native checklist".into()),
			disposed_at_micros: Some(1),
			delivered_turn_id: Some("turn".into()),
		};
		let result = super::render_agent_history(vec![event], 0, None);

		assert!(result.entries.is_empty());
	}
	#[test]
	fn disposition_does_not_imply_native_delivery_and_opaque_ids_are_not_truncated() {
		let mut event = decodex_database::AgentInboxEvent {
			id: 1,
			source_event_id: "source".into(),
			work_item_id: "work".into(),
			event_kind: "async_question_answer".into(),
			payload: "{}".into(),
			created_at_micros: 1,
			disposition: None,
			disposition_note: None,
			disposed_at_micros: None,
			delivered_turn_id: None,
		};
		let entry =
			super::agent_history_entry(&event, &serde_json::json!({}), "user", "Answer".into());
		let receipt = entry.receipt.unwrap();

		assert_eq!(receipt.event_kind, "async_question_answer");
		assert!(!receipt.disposed);
		assert!(receipt.delivered_turn_id.is_none());

		// A claimed or uncertain dispatch uses an empty native turn fence in the store.
		event.delivered_turn_id = Some(String::new());

		let claimed =
			super::agent_history_entry(&event, &serde_json::json!({}), "user", "Answer".into())
				.receipt
				.expect("uncertain input stays visible");

		assert!(claimed.delivered_turn_id.is_none() && !claimed.disposed);

		event.disposition = Some(decodex_database::AgentDisposition::Resolved);

		let receipt = super::agent_history_receipt(&event).unwrap();

		assert!(receipt.disposed);
		assert!(receipt.delivered_turn_id.is_none());

		event.delivered_turn_id = Some("native-turn".into());

		let receipt = super::agent_history_receipt(&event).unwrap();

		assert_eq!(receipt.delivered_turn_id.as_deref(), Some("native-turn"));

		event.delivered_turn_id = Some("x".repeat(513));

		assert!(super::agent_history_receipt(&event).is_none());

		event.delivered_turn_id = None;
		event.event_kind = "voice_user".into();
		event.source_event_id = serde_json::json!(["voice_transcript", "call", 7]).to_string();

		assert_eq!(
			super::agent_history_receipt(&event).unwrap().voice_session_id.as_deref(),
			Some("call")
		);

		event.event_kind = "user_message".into();

		assert!(super::agent_history_receipt(&event).unwrap().voice_session_id.is_none());

		event.event_kind = "voice_assistant".into();

		for source in [
			serde_json::json!(["wrong", "call", 7]),
			serde_json::json!(["voice_transcript", "", 7]),
			serde_json::json!(["voice_transcript", "call", -1]),
			serde_json::json!(["voice_transcript", "call", 7, "extra"]),
			serde_json::json!(["voice_transcript", "x".repeat(513), 7]),
		] {
			event.source_event_id = source.to_string();

			assert!(super::agent_history_receipt(&event).unwrap().voice_session_id.is_none());
		}
	}
}
#[cfg(test)]
mod tests {
	use std::fs;

	use crate::{
		account_launch::{ResetCardFailureCode, ResetCardOperationStatus},
		application::{
			self, ACCOUNT_COMMAND_RECEIPT_SCHEMA, AccountLifecycleError, AccountProfileClaimsView,
			AccountProfileRuntimeError, AccountProfileView, ProductStore, ResetCardServiceError,
			StoredAccountCommandOutcome,
		},
	};
	use decodex_core::{
		AccountId, AccountLifecycleReadiness, AccountOperationId, AccountOperationKind,
		AccountOperationPhase, AccountOperationStatus, AccountProvider, AccountQuotaDisposition,
		AccountQuotaWindow, AccountQuotaWindowObservation, AccountRecord, AccountState,
		ConversationId, DecodexRoot, ProviderIdentity, RuntimeSessionState,
		work::{WorkNotice, WorkNoticeKind},
	};
	use decodex_database::{
		AccountLifecycleRejection, AccountProfileDailyUsage, AccountProfileSnapshot,
		AgentDispatchState, AgentWorkItem, AgentWorkKind, AgentWorkStatus, EnqueueAgentEvent,
		OrdinaryTaskConversationReadback, OrdinaryTaskPreSessionState, SqliteStore,
	};
	use decodex_protocol::{
		AccountCommandRejectionDto, AccountProfileEmailDto, AccountQuotaStateDto,
		AgentActivityDetailResult, CommandError, ConversationRecoveryAction, ConversationState,
		ResetCardError, ResetCardOperationResult,
	};

	#[test]
	fn repeated_agent_notifications_preserve_entity_revision_order() {
		let revision = std::sync::atomic::AtomicU64::new(0);
		let mut observed = std::collections::HashMap::new();

		for work in ["first", "second", "first", "first"] {
			let id = decodex_protocol::EntityId::new(work).unwrap();
			let event = super::agent_command_publication(&revision, id.clone()).unwrap();

			assert_eq!(event.entity_id, id);
			assert_eq!(event.event, decodex_protocol::EventPayload::AgentChanged { work_id: id });

			if let Some(previous) = observed.insert(work, event.entity_revision) {
				assert!(event.entity_revision > previous, "same-entity publication must advance");
			}
		}
	}

	#[test]
	fn async_reply_history_is_readable_without_interpreting_partial_envelopes() {
		let question = decodex_protocol::AgentAsyncQuestionDto {
			arrived_live: false,
			id: "question-1".into(),
			title: "Which region?".into(),
			options: vec![],
		};
		let reply = decodex_protocol::agent_async_question_reply(&question, "Europe").unwrap();

		assert_eq!(
			super::agent_user_message_text(&serde_json::json!({"text": reply.as_str()})),
			"> Which region?\n\nEurope"
		);

		let quoted = format!("An example: {}", reply.as_str());

		assert_eq!(super::agent_user_message_text(&serde_json::json!({"text": quoted})), quoted);
	}

	#[test]
	fn exact_successful_empty_turn_is_a_record_not_an_execution_warning() {
		let mut value = serde_json::json!({"terminal":{"turn":{"status":"completed"}},"threadReadback":{"assistantMessages":[],"exactTurnReadback":true,"truncated":false}});

		for messages in [
			serde_json::json!([]),
			serde_json::json!([{"text":""}]),
			serde_json::json!([{"text":"  "},{"text":""}]),
		] {
			value["threadReadback"]["assistantMessages"] = messages;

			assert_eq!(
				super::agent_assistant_history(&value, &mut false),
				("system", "Completed without a text response.".into())
			);
		}
		for (pointer, replacement) in [
			("/terminal/turn/status", serde_json::json!("failed")),
			("/threadReadback/exactTurnReadback", serde_json::json!(false)),
			("/threadReadback/truncated", serde_json::json!(true)),
		] {
			let old = value.pointer_mut(pointer).unwrap().take();

			*value.pointer_mut(pointer).unwrap() = replacement;

			assert_eq!(super::agent_assistant_history(&value, &mut false).0, "execution_notice");

			*value.pointer_mut(pointer).unwrap() = old;
		}

		value["terminal"]["turn"]["error"] = serde_json::json!({"message":"Provider failure"});

		assert_eq!(super::agent_assistant_history(&value, &mut false).0, "execution_notice");
	}

	#[test]
	fn empty_interrupted_turn_is_a_normal_stop_not_a_failure() {
		let value = serde_json::json!({"terminal":{"turn":{"status":"interrupted"}},"threadReadback":{"assistantMessages":[]}});
		let (kind, text) = super::agent_assistant_history(&value, &mut false);

		assert_eq!(kind, "stopped");
		assert_eq!(text, "Stopped");
	}

	#[test]
	fn file_approval_details_preserve_request_identity_and_do_not_enrich_other_methods() {
		for method in ["item/fileChange/requestApproval", "item/tool/requestUserInput"] {
			let request = decodex_protocol::AgentRequestResult::Available {
				event_id: 7,
				work_id: "work".into(),
				method: method.into(),
				request_json: decodex_protocol::AgentRequestText::new("{\"reason\":\"Review\"}")
					.unwrap(),
			};

			assert_eq!(
				super::attach_file_approval_detail(
					request.clone(),
					AgentActivityDetailResult::Unavailable
				),
				request
			);

			let enriched = super::attach_file_approval_detail(
				request.clone(),
				AgentActivityDetailResult::Available {
					text: "Path: /tmp/file\n+new".into(),
					offset: 0,
					next: None,
					truncated: true,
				},
			);

			if method.ends_with("requestUserInput") {
				assert_eq!(enriched, request);

				continue;
			}

			let decodex_protocol::AgentRequestResult::Available {
				event_id,
				work_id,
				request_json,
				..
			} = enriched
			else {
				panic!("request");
			};

			assert_eq!(event_id, 7);
			assert_eq!(work_id, "work");

			let fields: serde_json::Value = serde_json::from_str(request_json.as_str()).unwrap();

			assert_eq!(fields["reason"], "Review");
			assert_eq!(fields["changeDetailsTruncated"], true);
			assert!(fields["changeDetails"].as_str().unwrap().contains("/tmp/file"));

			let oversized = super::attach_file_approval_detail(
				request,
				AgentActivityDetailResult::Available {
					text: "x".repeat(decodex_core::MAX_APPROVAL_ENVELOPE_BYTES),
					offset: 0,
					next: None,
					truncated: false,
				},
			);

			assert_eq!(
				super::page_agent_request(oversized, None, 0),
				decodex_protocol::AgentRequestResult::Unavailable
			);
		}
	}

	fn pre_session_conversation(
		state: OrdinaryTaskPreSessionState,
		decision_id: Option<&str>,
	) -> OrdinaryTaskConversationReadback {
		OrdinaryTaskConversationReadback {
			original_working_directory: "/saved/project".into(),
			native_settings: None,
			conversation_id: ConversationId::new("40000000-0000-4000-8000-000000001276").unwrap(),
			title: "Conversation fixture".to_owned(),
			conversation_revision: 1,
			runtime_session_id: None,
			runtime_session_revision: None,
			runtime_session_state: None,
			codex_thread_id: None,
			has_acknowledged_turn: false,
			active_turn_id: None,
			active_turn_revision: None,
			has_admitted_user_turn: false,
			has_active_provider_attempt: false,
			has_unknown_provider_attempt: false,
			pre_session_state: Some(state),
			routing_decision_id: decision_id.map(str::to_owned),
			updated_at_micros: 1,
		}
	}

	#[test]
	fn ordinary_native_settings_survive_durable_and_local_projection_without_becoming_intent() {
		let mut row = pre_session_conversation(OrdinaryTaskPreSessionState::RoutingPending, None);

		row.pre_session_state = None;
		row.runtime_session_id = Some(
			decodex_core::RuntimeSessionId::new("42000000-0000-4000-8000-000000001276").unwrap(),
		);
		row.runtime_session_revision = Some(3);
		row.runtime_session_state = Some(RuntimeSessionState::Active);
		row.codex_thread_id = Some("native-thread".into());
		row.has_acknowledged_turn = true;
		row.native_settings =
			Some(Box::new(decodex_database::ConversationNativeSettingsObservation {
				settings: decodex_database::ConversationNativeSettings {
					model: "server-model".into(),
					model_provider: "server-provider".into(),
					cwd: "/server/project".into(),
					reasoning_effort: Some("ultra".into()),
				},
				observed_at_micros: 42,
				process_generation_id: "43000000-0000-4000-8000-000000001276".into(),
				account_id: "44000000-0000-4000-8000-000000001276".into(),
				account_revision: 7,
			}));

		let durable = application::conversation_summary_from_row(row.clone(), None).unwrap();

		assert_eq!(durable.original_working_directory.as_ref().unwrap().as_str(), "/saved/project");
		assert_eq!(durable.native_settings.as_ref().unwrap().model_provider, "server-provider");

		let local = crate::conversation::ConversationProjection {
			readback: crate::conversation::ConversationReadback {
				operation_key: None,
				correlation_id: None,
				causation_id: None,
				conversation_id: row.conversation_id.clone(),
				conversation_revision: Some(row.conversation_revision),
				runtime_session_id: row.runtime_session_id.clone(),
				runtime_session_revision: row.runtime_session_revision,
				codex_thread_id: row.codex_thread_id.clone(),
				process_generation_id: None,
				active_turn_id: None,
				state: crate::conversation::ConversationLocalState::Ready,
			},
			recovery: None,
		};
		let live =
			application::conversation_summary_from_row(row.clone(), Some(local.clone())).unwrap();

		assert_eq!(live.native_settings, durable.native_settings);

		let wire = serde_json::to_vec(&live).unwrap();

		assert_eq!(
			serde_json::from_slice::<decodex_protocol::ConversationSummary>(&wire).unwrap(),
			live
		);

		let mut foreign = local;

		foreign.readback.codex_thread_id = Some("other-thread".into());

		assert!(application::conversation_summary_from_row(row.clone(), Some(foreign)).is_err());

		row.native_settings.as_mut().unwrap().settings.model_provider.clear();

		assert!(application::conversation_summary_from_row(row, None).is_err());
	}

	#[test]
	fn conversation_projection_distinguishes_routing_and_establishment_recovery() {
		let routing = application::conversation_summary_from_row(
			pre_session_conversation(OrdinaryTaskPreSessionState::RoutingPending, None),
			None,
		)
		.unwrap();
		let establishment = application::conversation_summary_from_row(
			pre_session_conversation(
				OrdinaryTaskPreSessionState::EstablishmentPending,
				Some("41000000-0000-4000-8000-000000001276"),
			),
			None,
		)
		.unwrap();
		let review = application::conversation_summary_from_row(
			pre_session_conversation(
				OrdinaryTaskPreSessionState::ModelSettingsReviewRequired,
				None,
			),
			None,
		)
		.expect("source review projection");

		assert_eq!(review.state, ConversationState::ModelSettingsReviewRequired);
		assert_eq!(review.recovery_action, Some(ConversationRecoveryAction::ReviewModelSettings));
		assert_eq!(routing.state, ConversationState::RoutingPending);
		assert_eq!(routing.recovery_action, Some(ConversationRecoveryAction::ResumeRouting));
		assert_eq!(establishment.state, ConversationState::EstablishmentPending);
		assert_eq!(
			establishment.recovery_action,
			Some(ConversationRecoveryAction::ResumeEstablishment),
		);
	}

	#[test]
	fn terminal_session_projection_never_reopens_routing_recovery() {
		let row = OrdinaryTaskConversationReadback {
			original_working_directory: "/saved/project".into(),
			native_settings: None,
			conversation_id: ConversationId::new("40000000-0000-4000-8000-000000001276").unwrap(),
			title: "Conversation fixture".to_owned(),
			conversation_revision: 1,
			runtime_session_id: Some(
				decodex_core::RuntimeSessionId::new("42000000-0000-4000-8000-000000001276")
					.unwrap(),
			),
			runtime_session_revision: Some(4),
			runtime_session_state: Some(RuntimeSessionState::Ended),
			codex_thread_id: None,
			has_acknowledged_turn: true,
			active_turn_id: None,
			active_turn_revision: None,
			has_admitted_user_turn: true,
			has_active_provider_attempt: false,
			has_unknown_provider_attempt: false,
			pre_session_state: None,
			routing_decision_id: Some("41000000-0000-4000-8000-000000001276".to_owned()),
			updated_at_micros: 1,
		};
		let projection = application::conversation_summary_from_row(row, None).unwrap();

		assert_eq!(projection.state, ConversationState::ManualRecovery);
		assert_eq!(
			projection.recovery_action,
			Some(ConversationRecoveryAction::StartNewConversation),
		);
	}

	#[test]
	fn optional_quota_absence_is_publicly_distinct_from_unknown_or_zero_usage() {
		let dto = application::quota_dto(AccountQuotaWindowObservation {
			duration_minutes: AccountQuotaWindow::FIVE_HOURS_MINUTES,
			observed_at_unix_micros: Some(1_000_000),
			disposition: AccountQuotaDisposition::NotApplicable,
		})
		.expect("confirmed optional absence has a bounded projection");

		assert_eq!(dto.result, AccountQuotaStateDto::NotApplicable);
		assert_eq!(dto.observed_at_unix_micros, Some(1_000_000));

		let encoded = serde_json::to_string(&dto).expect("quota DTO serializes");

		assert!(!encoded.contains("used_percent"));
		assert!(!encoded.contains("resets_at_unix_micros"));
	}

	#[test]
	fn stale_internal_quota_is_publicly_unknown_without_old_values() {
		let dto = application::quota_dto(AccountQuotaWindowObservation {
			duration_minutes: AccountQuotaWindow::SEVEN_DAYS_MINUTES,
			observed_at_unix_micros: Some(1_000_000),
			disposition: AccountQuotaDisposition::Stale(
				AccountQuotaWindow::new(AccountQuotaWindow::SEVEN_DAYS_MINUTES, 42, 2_000_000)
					.unwrap(),
			),
		})
		.expect("supported stale quota should have a bounded public projection");

		assert_eq!(dto.observed_at_unix_micros, None);
		assert_eq!(dto.result, AccountQuotaStateDto::Unknown);
	}

	#[test]
	fn account_profile_projection_keeps_email_visibility_and_bounded_daily_facts_explicit() {
		let dto = application::account_profile_dto(AccountProfileView {
			snapshot: AccountProfileSnapshot {
				account_id: AccountId::new("40000000-0000-4000-8000-000000000001").unwrap(),
				account_revision: 4,
				provider: ProviderIdentity::new(AccountProvider::Chatgpt, "provider-1").unwrap(),
				observed_at_unix_micros: 1_700_000_000_000_000,
				display_name: Some("Iris".into()),
				username: None,
				lifetime_tokens: Some(12_345),
				peak_daily_tokens: Some(900),
				longest_task_seconds: Some(600),
				current_streak_days: Some(3),
				longest_streak_days: Some(8),
				daily_usage: vec![AccountProfileDailyUsage {
					start_date: "2026-07-28".into(),
					tokens: 900,
				}],
			},
			email: Some("iris@example.test".into()),
			plan_type: Some("pro".into()),
		})
		.expect("validated profile snapshot must map");

		assert!(matches!(
			dto.email,
			AccountProfileEmailDto::Visible(ref email)
				if email.as_str() == "iris@example.test"
		));
		assert_eq!(dto.daily_usage[0].start_date.as_str(), "2026-07-28");
		assert_eq!(dto.daily_usage[0].tokens, 900);
	}

	#[test]
	fn prepared_account_uses_its_immutable_derived_alias_without_a_current_binding() {
		let account = AccountRecord {
			account_id: AccountId::new("40000000-0000-4000-8000-000000000002").unwrap(),
			label: "Val".to_owned(),
			enabled: true,
			revision: 1,
			observed_state: AccountState::Unknown,
			lifecycle_readiness: AccountLifecycleReadiness::OperationUnsettled,
			credential: None,
			unsettled_operation: Some(AccountOperationStatus {
				operation_id: AccountOperationId::new("40000000-0000-4000-8000-000000000003")
					.unwrap(),
				kind: AccountOperationKind::Enroll,
				phase: AccountOperationPhase::Prepared,
				recovery_code: None,
			}),
			usage_observation: None,
			five_hour_quota: AccountQuotaWindowObservation::unknown(
				AccountQuotaWindow::FIVE_HOURS_MINUTES,
			)
			.unwrap(),
			seven_day_quota: AccountQuotaWindowObservation::unknown(
				AccountQuotaWindow::SEVEN_DAYS_MINUTES,
			)
			.unwrap(),
			tombstoned: false,
		};

		assert_eq!(
			application::account_dto(account)
				.expect("prepared account must remain listable")
				.alias
				.as_str(),
			"Val",
		);
	}

	#[test]
	fn unavailable_profile_keeps_current_claims_and_a_typed_error() {
		let result = application::account_profile_unavailable_dto(
			AccountProfileClaimsView {
				email: Some("iris@example.test".into()),
				plan_type: Some("pro".into()),
			},
			AccountProfileRuntimeError::ProviderUnavailable,
		)
		.expect("bounded credential claims must map");

		assert!(matches!(
			result,
			decodex_protocol::AccountProfileResult::Unavailable {
				error: decodex_protocol::AccountProfileErrorDto::ProviderUnavailable,
				email: AccountProfileEmailDto::Visible(ref email),
				plan_type: Some(ref plan_type),
			} if email.as_str() == "iris@example.test" && plan_type.as_str() == "pro"
		));
	}

	#[test]
	fn transient_status_failure_is_not_projected_as_durable_pre_effect_failure() {
		let result = application::operation_query_result(Err(
			ResetCardServiceError::ProductStateUnavailable,
		));

		assert_eq!(
			result,
			ResetCardOperationResult::Unavailable {
				error: ResetCardError::ProductStateUnavailable,
			}
		);
		assert!(!matches!(result, ResetCardOperationResult::FailedBeforeEffect { .. }));
	}

	#[test]
	fn only_persisted_terminal_failure_projects_as_failed_before_effect() {
		assert_eq!(
			application::operation_query_result(Ok(ResetCardOperationStatus::FailedBeforeEffect(
				ResetCardFailureCode::InventoryChanged,
			))),
			ResetCardOperationResult::FailedBeforeEffect {
				error: ResetCardError::InventoryChanged,
			},
		);
	}

	#[test]
	fn account_command_receipt_decoder_rejects_unknown_fields() {
		let encoded = serde_json::to_value(StoredAccountCommandOutcome::Rejected {
			schema: ACCOUNT_COMMAND_RECEIPT_SCHEMA.to_owned(),
			error: decodex_protocol::CommandError::IdempotencyConflict,
		})
		.expect("typed receipt serialization must succeed");
		let mut unknown_envelope = encoded.clone();

		unknown_envelope
			.as_object_mut()
			.expect("the stored receipt is an object")
			.insert("unknown".to_owned(), serde_json::Value::Bool(true));

		let mut unknown_result = encoded;

		unknown_result["data"]
			.as_object_mut()
			.expect("the stored result is an object")
			.insert("unknown".to_owned(), serde_json::Value::Bool(true));

		assert!(application::decode_account_command_receipt(unknown_envelope).is_err());
		assert!(application::decode_account_command_receipt(unknown_result).is_err());
	}

	#[test]
	fn duplicate_provider_is_not_reported_as_credential_store_unavailable() {
		let error = application::account_lifecycle_command_error(
			AccountLifecycleError::CredentialStore(crate::CredentialStoreError::DuplicateProvider),
		);

		assert_eq!(
			error.clone(),
			CommandError::AccountCommandRejected {
				rejection: AccountCommandRejectionDto::ProviderAlreadyEnrolled,
				actual_revision: None,
			}
		);

		let encoded = application::encode_account_command_receipt(&Err(error.clone()))
			.expect("typed duplicate-provider rejection must encode");

		assert_eq!(
			encoded,
			serde_json::json!({
				"outcome": "rejected",
				"data": {
					"schema": "decodex/account-command-result/1",
					"error": {
						"reason": "account_command_rejected",
						"rejection": "provider_already_enrolled",
					},
				},
			}),
		);
		assert_eq!(application::decode_account_command_receipt(encoded), Ok(Err(error)));
	}

	#[test]
	fn provider_identity_conflicts_complete_and_replay_typed_provider_mismatch() {
		let error = CommandError::AccountCommandRejected {
			rejection: AccountCommandRejectionDto::ProviderMismatch,
			actual_revision: None,
		};

		assert_eq!(
			application::lifecycle_rejection(AccountLifecycleRejection::IdentityConflict, 0),
			error,
		);
		assert_eq!(
			application::account_lifecycle_command_error(AccountLifecycleError::ProviderMismatch),
			error,
		);

		let encoded = application::encode_account_command_receipt(&Err(error.clone()))
			.expect("typed provider-mismatch rejection must encode");

		assert_eq!(
			encoded,
			serde_json::json!({
				"outcome": "rejected",
				"data": {
					"schema": "decodex/account-command-result/1",
					"error": {
						"reason": "account_command_rejected",
						"rejection": "provider_mismatch",
					},
				},
			}),
		);
		assert_eq!(application::decode_account_command_receipt(encoded), Ok(Err(error)));
	}

	#[test]
	fn agent_history_keeps_turn_totals_and_last_call_details_from_the_same_receipt() {
		let mut receipt = serde_json::json!({
			"usage": {"input_tokens": 2_200, "output_tokens": 540, "details": {
				"responses": 2,
				"spend": {"usd_micros": 750, "estimated": true, "partial": false, "explanation": ""}
			}},
			"threadReadback": {"tokenUsage": {
				"last": {"totalTokens": 1_200, "inputTokens": 1_000, "cachedInputTokens": 500,
					"outputTokens": 200, "reasoningOutputTokens": 0},
				"total": {"totalTokens": 9_000, "inputTokens": 8_000, "cachedInputTokens": 4_500,
					"outputTokens": 1_000, "reasoningOutputTokens": 230}
			}}
		});
		let usage = super::agent_history_usage(&receipt).unwrap();

		assert_eq!((usage.input_tokens, usage.output_tokens), (2_200, 540));

		let details = usage.details.unwrap();

		assert_eq!((details.last_input, details.cached_input), (Some(1_000), Some(500)));
		assert_eq!((details.last_output, details.reasoning_output), (Some(200), Some(0)));
		assert_eq!(details.responses, Some(2));
		assert_eq!(details.spend.unwrap().usd_micros, 750);

		for field in ["input_tokens", "output_tokens"] {
			let mut oversized = receipt.clone();

			oversized["usage"][field] = serde_json::json!(i64::MAX as u64 + 1);

			assert!(super::agent_history_usage(&oversized).is_none());
		}

		receipt["threadReadback"]["tokenUsage"] = serde_json::Value::Null;

		let usage = super::agent_history_usage(&receipt).unwrap();

		assert_eq!((usage.input_tokens, usage.output_tokens), (2_200, 540));

		let details = usage.details.unwrap();

		assert_eq!(details.cached_input, None);
		assert_eq!(details.responses, Some(2));
	}

	#[tokio::test]
	async fn side_chat_titles_follow_the_same_numbering_in_active_and_archived_views() {
		let directory = tempfile::tempdir().unwrap();
		let root = DecodexRoot::new(directory.path().canonicalize().unwrap()).unwrap();
		let store = ProductStore::Available(SqliteStore::open(&root.paths()).unwrap());
		let decodex_protocol::AgentSnapshotResult::Available(mut full) =
			super::query_agent_snapshot(&store).await
		else {
			panic!("fixture snapshot")
		};

		for (id, source) in [
			("main", None),
			("other", None),
			("temporary", Some("main")),
			("first", Some("main")),
			("named", Some("main")),
			("third", Some("main")),
			("different-source", Some("other")),
		] {
			let mut work = crate::agent::AgentCoordinator::new_conversation_work(id).unwrap();

			work.codex_thread_id = Some(id.into());

			full.work_items.push(super::snapshot_work_item(work, &[]));

			if let Some(source) = source {
				full.side_chat_sources.insert(id.into(), source.into());
			}
		}

		full.conversation_titles.insert("named".into(), "Compare approaches".into());

		let mut without_temporary = full.clone();

		without_temporary.work_items.retain(|work| work.id != "temporary");

		super::add_side_chat_titles(&mut without_temporary, &Default::default());
		super::add_side_chat_titles(
			&mut full,
			&std::collections::BTreeSet::from(["temporary".into()]),
		);

		assert_eq!(full.conversation_titles.get("temporary").unwrap(), "Side chat 4");

		for (id, title) in [
			("first", "Side chat 1"),
			("named", "Compare approaches"),
			("third", "Side chat 3"),
			("different-source", "Side chat 1"),
		] {
			assert_eq!(full.conversation_titles.get(id).unwrap(), title);
			assert_eq!(without_temporary.conversation_titles.get(id).unwrap(), title);
		}

		let mut visibility = crate::agent_visibility::ArchiveVisibility::default();

		visibility.confirm_archived("first");

		let mut archived = full.clone();

		visibility.project_view(&mut archived, true);

		assert!(archived.archived_work_ids.contains("first"));
		assert_eq!(archived.conversation_titles.get("first").unwrap(), "Side chat 1");

		let mut active = full.clone();

		visibility.project_view(&mut active, false);

		assert!(!active.conversation_titles.contains_key("first"));
		assert_eq!(active.conversation_titles.get("third").unwrap(), "Side chat 3");

		visibility.confirm_active("first");
		visibility.project_view(&mut full, false);

		assert_eq!(full.conversation_titles.get("first").unwrap(), "Side chat 1");
	}

	#[tokio::test]
	async fn voice_draft_projection_waits_for_content_and_keeps_the_assistant_identity() {
		let directory = tempfile::tempdir().unwrap();
		let root = DecodexRoot::new(directory.path().canonicalize().unwrap()).unwrap();
		let store = SqliteStore::open(&root.paths()).unwrap();
		let owner = ProductStore::Available(store.clone());

		store
			.create_assistant(
				crate::agent::AgentCoordinator::new_conversation_work("assistant").unwrap(),
			)
			.await
			.unwrap();
		store
			.reserve_agent_voice_draft(
				crate::agent::AgentCoordinator::new_conversation_work("draft").unwrap(),
				None,
				None,
			)
			.await
			.unwrap();

		let decodex_protocol::AgentSnapshotResult::Available(snapshot) =
			super::query_agent_snapshot(&owner).await
		else {
			panic!("draft snapshot")
		};

		assert!(snapshot.is_valid());
		assert_eq!(snapshot.assistant.agent_id.as_deref(), Some("assistant"));
		assert!(!snapshot.agents.iter().any(|agent| agent.id == "draft"));
		assert_eq!(
			snapshot.work_items.iter().map(|work| work.id.as_str()).collect::<Vec<_>>(),
			["assistant"]
		);

		store
			.enqueue_agent_event(EnqueueAgentEvent {
				source_event_id: "first".into(),
				work_item_id: "draft".into(),
				event_kind: "user_message".into(),
				payload: "{\"text\":\"First content\"}".into(),
			})
			.await
			.unwrap();

		let decodex_protocol::AgentSnapshotResult::Available(snapshot) =
			super::query_agent_snapshot(&owner).await
		else {
			panic!("saved snapshot")
		};

		assert!(snapshot.is_valid());
		assert!(snapshot.agents.iter().any(|agent| agent.id == "draft" && !agent.assistant));
		assert!(snapshot.work_items.iter().any(|work| work.id == "draft"));
	}

	#[tokio::test]
	async fn agent_read_projection_uses_store_and_excludes_private_content() {
		let directory = tempfile::tempdir().unwrap();
		let root = DecodexRoot::new(directory.path().canonicalize().unwrap()).unwrap();
		let store = SqliteStore::open(&root.paths()).unwrap();
		let owner = ProductStore::Available(store.clone());
		let decodex_protocol::AgentSnapshotResult::Available(empty) =
			super::query_agent_snapshot(&owner).await
		else {
			panic!("empty store must be available");
		};

		assert!(empty.work_items.is_empty());

		store
			.create_agent_work_item(AgentWorkItem {
				id: "goal".into(),
				parent_goal_id: None,
				kind: AgentWorkKind::Goal,
				title: "Inspect real work".into(),
				instructions: "private instructions marker".into(),
				codex_thread_id: None,
				dispatch_state: AgentDispatchState::Idle,
				active_turn_id: None,
				status: AgentWorkStatus::Open,
				next_check_at_micros: None,
				created_at_micros: 1,
				updated_at_micros: 1,
			})
			.await
			.unwrap();
		store
			.enqueue_agent_event(EnqueueAgentEvent {
				source_event_id: "source:1".into(),
				work_item_id: "goal".into(),
				event_kind: "automation_result".into(),
				payload: "private provider payload marker".into(),
			})
			.await
			.unwrap();

		let decodex_protocol::AgentSnapshotResult::Available(snapshot) =
			super::query_agent_snapshot(&owner).await
		else {
			panic!("real work must be available");
		};

		assert_eq!(snapshot.work_items.len(), 1);
		assert_eq!(snapshot.pending_events.len(), 1);
		assert_eq!(snapshot.pending_events[0].source_event_id, "source:1");
		assert!(snapshot.is_valid());

		let encoded = serde_json::to_string(&snapshot).unwrap();

		assert!(!encoded.contains("private instructions"));
		assert!(!encoded.contains("private provider"));
		assert!(!encoded.contains("payload"));

		store.close();

		assert_eq!(
			super::query_agent_snapshot(&owner).await,
			decodex_protocol::AgentSnapshotResult::Unavailable
		);
	}

	#[tokio::test]
	async fn assignment_previews_roundtrip_without_displacing_work_at_the_snapshot_limit() {
		let directory = tempfile::tempdir().unwrap();
		let root = DecodexRoot::new(directory.path().canonicalize().unwrap()).unwrap();
		let store = SqliteStore::open(&root.paths()).unwrap();

		agent_query_work(&store, "lead").await;

		let mut worker = crate::agent::AgentCoordinator::new_conversation_work("reviewer").unwrap();

		worker.parent_goal_id = Some("lead".into());

		store.create_agent_manager(worker).await.unwrap();
		store.bind_agent_thread("reviewer".into(), "thread".into()).await.unwrap();

		let event = store
			.enqueue_agent_event(decodex_database::EnqueueAgentEvent {
				source_event_id: "instruction".into(),
				work_item_id: "reviewer".into(),
				event_kind: "work_instruction".into(),
				payload: r#"{"source":"agent","threadId":"thread","text":"Check the invoice"}"#
					.into(),
			})
			.await
			.unwrap();

		store.begin_agent_dispatch_with_events("reviewer".into(), vec![event.id]).await.unwrap();
		store.acknowledge_agent_dispatch("reviewer".into(), "turn".into()).await.unwrap();

		let decodex_protocol::AgentSnapshotResult::Available(mut snapshot) =
			super::query_agent_snapshot(&ProductStore::Available(store)).await
		else {
			panic!("snapshot")
		};

		assert_eq!(snapshot.assignment_previews["thread"], "Check the invoice");

		let wire = serde_json::to_vec(&snapshot).unwrap();

		assert_eq!(
			serde_json::from_slice::<decodex_protocol::AgentSnapshotDto>(&wire).unwrap(),
			*snapshot
		);

		let mut base = snapshot.clone();

		base.assignment_previews.clear();

		assert!(
			!serde_json::to_value(&base)
				.unwrap()
				.as_object()
				.unwrap()
				.contains_key("assignment_previews")
		);

		// Fill the remaining budget with valid display labels.
		let mut remaining =
			super::MAX_AGENT_SNAPSHOT_BYTES - serde_json::to_vec(&base).unwrap().len();

		for n in 1..=1_024 {
			if remaining < 20 {
				break;
			}

			let key = format!("{n:04}{}", "a".repeat((remaining - 16).min(1_450)));

			remaining -= key.len() + n.to_string().len() + 4;

			base.agent_slots.insert(key, n);
		}

		snapshot.agent_slots.clone_from(&base.agent_slots);

		assert!(base.is_valid());
		assert!(!snapshot.is_valid());
		assert!(super::valid_agent_snapshot(&mut snapshot));
		assert_eq!(snapshot, base);

		snapshot.work_status.notices.push(WorkNotice {
			kind: WorkNoticeKind::Decision,
			target: "venue".into(),
			sequence: 1,
			question_owner: None,
			input_version: String::new(),
		});
		snapshot.pending_questions.insert(
			"reviewer".into(),
			decodex_protocol::AgentQuestionTargetDto { id: "question".into(), arrived_live: true },
		);

		assert!(!snapshot.is_valid());
		assert!(super::valid_agent_snapshot(&mut snapshot));
		assert_eq!(snapshot, base);
	}

	async fn agent_query_work(store: &SqliteStore, id: &str) {
		store
			.create_agent_work_item(decodex_database::AgentWorkItem {
				id: id.into(),
				parent_goal_id: None,
				kind: decodex_database::AgentWorkKind::Goal,
				title: id.into(),
				instructions: "private instructions".into(),
				codex_thread_id: None,
				dispatch_state: decodex_database::AgentDispatchState::Idle,
				active_turn_id: None,
				status: decodex_database::AgentWorkStatus::Open,
				next_check_at_micros: None,
				created_at_micros: 1,
				updated_at_micros: 1,
			})
			.await
			.unwrap();
	}

	async fn seed_evicted_unconfirmed_inputs(store: &SqliteStore) -> Vec<i64> {
		let mut ids = Vec::new();

		for n in 0..40 {
			let text = if n == 39 { "界".repeat(10_000) } else { format!("Input {n}") };

			ids.push(
				store
					.enqueue_agent_event(decodex_database::EnqueueAgentEvent {
						source_event_id: format!("input-{n}"),
						work_item_id: "chosen".into(),
						event_kind: ["user_message", "async_question_answer", "work_instruction"]
							[n % 3]
							.into(),
						payload: serde_json::json!({"text":text}).to_string(),
					})
					.await
					.unwrap()
					.id,
			);
		}

		store.begin_agent_dispatch_with_events("chosen".into(), vec![ids[0]]).await.unwrap();
		store
			.enqueue_agent_event(decodex_database::EnqueueAgentEvent {
				source_event_id: "peer-input".into(),
				work_item_id: "peer".into(),
				event_kind: "user_message".into(),
				payload: serde_json::json!({"text":"Peer input"}).to_string(),
			})
			.await
			.unwrap();

		for n in 0..50 {
			store
				.enqueue_agent_event(decodex_database::EnqueueAgentEvent {
					source_event_id: format!("output-{n}"),
					work_item_id: "chosen".into(),
					event_kind: "assistant_message".into(),
					payload: serde_json::json!({"item":{"text":"Newer output"}}).to_string(),
				})
				.await
				.unwrap();
		}

		ids
	}

	#[tokio::test]
	async fn unconfirmed_input_pages_survive_history_eviction_restart_and_delivery_changes() {
		let directory = tempfile::tempdir().unwrap();
		let root = DecodexRoot::new(directory.path().canonicalize().unwrap()).unwrap();
		let store = SqliteStore::open(&root.paths()).unwrap();

		agent_query_work(&store, "chosen").await;
		agent_query_work(&store, "peer").await;

		store.bind_agent_thread("chosen".into(), "thread".into()).await.unwrap();

		let ids = seed_evicted_unconfirmed_inputs(&store).await;

		drop(store);

		let reopened = SqliteStore::open(&root.paths()).unwrap();
		let owner = ProductStore::Available(reopened.clone());
		let decodex_protocol::AgentHistoryResult::Available { entries, .. } =
			super::query_agent_history(&owner, "chosen").await
		else {
			panic!("history")
		};

		assert!(entries.iter().all(|entry| entry.kind != "user"));

		let decodex_protocol::AgentInputReceiptsResult::Available {
			entries,
			next_after,
			shortened,
			..
		} = super::query_agent_input_receipts(&owner, "chosen", None).await
		else {
			panic!("pending inputs")
		};

		assert_eq!(entries.iter().map(|entry| entry.id).collect::<Vec<_>>(), ids[..32]);
		assert_eq!(next_after, Some(ids[31]));
		assert!(!shortened);
		assert!(
			entries[0]
				.receipt
				.as_ref()
				.is_some_and(|receipt| receipt.delivered_turn_id.is_none() && !receipt.disposed)
		);

		let second = super::query_agent_input_receipts(&owner, "chosen", next_after).await;

		assert!(serde_json::to_vec(&second).unwrap().len() < 64 * 1_024);

		let decodex_protocol::AgentInputReceiptsResult::Available {
			entries,
			next_after,
			shortened,
			..
		} = second
		else {
			panic!("second page")
		};

		assert_eq!(entries.iter().map(|entry| entry.id).collect::<Vec<_>>(), ids[32..]);
		assert!(next_after.is_none() && shortened);
		assert!(entries.last().unwrap().text.ends_with('界'));

		// A separate client acknowledges/disposes records; a fresh query must remove both.
		let other = reopened.clone();

		other.acknowledge_agent_dispatch("chosen".into(), "accepted-turn".into()).await.unwrap();
		other
			.dispose_agent_event(
				ids[1],
				decodex_database::AgentDisposition::Resolved,
				"Handled".into(),
				None,
			)
			.await
			.unwrap();

		let decodex_protocol::AgentInputReceiptsResult::Available { entries, .. } =
			super::query_agent_input_receipts(&owner, "chosen", None).await
		else {
			panic!("fresh inputs")
		};

		assert!(entries.iter().all(|entry| entry.id != ids[0] && entry.id != ids[1]));
		assert_eq!(entries[0].id, ids[2]);
		assert_eq!(
			super::query_agent_input_receipts(&owner, "chosen", Some(0)).await,
			decodex_protocol::AgentInputReceiptsResult::Unavailable
		);
		assert_eq!(
			super::query_agent_input_receipts(&owner, "missing", None).await,
			decodex_protocol::AgentInputReceiptsResult::Unavailable
		);
	}

	#[tokio::test]
	async fn capacity_retry_history_exposes_only_the_current_cancellable_event() {
		let directory = tempfile::tempdir().unwrap();
		let root = DecodexRoot::new(directory.path().canonicalize().unwrap()).unwrap();
		let store = SqliteStore::open(&root.paths()).unwrap();
		let owner = ProductStore::Available(store.clone());

		agent_query_work(&store, "chosen").await;

		store.bind_agent_thread("chosen".into(), "thread".into()).await.unwrap();
		store.begin_agent_dispatch("chosen".into()).await.unwrap();
		store.acknowledge_agent_dispatch("chosen".into(), "turn".into()).await.unwrap();

		let event=store.complete_agent_turn_with_event("chosen".into(),"turn".into(),decodex_database::EnqueueAgentEvent {
			source_event_id:"capacity".into(),work_item_id:"chosen".into(),event_kind:"agent_turn_completed".into(),
			payload:serde_json::json!({"terminal":{"turn":{"status":"failed","error":{"message":"Selected model is at capacity.","codexErrorInfo":"serverOverloaded"}}},"threadReadback":{"capacityRetryEligible":true}}).to_string()
		}).await.unwrap();
		let decodex_protocol::AgentHistoryResult::Available { entries, .. } =
			super::query_agent_history(&owner, "chosen").await
		else {
			panic!("history");
		};

		assert_eq!(entries[0].kind, "capacity_retry_pending");
		assert_eq!(entries[0].id, event.id);
		assert_eq!(entries[0].text, "Model busy. Retry 1/3 scheduled automatically.");
		assert!(!entries[0].text.contains("Execution failed"));

		let (kind, text) = super::completed_agent_history(
			&serde_json::json!({"terminal":{"turn":{"status":"failed","error":{"message":"Selected model is at capacity."}}},"capacityRetry":{"attempt":1}}),
			&mut false,
			None,
			event.id,
			&mut Vec::new(),
		);

		assert_eq!(kind, "execution_notice");
		assert_eq!(text, "Model was busy. Automatic retry requested.");

		store.cancel_agent_capacity_retry("chosen".into(), event.id).await.unwrap();

		let decodex_protocol::AgentHistoryResult::Available { entries, .. } =
			super::query_agent_history(&owner, "chosen").await
		else {
			panic!("history");
		};

		assert!(entries.iter().all(|entry| entry.kind != "capacity_retry_pending"));
		assert!(entries[0].text.contains("cancelled"));
	}

	#[tokio::test]
	async fn history_projects_live_question_provenance_and_other_client_resolution() {
		let directory = tempfile::tempdir().unwrap();
		let root = DecodexRoot::new(directory.path().canonicalize().unwrap()).unwrap();
		let store = SqliteStore::open(&root.paths()).unwrap();

		agent_query_work(&store, "chosen").await;

		store.bind_agent_thread("chosen".into(), "thread".into()).await.unwrap();

		let record = |id: &str| {
			vec![(
				id.to_owned(),
				serde_json::json!({"id":id,"title":"Question","options":[]}).to_string(),
			)]
		};

		store
			.record_agent_async_questions(
				"thread".into(),
				"turn".into(),
				"old".into(),
				record("old"),
			)
			.await
			.unwrap();
		store
			.record_live_agent_async_questions(
				"thread".into(),
				"turn".into(),
				"live".into(),
				record("live"),
			)
			.await
			.unwrap();

		let owner = ProductStore::Available(store.clone());
		let decodex_protocol::AgentHistoryResult::Available { questions, .. } =
			super::query_agent_history(&owner, "chosen").await
		else {
			panic!("history")
		};

		assert_eq!(questions.len(), 2);
		assert!(!questions[0].arrived_live);
		assert!(questions[1].arrived_live);

		let other = SqliteStore::open(&root.paths()).unwrap();

		other.resolve_agent_async_questions("thread".into(), vec!["live".into()]).await.unwrap();

		let decodex_protocol::AgentHistoryResult::Available { questions, .. } =
			super::query_agent_history(&owner, "chosen").await
		else {
			panic!("history")
		};

		assert_eq!(questions.len(), 1);
		assert_eq!(questions[0].id, "old");
		assert!(!questions[0].arrived_live);
	}

	#[tokio::test]
	async fn agent_history_retains_context_without_restoring_invalid_turn_counters() {
		let directory = tempfile::tempdir().unwrap();
		let root = DecodexRoot::new(directory.path().canonicalize().unwrap()).unwrap();
		let store = SqliteStore::open(&root.paths()).unwrap();

		agent_query_work(&store, "chosen").await;

		store.bind_agent_thread("chosen".into(), "thread".into()).await.unwrap();

		for (source, thread, kind) in
			[("usage", "thread", "token_usage"), ("other-thread", "unrelated", "token_usage")]
		{
			let tokens = if thread == "thread" { 1_200 } else { 9_999 };
			let counts =
				serde_json::json!({"totalTokens":tokens,"inputTokens":1_000,"outputTokens":200});

			store.record_agent_observation(decodex_database::EnqueueAgentEvent {
				source_event_id: source.into(), work_item_id: "chosen".into(), event_kind: kind.into(),
				payload: serde_json::json!({"threadId":thread,"turnId":"model-turn","tokenUsage":{"total":counts,"last":counts,"modelContextWindow":128_000}}).to_string(),
			}).await.unwrap();
		}

		store.validate_agent_usage_resume("thread".into(), None).await.unwrap();

		drop(store);

		let store = SqliteStore::open(&root.paths()).unwrap();
		let owner = ProductStore::Available(store.clone());
		let decodex_protocol::AgentHistoryResult::Available { usage: Some(usage), .. } =
			super::query_agent_history(&owner, "chosen").await
		else {
			panic!("retained context")
		};

		assert_eq!(usage.context_tokens, 1_200);
		assert_eq!(usage.context_window, Some(128_000));
		assert!(store.read_agent_usage("chosen".into()).await.unwrap().is_none());
		assert!(
			store
				.read_agent_turn_usage("thread".into(), "model-turn".into())
				.await
				.unwrap()
				.is_none()
		);
		assert!(store.list_pending_agent_events(10).await.unwrap().is_empty());

		store
			.record_agent_observation(decodex_database::EnqueueAgentEvent {
				source_event_id: "compaction".into(),
				work_item_id: "chosen".into(),
				event_kind: "context_compacted".into(),
				payload: serde_json::json!({"threadId":"thread","turnId":"later-turn"}).to_string(),
			})
			.await
			.unwrap();

		assert!(super::query_agent_usage(&store, "chosen").await.is_none());

		agent_query_work(&store, "empty").await;

		assert!(super::query_agent_usage(&store, "empty").await.is_none());
	}

	#[tokio::test]
	async fn agent_history_deduplicates_async_questions_against_terminal_readback() {
		let directory = tempfile::tempdir().unwrap();
		let root = DecodexRoot::new(directory.path().canonicalize().unwrap()).unwrap();
		let store = SqliteStore::open(&root.paths()).unwrap();
		let owner = ProductStore::Available(store.clone());

		agent_query_work(&store, "chosen").await;

		store.bind_agent_thread("chosen".into(), "thread".into()).await.unwrap();
		store.begin_agent_dispatch("chosen".into()).await.unwrap();
		store.acknowledge_agent_dispatch("chosen".into(), "turn".into()).await.unwrap();

		let question = serde_json::json!({"id":"question","type":"agentMessage","delivery":"async","text":"Which format?\n- PDF\n- Markdown"});

		store
			.record_agent_observation(decodex_database::EnqueueAgentEvent {
				source_event_id: "question".into(),
				work_item_id: "chosen".into(),
				event_kind: "assistant_message".into(),
				payload: serde_json::json!({"threadId":"thread","turnId":"turn","item":question})
					.to_string(),
			})
			.await
			.unwrap();

		let counts = serde_json::json!({"totalTokens":1_200,"inputTokens":1_000,"cachedInputTokens":500,"outputTokens":200,"reasoningOutputTokens":100});
		let usage = serde_json::json!({"total":counts,"last":counts,"modelContextWindow":128_000});

		store
			.record_agent_observation(decodex_database::EnqueueAgentEvent {
				source_event_id: "usage".into(),
				work_item_id: "chosen".into(),
				event_kind: "token_usage".into(),
				payload:
					serde_json::json!({"threadId":"thread","turnId":"turn","tokenUsage":usage})
						.to_string(),
			})
			.await
			.unwrap();

		let decodex_protocol::AgentHistoryResult::Available { entries, .. } =
			super::query_agent_history(&owner, "chosen").await
		else {
			panic!("history");
		};

		assert!(entries.iter().any(|entry| entry.text.contains("Which format?")));

		store.complete_agent_turn_with_event("chosen".into(), "turn".into(), decodex_database::EnqueueAgentEvent {
			source_event_id:"completed".into(),work_item_id:"chosen".into(),event_kind:"agent_turn_completed".into(),
			payload:serde_json::json!({"threadReadback":{"turnId":"turn","assistantMessages":[question],"tokenUsage":usage}}).to_string()
		}).await.unwrap();

		let decodex_protocol::AgentHistoryResult::Available { entries, .. } =
			super::query_agent_history(&owner, "chosen").await
		else {
			panic!("history");
		};

		assert_eq!(entries.iter().filter(|entry| entry.text.contains("Which format?")).count(), 1);
		assert_eq!(
			entries.iter().filter(|entry| entry.text.contains("Thread total tokens: 1200")).count(),
			0
		);
		assert!(entries.iter().all(|entry| !entry.text.contains("Provider observation recorded")));
		assert!(entries.iter().all(|entry| entry.usage.is_none()));
	}

	#[tokio::test]
	async fn saved_misalignment_history_omits_continuation_without_live_native_evidence() {
		let directory = tempfile::tempdir().unwrap();

		fs::set_permissions(
			directory.path(),
			<std::fs::Permissions as std::os::unix::fs::PermissionsExt>::from_mode(0o700),
		)
		.unwrap();

		let root = DecodexRoot::new(directory.path().canonicalize().unwrap()).unwrap();
		let store = SqliteStore::open(&root.paths()).unwrap();

		agent_query_work(&store, "chosen").await;

		store.bind_agent_thread("chosen".into(), "thread".into()).await.unwrap();
		store.begin_agent_dispatch("chosen".into()).await.unwrap();
		store.acknowledge_agent_dispatch("chosen".into(), "turn".into()).await.unwrap();

		let details = serde_json::json!({"detailedExplanation":"Review scope","steer":{"message":"Continue within scope"}}).to_string();

		store
			.record_agent_misalignment("thread".into(), "turn".into(), Some(details))
			.await
			.unwrap();

		let decodex_protocol::AgentHistoryResult::Available { misalignment: Some(review), .. } =
			super::query_agent_history(&ProductStore::Available(store), "chosen").await
		else {
			panic!("precaution must remain visible");
		};

		assert_eq!(review.explanation.as_deref(), Some("Review scope"));
		assert!(review.continuation.is_none());
	}

	#[tokio::test]
	async fn strict_review_history_survives_restart_without_claiming_a_review_result() {
		let directory = tempfile::tempdir().unwrap();
		let root = DecodexRoot::new(directory.path().canonicalize().unwrap()).unwrap();
		let store = SqliteStore::open(&root.paths()).unwrap();

		agent_query_work(&store, "chosen").await;

		store.bind_agent_thread("chosen".into(), "thread".into()).await.unwrap();
		store.begin_agent_dispatch("chosen".into()).await.unwrap();
		store.acknowledge_agent_dispatch("chosen".into(), "turn".into()).await.unwrap();
		store.record_agent_strict_review("thread".into(), "turn".into(), 10, None).await.unwrap();
		store.mark_agent_dispatch_unknown("chosen".into()).await.unwrap();
		store.record_agent_strict_review("thread".into(), "turn".into(), 20, None).await.unwrap();

		drop(store);

		let store = SqliteStore::open(&root.paths()).unwrap();
		let decodex_protocol::AgentHistoryResult::Available { entries, .. } =
			super::query_agent_history(&ProductStore::Available(store.clone()), "chosen").await
		else {
			panic!("history")
		};

		assert_eq!(entries.len(), 1);
		assert_eq!(entries[0].kind, "execution_notice");
		assert!(entries[0].text.starts_with("Codex requested additional safety checks"));
		assert!(!entries[0].text.contains("Disposition:"));
		assert!(!entries[0].text.contains("approved"));
		assert!(store.list_agent_wake_events("chosen".into(), 32).await.unwrap().is_empty());
	}

	#[tokio::test]
	async fn agent_activity_history_projects_receipts_without_disposition_prose() {
		let directory = tempfile::tempdir().unwrap();
		let root = DecodexRoot::new(directory.path().canonicalize().unwrap()).unwrap();
		let store = SqliteStore::open(&root.paths()).unwrap();

		agent_query_work(&store, "chosen").await;

		store.bind_agent_thread("chosen".into(), "thread".into()).await.unwrap();
		store.begin_agent_dispatch("chosen".into()).await.unwrap();
		store.acknowledge_agent_dispatch("chosen".into(), "turn".into()).await.unwrap();

		let activity = decodex_protocol::AgentActivityDto {
			action: None,
			retained_output_lines: None,
			turn_id: "turn".into(),
			item_id: "item".into(),
			kind: "contextCompaction".into(),
			status: "completed".into(),
			label: "Compacting context".into(),
			detail: String::new(),
			plugin_id: None,
			mcp_progress: None,
			read_only_hint: None,
			native_timestamp_ms: None,
			duration_ms: None,
		};

		store
			.record_agent_activity(
				"thread".into(),
				"turn".into(),
				"item".into(),
				true,
				serde_json::to_string(&activity).unwrap(),
			)
			.await
			.unwrap();

		let decodex_protocol::AgentHistoryResult::Available { entries, .. } =
			super::query_agent_history(&ProductStore::Available(store), "chosen").await
		else {
			panic!("history");
		};

		assert_eq!(entries.len(), 1);
		assert_eq!(entries[0].activity.as_ref(), Some(&activity));
		assert!(entries[0].text.is_empty());
	}

	#[tokio::test]
	async fn agent_history_query_selects_latest_work_and_bounds_utf8_content() {
		let directory = tempfile::tempdir().unwrap();
		let root = DecodexRoot::new(directory.path().canonicalize().unwrap()).unwrap();
		let store = SqliteStore::open(&root.paths()).unwrap();
		let owner = ProductStore::Available(store.clone());

		agent_query_work(&store, "chosen").await;
		agent_query_work(&store, "other").await;

		assert_eq!(
			super::query_agent_history(&owner, "missing").await,
			decodex_protocol::AgentHistoryResult::Unavailable
		);

		for index in 0..35 {
			store
				.enqueue_agent_event(decodex_database::EnqueueAgentEvent {
					source_event_id: format!("chosen-{index}"),
					work_item_id: "chosen".into(),
					event_kind: "user_message".into(),
					payload: serde_json::json!({"text":format!("message-{index}")}).to_string(),
				})
				.await
				.unwrap();
		}

		store
			.enqueue_agent_event(decodex_database::EnqueueAgentEvent {
				source_event_id: "other-1".into(),
				work_item_id: "other".into(),
				event_kind: "user_message".into(),
				payload: serde_json::json!({"text":"other work private marker"}).to_string(),
			})
			.await
			.unwrap();

		let decodex_protocol::AgentHistoryResult::Available { entries, has_more, .. } =
			super::query_agent_history(&owner, "chosen").await
		else {
			panic!("selected history");
		};

		assert!(has_more);
		assert_eq!(entries.len(), 32);
		assert_eq!(entries.first().unwrap().text, "message-3");
		assert_eq!(entries.last().unwrap().text, "message-34");
		assert!(entries.windows(2).all(|pair| pair[0].id < pair[1].id));

		let before = entries.first().unwrap().id;
		let decodex_protocol::AgentHistoryResult::Available {
			entries: older,
			next_before,
			live,
			..
		} = super::query_agent_history_page(&owner, "chosen", Some(before), None).await
		else {
			panic!("older page");
		};

		assert_eq!(
			older.iter().map(|entry| entry.text.as_str()).collect::<Vec<_>>(),
			vec!["message-0", "message-1", "message-2"]
		);
		assert!(older.iter().all(|entry| entry.id < before));
		assert!(next_before.is_none());
		assert!(live.is_empty());

		for index in 0..9 {
			store
				.enqueue_agent_event(decodex_database::EnqueueAgentEvent {
					source_event_id: format!("large-{index}"),
					work_item_id: "chosen".into(),
					event_kind: "user_message".into(),
					payload: serde_json::json!({"text":"界".repeat(4_000)}).to_string(),
				})
				.await
				.unwrap();
		}

		let decodex_protocol::AgentHistoryResult::Available { entries, has_more, .. } =
			super::query_agent_history(&owner, "chosen").await
		else {
			panic!("bounded history");
		};

		assert!(has_more);
		assert!(entries.iter().all(|entry| entry.text.len() <= 65_536));
		assert!(entries.iter().map(|entry| entry.text.len()).sum::<usize>() <= 65_536);
		assert!(entries.last().unwrap().text.starts_with('界'));
	}

	#[tokio::test]
	async fn agent_history_reads_structured_assistant_results() {
		let directory = tempfile::tempdir().unwrap();
		let root = DecodexRoot::new(directory.path().canonicalize().unwrap()).unwrap();
		let store = SqliteStore::open(&root.paths()).unwrap();
		let owner = ProductStore::Available(store.clone());

		agent_query_work(&store, "chosen").await;

		// Show the Assistant's reply once, without a second row for the evidence.
		store.enqueue_agent_event(decodex_database::EnqueueAgentEvent {
			source_event_id: "external-evidence".into(),
			work_item_id: "chosen".into(),
			event_kind: "grok_result".into(),
			payload: serde_json::json!({"result":{"posts":["https://x.com/smithsonian/status/1989000913701274058"]}}).to_string(),
		}).await.unwrap();

		for (index, messages, truncated) in [
			(0, serde_json::json!([{ "text": "Saved result" }]), false),
			(1, serde_json::json!([{ "text": "界🙂\"\\\n".repeat(4_000) }]), true),
		] {
			store.enqueue_agent_event(decodex_database::EnqueueAgentEvent {
				source_event_id: format!("assistant-{index}"), work_item_id: "chosen".into(),
				event_kind: "agent_turn_completed".into(),
				payload: serde_json::json!({"threadReadback": {"assistantMessages":messages,"truncated":truncated}}).to_string(),
			}).await.unwrap();
		}

		let decodex_protocol::AgentHistoryResult::Available { entries, has_more, .. } =
			super::query_agent_history(&owner, "chosen").await
		else {
			panic!("history available");
		};

		assert!(has_more);
		assert_eq!(entries.len(), 2);
		assert_eq!(entries[0].text, "Saved result");
		assert!(
			entries[1].text.starts_with("[Assistant output truncated in saved history.]\n\n界🙂")
		);
		assert!(entries[1].text.len() <= 65_536);
	}

	#[tokio::test]
	async fn agent_history_explains_provider_failure_without_submitting_continuation() {
		let directory = tempfile::tempdir().unwrap();
		let root = DecodexRoot::new(directory.path().canonicalize().unwrap()).unwrap();
		let store = SqliteStore::open(&root.paths()).unwrap();

		agent_query_work(&store, "chosen").await;

		store.enqueue_agent_event(decodex_database::EnqueueAgentEvent {
			source_event_id:"failure".into(),work_item_id:"chosen".into(),event_kind:"agent_turn_completed".into(),
			payload:serde_json::json!({"terminal":{"turn":{"status":"failed","error":{"message":"Provider stopped the turn.","misalignment":{"detailedExplanation":"Please clarify the intended scope.","steer":{"message":"unconfirmed continuation"}}}}}}).to_string(),
		}).await.unwrap();

		let decodex_protocol::AgentHistoryResult::Available { entries, .. } =
			super::query_agent_history(&ProductStore::Available(store.clone()), "chosen").await
		else {
			panic!("history");
		};

		assert!(entries[0].text.contains("Provider stopped the turn."));
		assert!(entries[0].text.contains("Please clarify the intended scope."));
		assert!(!entries[0].text.contains("unconfirmed continuation"));
		assert!(store.list_agent_wake_events("chosen".into(), 10).await.unwrap().is_empty());
	}

	#[tokio::test]
	async fn installation_suggestion_projection_preserves_target_but_not_private_metadata() {
		let directory = tempfile::tempdir().unwrap();
		let root = DecodexRoot::new(directory.path().canonicalize().unwrap()).unwrap();
		let store = SqliteStore::open(&root.paths()).unwrap();
		let owner = ProductStore::Available(store.clone());

		agent_query_work(&store, "worker").await;

		store.bind_agent_thread("worker".into(), "thread".into()).await.unwrap();

		let meta = serde_json::json!({"codex_approval_kind":"tool_suggestion","tool_type":"plugin","suggest_type":"install","tool_id":"sample@market","tool_name":"Sample","suggestion_id":"suggestion-1","remote_plugin_id":"plugins~sample","app_connector_ids":["connector-1"],"install_url":"https://chatgpt.com/apps/sample","private_token":"PRIVATE_TOKEN"});
		let event = store.enqueue_agent_event(decodex_database::EnqueueAgentEvent {
			source_event_id: "install-suggestion".into(), work_item_id: "worker".into(),
			event_kind: "server_request_pending".into(),
			payload: serde_json::json!({"method":"mcpServer/elicitation/request","id":"private-rpc-id","params":{"threadId":"thread","serverName":"codex_apps","mode":"form","message":"Install Sample","requestedSchema":{"type":"object","properties":{}},"_meta":meta}}).to_string(),
		}).await.unwrap();
		let decodex_protocol::AgentRequestResult::Available { request_json, .. } =
			super::query_agent_request(&owner, event.id).await
		else {
			panic!("pending suggestion");
		};
		let value: serde_json::Value = serde_json::from_str(request_json.as_str()).unwrap();
		let suggestion =
			decodex_protocol::McpInstallSuggestion::from_request(&value).unwrap().unwrap();

		assert_eq!(suggestion.tool_id, "sample@market");
		assert_eq!(value["_meta"]["suggestion_id"], "suggestion-1");
		assert_eq!(value["_meta"]["remote_plugin_id"], "plugins~sample");
		assert_eq!(suggestion.install_url(), Some("https://chatgpt.com/apps/sample"));
		assert!(!request_json.as_str().contains("PRIVATE_TOKEN"));
		assert!(!request_json.as_str().contains("private-rpc-id"));

		store.acknowledge_agent_request_event(event.id).await.unwrap();

		assert_eq!(
			super::query_agent_request(&owner, event.id).await,
			decodex_protocol::AgentRequestResult::Unavailable
		);
	}

	#[tokio::test]
	async fn standalone_mcp_elicitation_projects_only_owned_request_fields() {
		let directory = tempfile::tempdir().unwrap();
		let root = DecodexRoot::new(directory.path().canonicalize().unwrap()).unwrap();
		let store = SqliteStore::open(&root.paths()).unwrap();
		let owner = ProductStore::Available(store.clone());

		agent_query_work(&store, "worker").await;

		store.bind_agent_thread("worker".into(), "thread".into()).await.unwrap();

		for (index, thread, turn, available) in [
			(0, "thread", serde_json::Value::Null, true),
			(1, "other", serde_json::Value::Null, false),
			(2, "thread", serde_json::json!("stale"), false),
			(3, "thread", serde_json::Value::Null, true),
			(4, "thread", serde_json::Value::Null, true),
			(5, "thread", serde_json::Value::Null, true),
			(6, "thread", serde_json::Value::Null, true),
			(7, "thread", serde_json::Value::Null, true),
			(8, "thread", serde_json::Value::Null, true),
			(9, "thread", serde_json::Value::Null, true),
			(10, "thread", serde_json::Value::Null, true),
			(11, "thread", serde_json::Value::Null, true),
		] {
			let server = if index >= 5 { "codex_settings" } else { "calendar" };
			let mode = if (3..=4).contains(&index) { "openaiForm" } else { "form" };
			let message = if index == 5 || index >= 7 {
				"Update my settings?\n\nReasoning effort changes to high."
			} else {
				"Fixture prompt"
			};
			let mut schema = match index {
				3 => serde_json::json!(true),
				4 => serde_json::Value::Null,
				5 | 6 | 8..=11 =>
					serde_json::json!({"type":"object","properties":{"scope":{"type":"string","oneOf":[{"const":"no","title":"Keep current settings"},{"const":"now","title":"Apply for this session"},{"const":"save","title":"Apply and save as defaults"}]}},"required":["scope"]}),
				_ =>
					serde_json::json!({"type":"object","properties":{"date":{"type":"string","format":"date"}}}),
			};

			if matches!(index, 8 | 9 | 11) {
				schema["properties"]["reasoning_effort"] = serde_json::json!({
					"type":"string","title":"Reasoning effort","enum":["low","medium","high"],"default":"high"
				});

				if index != 11 {
					schema["required"].as_array_mut().unwrap().push("reasoning_effort".into());
				}
			}
			if matches!(index, 8 | 10) {
				schema["properties"]["max_concurrent_subagents"] = serde_json::json!({
					"type":"integer","title":"Maximum concurrent subagents","minimum":1,"default":4
				});

				schema["required"].as_array_mut().unwrap().push("max_concurrent_subagents".into());
			}

			let payload = serde_json::json!({"method":"mcpServer/elicitation/request","params":{"threadId":thread,"turnId":turn,"serverName":server,"mode":mode,"message":message,"requestedSchema":schema,"challenge":"PRIVATE_CHALLENGE","_meta":{"tool_name":"calendar.create","connector_id":"calendar","link_id":"work-link","link_is_implicit":false,"private_token":"PRIVATE_TOKEN"}}});
			let event = store
				.enqueue_agent_event(decodex_database::EnqueueAgentEvent {
					source_event_id: format!("elicitation-{index}"),
					work_item_id: "worker".into(),
					event_kind: "server_request_pending".into(),
					payload: payload.to_string(),
				})
				.await
				.unwrap();
			let result = super::query_agent_request(&owner, event.id).await;

			assert_eq!(
				matches!(result, decodex_protocol::AgentRequestResult::Available { .. }),
				available
			);

			if let decodex_protocol::AgentRequestResult::Available { request_json, .. } = result {
				let value: serde_json::Value = serde_json::from_str(request_json.as_str()).unwrap();

				if matches!(index, 5 | 8..=10) {
					schema["properties"]["scope"]["oneOf"].as_array_mut().unwrap().pop();
				}

				assert_eq!(value["mode"], mode);

				if matches!(index, 7 | 11) {
					assert!(value.get("requestedSchema").is_none());
				} else {
					assert_eq!(value["requestedSchema"], schema);
				}

				assert_eq!(value["_meta"]["tool_name"], "calendar.create");
				assert_eq!(value["_meta"]["connector_id"], "calendar");
				assert_eq!(value["_meta"]["link_id"], "work-link");
				assert_eq!(value["_meta"]["link_is_implicit"], false);
				assert!(!request_json.as_str().contains("PRIVATE_"));
			}
		}
	}

	#[tokio::test]
	async fn live_background_approval_is_visible_after_its_origin_turn_ends() {
		let directory = tempfile::tempdir().unwrap();
		let root = DecodexRoot::new(directory.path().canonicalize().unwrap()).unwrap();
		let store = SqliteStore::open(&root.paths()).unwrap();

		agent_query_work(&store, "worker").await;

		store.bind_agent_thread("worker".into(), "thread".into()).await.unwrap();
		store.begin_agent_dispatch("worker".into()).await.unwrap();
		store.acknowledge_agent_dispatch("worker".into(), "new-turn".into()).await.unwrap();

		let owner = ProductStore::Available(store.clone());

		for (index, thread) in ["thread", "foreign"].into_iter().enumerate() {
			let event = store.enqueue_agent_event(decodex_database::EnqueueAgentEvent {
				source_event_id:format!("background-approval-{index}"),work_item_id:"worker".into(),event_kind:"permission_pending".into(),
				payload:serde_json::json!({"id":index,"method":"item/commandExecution/requestApproval","params":{"threadId":thread,"turnId":"old-turn","command":"curl https://example.test","cwd":"/original","environmentId":"original-executor","networkApprovalContext":{"host":"example.test","protocol":"https"},"availableDecisions":["accept","decline"]}}).to_string(),
			}).await.unwrap();

			assert_eq!(
				super::query_agent_request_scoped(&owner, event.id, false).await,
				decodex_protocol::AgentRequestResult::Unavailable
			);

			let live = super::query_agent_request_scoped(&owner, event.id, true).await;

			if index == 1 {
				assert_eq!(live, decodex_protocol::AgentRequestResult::Unavailable);

				continue;
			}

			let decodex_protocol::AgentRequestResult::Available { request_json, .. } = live else {
				panic!("still-live background approval")
			};
			let fields: serde_json::Value = serde_json::from_str(request_json.as_str()).unwrap();

			assert_eq!(fields["cwd"], "/original");
			assert_eq!(fields["environmentId"], "original-executor");
			assert_eq!(fields["networkApprovalContext"]["host"], "example.test");

			store.acknowledge_agent_request_event(event.id).await.unwrap();

			assert_eq!(
				super::query_agent_request_scoped(&owner, event.id, true).await,
				decodex_protocol::AgentRequestResult::Unavailable
			);
		}
	}

	#[tokio::test]
	async fn complete_file_approval_pages_bind_the_enriched_diff() {
		let request = decodex_protocol::AgentRequestResult::Available {
			event_id: 77,
			work_id: "work".into(),
			method: "item/fileChange/requestApproval".into(),
			request_json: decodex_protocol::AgentRequestText::new(
				"{\"reason\":\"Review changes\"}",
			)
			.unwrap(),
		};
		let diff = format!("Path: /tmp/patch\n{} REQUIRED DIFF SUFFIX", "+界\n".repeat(20_000));
		let enriched = super::attach_file_approval_detail(
			request.clone(),
			AgentActivityDetailResult::Available {
				text: diff.clone(),
				truncated: false,
				offset: 0,
				next: None,
			},
		);
		let mut page = super::page_agent_request(enriched.clone(), None, 0);
		let mut complete = String::new();

		loop {
			let decodex_protocol::AgentRequestResult::Page { text, digest, next_offset, .. } = page
			else {
				panic!("file detail page")
			};

			complete.push_str(text.as_str());

			let Some(offset) = next_offset else { break };

			assert_eq!(
				super::page_agent_request(request.clone(), Some(&digest), offset),
				decodex_protocol::AgentRequestResult::Unavailable
			);

			page = super::page_agent_request(enriched.clone(), Some(&digest), offset);
		}

		let fields: serde_json::Value = serde_json::from_str(&complete).unwrap();

		assert_eq!(fields["changeDetails"], diff);
		assert_eq!(fields["changeDetailsTruncated"], false);

		let changed = super::attach_file_approval_detail(
			request,
			AgentActivityDetailResult::Available {
				text: format!("{diff} CHANGED"),
				truncated: false,
				offset: 0,
				next: None,
			},
		);
		let decodex_protocol::AgentRequestResult::Page {
			digest, next_offset: Some(offset), ..
		} = super::page_agent_request(enriched, None, 0)
		else {
			panic!("first page")
		};

		assert_eq!(
			super::page_agent_request(changed, Some(&digest), offset),
			decodex_protocol::AgentRequestResult::Unavailable
		);
	}

	#[tokio::test]
	async fn saved_child_file_approval_projects_exact_diff_without_parent_active_turn() {
		let directory = tempfile::tempdir().unwrap();
		let root = DecodexRoot::new(directory.path().canonicalize().unwrap()).unwrap();
		let store = SqliteStore::open(&root.paths()).unwrap();

		agent_query_work(&store, "parent").await;

		store.bind_agent_thread("parent".into(), "parent-thread".into()).await.unwrap();

		let diff = format!("+{} FINAL DIFF", "界".repeat(30_000));
		let payload = serde_json::json!({"id":7,"method":"item/fileChange/requestApproval","ownerThreadId":"parent-thread",
			"params":{"threadId":"child-thread","turnId":"child-turn","itemId":"patch"},
			"fileChange":{"id":"patch","type":"fileChange","changes":[{"path":"/tmp/file","kind":{"type":"add"},"diff":diff}]}});

		for (index, owner_thread) in ["parent-thread", "wrong-parent"].into_iter().enumerate() {
			let mut payload = payload.clone();

			payload["ownerThreadId"] = serde_json::json!(owner_thread);

			let event = store
				.enqueue_agent_event(decodex_database::EnqueueAgentEvent {
					source_event_id: format!("child-file-{index}"),
					work_item_id: "parent".into(),
					event_kind: "permission_pending".into(),
					payload: payload.to_string(),
				})
				.await
				.unwrap();
			let owner = ProductStore::Available(SqliteStore::open(&root.paths()).unwrap());
			let projected = super::query_agent_request_scoped(&owner, event.id, true).await;

			if index == 1 {
				assert_eq!(projected, decodex_protocol::AgentRequestResult::Unavailable);

				continue;
			}

			let decodex_protocol::AgentRequestResult::Available { work_id, request_json, .. } =
				projected
			else {
				panic!("saved child detail")
			};

			assert_eq!(work_id, "parent");

			let fields: serde_json::Value = serde_json::from_str(request_json.as_str()).unwrap();

			assert!(fields["changeDetails"].as_str().unwrap().ends_with(&diff));
			assert_eq!(fields["changeDetailsTruncated"], false);

			store.acknowledge_agent_request_event(event.id).await.unwrap();

			assert_eq!(
				super::query_agent_request_scoped(&owner, event.id, true).await,
				decodex_protocol::AgentRequestResult::Unavailable
			);
		}
	}

	#[tokio::test]
	async fn request_scope_keeps_live_background_and_owned_child_approvals() {
		let directory = tempfile::tempdir().unwrap();
		let root = DecodexRoot::new(directory.path().canonicalize().unwrap()).unwrap();
		let store = SqliteStore::open(&root.paths()).unwrap();

		agent_query_work(&store, "worker").await;

		let mut work = store.get_agent_work_item("worker".into()).await.unwrap();

		work.codex_thread_id = Some("parent".into());

		let mut payload = serde_json::json!({"method":"item/commandExecution/requestApproval","ownerThreadId":"parent","params":{"threadId":"parent","turnId":"old-turn"}});

		assert!(!super::request_belongs_to_work(&payload, &work, false));
		assert!(super::request_belongs_to_work(&payload, &work, true));

		payload["params"]["threadId"] = serde_json::json!("child");

		assert!(super::request_belongs_to_work(&payload, &work, true));

		payload["ownerThreadId"] = serde_json::json!("foreign");

		assert!(!super::request_belongs_to_work(&payload, &work, true));
	}

	#[tokio::test]
	async fn saved_file_approval_pages_keep_complete_diff_and_reject_changed_evidence() {
		let directory = tempfile::tempdir().unwrap();
		let root = DecodexRoot::new(directory.path().canonicalize().unwrap()).unwrap();
		let store = SqliteStore::open(&root.paths()).unwrap();

		agent_query_work(&store, "worker").await;

		store.bind_agent_thread("worker".into(), "thread".into()).await.unwrap();
		store.begin_agent_dispatch("worker".into()).await.unwrap();
		store.acknowledge_agent_dispatch("worker".into(), "turn".into()).await.unwrap();

		let diff = format!("+{} REQUIRED FILE SUFFIX", "界".repeat(30_000));
		let file = serde_json::json!({"id":"patch","type":"fileChange","changes":[{"path":"/tmp/fixture","kind":{"type":"add"},"diff":diff}]});
		let event=store.enqueue_agent_event(decodex_database::EnqueueAgentEvent{source_event_id:"file".into(),work_item_id:"worker".into(),event_kind:"permission_pending".into(),payload:serde_json::json!({"id":7,"method":"item/fileChange/requestApproval","params":{"threadId":"thread","turnId":"turn","itemId":"patch","reason":"Review"},"fileChange":file}).to_string()}).await.unwrap();
		let owner = ProductStore::Available(store);
		let request = super::query_agent_request(&owner, event.id).await;
		let mut offset = 0;
		let mut digest = None;
		let mut assembled = String::new();

		loop {
			let decodex_protocol::AgentRequestResult::Page {
				text,
				digest: current,
				next_offset,
				..
			} = super::page_agent_request(request.clone(), digest.as_deref(), offset)
			else {
				panic!("file page")
			};

			assembled.push_str(text.as_str());

			digest = Some(current);

			let Some(next) = next_offset else { break };

			offset = next;
		}

		let fields: serde_json::Value = serde_json::from_str(&assembled).unwrap();

		assert!(fields["changeDetails"].as_str().unwrap().ends_with("REQUIRED FILE SUFFIX"));
		assert!(fields["changeDetails"].as_str().unwrap().contains(&diff));
		assert_eq!(fields["changeDetailsTruncated"], false);

		let decodex_protocol::AgentRequestResult::Available { event_id, work_id, method, .. } =
			request
		else {
			panic!("selected file")
		};
		let changed = decodex_protocol::AgentRequestResult::Available {
			event_id,
			work_id,
			method,
			request_json: decodex_protocol::AgentRequestText::new(
				assembled.replace("REQUIRED FILE SUFFIX", "CHANGED FILE SUFFIX"),
			)
			.unwrap(),
		};

		assert_eq!(
			super::page_agent_request(changed, digest.as_deref(), 0),
			decodex_protocol::AgentRequestResult::Unavailable
		);
	}

	#[tokio::test]
	async fn large_request_pages_preserve_selected_action_and_recheck_liveness() {
		let directory = tempfile::tempdir().unwrap();
		let root = DecodexRoot::new(directory.path().canonicalize().unwrap()).unwrap();
		let store = SqliteStore::open(&root.paths()).unwrap();
		let owner = ProductStore::Available(store.clone());

		agent_query_work(&store, "worker").await;

		store.bind_agent_thread("worker".into(), "thread".into()).await.unwrap();
		store.begin_agent_dispatch("worker".into()).await.unwrap();
		store.acknowledge_agent_dispatch("worker".into(), "turn".into()).await.unwrap();

		let command = "echo 界🙂\\\"\n".repeat(20_000) + "REQUIRED SUFFIX";
		let event = store
			.enqueue_agent_event(decodex_database::EnqueueAgentEvent {
				source_event_id: "large-request".into(),
				work_item_id: "worker".into(),
				event_kind: "permission_pending".into(),
				payload:
					serde_json::json!({"id":7,"method":"item/commandExecution/requestApproval",
				"params":{"threadId":"thread","turnId":"turn","command":command,"cwd":"/tmp",
				"authorization":"PRIVATE PROVIDER FIELD","availableDecisions":["accept","decline"]}})
					.to_string(),
			})
			.await
			.unwrap();

		assert_eq!(
			super::query_agent_request_with_details(&owner, event.id, None).await,
			decodex_protocol::AgentRequestResult::Unavailable,
			"Stored content alone is not a live request"
		);

		let mut offset = 0;
		let mut digest: Option<String> = None;
		let mut assembled = String::new();

		loop {
			let request = super::query_agent_request(&owner, event.id).await;
			let page = super::page_agent_request(request, digest.as_deref(), offset);

			assert!(serde_json::to_vec(&page).unwrap().len() < 64 * 1_024);

			let decodex_protocol::AgentRequestResult::Page {
				event_id,
				text,
				digest: returned,
				offset: returned_offset,
				next_offset,
				..
			} = page
			else {
				panic!("request page")
			};

			assert_eq!(event_id, event.id);
			assert_eq!(returned_offset, assembled.len());

			assembled.push_str(text.as_str());

			digest = Some(returned);

			let Some(next) = next_offset else { break };

			offset = next;
		}

		let selected: serde_json::Value = serde_json::from_str(&assembled).unwrap();

		assert_eq!(selected["command"], command);
		assert!(!assembled.contains("PRIVATE PROVIDER FIELD"));
		assert!(selected.get("threadId").is_none());
		assert_eq!(
			super::page_agent_request(
				super::query_agent_request(&owner, event.id).await,
				Some("wrong"),
				8_192
			),
			decodex_protocol::AgentRequestResult::Unavailable
		);

		store.acknowledge_agent_request_event(event.id).await.unwrap();

		assert_eq!(
			super::page_agent_request(
				super::query_agent_request(&owner, event.id).await,
				digest.as_deref(),
				offset
			),
			decodex_protocol::AgentRequestResult::Unavailable
		);
	}

	async fn assert_stdin_request_projection(
		store: &SqliteStore,
		owner: &ProductStore,
		payload: &serde_json::Value,
	) {
		let mut stdin = payload.clone();

		stdin["params"]["kind"] = serde_json::json!("writeStdin");
		stdin["params"]["command"] = serde_json::json!("yes\\n");
		stdin["params"]["availableDecisions"] = serde_json::Value::Null;
		stdin["params"]["additionalPermissions"] = serde_json::json!({"network":{"enabled":true}});

		let stdin = store
			.enqueue_agent_event(decodex_database::EnqueueAgentEvent {
				source_event_id: "stdin-request".into(),
				work_item_id: "worker".into(),
				event_kind: "permission_pending".into(),
				payload: stdin.to_string(),
			})
			.await
			.unwrap();
		let decodex_protocol::AgentRequestResult::Available { request_json, .. } =
			super::query_agent_request(owner, stdin.id).await
		else {
			panic!("stdin request");
		};
		let selected: serde_json::Value = serde_json::from_str(request_json.as_str()).unwrap();

		assert_eq!(selected["kind"], "writeStdin");
		assert_eq!(selected["additionalPermissions"]["network"]["enabled"], true);
		assert!(!request_json.as_str().contains("private"));
	}

	#[tokio::test]
	async fn agent_request_query_filters_private_fields_and_rejects_stale_malformed_or_resolved() {
		let directory = tempfile::tempdir().unwrap();
		let root = DecodexRoot::new(directory.path().canonicalize().unwrap()).unwrap();
		let store = SqliteStore::open(&root.paths()).unwrap();
		let owner = ProductStore::Available(store.clone());

		agent_query_work(&store, "worker").await;

		store.bind_agent_thread("worker".into(), "thread".into()).await.unwrap();
		store.begin_agent_dispatch("worker".into()).await.unwrap();
		store.acknowledge_agent_dispatch("worker".into(), "turn".into()).await.unwrap();

		let payload = serde_json::json!({"method":"item/commandExecution/requestApproval", "id":"private-request-id", "token":"private-top-level", "params": {
			"threadId":"thread", "turnId":"turn", "command":"pwd", "cwd":"/tmp", "reason":"inspect directory",
			"availableDecisions":["accept","decline"], "authorization":"private-credential", "env":{"SECRET":"private-env"}
		}});
		let event = store
			.enqueue_agent_event(decodex_database::EnqueueAgentEvent {
				source_event_id: "request-1".into(),
				work_item_id: "worker".into(),
				event_kind: "permission_pending".into(),
				payload: payload.to_string(),
			})
			.await
			.unwrap();
		let decodex_protocol::AgentRequestResult::Available {
			event_id, work_id, request_json, ..
		} = super::query_agent_request(&owner, event.id).await
		else {
			panic!("live request");
		};

		assert_eq!(event_id, event.id);
		assert_eq!(work_id, "worker");

		let selected: serde_json::Value = serde_json::from_str(request_json.as_str()).unwrap();

		assert_eq!(selected["command"], "pwd");
		assert_eq!(selected["kind"], "command");
		assert!(!request_json.as_str().contains("private"));
		assert!(selected.get("threadId").is_none());

		assert_question_metadata_projection(&store, &owner).await;
		assert_stdin_request_projection(&store, &owner, &payload).await;

		store.acknowledge_agent_request_event(event.id).await.unwrap();

		assert_eq!(
			super::query_agent_request(&owner, event.id).await,
			decodex_protocol::AgentRequestResult::Unavailable
		);

		let mut invalids = Vec::new();
		let mut unknown_kind = payload.clone();

		unknown_kind["params"]["kind"] = serde_json::json!("unknown-action");

		invalids.push(unknown_kind);

		let mut stale = payload.clone();

		stale["params"]["turnId"] = serde_json::json!("old-turn");

		invalids.push(stale);

		let mut malformed = payload.clone();

		malformed["params"] = serde_json::json!("invalid");

		invalids.push(malformed);

		let mut malformed = payload.clone();

		malformed["params"]["command"] = serde_json::json!({"token":"private"});

		invalids.push(malformed);

		let mut unsupported = payload.clone();

		unsupported["method"] = serde_json::json!("account/login");

		invalids.push(unsupported);
		invalids.push(serde_json::Value::Null);

		for (index, payload) in invalids.into_iter().enumerate() {
			let event = store
				.enqueue_agent_event(decodex_database::EnqueueAgentEvent {
					source_event_id: format!("invalid-{index}"),
					work_item_id: "worker".into(),
					event_kind: "permission_pending".into(),
					payload: payload.to_string(),
				})
				.await
				.unwrap();

			assert_eq!(
				super::query_agent_request(&owner, event.id).await,
				decodex_protocol::AgentRequestResult::Unavailable,
				"case {index}"
			);
		}

		assert_eq!(
			super::query_agent_request(&owner, 99_999).await,
			decodex_protocol::AgentRequestResult::Unavailable
		);
	}

	#[tokio::test]
	async fn approval_request_projection_preserves_the_native_executor() {
		let directory = tempfile::tempdir().unwrap();

		fs::set_permissions(
			directory.path(),
			<std::fs::Permissions as std::os::unix::fs::PermissionsExt>::from_mode(0o700),
		)
		.unwrap();

		let root = DecodexRoot::new(directory.path().canonicalize().unwrap()).unwrap();
		let store = SqliteStore::open(&root.paths()).unwrap();
		let owner = ProductStore::Available(store.clone());

		agent_query_work(&store, "worker").await;

		store.bind_agent_thread("worker".into(), "thread".into()).await.unwrap();
		store.begin_agent_dispatch("worker".into()).await.unwrap();
		store.acknowledge_agent_dispatch("worker".into(), "turn".into()).await.unwrap();

		for method in ["item/permissions/requestApproval", "item/commandExecution/requestApproval"]
		{
			for (index, environment) in
				[serde_json::json!("remote/工作"), serde_json::Value::Null, serde_json::json!(42)]
					.into_iter()
					.enumerate()
			{
				let permissions = serde_json::json!({"fileSystem":{"entries":[{"path":{"type":"special","value":{"kind":"project_roots"}},"access":"write"}]}});
				let payload = serde_json::json!({"method":method,"params":{"threadId":"thread","turnId":"turn","environmentId":environment,"cwd":"C:\\workspace","permissions":permissions,"privateToken":"hidden"}});
				let event = store
					.enqueue_agent_event(decodex_database::EnqueueAgentEvent {
						source_event_id: format!("executor-{method}-{index}"),
						work_item_id: "worker".into(),
						event_kind: "permission_pending".into(),
						payload: payload.to_string(),
					})
					.await
					.unwrap();
				let result = super::query_agent_request(&owner, event.id).await;

				if environment.is_number() {
					assert_eq!(result, decodex_protocol::AgentRequestResult::Unavailable);

					continue;
				}

				let decodex_protocol::AgentRequestResult::Available { request_json, .. } = result
				else {
					panic!("permission request")
				};
				let value: serde_json::Value = serde_json::from_str(request_json.as_str()).unwrap();

				assert_eq!(value["environmentId"], environment);
				assert_eq!(value["cwd"], "C:\\workspace");

				if method == "item/permissions/requestApproval" {
					assert_eq!(value["permissions"], permissions);
				}

				assert!(value.get("privateToken").is_none());
			}
		}
	}

	async fn assert_question_metadata_projection(store: &SqliteStore, owner: &ProductStore) {
		for (index, blocking) in
			[serde_json::json!(false), serde_json::json!(true), serde_json::json!("false")]
				.into_iter()
				.enumerate()
		{
			let request = serde_json::json!({"method":"item/tool/requestUserInput","params":{"threadId":"thread","turnId":"turn","questions":[],"isBlocking":blocking,"autoResolutionMs":1}});
			let event = store
				.enqueue_agent_event(decodex_database::EnqueueAgentEvent {
					source_event_id: format!("question-{index}"),
					work_item_id: "worker".into(),
					event_kind: "user_input_pending".into(),
					payload: request.to_string(),
				})
				.await
				.unwrap();
			let result = super::query_agent_request(owner, event.id).await;
			let header = super::snapshot_pending_event(event);

			assert_eq!(header.is_blocking, blocking.as_bool());
			assert!(!serde_json::to_string(&header).unwrap().contains("questions"));

			if blocking.is_boolean() {
				let decodex_protocol::AgentRequestResult::Available { request_json, .. } = result
				else {
					panic!("question metadata");
				};
				let fields: serde_json::Value =
					serde_json::from_str(request_json.as_str()).unwrap();

				assert_eq!(fields["isBlocking"], blocking);
				assert!(fields.get("autoResolutionMs").is_none());
			} else {
				assert_eq!(result, decodex_protocol::AgentRequestResult::Unavailable);
			}
		}
	}
}
#[cfg(test)]
#[path = "application_desktop_settings_tests.rs"]
mod desktop_settings_tests;
