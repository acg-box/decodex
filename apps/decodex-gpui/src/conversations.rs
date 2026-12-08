//! Presentation-neutral ownership of the ordinary Conversations destination.

#[path = "conversation_control_recovery.rs"] mod control_recovery;
#[path = "conversation_drafts.rs"] mod drafts;
#[path = "conversation_model_settings.rs"] mod model_settings;
#[path = "conversation_turn_recovery.rs"] mod turn_recovery;

pub(crate) use control_recovery::ControlObservation;

use std::{
	collections::VecDeque,
	env, mem, process,
	sync::{
		Arc, Mutex, MutexGuard, PoisonError,
		atomic::{AtomicU64, Ordering},
	},
	time::{SystemTime, UNIX_EPOCH},
};

use sha2::{Digest, Sha256};
use tokio::sync::Notify;

use crate::creation_defaults;
use decodex_protocol::{
	AgentCapabilitiesResult, AgentModelDto, CURRENT_VERSION, CausationId, ClientCommandId,
	CommandEnvelope, CommandError, CommandOutcome, CommandPayload, CommandReceipt,
	CommandResultEnvelope, ConversationExecutionOverrides, ConversationExecutionSettings,
	ConversationHistoryPage, ConversationListCursor, ConversationListResult, ConversationListSize,
	ConversationModel, ConversationModelReviewResult, ConversationReasoningEffort,
	ConversationRecoveryAction, ConversationResult, ConversationState, ConversationSummary,
	ConversationWorkingDirectory, CorrelationId, DesktopCreationIntent, EntityId, EntityRevision,
	EventEnvelope, EventPayload, HistoryText, IdempotencyKey, InitialExecutionDefaults,
	InitialModelCatalogRequest, InitialModelCatalogResult, InitialModelDefaults,
	ModelCatalogPurpose, QueryEnvelope, QueryId, QueryPayload, QueryResultEnvelope,
	QueryResultPayload, ReceiptDisposition, ResultPayload, ServerId,
};
use drafts::DeliveryDrafts;
use model_settings::Observation;

const MAX_LIVE_DELTAS: usize = 64;
const MAX_LIVE_DELTA_BYTES: usize = 64 * 1_024;
const MAX_LIST_PAGES: usize = 32;
const CONVERSATION_WORKING_DIRECTORY_ENV: &str = "DECODEX_CONVERSATION_WORKING_DIRECTORY";
static NEXT_ID: AtomicU64 = AtomicU64::new(0);

/// Current bounded state rendered by the Conversations destination.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct ConversationsSnapshot {
	pub(crate) model_review_message: Option<String>,
	pub(crate) load: ConversationsLoadState,
	pub(crate) command: ConversationCommandState,
	/// Exact Conversation affected by the visible command state. Background batch
	/// reconciliation does not claim any selected Conversation's feedback surface.
	pub(crate) command_conversation_id: Option<EntityId>,
	/// Monotonic terminal result for Create/Submit commands only.
	pub(crate) submission_result_generation: u64,
	pub(crate) last_submission_accepted: bool,
	pub(crate) refresh: ConversationRefreshState,
	pub(crate) tasks: Vec<ConversationSummary>,
	pub(crate) selected: Option<EntityId>,
	pub(crate) live_deltas: Vec<ConversationLiveDelta>,
	pub(crate) can_submit: bool,
	pub(crate) execution: ConversationExecutionSettings,
	pub(crate) catalog: Option<Vec<AgentModelDto>>,
	pub(crate) initial_defaults_ready: bool,
	pub(crate) model_settings_ready: bool,
}
impl ConversationsSnapshot {
	pub(crate) fn selected_task(&self) -> Option<&ConversationSummary> {
		let selected = self.selected.as_ref()?;

		self.tasks.iter().find(|task| &task.conversation_id == selected)
	}
}

/// One bounded normalized assistant delta already persisted by the daemon.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct ConversationLiveDelta {
	pub(crate) history_item_id: EntityId,
	pub(crate) conversation_id: EntityId,
	pub(crate) turn_id: EntityId,
	pub(crate) text: HistoryText,
}

/// Exact local identity of one user submission queued for transport.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct QueuedConversationSubmission {
	pub(crate) conversation_id: EntityId,
	/// Later turns carry their caller-selected identity. Initial-turn identity remains
	/// daemon-owned.
	pub(crate) turn_id: Option<EntityId>,
}

/// Cloneable controller. It owns no task, transport, cache, or product authority.
#[derive(Clone)]
pub(crate) struct Conversations {
	inner: Arc<ConversationsInner>,
}
impl Conversations {
	pub(crate) fn working_directory(&self) -> Option<ConversationWorkingDirectory> {
		self.inner.working_directory.clone()
	}

	pub(crate) fn production() -> Self {
		let configured_working_directory = env::var(CONVERSATION_WORKING_DIRECTORY_ENV).ok();
		let home = env::var("HOME").ok();

		Self {
			inner: Arc::new(ConversationsInner {
				state: Mutex::new(State::new()),
				notify: Notify::new(),
				working_directory: production_working_directory(configured_working_directory, home),
			}),
		}
	}

	pub(crate) fn activate(&self) {
		let mut state = self.lock();

		state.active = true;

		let queued = state.queue_list();

		if state.session.is_none() {
			state.load = ConversationsLoadState::Offline;
		}

		drop(state);

		if queued {
			self.inner.notify.notify_one();
		}
	}

	pub(crate) fn deactivate(&self) {
		self.lock().active = false;
	}

	pub(crate) fn snapshot(&self) -> ConversationsSnapshot {
		self.lock().snapshot()
	}

	pub(crate) fn select(&self, conversation_id: EntityId) -> bool {
		let mut state = self.lock();

		if !state.tasks.iter().any(|task| task.conversation_id == conversation_id) {
			return false;
		}
		if state.selected.as_ref() != Some(&conversation_id) {
			state.creation_intent = Default::default();
			state.execution_source = None;

			state.clear_catalog();
		}

		state.selected = Some(conversation_id);
		state.requested_selection = None;
		state.selection_suppressed = false;

		true
	}

	pub(crate) fn begin_new(&self) {
		let mut state = self.lock();

		state.creation_intent = Default::default();
		state.requested_selection = None;

		state.clear_catalog();

		state.selected = None;
		state.selection_suppressed = true;

		if state.pending_command.is_none()
			&& state.in_flight_command.is_none()
			&& state.command != ConversationCommandState::OutcomeUnknown
		{
			state.command = ConversationCommandState::Idle;
		}
	}

	pub(crate) fn cycle_model(&self) {
		let mut state = self.lock();

		state.prepare_execution_choice();

		if let Some(models) = state.current_catalog() {
			if models.is_empty() {
				return;
			}

			let next = models
				.iter()
				.position(|model| model.model == state.execution.model)
				.map_or(0, |i| (i + 1) % models.len());
			let model = models[next].clone();

			state.creation_intent.model = true;
			state.execution.model = model.model;

			state.apply_initial_defaults();

			if state
				.execution
				.reasoning_effort
				.as_ref()
				.is_some_and(|effort| !model.efforts.contains(effort))
				&& let Some(effort) =
					model.default_effort.or_else(|| model.efforts.first().cloned())
			{
				state.execution.reasoning_effort = Some(effort);
				state.creation_intent.reasoning = true;
			}

			state.reconcile_catalog_tier();
			state.remember_execution();
		}
	}

	pub(crate) fn cycle_reasoning_effort(&self) {
		let mut state = self.lock();

		state.prepare_execution_choice();

		let supported = state
			.current_catalog()
			.and_then(|models| models.iter().find(|model| model.model == state.execution.model))
			.map(|model| model.efforts.clone())
			.unwrap_or_default();

		if supported.is_empty() {
			return;
		}

		let next = supported
			.iter()
			.position(|effort| Some(effort) == state.execution.reasoning_effort.as_ref())
			.map_or(0, |index| (index + 1) % supported.len());

		state.execution.reasoning_effort = Some(supported[next].clone());
		state.creation_intent.reasoning = true;

		state.apply_initial_defaults();
		state.remember_execution();
	}

	pub(crate) fn toggle_fast(&self) {
		let mut state = self.lock();

		state.prepare_execution_choice();

		state.execution.service_tier = if state.execution.service_tier.as_str() == "priority" {
			decodex_protocol::ServiceTier::standard()
		} else {
			decodex_protocol::ServiceTier::priority()
		};
		state.creation_intent.service_tier = true;
	}

	pub(crate) fn ensure_initial_catalog(&self) {
		let needed = {
			let state = self.lock();

			state.selected.is_none() && !state.initial_defaults_requested
		};

		if needed {
			self.refresh_catalog();
		}
	}

	pub(crate) fn refresh_catalog(&self) -> bool {
		let mut state = self.lock();

		state.model_settings_requested = None;
		state.execution_source = None;

		let epoch = state.catalog_epoch;
		let (query, purpose) = if let Some(conversation_id) = state.selected.clone() {
			let Some(source) = state.selected_task().cloned() else {
				return false;
			};

			if source.state == ConversationState::ModelSettingsReviewRequired {
				(
					QueryPayload::GetConversationModelReview {
						conversation_id,
						expected_revision: source.conversation_revision,
					},
					ConversationQueryPurpose::ReviewCatalog { epoch, source: Box::new(source) },
				)
			} else {
				(
					QueryPayload::GetConversationCapabilities {
						conversation_id: conversation_id.clone(),
					},
					ConversationQueryPurpose::Catalog {
						conversation_id,
						epoch,
						source: Box::new(source),
					},
				)
			}
		} else {
			let Some(working_directory) = self.inner.working_directory.clone() else {
				return false;
			};

			(
				QueryPayload::GetInitialModelCatalog {
					request: InitialModelCatalogRequest {
						working_directory: working_directory.clone(),
						purpose: ModelCatalogPurpose::Conversation,
						account_id: None,
					},
				},
				ConversationQueryPurpose::InitialCatalog { epoch, working_directory },
			)
		};
		let cold = state.selected.is_none();
		let queued = state.queue_query(query, purpose);

		if queued && cold {
			state.initial_defaults_requested = true;
			state.initial_defaults_ready = false;
		}
		if queued {
			state.catalog = None;
		}

		drop(state);

		if queued {
			self.inner.notify.notify_one();
		}

		queued
	}

	pub(crate) fn select_service_tier(&self, tier: decodex_protocol::ServiceTier) -> bool {
		let mut state = self.lock();

		state.prepare_execution_choice();

		if tier.as_str() != "default"
			&& !state.current_catalog().is_some_and(|models| {
				models.iter().any(|model| {
					model.model == state.execution.model
						&& model.service_tiers.iter().any(|choice| choice.id == tier)
				})
			}) {
			return false;
		}

		state.execution = state.execution.clone().with_service_tier(tier);
		state.creation_intent.service_tier = true;
		state.remember_execution();

		true
	}

	/// Re-observe the selected provider thread by exact ID.
	pub(crate) fn refresh_selected(&self) -> Result<(), ConversationInputError> {
		self.queue_selected_refresh(true)
	}

	/// Re-observe after local history opens without claiming the user-command feedback surface.
	pub(crate) fn refresh_selected_silently(&self) -> Result<(), ConversationInputError> {
		self.queue_selected_refresh(false)
	}

	fn queue_selected_refresh(&self, feedback_visible: bool) -> Result<(), ConversationInputError> {
		let state = self.lock();
		let selected = state.selected_task().cloned();

		drop(state);

		let task = selected.ok_or(ConversationInputError::NoSelection)?;

		if !task_needs_reconciliation(&task) {
			return Err(ConversationInputError::NotReady);
		}

		self.queue_command(
			CommandPayload::RefreshConversation { conversation_id: task.conversation_id },
			Some(task.conversation_revision),
			None,
			feedback_visible,
		)
	}

	/// Reconcile every local provider-backed conversation against Codex, one at a time.
	pub(crate) fn refresh_all(&self) -> Result<(), ConversationInputError> {
		let mut state = self.lock();

		if state.session.is_none() {
			return Err(ConversationInputError::Offline);
		}
		if state.refresh_batch.is_some()
			|| state.pending_command.is_some()
			|| state.in_flight_command.is_some()
			|| state.in_flight_query.is_some()
			|| state.command == ConversationCommandState::OutcomeUnknown
		{
			return Err(ConversationInputError::Busy);
		}
		if state.load != ConversationsLoadState::Ready {
			return Err(ConversationInputError::NotReady);
		}

		// A queued list has not left this controller, so supersede it with the final
		// list readback that follows the exact provider observations below.
		state.reset_pagination();

		let mut commands = state
			.tasks
			.iter()
			.filter(|task| task_needs_reconciliation(task))
			.map(|task| {
				pending_command(
					CommandPayload::RefreshConversation {
						conversation_id: task.conversation_id.clone(),
					},
					Some(task.conversation_revision),
					None,
				)
			})
			.collect::<Result<VecDeque<_>, _>>()?;
		let total = commands.len();

		if total == 0 {
			state.refresh =
				ConversationRefreshState::Complete { checked: 0, archived: 0, failed: 0 };
			state.next_list_cursor = None;

			let queued = state.queue_list();

			drop(state);

			if queued {
				self.inner.notify.notify_one();
			}

			return Ok(());
		}

		state.pending_command = commands.pop_front();
		state.refresh_batch = Some(RefreshBatch {
			remaining: commands,
			completed: 0,
			total,
			archived: 0,
			failed: 0,
			reloading: false,
		});
		state.refresh =
			ConversationRefreshState::Refreshing { completed: 0, total, archived: 0, failed: 0 };
		state.command = ConversationCommandState::Sending;
		state.command_feedback_visible = false;

		drop(state);

		self.inner.notify.notify_one();

		Ok(())
	}

	pub(crate) fn archive_selected(&self) -> Result<(), ConversationInputError> {
		let state = self.lock();
		let task = state.selected_task().ok_or(ConversationInputError::NoSelection)?.clone();

		drop(state);

		if task.state != ConversationState::Ready && !task_has_safe_stale_reconciliation(&task) {
			return Err(ConversationInputError::NotReady);
		}

		self.queue_command(
			CommandPayload::ArchiveConversation { conversation_id: task.conversation_id },
			Some(task.conversation_revision),
			None,
			true,
		)
	}

	pub(crate) fn confirm_model_review(&self) -> Result<(), ConversationInputError> {
		let state = self.lock();
		let Some(CatalogSource::Review { task, source, .. }) = &state.catalog_source else {
			return Err(ConversationInputError::NotReady);
		};
		let models = state.current_catalog().ok_or(ConversationInputError::NotReady)?;

		if !models.iter().any(|model| {
			model.model == state.execution.model
				&& state
					.execution
					.reasoning_effort
					.as_ref()
					.is_none_or(|effort| model.efforts.contains(effort))
		}) {
			return Err(ConversationInputError::NotReady);
		}

		let payload = CommandPayload::ReviewConversationModelSettings {
			conversation_id: task.conversation_id.clone(),
			execution: state.execution.clone(),
			source: source.clone(),
		};
		let revision = task.conversation_revision;

		drop(state);

		self.queue_command(payload, Some(revision), None, true)
	}

	pub(crate) fn create(
		&self,
		message: &str,
	) -> Result<QueuedConversationSubmission, ConversationInputError> {
		let working_directory = self
			.inner
			.working_directory
			.clone()
			.ok_or(ConversationInputError::WorkingDirectoryUnavailable)?;
		let conversation_id = entity_id()?;
		let (execution, initial_model_source) = {
			let state = self.lock();

			if state.pending_command.is_some()
				|| state.in_flight_command.is_some()
				|| state.command == ConversationCommandState::OutcomeUnknown
			{
				return Err(ConversationInputError::Busy);
			}
			if state.selected.is_none()
				&& (state.requested_selection.is_some() || !state.creation_ready())
			{
				return Err(ConversationInputError::NotReady);
			}
			if !matches!(state.execution.service_tier.as_str(), "default" | "flex")
				&& state.current_catalog().is_none()
			{
				return Err(ConversationInputError::NotReady);
			}

			(
				state.execution.clone(),
				match &state.catalog_source {
					Some(CatalogSource::Initial { account_id, account_revision })
						if state.current_catalog().is_some() =>
						Some(Box::new(decodex_protocol::InitialModelSource {
							account_id: account_id.clone(),
							account_revision: *account_revision,
						})),
					_ => None,
				},
			)
		};
		let payload = CommandPayload::CreateConversation {
			conversation_id: conversation_id.clone(),
			message: message_text(message)?,
			working_directory,
			execution,
			initial_model_source,
		};

		self.queue_command(payload, None, Some(conversation_id.clone()), true)?;

		Ok(QueuedConversationSubmission { conversation_id, turn_id: None })
	}

	pub(crate) fn submit(
		&self,
		message: &str,
	) -> Result<QueuedConversationSubmission, ConversationInputError> {
		let state = self.lock();

		if state.command == ConversationCommandState::OutcomeUnknown
			|| state.pending_command.is_some()
			|| state.in_flight_command.is_some()
		{
			return Err(ConversationInputError::Busy);
		}

		let task = state.selected_task().ok_or(ConversationInputError::NoSelection)?.clone();

		if !state.ordinary_execution_ready() || !task_accepts_turn(&task) {
			return Err(ConversationInputError::NotReady);
		}

		let execution = {
			if state.creation_intent.service_tier
				&& !matches!(state.execution.service_tier.as_str(), "default" | "flex")
				&& state.current_catalog().is_none()
			{
				return Err(ConversationInputError::NotReady);
			}

			state.execution.clone()
		};
		let overrides = ConversationExecutionOverrides {
			model: state.creation_intent.model,
			reasoning: state.creation_intent.reasoning,
			service_tier: state.creation_intent.service_tier,
		};

		drop(state);

		let turn_id = entity_id()?;
		let message = message_text(message)?;
		// Use the selected native directory, or its persisted original request
		// directory when native settings have not yet been observed.
		// This remains untrusted input: runtime revalidates the directory and exact
		// resumed thread before authorizing model execution.
		let working_directory = match task.native_settings.as_deref() {
			Some(settings) => ConversationWorkingDirectory::new(settings.cwd.clone())
				.map_err(|_| ConversationInputError::WorkingDirectoryUnavailable)?,
			None => task
				.original_working_directory
				.clone()
				.ok_or(ConversationInputError::WorkingDirectoryUnavailable)?,
		};
		let submission = QueuedConversationSubmission {
			conversation_id: task.conversation_id.clone(),
			turn_id: Some(turn_id.clone()),
		};
		let payload = CommandPayload::SubmitConversationTurn {
			conversation_id: task.conversation_id,
			turn_id,
			message,
			working_directory,
			execution,
			overrides,
		};

		self.queue_command(payload, Some(task.conversation_revision), None, true)?;

		Ok(submission)
	}

	/// Execute one explicit pre-session recovery action without consuming composer text.
	pub(crate) fn recover_selected(&self) -> Result<(), ConversationInputError> {
		let state = self.lock();

		if state.command == ConversationCommandState::OutcomeUnknown
			|| state.pending_command.is_some()
			|| state.in_flight_command.is_some()
		{
			return Err(ConversationInputError::Busy);
		}

		let task = state.selected_task().ok_or(ConversationInputError::NoSelection)?.clone();
		let payload = task_recovery_command(&task).ok_or(ConversationInputError::NotReady)?;

		drop(state);

		self.queue_command(payload, Some(task.conversation_revision), None, true)
	}

	pub(crate) fn take_history_reload_request(&self) -> Option<EntityId> {
		self.lock().history_reload_requested.take()
	}

	pub(crate) fn interrupt(&self) -> Result<(), ConversationInputError> {
		let state = self.lock();
		let task = state.selected_task().ok_or(ConversationInputError::NoSelection)?.clone();
		let turn_id =
			task.active_turn_id.clone().ok_or(ConversationInputError::NotInterruptible)?;

		if task.state != ConversationState::Running {
			return Err(ConversationInputError::NotInterruptible);
		}

		drop(state);

		self.queue_command(
			CommandPayload::InterruptConversation {
				conversation_id: task.conversation_id,
				turn_id,
			},
			Some(task.conversation_revision),
			None,
			true,
		)
	}

	fn queue_command(
		&self,
		payload: CommandPayload,
		expected_revision: Option<EntityRevision>,
		select_after_acceptance: Option<EntityId>,
		feedback_visible: bool,
	) -> Result<(), ConversationInputError> {
		let mut state = self.lock();

		if state.session.is_none() {
			return Err(ConversationInputError::Offline);
		}
		if state.pending_command.is_some() || state.in_flight_command.is_some() {
			return Err(ConversationInputError::Busy);
		}
		if state.refresh_batch.is_some() {
			return Err(ConversationInputError::Busy);
		}
		if state.command == ConversationCommandState::OutcomeUnknown {
			return Err(ConversationInputError::Busy);
		}

		let identity = command_identity()?;
		let envelope = CommandEnvelope {
			version: CURRENT_VERSION,
			client_command_id: identity.client_command_id,
			idempotency_key: identity.idempotency_key,
			expected_revision,
			correlation_id: identity.correlation_id,
			causation_id: None::<CausationId>,
			payload,
		};
		let routing_successor_reconciliation =
			RoutingSuccessorReconciliation::from_command(&envelope);

		state.outcome_unknown_readback_generation = None;
		state.refresh = ConversationRefreshState::Idle;
		state.routing_successor_reconciliation = routing_successor_reconciliation;

		state.delivery.unconfirmed.push(envelope.clone());

		state.pending_command = Some(PendingCommand { envelope, select_after_acceptance });
		state.command = ConversationCommandState::Sending;
		state.command_feedback_visible = feedback_visible;

		drop(state);

		self.inner.notify.notify_one();

		Ok(())
	}

	pub(crate) fn bind_session(&self, generation: u64, server_id: ServerId) {
		let binding = SessionBinding { generation, server_id };
		let mut state = self.lock();

		if state.session.as_ref() == Some(&binding) {
			return;
		}

		state.delivery.readbacks.clear();
		state.delivery.turn_readbacks.clear();
		state.delivery.control_readbacks.clear();
		state.latch_in_flight_outcome_unknown();
		state.cancel_refresh_batch();
		state.reset_pagination();
		state.clear_catalog();

		state.session = Some(binding);
		state.outcome_unknown_readback_generation = (state.command
			== ConversationCommandState::OutcomeUnknown
			&& state.pending_command.is_none()
			&& state.in_flight_command.is_none())
		.then_some(generation);

		let command_queued = state.pending_command.is_some();
		let query_queued = state.queue_list();

		drop(state);

		if command_queued || query_queued {
			self.inner.notify.notify_one();
		}
	}

	pub(crate) fn session_ended(&self, generation: u64) {
		let mut state = self.lock();

		if !state.session.as_ref().is_some_and(|binding| binding.generation == generation) {
			return;
		}

		state.delivery.readbacks.clear();
		state.delivery.turn_readbacks.clear();
		state.delivery.control_readbacks.clear();
		state.latch_in_flight_outcome_unknown();
		state.cancel_refresh_batch();
		state.reset_pagination();

		state.outcome_unknown_readback_generation = None;
		state.session = None;

		state.clear_catalog();

		state.load = ConversationsLoadState::Offline;

		drop(state);

		self.inner.notify.notify_one();
	}

	pub(crate) async fn next_dispatch(
		&self,
		generation: u64,
		server_id: &ServerId,
	) -> ConversationDispatch {
		loop {
			let notified = self.inner.notify.notified();

			if let Some(dispatch) = self.try_take_dispatch(generation, server_id) {
				return dispatch;
			}

			notified.await;
		}
	}

	fn try_take_dispatch(
		&self,
		generation: u64,
		server_id: &ServerId,
	) -> Option<ConversationDispatch> {
		let binding = SessionBinding { generation, server_id: server_id.clone() };
		let mut state = self.lock();

		if state.session.as_ref() != Some(&binding) {
			return None;
		}
		if state.in_flight_command.is_none()
			&& (!state.delivery.required
				|| state
					.pending_command
					.as_ref()
					.is_some_and(|pending| state.delivery.saved.contains(&pending.envelope)))
			&& let Some(pending) = state.pending_command.take()
		{
			let envelope = pending.envelope.clone();

			if !state.delivery.unconfirmed.contains(&envelope) {
				state.delivery.unconfirmed.push(envelope.clone());
			}

			state.in_flight_command = Some(InFlightCommand {
				envelope: pending.envelope,
				binding,
				select_after_acceptance: pending.select_after_acceptance,
			});

			return Some(ConversationDispatch::Command(envelope));
		}
		if state.in_flight_query.is_none()
			&& let Some(pending) = state.pending_query.take()
		{
			let envelope = pending.envelope.clone();

			state.in_flight_query = Some(InFlightQuery {
				query_id: pending.envelope.query_id,
				binding,
				purpose: pending.purpose,
			});

			return Some(ConversationDispatch::Query(envelope));
		}

		None
	}

	pub(crate) fn command_send_failed(&self, dispatch: &ConversationDispatch) {
		let Some(command) = dispatch.command() else {
			return;
		};
		let mut state = self.lock();
		let matches = state.in_flight_command.as_ref().is_some_and(|in_flight| {
			in_flight.envelope.client_command_id == command.client_command_id
		});
		let mut query_queued = false;

		if matches {
			state.latch_in_flight_outcome_unknown();
			state.cancel_refresh_batch();

			query_queued = state.queue_command_readback();
		}

		drop(state);

		if query_queued {
			self.inner.notify.notify_one();
		}
	}

	pub(crate) fn command_sent(&self, dispatch: &ConversationDispatch) {
		let Some(command) = dispatch.command() else {
			return;
		};
		let mut state = self.lock();

		if state.in_flight_command.as_ref().is_some_and(|in_flight| {
			in_flight.envelope.client_command_id == command.client_command_id
		}) {
			state.command = ConversationCommandState::AwaitingResult;
		}
	}

	pub(crate) fn apply_event(&self, event: &EventEnvelope) {
		let mut state = self.lock();

		if matches!(&event.payload, EventPayload::ConversationTurnFinished { .. })
			&& state.command == ConversationCommandState::Accepted
		{
			state.command = ConversationCommandState::Idle;
		}
		if state.selected.is_none()
			&& matches!(
				&event.payload,
				EventPayload::AccountChanged { .. }
					| EventPayload::AccountLoggedOut { .. }
					| EventPayload::AccountRoutingChanged { .. }
					| EventPayload::AccountRouted { .. }
					| EventPayload::CodexAccountSwitched { .. }
					| EventPayload::DesktopSettingsChanged { .. }
			) {
			state.clear_catalog();
		}

		match &event.payload {
			EventPayload::ConversationChanged { conversation }
			| EventPayload::ConversationTurnFinished { conversation, .. } => {
				state.invalidate_control_state(&conversation.conversation_id);
				state.upsert_task(conversation.clone());

				if state.command == ConversationCommandState::Accepted {
					state.command = ConversationCommandState::Idle;
				}
			},
			EventPayload::ConversationMessageDelta { conversation_id, turn_id, delta } => {
				state.push_delta(ConversationLiveDelta {
					history_item_id: event.entity_id.clone(),
					conversation_id: conversation_id.clone(),
					turn_id: turn_id.clone(),
					text: delta.clone(),
				});
			},
			EventPayload::ConversationArchived { conversation_id, .. } => {
				state.invalidate_control_state(conversation_id);
				state.remove_task(conversation_id);

				if state.command == ConversationCommandState::Accepted {
					state.command = ConversationCommandState::Idle;
				}
			},
			_ => {},
		}
	}

	pub(crate) fn reconcile_durable_history(
		&self,
		conversation_id: &EntityId,
		page: &ConversationHistoryPage,
	) {
		let mut state = self.lock();

		state.live_deltas.retain(|delta| {
			&delta.conversation_id != conversation_id
				|| !page.items.iter().any(|item| {
					item.history_item_id == delta.history_item_id
						&& item.payload.inline_text().is_some()
				})
		});

		state.live_delta_bytes =
			state.live_deltas.iter().map(|delta| delta.text.as_str().len()).sum();
	}

	pub(crate) fn route_query_result(
		&self,
		generation: u64,
		server_id: &ServerId,
		result: &QueryResultEnvelope,
	) -> ConversationRouteOutcome {
		let mut state = self.lock();
		let Some(in_flight) = state.in_flight_query.as_ref() else {
			return ConversationRouteOutcome::Unmatched;
		};

		if in_flight.query_id != result.query_id {
			return ConversationRouteOutcome::Unmatched;
		}

		let purpose = in_flight.purpose.clone();
		let expected = SessionBinding { generation, server_id: server_id.clone() };

		if in_flight.binding != expected
			|| state.session.as_ref() != Some(&expected)
			|| result.version != CURRENT_VERSION
			|| result.server_id != *server_id
		{
			state.in_flight_query = None;
			state.load = ConversationsLoadState::Refused;

			state.cancel_refresh_batch();

			return ConversationRouteOutcome::Refused;
		}

		state.in_flight_query = None;

		let (outcome, query_queued) = match purpose {
			ConversationQueryPurpose::ReviewCatalog { epoch, source } => {
				state.apply_model_review(epoch, source.as_ref(), &result.payload);

				(ConversationRouteOutcome::Fresh, false)
			},
			ConversationQueryPurpose::ControlState { command, source } =>
				state.route_control_state(&command, source.as_deref(), &result.payload),
			ConversationQueryPurpose::ModelSettings { epoch, source } =>
				state.route_model_settings(epoch, &source, &result.payload),
			ConversationQueryPurpose::TurnOutcome { command } =>
				state.route_turn_outcome(&command, &result.payload),
			ConversationQueryPurpose::CreationReceipt { command } =>
				state.route_creation_receipt(&command, &result.payload),
			ConversationQueryPurpose::InitialCatalog { epoch, working_directory } => {
				state.apply_initial_catalog_result(epoch, &working_directory, &result.payload);

				(ConversationRouteOutcome::Fresh, false)
			},

			ConversationQueryPurpose::Catalog { conversation_id, epoch, source } => {
				if state.selected.as_ref() == Some(&conversation_id)
					&& state.catalog_epoch == epoch
					&& state.selected_task() == Some(source.as_ref())
				{
					state.catalog_source = Some(CatalogSource::Conversation(source));
					state.catalog = match &result.payload {
						QueryResultPayload::ConversationCapabilities(
							AgentCapabilitiesResult::Available { models, .. },
						) => Some(models.clone()),
						_ => None,
					};

					state.reconcile_catalog_tier();
				}

				(ConversationRouteOutcome::Fresh, false)
			},
			ConversationQueryPurpose::List { after } =>
				state.route_list_query_result(generation, after, &result.payload),
			ConversationQueryPurpose::RoutingSuccessorSource { reconciliation } => state
				.route_routing_successor_source_result(generation, reconciliation, &result.payload),
			ConversationQueryPurpose::RoutingSuccessorProjection { reconciliation, successor } =>
				state.route_routing_successor_projection_result(
					generation,
					reconciliation,
					successor,
					&result.payload,
				),
		};
		let query_queued = if state.command_readback_pending {
			state.queue_command_readback() || query_queued
		} else {
			query_queued
		};

		drop(state);

		if query_queued {
			self.inner.notify.notify_one();
		}

		outcome
	}

	pub(crate) fn route_receipt(
		&self,
		generation: u64,
		server_id: &ServerId,
		receipt: &CommandReceipt,
	) -> ConversationRouteOutcome {
		let mut state = self.lock();
		let Some(in_flight) = state.in_flight_command.as_ref() else {
			return ConversationRouteOutcome::Unmatched;
		};

		if in_flight.envelope.client_command_id != receipt.client_command_id {
			return ConversationRouteOutcome::Unmatched;
		}

		let expected = SessionBinding { generation, server_id: server_id.clone() };

		if in_flight.binding != expected
			|| state.session.as_ref() != Some(&expected)
			|| receipt.version != CURRENT_VERSION
			|| receipt.server_id != *server_id
			|| receipt.idempotency_key != in_flight.envelope.idempotency_key
		{
			state.in_flight_command = None;
			state.command = ConversationCommandState::OutcomeUnknown;

			state.cancel_refresh_batch();

			let query_queued = state.queue_command_readback();

			drop(state);

			if query_queued {
				self.inner.notify.notify_one();
			}

			return ConversationRouteOutcome::Refused;
		}

		let original = in_flight.envelope.clone();
		let submission = is_submission_command(&in_flight.envelope.payload);
		let dispatch_queued = match receipt.disposition {
			ReceiptDisposition::Executed | ReceiptDisposition::Duplicate => {
				state.command = ConversationCommandState::AwaitingResult;

				false
			},
			ReceiptDisposition::Refused => {
				state.confirm_delivery(&original);

				if submission {
					state.submission_result_generation =
						state.submission_result_generation.saturating_add(1);
					state.last_submission_accepted = false;
				}

				state.in_flight_command = None;
				state.routing_successor_reconciliation = None;
				state.outcome_unknown_readback_generation = None;

				if state.refresh_batch.is_some() {
					state.advance_refresh_batch(false, true)
				} else {
					state.command = ConversationCommandState::Refused;

					false
				}
			},
		};

		drop(state);

		if dispatch_queued {
			self.inner.notify.notify_one();
		}

		ConversationRouteOutcome::Fresh
	}

	pub(crate) fn route_command_result(
		&self,
		generation: u64,
		server_id: &ServerId,
		result: &CommandResultEnvelope,
	) -> ConversationRouteOutcome {
		let mut state = self.lock();
		let Some(in_flight) = state.in_flight_command.as_ref() else {
			return ConversationRouteOutcome::Unmatched;
		};

		if in_flight.envelope.client_command_id != result.client_command_id {
			return ConversationRouteOutcome::Unmatched;
		}

		let expected = SessionBinding { generation, server_id: server_id.clone() };

		if in_flight.binding != expected
			|| state.session.as_ref() != Some(&expected)
			|| result.version != CURRENT_VERSION
			|| result.server_id != *server_id
			|| result.idempotency_key != in_flight.envelope.idempotency_key
		{
			return self.refuse_unconfirmed_result(state);
		}

		let in_flight = state
			.in_flight_command
			.take()
			.expect("matching Conversation command remains in flight");
		let confirmed = state.confirm_terminal_delivery(&in_flight, result);
		let explicit_unknown = result.outcome == CommandOutcome::AcceptanceUnknown
			|| (result.outcome == CommandOutcome::Rejected
				&& result.error == Some(CommandError::AcceptanceUnknown));

		if !confirmed && !explicit_unknown {
			return self.refuse_unconfirmed_result(state);
		}

		self.apply_command_outcome(state, in_flight, result)
	}

	fn refuse_unconfirmed_result(
		&self,
		mut state: MutexGuard<'_, State>,
	) -> ConversationRouteOutcome {
		// An invalid result cannot prove that a dispatched command was rejected.
		state.latch_in_flight_outcome_unknown();

		state.command = ConversationCommandState::OutcomeUnknown;

		state.cancel_refresh_batch();

		let query_queued = state.queue_command_readback();

		drop(state);

		if query_queued {
			self.inner.notify.notify_one();
		}

		ConversationRouteOutcome::Refused
	}

	fn apply_command_outcome(
		&self,
		mut state: MutexGuard<'_, State>,
		in_flight: InFlightCommand,
		result: &CommandResultEnvelope,
	) -> ConversationRouteOutcome {
		let submission = is_submission_command(&in_flight.envelope.payload);

		if submission {
			state.submission_result_generation =
				state.submission_result_generation.saturating_add(1);
			state.last_submission_accepted = false;
			state.history_reload_requested =
				Some(command_conversation_id(&in_flight.envelope.payload));
		}

		let select_after_acceptance = in_flight.select_after_acceptance.clone();
		let select_returned_successor = matches!(
			&in_flight.envelope.payload,
			CommandPayload::CreateConversationRoutingSuccessor { .. }
		);
		let batch_refresh = state.refresh_batch.is_some()
			&& matches!(&in_flight.envelope.payload, CommandPayload::RefreshConversation { .. });
		let mut dispatch_queued = false;
		let outcome = match result.outcome {
			CommandOutcome::Succeeded => {
				if let Some(conversation_id) = accepted_archive_result(&in_flight, result) {
					state.remove_task(&conversation_id);

					state.routing_successor_reconciliation = None;
					state.outcome_unknown_readback_generation = None;

					if batch_refresh {
						dispatch_queued = state.advance_refresh_batch(true, false);
					} else {
						state.command = ConversationCommandState::Accepted;
					}

					drop(state);

					if dispatch_queued {
						self.inner.notify.notify_one();
					}

					return ConversationRouteOutcome::Fresh;
				}

				let task = accepted_result_task(&in_flight, result);
				let Some(task) = task else {
					if batch_refresh {
						dispatch_queued = state.advance_refresh_batch(false, true);
					} else if state.routing_successor_reconciliation.is_some() {
						state.command = ConversationCommandState::OutcomeUnknown;
						dispatch_queued = state.queue_command_readback();
					} else {
						state.command = ConversationCommandState::Refused;
					}

					drop(state);

					if dispatch_queued {
						self.inner.notify.notify_one();
					}

					return ConversationRouteOutcome::Refused;
				};

				if select_returned_successor
					&& let CommandPayload::CreateConversationRoutingSuccessor { conversation_id } =
						&in_flight.envelope.payload
				{
					state.apply_routing_successor_transition(conversation_id, task);
				} else {
					state.upsert_task(task);
				}

				if let Some(conversation_id) = select_after_acceptance {
					state.selected = Some(conversation_id);
					state.selection_suppressed = false;
				}

				state.routing_successor_reconciliation = None;
				state.outcome_unknown_readback_generation = None;

				if submission {
					state.last_submission_accepted = true;
				}
				if batch_refresh {
					dispatch_queued = state.advance_refresh_batch(false, false);
				} else {
					state.command = ConversationCommandState::Accepted;
				}

				ConversationRouteOutcome::Fresh
			},
			CommandOutcome::AcceptanceUnknown => {
				if submission {
					state.requested_selection =
						Some(command_conversation_id(&in_flight.envelope.payload));
				}

				state.command = ConversationCommandState::OutcomeUnknown;

				state.cancel_refresh_batch();

				dispatch_queued = state.queue_command_readback();

				ConversationRouteOutcome::Fresh
			},
			CommandOutcome::Rejected => {
				dispatch_queued =
					state.apply_rejected_command(&in_flight, result, submission, batch_refresh);

				ConversationRouteOutcome::Fresh
			},
		};

		drop(state);

		if dispatch_queued {
			self.inner.notify.notify_one();
		}

		outcome
	}

	fn lock(&self) -> MutexGuard<'_, State> {
		self.inner.state.lock().unwrap_or_else(PoisonError::into_inner)
	}
}

struct ConversationsInner {
	state: Mutex<State>,
	notify: Notify,
	working_directory: Option<ConversationWorkingDirectory>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
struct SessionBinding {
	generation: u64,
	server_id: ServerId,
}

struct State {
	delivery: DeliveryDrafts,
	catalog: Option<Vec<AgentModelDto>>,
	catalog_epoch: u64,
	catalog_source: Option<CatalogSource>,
	initial_defaults: Option<Box<InitialModelDefaults>>,
	initial_defaults_requested: bool,
	execution_source: Option<Observation>,
	execution_choice_owner: Option<EntityId>,
	model_settings_requested: Option<Box<ConversationSummary>>,
	initial_defaults_ready: bool,
	creation_intent: DesktopCreationIntent,
	session: Option<SessionBinding>,
	active: bool,
	load: ConversationsLoadState,
	command: ConversationCommandState,
	command_feedback_visible: bool,
	submission_result_generation: u64,
	last_submission_accepted: bool,
	history_reload_requested: Option<EntityId>,
	refresh: ConversationRefreshState,
	refresh_batch: Option<RefreshBatch>,
	tasks: Vec<ConversationSummary>,
	selected: Option<EntityId>,
	selection_suppressed: bool,
	requested_selection: Option<EntityId>,
	pending_query: Option<PendingQuery>,
	in_flight_query: Option<InFlightQuery>,
	pending_command: Option<PendingCommand>,
	in_flight_command: Option<InFlightCommand>,
	next_query_sequence: u64,
	next_list_cursor: Option<ConversationListCursor>,
	seen_list_cursors: Vec<ConversationListCursor>,
	list_pages_accepted: usize,
	list_accumulator: Vec<ConversationSummary>,
	outcome_unknown_readback_generation: Option<u64>,
	command_readback_pending: bool,
	routing_successor_reconciliation: Option<RoutingSuccessorReconciliation>,
	live_deltas: VecDeque<ConversationLiveDelta>,
	live_delta_bytes: usize,
	execution: ConversationExecutionSettings,
}
impl State {
	fn apply_initial_catalog_result(
		&mut self,
		epoch: u64,
		working_directory: &ConversationWorkingDirectory,
		payload: &QueryResultPayload,
	) {
		if self.selected.is_none() && self.catalog_epoch == epoch {
			self.catalog = None;
			self.catalog_source = None;
			self.initial_defaults = None;
			self.initial_defaults_ready = false;

			if let QueryResultPayload::InitialModelCatalog(InitialModelCatalogResult::Available {
				account_id,
				account_revision,
				working_directory: actual,
				models,
				defaults,
			}) = payload
				&& actual == working_directory
				&& *account_revision > 0
			{
				self.catalog_source = Some(CatalogSource::Initial {
					account_id: account_id.clone(),
					account_revision: *account_revision,
				});
				self.catalog = Some(models.clone());
				self.initial_defaults = defaults.clone();

				self.apply_initial_defaults();
			}

			self.reconcile_catalog_tier();
		}
	}

	fn apply_rejected_command(
		&mut self,
		in_flight: &InFlightCommand,
		result: &CommandResultEnvelope,
		submission: bool,
		batch_refresh: bool,
	) -> bool {
		let mut dispatch_queued = false;

		if matches!(result.error.as_ref(), Some(CommandError::AcceptanceUnknown)) {
			if submission {
				self.requested_selection =
					Some(command_conversation_id(&in_flight.envelope.payload));
			}

			self.command = ConversationCommandState::OutcomeUnknown;

			self.cancel_refresh_batch();

			dispatch_queued = self.queue_command_readback();
		} else if batch_refresh {
			self.routing_successor_reconciliation = None;
			self.outcome_unknown_readback_generation = None;
			dispatch_queued = self.advance_refresh_batch(false, true);
		} else {
			self.routing_successor_reconciliation = None;
			self.outcome_unknown_readback_generation = None;
			self.command = match result.error.as_ref() {
				Some(CommandError::ConversationRecoveryRequired { action }) =>
					ConversationCommandState::ManualRecovery(*action),
				_ => ConversationCommandState::Refused,
			};

			if matches!(
				result.error.as_ref(),
				Some(CommandError::ConversationRecoveryRequired { .. })
			) {
				self.reset_pagination();

				dispatch_queued = self.queue_list();
			}
		}

		dispatch_queued
	}

	fn apply_model_review(
		&mut self,
		epoch: u64,
		source: &ConversationSummary,
		payload: &QueryResultPayload,
	) {
		if self.catalog_epoch != epoch || self.selected_task() != Some(source) {
			return;
		}

		self.catalog = None;
		self.catalog_source = None;

		let QueryResultPayload::ConversationModelReview(ConversationModelReviewResult::Available(
			review,
		)) = payload
		else {
			return;
		};

		if review.conversation_id != source.conversation_id
			|| review.conversation_revision != source.conversation_revision
		{
			return;
		}

		let InitialModelCatalogResult::Available { account_id, account_revision, models, .. } =
			&review.catalog
		else {
			return;
		};

		if *account_revision <= 0 {
			return;
		}

		self.execution = review.execution.clone();
		self.execution_choice_owner = Some(source.conversation_id.clone());
		self.creation_intent = Default::default();
		self.catalog = Some(models.clone());
		self.catalog_source = Some(CatalogSource::Review {
			task: Box::new(source.clone()),
			source: decodex_protocol::InitialModelSource {
				account_id: account_id.clone(),
				account_revision: *account_revision,
			},
			message: review.message.clone(),
		});
	}

	fn remember_execution(&self) {
		crate::session_settings::Defaults::remember_execution(InitialExecutionDefaults {
			model: Some(self.execution.model.clone()),
			reasoning_effort: self.execution.reasoning_effort.clone(),
			service_tier: Some(self.execution.effective_service_tier()),
		});
	}

	fn creation_ready(&self) -> bool {
		self.initial_defaults_ready
			|| (self.creation_intent.model
				&& self.creation_intent.reasoning
				&& self.creation_intent.service_tier)
	}

	fn apply_initial_defaults(&mut self) {
		if self.selected.is_some() {
			return;
		}

		self.initial_defaults_ready = false;

		if self.pending_command.is_some()
			|| self.in_flight_command.is_some()
			|| self.command == ConversationCommandState::OutcomeUnknown
		{
			return;
		}

		let Some(defaults) = self.initial_defaults.as_ref() else { return };

		if self.current_catalog().is_none() {
			return;
		}

		let resolved = creation_defaults::resolve(
			defaults,
			&self.creation_intent,
			InitialExecutionDefaults {
				model: Some(self.execution.model.clone()),
				reasoning_effort: self.execution.reasoning_effort.clone(),
				service_tier: Some(self.execution.effective_service_tier()),
			},
			self.current_catalog().expect("catalog checked above"),
			&crate::session_settings::Defaults::load().last_execution(),
		);
		let Some(model) = resolved.model else { return };

		self.execution = ConversationExecutionSettings {
			model,
			reasoning_effort: resolved.reasoning_effort,
			service_tier: resolved
				.service_tier
				.unwrap_or_else(decodex_protocol::ServiceTier::standard),
		};
		self.initial_defaults_ready = true;
	}
}

impl State {
	fn current_catalog(&self) -> Option<&Vec<AgentModelDto>> {
		let current = match &self.catalog_source {
			Some(CatalogSource::Review { task: source, .. })
			| Some(CatalogSource::Conversation(source)) => self.selected_task() == Some(source.as_ref()),
			Some(CatalogSource::Initial { account_id, account_revision }) =>
				self.selected.is_none() && *account_revision > 0 && !account_id.as_str().is_empty(),
			None => false,
		};

		current.then_some(self.catalog.as_ref()).flatten()
	}

	fn clear_catalog(&mut self) {
		self.model_settings_requested = None;
		self.execution_source = None;
		self.catalog = None;
		self.catalog_source = None;
		self.initial_defaults = None;
		self.initial_defaults_ready = false;
		self.initial_defaults_requested = false;
		self.catalog_epoch = self.catalog_epoch.wrapping_add(1);

		if self.selected.is_none() && !self.creation_intent.service_tier {
			self.execution.service_tier = decodex_protocol::ServiceTier::standard();
		}
	}

	fn reconcile_catalog_tier(&mut self) {
		let tier = self.execution.effective_service_tier();

		if !matches!(tier.as_str(), "default" | "flex")
			&& !self.current_catalog().is_some_and(|models| {
				models.iter().any(|model| {
					model.model == self.execution.model
						&& model.service_tiers.iter().any(|choice| choice.id == tier)
				})
			}) {
			self.execution =
				self.execution.clone().with_service_tier(decodex_protocol::ServiceTier::standard());
		}
	}

	fn new() -> Self {
		Self {
			delivery: Default::default(),
			catalog: None,
			catalog_epoch: 0,
			catalog_source: None,
			initial_defaults: None,
			initial_defaults_requested: false,
			execution_source: None,
			execution_choice_owner: None,
			model_settings_requested: None,
			initial_defaults_ready: false,
			creation_intent: Default::default(),
			session: None,
			active: false,
			load: ConversationsLoadState::NeverRequested,
			command: ConversationCommandState::Idle,
			command_feedback_visible: false,
			submission_result_generation: 0,
			last_submission_accepted: false,
			history_reload_requested: None,
			refresh: ConversationRefreshState::Idle,
			refresh_batch: None,
			tasks: Vec::new(),
			selected: None,
			selection_suppressed: true,
			requested_selection: None,
			pending_query: None,
			in_flight_query: None,
			pending_command: None,
			in_flight_command: None,
			next_query_sequence: 0,
			next_list_cursor: None,
			seen_list_cursors: Vec::new(),
			list_pages_accepted: 0,
			list_accumulator: Vec::new(),
			outcome_unknown_readback_generation: None,
			command_readback_pending: false,
			routing_successor_reconciliation: None,
			live_deltas: VecDeque::new(),
			live_delta_bytes: 0,
			execution: ConversationExecutionSettings::new(
				ConversationModel::new("gpt-5.6-sol").expect("default model is valid"),
				ConversationReasoningEffort::High,
				decodex_protocol::ServiceTier::standard(),
			),
		}
	}

	fn reset_pagination(&mut self) {
		self.pending_query = None;
		self.in_flight_query = None;
		self.next_list_cursor = None;

		self.seen_list_cursors.clear();

		self.list_pages_accepted = 0;

		self.list_accumulator.clear();
	}

	fn queue_list(&mut self) -> bool {
		if !self.active || self.pending_query.is_some() || self.in_flight_query.is_some() {
			return false;
		}
		if self.next_list_cursor.is_none() {
			self.seen_list_cursors.clear();

			self.list_pages_accepted = 0;

			self.list_accumulator.clear();
		}

		let after = self.next_list_cursor.clone();
		let queued = self.queue_query(
			QueryPayload::ListConversations {
				after: after.clone(),
				page_size: ConversationListSize::new(32)
					.expect("constant Conversation page size is valid"),
			},
			ConversationQueryPurpose::List { after },
		);

		if !queued {
			return false;
		}

		self.load = ConversationsLoadState::Loading;

		true
	}

	fn queue_routing_successor_source_readback(&mut self, generation: u64) -> bool {
		if self.outcome_unknown_readback_generation != Some(generation)
			|| self.command != ConversationCommandState::OutcomeUnknown
			|| self.pending_command.is_some()
			|| self.in_flight_command.is_some()
		{
			return false;
		}

		let Some(reconciliation) = self.routing_successor_reconciliation.clone() else {
			return false;
		};

		self.queue_query(
			QueryPayload::GetConversation {
				conversation_id: reconciliation.source_conversation_id.clone(),
			},
			ConversationQueryPurpose::RoutingSuccessorSource { reconciliation },
		)
	}

	fn queue_routing_successor_projection_readback(
		&mut self,
		generation: u64,
		reconciliation: RoutingSuccessorReconciliation,
		successor: RoutingSuccessorBinding,
	) -> bool {
		if self.outcome_unknown_readback_generation != Some(generation)
			|| self.command != ConversationCommandState::OutcomeUnknown
			|| self.routing_successor_reconciliation.as_ref() != Some(&reconciliation)
			|| self.pending_command.is_some()
			|| self.in_flight_command.is_some()
		{
			return false;
		}

		self.queue_query(
			QueryPayload::GetConversation { conversation_id: successor.conversation_id.clone() },
			ConversationQueryPurpose::RoutingSuccessorProjection { reconciliation, successor },
		)
	}

	fn queue_command_readback(&mut self) -> bool {
		if self.command != ConversationCommandState::OutcomeUnknown
			|| self.pending_command.is_some()
			|| self.in_flight_command.is_some()
		{
			return false;
		}

		let Some(generation) = self.session.as_ref().map(|session| session.generation) else {
			return false;
		};

		if self.pending_query.is_some() || self.in_flight_query.is_some() {
			self.command_readback_pending = true;
			self.outcome_unknown_readback_generation = None;

			return false;
		}

		self.command_readback_pending = false;
		self.outcome_unknown_readback_generation = Some(generation);
		self.next_list_cursor = None;

		self.queue_list()
	}

	fn queue_query(&mut self, payload: QueryPayload, purpose: ConversationQueryPurpose) -> bool {
		let Some(generation) = self.session.as_ref().map(|session| session.generation) else {
			return false;
		};

		if !self.active || self.pending_query.is_some() || self.in_flight_query.is_some() {
			return false;
		}

		let Some(sequence) = self.next_query_sequence.checked_add(1) else {
			self.load = ConversationsLoadState::Refused;

			return false;
		};

		self.next_query_sequence = sequence;
		self.pending_query = Some(PendingQuery {
			envelope: QueryEnvelope {
				version: CURRENT_VERSION,
				query_id: QueryId::new(format!("gpui-conversations/{generation}/{sequence}"))
					.expect("bounded numeric Conversation query identity"),
				payload,
			},
			purpose,
		});

		true
	}

	fn route_list_query_result(
		&mut self,
		generation: u64,
		requested_after: Option<ConversationListCursor>,
		payload: &QueryResultPayload,
	) -> (ConversationRouteOutcome, bool) {
		match payload {
			QueryResultPayload::Conversations(ConversationListResult::Available(page)) => {
				if requested_after
					.as_ref()
					.is_some_and(|cursor| !self.seen_list_cursors.iter().any(|seen| seen == cursor))
				{
					self.next_list_cursor = None;

					self.list_accumulator.clear();

					self.load = ConversationsLoadState::Refused;

					return (ConversationRouteOutcome::Refused, false);
				}

				let Some(page_count) = self.list_pages_accepted.checked_add(1) else {
					self.next_list_cursor = None;

					self.list_accumulator.clear();

					self.load = ConversationsLoadState::Refused;

					return (ConversationRouteOutcome::Refused, false);
				};

				self.list_pages_accepted = page_count;

				self.accumulate_tasks(page.conversations.clone());

				match page.next_cursor.clone() {
					Some(next_cursor)
						if page_count >= MAX_LIST_PAGES
							|| self.seen_list_cursors.iter().any(|seen| seen == &next_cursor) =>
					{
						self.next_list_cursor = None;

						self.list_accumulator.clear();

						self.load = ConversationsLoadState::Refused;

						(ConversationRouteOutcome::Refused, false)
					},
					Some(next_cursor) => {
						self.seen_list_cursors.push(next_cursor.clone());

						self.next_list_cursor = Some(next_cursor);

						let query_queued = self.queue_list();

						(ConversationRouteOutcome::Fresh, query_queued)
					},
					None => {
						self.next_list_cursor = None;

						let tasks = mem::take(&mut self.list_accumulator);

						self.replace_tasks(tasks);

						self.load = ConversationsLoadState::Ready;

						if self.refresh_batch.as_ref().is_some_and(|batch| batch.reloading) {
							self.finish_refresh_batch();
						}
						if self.routing_successor_reconciliation.is_some()
							&& self.command == ConversationCommandState::OutcomeUnknown
							&& self.outcome_unknown_readback_generation == Some(generation)
						{
							let query_queued =
								self.queue_routing_successor_source_readback(generation);

							if query_queued {
								(ConversationRouteOutcome::Fresh, true)
							} else {
								self.load = ConversationsLoadState::Refused;

								(ConversationRouteOutcome::Refused, false)
							}
						} else {
							self.finish_outcome_unknown_readback(generation);

							(ConversationRouteOutcome::Fresh, false)
						}
					},
				}
			},
			QueryResultPayload::Conversations(ConversationListResult::Unavailable { .. }) => {
				self.next_list_cursor = None;

				self.list_accumulator.clear();

				self.load = ConversationsLoadState::Unavailable;

				self.finish_refresh_batch();

				(ConversationRouteOutcome::Fresh, false)
			},
			_ => {
				self.next_list_cursor = None;

				self.list_accumulator.clear();

				self.load = ConversationsLoadState::Refused;

				self.finish_refresh_batch();

				(ConversationRouteOutcome::Refused, false)
			},
		}
	}

	fn route_routing_successor_source_result(
		&mut self,
		generation: u64,
		reconciliation: RoutingSuccessorReconciliation,
		payload: &QueryResultPayload,
	) -> (ConversationRouteOutcome, bool) {
		match payload {
			QueryResultPayload::Conversation(ConversationResult::Available(source))
				if self.routing_successor_reconciliation_matches(generation, &reconciliation)
					&& source.conversation_id == reconciliation.source_conversation_id
					&& source.conversation_revision.0
						>= reconciliation.expected_source_revision.0 =>
			{
				self.upsert_task(source.clone());
				self.finish_routing_successor_reconciliation();

				(ConversationRouteOutcome::Fresh, false)
			},
			QueryResultPayload::Conversation(ConversationResult::RoutingSuccessorRedirect {
				source_conversation_id,
				source_conversation_revision,
				successor_conversation_id,
				successor_conversation_revision,
			}) if self.routing_successor_reconciliation_matches(generation, &reconciliation)
				&& source_conversation_id == &reconciliation.source_conversation_id
				&& reconciliation.expected_source_revision.0.checked_add(1)
					== Some(source_conversation_revision.0)
				&& successor_conversation_id != source_conversation_id
				&& successor_conversation_revision.0 > 0 =>
			{
				let query_queued = self.queue_routing_successor_projection_readback(
					generation,
					reconciliation,
					RoutingSuccessorBinding {
						conversation_id: successor_conversation_id.clone(),
						conversation_revision: *successor_conversation_revision,
					},
				);

				if query_queued {
					(ConversationRouteOutcome::Fresh, true)
				} else {
					self.load = ConversationsLoadState::Refused;

					(ConversationRouteOutcome::Refused, false)
				}
			},
			QueryResultPayload::Conversation(ConversationResult::Unavailable { .. }) => {
				self.load = ConversationsLoadState::Unavailable;

				(ConversationRouteOutcome::Fresh, false)
			},
			_ => {
				self.load = ConversationsLoadState::Refused;

				(ConversationRouteOutcome::Refused, false)
			},
		}
	}

	fn route_routing_successor_projection_result(
		&mut self,
		generation: u64,
		reconciliation: RoutingSuccessorReconciliation,
		successor: RoutingSuccessorBinding,
		payload: &QueryResultPayload,
	) -> (ConversationRouteOutcome, bool) {
		match payload {
			QueryResultPayload::Conversation(ConversationResult::Available(projection))
				if self.routing_successor_reconciliation_matches(generation, &reconciliation)
					&& projection.conversation_id == successor.conversation_id
					&& projection.conversation_revision.0 >= successor.conversation_revision.0 =>
			{
				self.apply_routing_successor_transition(
					&reconciliation.source_conversation_id,
					projection.clone(),
				);
				self.finish_routing_successor_reconciliation();

				(ConversationRouteOutcome::Fresh, false)
			},
			QueryResultPayload::Conversation(ConversationResult::Unavailable { .. }) => {
				self.load = ConversationsLoadState::Unavailable;

				(ConversationRouteOutcome::Fresh, false)
			},
			_ => {
				self.load = ConversationsLoadState::Refused;

				(ConversationRouteOutcome::Refused, false)
			},
		}
	}

	fn selected_task(&self) -> Option<&ConversationSummary> {
		let selected = self.selected.as_ref()?;

		self.tasks.iter().find(|task| &task.conversation_id == selected)
	}

	fn advance_refresh_batch(&mut self, archived: bool, failed: bool) -> bool {
		let Some(mut batch) = self.refresh_batch.take() else {
			return false;
		};

		batch.completed = batch.completed.saturating_add(1);
		batch.archived = batch.archived.saturating_add(usize::from(archived));
		batch.failed = batch.failed.saturating_add(usize::from(failed));
		self.refresh = ConversationRefreshState::Refreshing {
			completed: batch.completed,
			total: batch.total,
			archived: batch.archived,
			failed: batch.failed,
		};

		if let Some(next) = batch.remaining.pop_front() {
			self.pending_command = Some(next);
			self.command = ConversationCommandState::Sending;
			self.refresh_batch = Some(batch);

			return true;
		}

		self.command = ConversationCommandState::Idle;
		batch.reloading = true;
		self.refresh_batch = Some(batch);
		self.next_list_cursor = None;

		let queued = self.queue_list();

		if !queued {
			self.finish_refresh_batch();
		}

		queued
	}

	fn finish_refresh_batch(&mut self) {
		let Some(batch) = self.refresh_batch.take() else {
			return;
		};

		self.refresh = ConversationRefreshState::Complete {
			checked: batch.completed,
			archived: batch.archived,
			failed: batch.failed,
		};
	}

	fn cancel_refresh_batch(&mut self) {
		let Some(batch) = self.refresh_batch.take() else {
			return;
		};

		self.pending_command = None;
		self.refresh = ConversationRefreshState::Stopped {
			checked: batch.completed,
			total: batch.total,
			archived: batch.archived,
			failed: batch.failed,
		};
	}

	fn replace_tasks(&mut self, mut tasks: Vec<ConversationSummary>) {
		if self.tasks != tasks {
			self.delivery.control_readbacks.clear();
		}

		let prior_selection = self.selected.clone().or_else(|| self.requested_selection.clone());

		for task in &mut tasks {
			let Some(existing) =
				self.tasks.iter().find(|existing| existing.conversation_id == task.conversation_id)
			else {
				continue;
			};

			if !task_can_replace(existing, task) {
				*task = existing.clone();
			}
		}

		if let Some(requested) = self.requested_selection.as_ref()
			&& tasks.iter().any(|task| &task.conversation_id == requested)
		{
			self.selected = self.requested_selection.take();
		}

		let selected_is_present = self
			.selected
			.as_ref()
			.is_some_and(|selected| tasks.iter().any(|task| &task.conversation_id == selected));
		let preserves_unknown_successor_source =
			self.routing_successor_reconciliation.as_ref().is_some_and(|reconciliation| {
				self.selected.as_ref() == Some(&reconciliation.source_conversation_id)
			});

		if !selected_is_present && !preserves_unknown_successor_source {
			self.selected = if self.selection_suppressed {
				None
			} else {
				tasks.first().map(|task| task.conversation_id.clone())
			};
		}
		if prior_selection != self.selected.clone().or_else(|| self.requested_selection.clone()) {
			self.creation_intent = Default::default();
			self.execution_source = None;

			self.clear_catalog();
		}

		self.tasks = tasks;
	}

	fn accumulate_tasks(&mut self, tasks: Vec<ConversationSummary>) {
		for task in tasks {
			if let Some(existing) = self
				.list_accumulator
				.iter_mut()
				.find(|existing| existing.conversation_id == task.conversation_id)
			{
				if task_can_replace(existing, &task) {
					*existing = task;
				}
			} else {
				self.list_accumulator.push(task);
			}
		}
	}

	fn upsert_task(&mut self, task: ConversationSummary) {
		let requested = self.requested_selection.as_ref() == Some(&task.conversation_id);

		if let Some(existing) =
			self.tasks.iter_mut().find(|existing| existing.conversation_id == task.conversation_id)
		{
			if task_can_replace(existing, &task) {
				*existing = task;
			}
		} else {
			self.tasks.insert(0, task.clone());

			if self.selected.is_none() && !self.selection_suppressed {
				self.selected = Some(task.conversation_id);
			}
		}

		if requested {
			self.selected = self.requested_selection.take();
			self.selection_suppressed = false;
		}
	}

	fn apply_routing_successor_transition(
		&mut self,
		source_conversation_id: &EntityId,
		successor: ConversationSummary,
	) {
		let successor_conversation_id = successor.conversation_id.clone();

		self.tasks.retain(|task| &task.conversation_id != source_conversation_id);
		self.upsert_task(successor);

		self.selected = Some(successor_conversation_id);
		self.selection_suppressed = false;
	}

	fn remove_task(&mut self, conversation_id: &EntityId) {
		self.tasks.retain(|task| &task.conversation_id != conversation_id);
		self.live_deltas.retain(|delta| &delta.conversation_id != conversation_id);

		self.live_delta_bytes =
			self.live_deltas.iter().map(|delta| delta.text.as_str().len()).sum();

		if self.selected.as_ref() == Some(conversation_id) {
			// Never retarget an unsent composer draft to a different provider thread.
			self.selected = None;
			self.selection_suppressed = true;
		}
	}

	fn push_delta(&mut self, delta: ConversationLiveDelta) {
		self.live_delta_bytes = self.live_delta_bytes.saturating_add(delta.text.as_str().len());

		self.live_deltas.push_back(delta);

		while self.live_deltas.len() > MAX_LIVE_DELTAS
			|| self.live_delta_bytes > MAX_LIVE_DELTA_BYTES
		{
			let Some(removed) = self.live_deltas.pop_front() else {
				break;
			};

			self.live_delta_bytes =
				self.live_delta_bytes.saturating_sub(removed.text.as_str().len());
		}
	}

	fn latch_in_flight_outcome_unknown(&mut self) {
		if let Some(command) = self.in_flight_command.take() {
			if !self.delivery.unconfirmed.contains(&command.envelope) {
				self.delivery.unconfirmed.push(command.envelope);
			}

			self.pending_command = None;
			self.command = ConversationCommandState::OutcomeUnknown;
		}
	}

	fn finish_outcome_unknown_readback(&mut self, generation: u64) {
		if self.routing_successor_reconciliation.is_none()
			&& self.outcome_unknown_readback_generation.take() == Some(generation)
			&& self.command == ConversationCommandState::OutcomeUnknown
			&& self.pending_command.is_none()
			&& self.in_flight_command.is_none()
			&& !self.delivery.unconfirmed.iter().any(|command| {
				matches!(
					command.payload,
					CommandPayload::CreateConversation { .. }
						| CommandPayload::SubmitConversationTurn { .. }
						| CommandPayload::ResumeConversationRouting { .. }
						| CommandPayload::ResumeConversationEstablishment { .. }
						| CommandPayload::CreateConversationRoutingSuccessor { .. }
				)
			}) {
			self.command = ConversationCommandState::Idle;
		}
	}

	fn routing_successor_reconciliation_matches(
		&self,
		generation: u64,
		reconciliation: &RoutingSuccessorReconciliation,
	) -> bool {
		self.command == ConversationCommandState::OutcomeUnknown
			&& self.pending_command.is_none()
			&& self.in_flight_command.is_none()
			&& self.outcome_unknown_readback_generation == Some(generation)
			&& self.routing_successor_reconciliation.as_ref() == Some(reconciliation)
	}

	fn finish_routing_successor_reconciliation(&mut self) {
		self.routing_successor_reconciliation = None;
		self.outcome_unknown_readback_generation = None;
		self.command = if self.delivery.unconfirmed.is_empty() {
			ConversationCommandState::Idle
		} else {
			ConversationCommandState::OutcomeUnknown
		};
	}

	fn snapshot(&self) -> ConversationsSnapshot {
		let command_conversation_id =
			if !self.command_feedback_visible || self.refresh_batch.is_some() {
				None
			} else {
				self.pending_command
					.as_ref()
					.map(|command| command_conversation_id(&command.envelope.payload))
					.or_else(|| {
						self.in_flight_command
							.as_ref()
							.map(|command| command_conversation_id(&command.envelope.payload))
					})
					.or_else(|| {
						matches!(self.command, ConversationCommandState::OutcomeUnknown)
							.then(|| self.selected.clone())
							.flatten()
					})
			};

		ConversationsSnapshot {
			model_review_message: match &self.catalog_source {
				Some(CatalogSource::Review { message, .. }) if self.current_catalog().is_some() =>
					Some(message.as_str().to_owned()),
				_ => None,
			},
			catalog: self.current_catalog().cloned(),
			initial_defaults_ready: self.creation_ready(),
			model_settings_ready: self.ordinary_execution_ready(),
			load: self.load,
			command: self.command,
			command_conversation_id,
			submission_result_generation: self.submission_result_generation,
			last_submission_accepted: self.last_submission_accepted,
			refresh: self.refresh,
			tasks: self.tasks.clone(),
			selected: self.selected.clone(),
			live_deltas: self.live_deltas.iter().cloned().collect(),
			can_submit: ((self.selected.is_some()
				&& (self.ordinary_execution_ready()
					|| self.selected_task().is_some_and(|task| {
						task.state == ConversationState::ModelSettingsReviewRequired
					})))
				|| (self.selected.is_none()
					&& self.requested_selection.is_none()
					&& self.creation_ready()))
				&& self.session.is_some()
				&& self.refresh_batch.is_none()
				&& self.pending_command.is_none()
				&& self.in_flight_command.is_none()
				&& self.command != ConversationCommandState::OutcomeUnknown,
			execution: self.execution.clone(),
		}
	}
}

struct PendingCommand {
	envelope: CommandEnvelope,
	select_after_acceptance: Option<EntityId>,
}

struct RefreshBatch {
	remaining: VecDeque<PendingCommand>,
	completed: usize,
	total: usize,
	archived: usize,
	failed: usize,
	reloading: bool,
}

struct PendingQuery {
	envelope: QueryEnvelope,
	purpose: ConversationQueryPurpose,
}

struct InFlightCommand {
	envelope: CommandEnvelope,
	binding: SessionBinding,
	select_after_acceptance: Option<EntityId>,
}

struct InFlightQuery {
	query_id: QueryId,
	binding: SessionBinding,
	purpose: ConversationQueryPurpose,
}

#[derive(Clone, Debug, Eq, PartialEq)]
struct RoutingSuccessorReconciliation {
	source_conversation_id: EntityId,
	expected_source_revision: EntityRevision,
}
impl RoutingSuccessorReconciliation {
	fn from_command(command: &CommandEnvelope) -> Option<Self> {
		let CommandPayload::CreateConversationRoutingSuccessor { conversation_id } =
			&command.payload
		else {
			return None;
		};
		let expected_source_revision =
			command.expected_revision.filter(|revision| revision.0 > 0)?;

		Some(Self { source_conversation_id: conversation_id.clone(), expected_source_revision })
	}
}

#[derive(Clone, Debug, Eq, PartialEq)]
struct RoutingSuccessorBinding {
	conversation_id: EntityId,
	conversation_revision: EntityRevision,
}

struct CommandIdentity {
	client_command_id: ClientCommandId,
	idempotency_key: IdempotencyKey,
	correlation_id: CorrelationId,
}

/// Finite list/readback state. The daemon-owned product store remains authoritative.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum ConversationsLoadState {
	NeverRequested,
	Loading,
	Ready,
	Offline,
	Unavailable,
	Refused,
}

/// Finite state for the one possibly side-effecting command owned by the destination.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum ConversationCommandState {
	Idle,
	Sending,
	AwaitingResult,
	Accepted,
	ManualRecovery(ConversationRecoveryAction),
	OutcomeUnknown,
	Refused,
}

/// Bounded progress for an explicit sidebar-wide provider reconciliation.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum ConversationRefreshState {
	Idle,
	Refreshing { completed: usize, total: usize, archived: usize, failed: usize },
	Complete { checked: usize, archived: usize, failed: usize },
	Stopped { checked: usize, total: usize, archived: usize, failed: usize },
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum ConversationInputError {
	Offline,
	Busy,
	InvalidMessage,
	NoSelection,
	NotReady,
	NotInterruptible,
	IdentityUnavailable,
	WorkingDirectoryUnavailable,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum ConversationRouteOutcome {
	Fresh,
	Unmatched,
	Refused,
}

/// Exactly one query or command reserved for one retained-session generation.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) enum ConversationDispatch {
	Query(QueryEnvelope),
	Command(CommandEnvelope),
}
impl ConversationDispatch {
	pub(crate) fn query(&self) -> Option<&QueryEnvelope> {
		match self {
			Self::Query(envelope) => Some(envelope),
			Self::Command(_) => None,
		}
	}

	pub(crate) fn command(&self) -> Option<&CommandEnvelope> {
		match self {
			Self::Command(envelope) => Some(envelope),
			Self::Query(_) => None,
		}
	}
}

#[derive(Clone, Debug, Eq, PartialEq)]
enum CatalogSource {
	Review {
		task: Box<ConversationSummary>,
		source: decodex_protocol::InitialModelSource,
		message: HistoryText,
	},
	Conversation(Box<ConversationSummary>),
	Initial {
		account_id: EntityId,
		account_revision: i64,
	},
}

#[derive(Clone, Debug, Eq, PartialEq)]
enum ConversationQueryPurpose {
	ReviewCatalog {
		epoch: u64,
		source: Box<ConversationSummary>,
	},
	ControlState {
		command: Box<CommandEnvelope>,
		source: Option<Box<ConversationSummary>>,
	},
	ModelSettings {
		epoch: u64,
		source: Box<ConversationSummary>,
	},
	TurnOutcome {
		command: Box<CommandEnvelope>,
	},
	CreationReceipt {
		command: Box<CommandEnvelope>,
	},
	InitialCatalog {
		epoch: u64,
		working_directory: ConversationWorkingDirectory,
	},

	Catalog {
		conversation_id: EntityId,
		epoch: u64,
		source: Box<ConversationSummary>,
	},
	List {
		after: Option<ConversationListCursor>,
	},
	RoutingSuccessorSource {
		reconciliation: RoutingSuccessorReconciliation,
	},
	RoutingSuccessorProjection {
		reconciliation: RoutingSuccessorReconciliation,
		successor: RoutingSuccessorBinding,
	},
}

fn accepted_result_task(
	in_flight: &InFlightCommand,
	result: &CommandResultEnvelope,
) -> Option<ConversationSummary> {
	if let (
		CommandPayload::CreateConversationRoutingSuccessor { conversation_id },
		Some(ResultPayload::ConversationRoutingSuccessorAccepted {
			source_conversation_id,
			source_conversation_revision,
			successor,
		}),
	) = (&in_flight.envelope.payload, result.payload.as_ref())
	{
		return (source_conversation_id == conversation_id
			&& in_flight.envelope.expected_revision?.0.checked_add(1)
				== Some(source_conversation_revision.0)
			&& successor.conversation_id != *conversation_id
			&& result.entity_revision == Some(successor.conversation_revision))
		.then(|| successor.clone());
	}

	let conversation = match (&in_flight.envelope.payload, result.payload.as_ref()) {
		(
			CommandPayload::CreateConversation { .. }
			| CommandPayload::ReviewConversationModelSettings { .. }
			| CommandPayload::ResumeConversationRouting { .. }
			| CommandPayload::ResumeConversationEstablishment { .. }
			| CommandPayload::SubmitConversationTurn { .. }
			| CommandPayload::RefreshConversation { .. },
			Some(ResultPayload::ConversationAccepted { conversation }),
		) => conversation,
		(
			CommandPayload::InterruptConversation { .. },
			Some(ResultPayload::ConversationInterruptAccepted { conversation }),
		) => conversation,
		_ => return None,
	};
	let expected_conversation = command_conversation_id(&in_flight.envelope.payload);

	if conversation.conversation_id != expected_conversation
		|| conversation.conversation_revision.0 == 0
		|| result.entity_revision != Some(conversation.conversation_revision)
	{
		return None;
	}

	Some(conversation.clone())
}

fn accepted_archive_result(
	in_flight: &InFlightCommand,
	result: &CommandResultEnvelope,
) -> Option<EntityId> {
	let command_conversation = match &in_flight.envelope.payload {
		CommandPayload::ArchiveConversation { conversation_id }
		| CommandPayload::RefreshConversation { conversation_id } => conversation_id,
		_ => return None,
	};
	let Some(ResultPayload::ConversationArchived { conversation_id, conversation_revision }) =
		result.payload.as_ref()
	else {
		return None;
	};

	(command_conversation == conversation_id
		&& in_flight.envelope.expected_revision?.0.checked_add(1) == Some(conversation_revision.0)
		&& result.entity_revision == Some(*conversation_revision))
	.then(|| conversation_id.clone())
}

fn pending_command(
	payload: CommandPayload,
	expected_revision: Option<EntityRevision>,
	select_after_acceptance: Option<EntityId>,
) -> Result<PendingCommand, ConversationInputError> {
	let identity = command_identity()?;

	Ok(PendingCommand {
		envelope: CommandEnvelope {
			version: CURRENT_VERSION,
			client_command_id: identity.client_command_id,
			idempotency_key: identity.idempotency_key,
			expected_revision,
			correlation_id: identity.correlation_id,
			causation_id: None::<CausationId>,
			payload,
		},
		select_after_acceptance,
	})
}

fn command_identity() -> Result<CommandIdentity, ConversationInputError> {
	let value = canonical_uuid_v4()?;

	Ok(CommandIdentity {
		client_command_id: ClientCommandId::new(format!("gpui/{value}"))
			.expect("canonical command identity is bounded"),
		idempotency_key: IdempotencyKey::new(format!("conversation/{value}"))
			.expect("canonical idempotency key is bounded"),
		correlation_id: CorrelationId::new(value)
			.expect("canonical correlation identity is bounded"),
	})
}

fn entity_id() -> Result<EntityId, ConversationInputError> {
	EntityId::new(canonical_uuid_v4()?).map_err(|_| ConversationInputError::IdentityUnavailable)
}

fn canonical_uuid_v4() -> Result<String, ConversationInputError> {
	let sequence = NEXT_ID.fetch_add(1, Ordering::Relaxed);
	let nanos = SystemTime::now()
		.duration_since(UNIX_EPOCH)
		.map_err(|_| ConversationInputError::IdentityUnavailable)?
		.as_nanos();
	let mut digest = Sha256::new();

	digest.update(process::id().to_be_bytes());
	digest.update(nanos.to_be_bytes());
	digest.update(sequence.to_be_bytes());

	let mut bytes: [u8; 16] =
		digest.finalize()[..16].try_into().expect("SHA-256 always contains sixteen identity bytes");

	bytes[6] = (bytes[6] & 0x0f) | 0x40;
	bytes[8] = (bytes[8] & 0x3f) | 0x80;

	Ok(format!(
		"{:02x}{:02x}{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}",
		bytes[0],
		bytes[1],
		bytes[2],
		bytes[3],
		bytes[4],
		bytes[5],
		bytes[6],
		bytes[7],
		bytes[8],
		bytes[9],
		bytes[10],
		bytes[11],
		bytes[12],
		bytes[13],
		bytes[14],
		bytes[15],
	))
}

fn message_text(value: &str) -> Result<HistoryText, ConversationInputError> {
	if value.trim().is_empty() {
		return Err(ConversationInputError::InvalidMessage);
	}

	HistoryText::new(value).map_err(|_| ConversationInputError::InvalidMessage)
}

fn command_conversation_id(payload: &CommandPayload) -> EntityId {
	match payload {
		CommandPayload::CreateConversation { conversation_id, .. }
		| CommandPayload::ReviewConversationModelSettings { conversation_id, .. }
		| CommandPayload::ResumeConversationRouting { conversation_id }
		| CommandPayload::CreateConversationRoutingSuccessor { conversation_id }
		| CommandPayload::ResumeConversationEstablishment { conversation_id }
		| CommandPayload::SubmitConversationTurn { conversation_id, .. }
		| CommandPayload::RefreshConversation { conversation_id }
		| CommandPayload::ArchiveConversation { conversation_id }
		| CommandPayload::InterruptConversation { conversation_id, .. } => conversation_id.clone(),
		_ => unreachable!("Conversations queues only ordinary Conversation commands"),
	}
}

fn production_working_directory(
	configured: Option<String>,
	home: Option<String>,
) -> Option<ConversationWorkingDirectory> {
	match configured {
		Some(configured) => ConversationWorkingDirectory::new(configured).ok(),
		None => home.and_then(|home| ConversationWorkingDirectory::new(home).ok()),
	}
}

fn task_accepts_turn(task: &ConversationSummary) -> bool {
	task.state == ConversationState::Ready
}

fn task_needs_reconciliation(task: &ConversationSummary) -> bool {
	matches!(
		task.state,
		ConversationState::Ready | ConversationState::Running | ConversationState::OutcomeUnknown
	) || task_has_safe_stale_reconciliation(task)
}

fn task_has_safe_stale_reconciliation(task: &ConversationSummary) -> bool {
	matches!(
		(task.state, task.recovery_action),
		(ConversationState::Establishing, Some(ConversationRecoveryAction::ResumeEstablishment),)
			| (
				ConversationState::ManualRecovery,
				Some(
					ConversationRecoveryAction::ResolvePriorActiveTurn
						| ConversationRecoveryAction::SelectWorkingDirectory
						| ConversationRecoveryAction::RestoreArchivedThread
						| ConversationRecoveryAction::WaitForThreadClose
						| ConversationRecoveryAction::ReviewSandboxConfiguration
						| ConversationRecoveryAction::ReviewCodexConfiguration
						| ConversationRecoveryAction::StartNewConversation,
				),
			)
	)
}

fn is_submission_command(payload: &CommandPayload) -> bool {
	matches!(
		payload,
		CommandPayload::CreateConversation { .. } | CommandPayload::SubmitConversationTurn { .. }
	)
}

fn task_recovery_command(task: &ConversationSummary) -> Option<CommandPayload> {
	let conversation_id = task.conversation_id.clone();

	match (task.state, task.recovery_action) {
		(ConversationState::RoutingPending, Some(ConversationRecoveryAction::ResumeRouting)) =>
			Some(CommandPayload::ResumeConversationRouting { conversation_id }),
		(
			ConversationState::EstablishmentPending | ConversationState::Establishing,
			Some(ConversationRecoveryAction::ResumeEstablishment),
		) => Some(CommandPayload::ResumeConversationEstablishment { conversation_id }),
		(
			ConversationState::QuotaExhausted | ConversationState::NoRoute,
			Some(ConversationRecoveryAction::CreateRoutingSuccessor),
		) => Some(CommandPayload::CreateConversationRoutingSuccessor { conversation_id }),
		_ => None,
	}
}

fn task_can_replace(existing: &ConversationSummary, task: &ConversationSummary) -> bool {
	task.projection_updated_at_micros > existing.projection_updated_at_micros
		|| task.projection_updated_at_micros == existing.projection_updated_at_micros
			&& task == existing
}

#[cfg(test)]
pub(crate) mod tests {
	use crate::conversations::{
		self, Arc, CURRENT_VERSION, CatalogSource, CommandEnvelope, CommandError, CommandOutcome,
		CommandPayload, CommandReceipt, CommandResultEnvelope, ConversationCommandState,
		ConversationDispatch, ConversationExecutionSettings, ConversationInputError,
		ConversationListCursor, ConversationListResult, ConversationLiveDelta, ConversationModel,
		ConversationReasoningEffort, ConversationRecoveryAction, ConversationRefreshState,
		ConversationResult, ConversationRouteOutcome, ConversationState, ConversationSummary,
		ConversationWorkingDirectory, Conversations, ConversationsInner, ConversationsLoadState,
		EntityId, EventEnvelope, EventPayload, HistoryText, IdempotencyKey, MAX_LIVE_DELTA_BYTES,
		Mutex, Notify, QueryEnvelope, QueryPayload, QueryResultEnvelope, QueryResultPayload,
		ReceiptDisposition, ResultPayload, ServerId, State, creation_defaults_tests,
	};
	use decodex_protocol::{ConversationListPage, EntityRevision};

	pub(crate) fn recorded_turn_fixture(
		outcome: decodex_protocol::ConversationTurnOutcomeState,
	) -> (Conversations, ServerId, CommandEnvelope) {
		let (source, server, _) = connected_conversations();

		source.submit("Original message").expect("submit");

		let original = dispatched_command(&source, &server);

		source.session_ended(1);

		let draft = source.ordinary_draft("Original message").expect("draft");
		let (restored, server, _) = connected_conversations();

		assert!(restored.restore_ordinary_draft(&draft));

		reply_recorded_turn(&restored, &server, &original, outcome);

		(restored, server, original)
	}

	pub(crate) fn reply_recorded_turn(
		restored: &Conversations,
		server: &ServerId,
		original: &CommandEnvelope,
		outcome: decodex_protocol::ConversationTurnOutcomeState,
	) {
		restored.lock().pending_query = None;

		assert!(restored.check_ordinary_turn(original));

		let dispatch = restored.try_take_dispatch(1, server).expect("query");
		let query = dispatch.query().expect("read only");
		let CommandPayload::SubmitConversationTurn { conversation_id, turn_id, .. } =
			&original.payload
		else {
			panic!("turn")
		};

		assert_eq!(
			restored.route_query_result(
				1,
				server,
				&QueryResultEnvelope {
					version: CURRENT_VERSION,
					query_id: query.query_id.clone(),
					server_id: server.clone(),
					payload: QueryResultPayload::ConversationTurnOutcome(
						decodex_protocol::ConversationTurnOutcomeResult::Observed {
							conversation_id: conversation_id.clone(),
							turn_id: turn_id.clone(),
							outcome
						}
					),
				}
			),
			ConversationRouteOutcome::Fresh
		);
	}

	pub(crate) fn recorded_archive_fixture() -> (Conversations, ServerId, CommandEnvelope) {
		let (source, server, _) = connected_conversations();

		source.archive_selected().expect("archive");

		let original = dispatched_command(&source, &server);

		source.session_ended(1);

		let draft = source.ordinary_draft("Preserved draft").expect("draft");
		let (restored, server, _) = connected_conversations();

		assert!(restored.restore_ordinary_draft(&draft));

		restored.lock().pending_query = None;

		(restored, server, original)
	}

	pub(crate) fn recorded_routing_fixture(
		kind: usize,
	) -> (Conversations, ServerId, CommandEnvelope) {
		let (source, server, _) = connected_conversations();
		let (state, action) = match kind {
			0 => (ConversationState::RoutingPending, ConversationRecoveryAction::ResumeRouting),
			1 => (
				ConversationState::EstablishmentPending,
				ConversationRecoveryAction::ResumeEstablishment,
			),
			_ => (ConversationState::NoRoute, ConversationRecoveryAction::CreateRoutingSuccessor),
		};
		let id = EntityId::new(format!("00000000-0000-4000-8000-00000000010{kind}")).expect("id");
		let task = conversation_summary(
			id.clone(),
			EntityRevision(1),
			1,
			None,
			None,
			state,
			None,
			Some(action),
		)
		.expect("routing projection");

		{
			let mut state = source.lock();

			state.tasks = vec![task];
			state.selected = Some(id);
		}

		source.recover_selected().expect("recovery command");

		let original = dispatched_command(&source, &server);

		source.session_ended(1);

		let draft = source.ordinary_draft("Preserved source text").expect("draft");
		let (restored, server, _) = connected_conversations();

		assert!(restored.restore_ordinary_draft(&draft));

		restored.lock().pending_query = None;

		(restored, server, original)
	}

	pub(crate) fn reply_routing_check(
		controller: &Conversations,
		server: &ServerId,
		original: &CommandEnvelope,
	) {
		let dispatch = controller.try_take_dispatch(1, server).expect("check query");
		let query = dispatch.query().expect("read only");
		let target = conversations::command_conversation_id(&original.payload);

		assert_eq!(
			query.payload,
			QueryPayload::GetConversation { conversation_id: target.clone() }
		);

		let result = if matches!(
			original.payload,
			CommandPayload::CreateConversationRoutingSuccessor { .. }
		) {
			ConversationResult::RoutingSuccessorRedirect {
				source_conversation_id: target.clone(),
				source_conversation_revision: EntityRevision(2),
				successor_conversation_id: EntityId::new("00000000-0000-4000-8000-000000000199")
					.expect("successor"),
				successor_conversation_revision: EntityRevision(3),
			}
		} else {
			let mut ready = connected_conversations().2;

			ready.conversation_id = target.clone();
			ready.conversation_revision = EntityRevision(2);

			ConversationResult::Available(ready)
		};

		assert_eq!(
			controller.route_query_result(
				1,
				server,
				&QueryResultEnvelope {
					version: CURRENT_VERSION,
					query_id: query.query_id.clone(),
					server_id: server.clone(),
					payload: QueryResultPayload::Conversation(result),
				}
			),
			ConversationRouteOutcome::Fresh
		);
	}

	pub(crate) fn prepare_control_check(controller: &Conversations) {
		controller.lock().pending_query = None;
	}

	pub(crate) fn reply_archive_check(
		controller: &Conversations,
		server: &ServerId,
		original: &CommandEnvelope,
	) {
		let dispatch = controller.try_take_dispatch(1, server).expect("check query");
		let query = dispatch.query().expect("read-only control check");
		let CommandPayload::ArchiveConversation { conversation_id } = &original.payload else {
			panic!("archive command")
		};

		assert_eq!(
			query.payload,
			QueryPayload::GetConversation { conversation_id: conversation_id.clone() }
		);
		assert_eq!(
			controller.route_query_result(
				1,
				server,
				&QueryResultEnvelope {
					version: CURRENT_VERSION,
					query_id: query.query_id.clone(),
					server_id: server.clone(),
					payload: QueryResultPayload::Conversation(ConversationResult::Archived {
						conversation_id: conversation_id.clone(),
						conversation_revision: EntityRevision(
							original.expected_revision.expect("revision").0 + 1
						),
					}),
				}
			),
			ConversationRouteOutcome::Fresh
		);
	}

	pub(crate) fn connected_conversations() -> (Conversations, ServerId, ConversationSummary) {
		let conversations = Conversations {
			inner: Arc::new(ConversationsInner {
				state: Mutex::new(State::new()),
				notify: Notify::new(),
				working_directory: Some(
					ConversationWorkingDirectory::new("/tmp")
						.expect("test working directory is valid"),
				),
			}),
		};
		let server_id = ServerId::new("conversation-test-server").expect("test server ID is valid");
		let conversation_id =
			EntityId::new("00000000-0000-4000-8000-000000000001").expect("test ID is valid");
		let task = conversation_summary(
			conversation_id.clone(),
			EntityRevision(1),
			1,
			Some(
				EntityId::new("00000000-0000-4000-8000-000000000002")
					.expect("test session ID is valid"),
			),
			Some(EntityRevision(1)),
			ConversationState::Ready,
			None,
			None,
		)
		.expect("test Conversation is valid");

		conversations.activate();
		conversations.bind_session(1, server_id.clone());

		{
			let mut state = conversations.lock();

			state.tasks = vec![task.clone()];
			state.selected = Some(conversation_id.clone());
			state.execution_choice_owner = Some(conversation_id.clone());
			state.creation_intent = decodex_protocol::DesktopCreationIntent {
				model: true,
				reasoning: true,
				service_tier: true,
			};
			state.selection_suppressed = false;
		}

		(conversations, server_id, task)
	}

	pub(super) fn seed_execution_catalog(conversations: &Conversations) {
		let mut state = conversations.lock();
		let source = state.selected_task().expect("selected fixture conversation").clone();
		state.catalog = Some(
			["gpt-5.6-sol", "gpt-5.6-terra"]
				.into_iter()
				.map(|id| decodex_protocol::AgentModelDto {
					model: ConversationModel::new(id).unwrap(),
					name: id.into(),
					efforts: vec![
						ConversationReasoningEffort::Low,
						ConversationReasoningEffort::Medium,
						ConversationReasoningEffort::High,
						ConversationReasoningEffort::XHigh,
						ConversationReasoningEffort::Max,
						ConversationReasoningEffort::Ultra,
					],
					default_effort: Some(ConversationReasoningEffort::High),
					supports_fast: true,
					service_tiers: vec![decodex_protocol::AgentServiceTierDto {
						id: decodex_protocol::ServiceTier::priority(),
						name: "Fast".into(),
						description: String::new(),
					}],
					default_service_tier: None,
					available_cyber_programs: None,
					specialty: None,
					supports_images: true,
					availability: None,
					upgrade: None,
				})
				.collect(),
		);
		state.catalog_source = Some(CatalogSource::Conversation(Box::new(source)));
	}

	#[test]
	fn missing_catalog_does_not_cycle_through_fixed_models_or_efforts() {
		let (conversations, _, _) = connected_conversations();
		let before = conversations.snapshot().execution;
		conversations.cycle_model();
		conversations.cycle_reasoning_effort();
		assert_eq!(conversations.snapshot().execution, before);
	}

	pub(crate) fn recorded_creation_fixture(
		text: &str,
	) -> (Conversations, ServerId, CommandEnvelope) {
		let (source, server, _) = connected_conversations();

		source.create("Original creation input").expect("creation");

		let original = dispatched_command(&source, &server);

		source.session_ended(1);

		let mut draft = source.ordinary_draft(text).expect("draft");

		draft.composer.conversation_id = None;

		let (restored, server, _) = connected_conversations();

		restored.require_saved_dispatch();

		assert!(restored.restore_ordinary_draft(&draft));

		restored.lock().pending_query = None;

		assert!(restored.check_ordinary_creation(&original));

		let dispatch = restored.try_take_dispatch(1, &server).expect("query");
		let query = dispatch.query().expect("read query");
		let CommandPayload::CreateConversation { conversation_id, .. } = &original.payload else {
			panic!("creation")
		};
		let result = QueryResultEnvelope {
			version: CURRENT_VERSION,
			server_id: server.clone(),
			query_id: query.query_id.clone(),
			payload: QueryResultPayload::ConversationCreationReceipt(
				decodex_protocol::ConversationCreationReceiptResult::Recorded {
					conversation_id: conversation_id.clone(),
					creation_revision: EntityRevision(1),
				},
			),
		};

		assert_eq!(
			restored.route_query_result(1, &server, &result),
			ConversationRouteOutcome::Fresh
		);

		(restored, server, original)
	}

	pub(crate) fn take_ready_command(
		conversations: &Conversations,
		server_id: &ServerId,
	) -> Option<CommandEnvelope> {
		conversations
			.try_take_dispatch(1, server_id)
			.and_then(|dispatch| dispatch.command().cloned())
	}

	pub(crate) fn dispatched_command(
		conversations: &Conversations,
		server_id: &ServerId,
	) -> CommandEnvelope {
		conversations.try_take_dispatch(1, server_id).unwrap().command().unwrap().clone()
	}

	pub(crate) fn reply_native_model_settings(conversations: &Conversations, server: &ServerId) {
		conversations.lock().pending_query = None;

		conversations.ensure_model_settings();

		let dispatch = conversations.try_take_dispatch(1, server).expect("settings query");
		let query = dispatch.query().expect("read-only query");

		assert!(matches!(query.payload, QueryPayload::GetConversationModelSettings { .. }));

		let reply = QueryResultEnvelope {
			version: CURRENT_VERSION,
			server_id: server.clone(),
			query_id: query.query_id.clone(),
			payload: QueryResultPayload::ConversationModelSettings(
				decodex_protocol::ConversationModelSettingsResult::Available {
					model_provider: Some("native-provider".into()),
					model: Some(ConversationModel::new("new-native-model").expect("model")),
					reasoning_effort: Some(ConversationReasoningEffort::Low),
					requested_service_tier: None,
				},
			),
		};

		assert_eq!(
			conversations.route_query_result(1, server, &reply),
			ConversationRouteOutcome::Fresh
		);
	}

	pub(crate) fn take_fixture_dispatch(
		conversations: &Conversations,
		server: &ServerId,
	) -> Option<ConversationDispatch> {
		conversations.try_take_dispatch(1, server)
	}

	pub(crate) fn model_review_fixture()
	-> (Conversations, ServerId, decodex_protocol::ConversationModelReview) {
		let (conversations, server_id, original) = catalog_conversations();
		let snapshot = conversations.snapshot();
		let task = conversation_summary(
			original.conversation_id,
			EntityRevision(1),
			2,
			None,
			None,
			ConversationState::ModelSettingsReviewRequired,
			None,
			Some(ConversationRecoveryAction::ReviewModelSettings),
		)
		.expect("review task");

		{
			let mut state = conversations.lock();

			state.tasks = vec![task.clone()];

			state.clear_catalog();
		}

		let review = decodex_protocol::ConversationModelReview {
			conversation_id: task.conversation_id,
			conversation_revision: task.conversation_revision,
			message: HistoryText::new("Original request awaiting model review")
				.expect("saved request"),
			execution: snapshot.execution,
			catalog: decodex_protocol::InitialModelCatalogResult::Available {
				account_id: EntityId::new("11234567-89ab-4def-8123-456789abcdef").expect("account"),
				account_revision: 7,
				working_directory: ConversationWorkingDirectory::new("/tmp/original-request")
					.expect("cwd"),
				models: snapshot.catalog.expect("models"),
				defaults: None,
			},
		};

		(conversations, server_id, review)
	}

	pub(crate) fn native_settings_fixture() -> Conversations {
		let (conversations, _, mut task) = connected_conversations();

		task.codex_thread_id = Some(
			decodex_protocol::ProviderThreadId::new("native-thread")
				.expect("valid native settings fixture"),
		);
		task.native_settings = Some(serde_json::from_value(serde_json::json!({
			"model":"native-observed-model","model_provider":"native-observed-provider","cwd":"/native/project","reasoning_effort":"ultra","observed_at_micros":42,
			"source_account_id":"10000000-0000-4000-8000-000000000001","source_account_revision":3,"source_process_generation_id":"20000000-0000-4000-8000-000000000001"
		})).expect("valid native settings fixture"));
		task.projection_updated_at_micros = 43;

		conversations.lock().upsert_task(task);

		conversations
	}

	pub(crate) fn catalog_conversations() -> (Conversations, ServerId, ConversationSummary) {
		let (conversations, server_id, task) = connected_conversations();

		conversations.lock().pending_query = None;

		assert!(conversations.refresh_catalog());

		let query =
			conversations.try_take_dispatch(1, &server_id).unwrap().query().unwrap().clone();
		let model = decodex_protocol::AgentModelDto {
			model: ConversationModel::new("gpt-5.6-sol").unwrap(),
			name: "Sol".into(),
			efforts: vec![ConversationReasoningEffort::High],
			default_effort: Some(ConversationReasoningEffort::High),
			supports_fast: false,
			available_cyber_programs: None,
			specialty: None,
			supports_images: true,
			availability: None,
			upgrade: None,
			service_tiers: vec![decodex_protocol::AgentServiceTierDto {
				id: decodex_protocol::ServiceTier::new("ultrafast").unwrap(),
				name: "Ultrafast".into(),
				description: "More usage".into(),
			}],
			default_service_tier: None,
		};
		let response = QueryResultEnvelope {
			version: CURRENT_VERSION,
			server_id: server_id.clone(),
			query_id: query.query_id,
			payload: QueryResultPayload::ConversationCapabilities(
				decodex_protocol::AgentCapabilitiesResult::Available {
					models: vec![model],
					memory_enabled: None,
				},
			),
		};

		assert_eq!(
			conversations.route_query_result(1, &server_id, &response),
			ConversationRouteOutcome::Fresh
		);

		(conversations, server_id, task)
	}

	#[allow(clippy::too_many_arguments)]
	fn conversation_summary(
		conversation_id: EntityId,
		conversation_revision: EntityRevision,
		projection_updated_at_micros: i64,
		runtime_session_id: Option<EntityId>,
		runtime_session_revision: Option<EntityRevision>,
		state: ConversationState,
		active_turn_id: Option<EntityId>,
		recovery_action: Option<ConversationRecoveryAction>,
	) -> Result<ConversationSummary, decodex_protocol::ConversationContractError> {
		ConversationSummary::new(
			conversation_id,
			decodex_protocol::ConversationTitle::new("Test conversation")
				.expect("test title is valid"),
			None,
			conversation_revision,
			projection_updated_at_micros,
			runtime_session_id,
			runtime_session_revision,
			state,
			active_turn_id,
			recovery_action,
		)
		.map(|mut summary| {
			summary.original_working_directory = Some(
				ConversationWorkingDirectory::new("/saved/project")
					.expect("saved directory fixture"),
			);

			summary
		})
	}

	#[test]
	fn explicit_production_working_directory_overrides_home() {
		let working_directory = conversations::production_working_directory(
			Some("/private/tmp/decodex-empty-project".to_owned()),
			Some("/Users/tester".to_owned()),
		)
		.expect("explicit working directory is valid");

		assert_eq!(working_directory.as_str(), "/private/tmp/decodex-empty-project");
	}

	#[test]
	fn production_working_directory_uses_home_without_an_override() {
		let working_directory =
			conversations::production_working_directory(None, Some("/Users/tester".to_owned()))
				.expect("home working directory is valid");

		assert_eq!(working_directory.as_str(), "/Users/tester");
	}

	#[test]
	fn invalid_explicit_production_working_directory_does_not_fall_back() {
		let working_directory = conversations::production_working_directory(
			Some("relative/project".to_owned()),
			Some("/Users/tester".to_owned()),
		);

		assert_eq!(working_directory, None);
	}

	#[test]
	fn outcome_unknown_is_a_readback_candidate_and_never_a_turn_submission_state() {
		let task = conversation_summary(
			EntityId::new("00000000-0000-4000-8000-000000000091").expect("conversation ID"),
			EntityRevision(3),
			1,
			Some(EntityId::new("00000000-0000-4000-8000-000000000092").expect("session ID")),
			Some(EntityRevision(4)),
			ConversationState::OutcomeUnknown,
			None,
			None,
		)
		.expect("outcome-unknown Conversation");

		assert!(conversations::task_needs_reconciliation(&task));
		assert!(!conversations::task_accepts_turn(&task));
	}

	#[test]
	fn model_defined_effort_is_selected_and_sent_without_replacement() {
		let (conversations, server_id, _) = catalog_conversations();
		let custom =
			ConversationReasoningEffort::new("provider-defined-effort").expect("custom effort");

		conversations.lock().catalog.as_mut().expect("catalog")[0].efforts.push(custom.clone());
		conversations.cycle_reasoning_effort();

		assert_eq!(conversations.snapshot().execution.reasoning_effort, Some(custom));

		conversations.submit("Use the advertised effort").expect("explicit send");

		let command = conversations
			.try_take_dispatch(1, &server_id)
			.expect("dispatch")
			.command()
			.expect("command")
			.clone();
		let encoded = serde_json::to_string(&decodex_protocol::ClientMessage::Command(command))
			.expect("wire command");
		let decoded =
			decodex_protocol::decode_client_message(&encoded).expect("admitted custom effort");
		let decodex_protocol::ClientMessage::Command(command) = decoded else {
			panic!("command");
		};
		let CommandPayload::SubmitConversationTurn { execution, .. } = command.payload else {
			panic!("turn");
		};

		assert_eq!(
			execution.reasoning_effort.as_ref().unwrap().as_str(),
			"provider-defined-effort"
		);
		assert!(encoded.contains("provider-defined-effort"));
	}

	#[test]
	fn warning_history_publication_does_not_finish_an_active_command() {
		let (conversations, server_id, mut task) = connected_conversations();

		task.state = ConversationState::Running;
		task.active_turn_id = Some(EntityId::new("active-turn").unwrap());
		task.conversation_revision = EntityRevision(2);
		task.projection_updated_at_micros = 2;

		conversations.lock().upsert_task(task.clone());

		conversations.lock().command = ConversationCommandState::Accepted;

		let event = EventEnvelope {
			version: decodex_protocol::CURRENT_VERSION,
			server_id,
			cursor: decodex_protocol::Cursor(1),
			channel: decodex_protocol::Channel::ConversationStream,
			entity_id: EntityId::new("warning-history").unwrap(),
			entity_revision: EntityRevision(1),
			correlation_id: decodex_protocol::CorrelationId::new("warning-observation").unwrap(),
			causation_id: None,
			payload: EventPayload::ConversationHistoryChanged {
				conversation_id: task.conversation_id.clone(),
			},
		};

		conversations.apply_event(&event);

		assert_eq!(conversations.lock().command, ConversationCommandState::Accepted);
		assert_eq!(conversations.lock().tasks[0].active_turn_id, task.active_turn_id);
	}

	#[test]
	fn composer_create_serializes_to_an_admitted_wire_command() {
		let (conversations, server_id, _) = connected_conversations();

		conversations.create("Reply with OK.").unwrap();

		let dispatch = conversations.try_take_dispatch(1, &server_id).unwrap();
		let message = decodex_protocol::ClientMessage::Command(dispatch.command().unwrap().clone());
		let encoded = serde_json::to_string(&message).unwrap();

		assert_eq!(decodex_protocol::decode_client_message(&encoded).unwrap(), message);
	}

	#[test]
	fn ordinary_creation_receipt_requires_exact_source_and_never_replays() {
		let (source, server, _) = connected_conversations();

		source.create("Original creation input").expect("queue creation");

		let original = dispatched_command(&source, &server);

		source.session_ended(1);

		let draft = source.ordinary_draft("Later editor text").expect("draft");
		let CommandPayload::CreateConversation { conversation_id, .. } = &original.payload else {
			panic!("creation")
		};

		for (wrong_server, receipt, accepted) in [
			(
				false,
				decodex_protocol::ConversationCreationReceiptResult::Recorded {
					conversation_id: conversation_id.clone(),
					creation_revision: EntityRevision(1),
				},
				true,
			),
			(true, decodex_protocol::ConversationCreationReceiptResult::NotRecorded, false),
			(
				false,
				decodex_protocol::ConversationCreationReceiptResult::Recorded {
					conversation_id: EntityId::new("30000000-0000-4000-8000-000000000099")
						.expect("ID"),
					creation_revision: EntityRevision(1),
				},
				false,
			),
			(false, decodex_protocol::ConversationCreationReceiptResult::NotRecorded, true),
		] {
			let (restored, server, _) = connected_conversations();

			restored.require_saved_dispatch();

			assert!(restored.restore_ordinary_draft(&draft));

			restored.lock().pending_query = None;

			assert!(restored.check_ordinary_creation(&original));

			let dispatch = restored.try_take_dispatch(1, &server).expect("read query");
			let query = dispatch.query().expect("never a command");
			let QueryPayload::GetConversationCreationReceipt { request } = &query.payload else {
				panic!("receipt query")
			};

			assert_eq!(request.message.as_str(), "Original creation input");

			let result = QueryResultEnvelope {
				version: CURRENT_VERSION,
				query_id: query.query_id.clone(),
				server_id: if wrong_server {
					ServerId::new("other-server").expect("server")
				} else {
					server.clone()
				},
				payload: QueryResultPayload::ConversationCreationReceipt(receipt.clone()),
			};

			assert_eq!(
				restored.route_query_result(1, &server, &result),
				if accepted {
					ConversationRouteOutcome::Fresh
				} else {
					ConversationRouteOutcome::Refused
				}
			);
			assert_eq!(
				restored.ordinary_creation_receipts(),
				vec![(original.clone(), accepted.then_some(receipt))]
			);
			assert_eq!(restored.ordinary_draft("Later editor text"), Some(draft.clone()));
			assert!(!restored.cancel_unsent_ordinary());
			assert!(take_ready_command(&restored, &server).is_none());

			restored.session_ended(1);

			assert_eq!(restored.ordinary_creation_receipts(), vec![(original.clone(), None)]);
		}
	}

	#[test]
	fn ordinary_turn_readback_requires_exact_source_and_terminal_evidence() {
		let (source, server, _) = connected_conversations();

		source.submit("Original message").expect("queue submission");

		let original = dispatched_command(&source, &server);

		source.session_ended(1);

		let draft = source.ordinary_draft("Later editor text").expect("draft");
		let CommandPayload::SubmitConversationTurn { conversation_id, turn_id, .. } =
			&original.payload
		else {
			panic!("turn")
		};

		for (wrong_server, wrong_turn, outcome) in [
			(false, false, decodex_protocol::ConversationTurnOutcomeState::Unknown),
			(false, false, decodex_protocol::ConversationTurnOutcomeState::Pending),
			(false, false, decodex_protocol::ConversationTurnOutcomeState::Completed),
			(false, false, decodex_protocol::ConversationTurnOutcomeState::Failed),
			(false, false, decodex_protocol::ConversationTurnOutcomeState::NotSubmitted),
			(true, false, decodex_protocol::ConversationTurnOutcomeState::Completed),
			(false, true, decodex_protocol::ConversationTurnOutcomeState::Completed),
		] {
			let (restored, server, _) = connected_conversations();

			restored.require_saved_dispatch();

			assert!(restored.restore_ordinary_draft(&draft));

			restored.lock().pending_query = None;

			assert!(restored.check_ordinary_turn(&original));

			let dispatch = restored.try_take_dispatch(1, &server).expect("read query");
			let query = dispatch.query().expect("never resend");
			let QueryPayload::GetConversationTurnOutcome { request } = &query.payload else {
				panic!("outcome query")
			};

			assert_eq!(request.turn_id, *turn_id);
			assert_eq!(request.idempotency_key, original.idempotency_key);

			let result = QueryResultEnvelope {
				version: CURRENT_VERSION,
				query_id: query.query_id.clone(),
				server_id: if wrong_server {
					ServerId::new("other-server").expect("server")
				} else {
					server.clone()
				},
				payload: QueryResultPayload::ConversationTurnOutcome(
					decodex_protocol::ConversationTurnOutcomeResult::Observed {
						conversation_id: conversation_id.clone(),
						turn_id: if wrong_turn {
							EntityId::new("50000000-0000-4000-8000-000000000099").expect("ID")
						} else {
							turn_id.clone()
						},
						outcome,
					},
				),
			};
			let valid = !wrong_server && !wrong_turn;

			assert_eq!(
				restored.route_query_result(1, &server, &result),
				if valid {
					ConversationRouteOutcome::Fresh
				} else {
					ConversationRouteOutcome::Refused
				}
			);
			assert_eq!(restored.ordinary_draft("Later editor text"), Some(draft.clone()));
			assert!(take_ready_command(&restored, &server).is_none());

			let terminal = valid
				&& matches!(
					outcome,
					decodex_protocol::ConversationTurnOutcomeState::Completed
						| decodex_protocol::ConversationTurnOutcomeState::Failed
						| decodex_protocol::ConversationTurnOutcomeState::NotSubmitted
				);

			assert_eq!(restored.acknowledge_ordinary_turn(&original), terminal.then_some(outcome));

			let after = restored.ordinary_draft("Later editor text").expect("draft");

			assert_eq!(after.composer.text, "Later editor text");
			assert_eq!(after.unconfirmed.is_empty(), terminal);
			assert!(take_ready_command(&restored, &server).is_none());

			restored.session_ended(1);

			if !terminal {
				assert_eq!(restored.ordinary_turn_outcomes(), vec![(original.clone(), None)]);
			}
		}
	}

	#[test]
	fn ordinary_cancel_only_removes_a_command_still_owned_by_the_queue() {
		let (conversations, server, _) = connected_conversations();

		conversations.require_saved_dispatch();
		conversations.submit("Unsent message").expect("queue submission");

		let draft = conversations.ordinary_draft("Later input").expect("draft");

		assert!(conversations.can_cancel_unsent_ordinary());
		assert!(conversations.cancel_unsent_ordinary());
		assert_eq!(conversations.confirmed_ordinary_commands(), draft.unconfirmed);
		assert!(conversations.ordinary_draft("Later input").expect("draft").unconfirmed.is_empty());

		conversations.release_saved_commands(&draft.unconfirmed);

		assert!(take_ready_command(&conversations, &server).is_none());

		conversations.submit("Dispatched message").expect("queue next submission");

		let outgoing = conversations.ordinary_draft("Still later input").expect("draft");

		conversations.release_saved_commands(&outgoing.unconfirmed);

		assert!(take_ready_command(&conversations, &server).is_some());
		assert!(!conversations.cancel_unsent_ordinary());

		conversations.session_ended(1);

		assert!(!conversations.cancel_unsent_ordinary());
		assert_eq!(conversations.ordinary_draft("Still later input"), Some(outgoing.clone()));

		let (restored, _, _) = connected_conversations();

		restored.require_saved_dispatch();

		assert!(restored.restore_ordinary_draft(&outgoing));
		assert!(!restored.cancel_unsent_ordinary());
	}

	#[test]
	fn ordinary_dispatch_requires_the_exact_saved_envelope() {
		let (conversations, server_id, _) = connected_conversations();

		conversations.require_saved_dispatch();
		conversations.submit("Original message").expect("queue submission");

		let draft = conversations.ordinary_draft("Later editor text").expect("draft");

		assert_eq!(draft.unconfirmed.len(), 1);

		let original = draft.unconfirmed[0].clone();

		assert!(!matches!(
			conversations.try_take_dispatch(1, &server_id),
			Some(ConversationDispatch::Command(_))
		));

		let mut altered = original.clone();

		altered.expected_revision = Some(EntityRevision(999));

		conversations.release_saved_commands(&[altered]);

		assert!(!matches!(
			conversations.try_take_dispatch(1, &server_id),
			Some(ConversationDispatch::Command(_))
		));

		conversations.release_saved_commands(&draft.unconfirmed);

		let dispatch = conversations.try_take_dispatch(1, &server_id).expect("saved dispatch");

		assert_eq!(dispatch.command(), Some(&original));
		assert!(!matches!(
			conversations.try_take_dispatch(1, &server_id),
			Some(ConversationDispatch::Command(_))
		));
	}

	#[test]
	fn ordinary_disconnect_and_restore_preserve_original_without_replay() {
		let (conversations, server_id, _) = connected_conversations();

		conversations.submit("Original message").expect("queue submission");

		let dispatch = conversations.try_take_dispatch(1, &server_id).expect("dispatch");
		let original = dispatch.command().expect("command").clone();

		conversations.command_sent(&dispatch);
		conversations.session_ended(1);

		let draft = conversations.ordinary_draft("Later editor text").expect("draft");

		assert_eq!(draft.unconfirmed, vec![original]);
		assert_eq!(draft.composer.text, "Later editor text");

		let encoded = serde_json::to_string(&draft).expect("encode persisted draft");
		let restored = serde_json::from_str(&encoded).expect("decode persisted draft");
		let (replacement, replacement_server, _) = connected_conversations();

		replacement.require_saved_dispatch();

		assert!(replacement.restore_ordinary_draft(&restored));

		replacement.release_saved_commands(&draft.unconfirmed);

		assert_eq!(replacement.ordinary_draft("Later editor text"), Some(draft));
		assert_eq!(replacement.snapshot().command, ConversationCommandState::OutcomeUnknown);
		assert!(!matches!(
			replacement.try_take_dispatch(1, &replacement_server),
			Some(ConversationDispatch::Command(_))
		));
		assert!(replacement.lock().pending_command.is_none());
	}

	#[test]
	fn ordinary_restore_keeps_missing_owner_and_rejects_live_delivery() {
		let (source, _, _) = connected_conversations();
		let draft = source.ordinary_draft("Owner-bound text").expect("draft");
		let (replacement, _, _) = connected_conversations();

		replacement.lock().tasks.clear();

		assert!(replacement.restore_ordinary_draft(&draft));
		assert_eq!(replacement.ordinary_editor_owner(), draft.composer.conversation_id);
		assert!(!replacement.snapshot().can_submit);
		assert!(replacement.create("Must not retarget").is_err());

		let (busy, _, _) = connected_conversations();

		busy.submit("Pending original").expect("queue submission");

		let before = busy.ordinary_draft("Current editor");

		assert!(!busy.restore_ordinary_draft(&draft));
		assert_eq!(busy.ordinary_draft("Current editor"), before);
	}

	#[test]
	fn selecting_an_unseen_conversation_cannot_send_previous_execution_choices() {
		let (conversations, _, mut other) = connected_conversations();

		seed_execution_catalog(&conversations);
		conversations.cycle_model();

		other.conversation_id = EntityId::new("00000000-0000-4000-8000-000000000099").unwrap();

		conversations.lock().tasks.push(other.clone());

		assert!(conversations.select(other.conversation_id));
		assert!(matches!(
			conversations.submit("Do not use the prior model"),
			Err(ConversationInputError::NotReady)
		));
	}

	#[test]
	fn configured_settings_are_source_bound_and_preserve_current_explicit_model() {
		let (conversations, server, mut target) = connected_conversations();

		target.conversation_id = EntityId::new("00000000-0000-4000-8000-000000000099").unwrap();

		conversations.lock().tasks.push(target.clone());

		assert!(conversations.select(target.conversation_id.clone()));

		let unknown = conversations.ordinary_draft("Pending configuration").unwrap();

		assert!(!unknown.composer.creation_intent.model);

		let (cold, _, _) = connected_conversations();

		assert!(cold.restore_ordinary_draft(&unknown));
		assert!(!cold.snapshot().model_settings_ready);
		assert!(!cold.snapshot().can_submit);

		conversations.lock().pending_query = None;

		conversations.ensure_model_settings();

		let dispatch = conversations.try_take_dispatch(1, &server).unwrap();
		let query = dispatch.query().unwrap();

		assert!(
			matches!(&query.payload, QueryPayload::GetConversationModelSettings { conversation_id } if conversation_id == &target.conversation_id)
		);

		seed_execution_catalog(&conversations);
		conversations.cycle_model();

		let selected = conversations.snapshot().execution.model;
		let mut result = QueryResultEnvelope {
			version: CURRENT_VERSION,
			server_id: server.clone(),
			query_id: query.query_id.clone(),
			payload: QueryResultPayload::ConversationModelSettings(
				decodex_protocol::ConversationModelSettingsResult::Available {
					model_provider: Some("native-provider".into()),
					model: Some(ConversationModel::new("native-model").unwrap()),
					reasoning_effort: None,
					requested_service_tier: Some(
						decodex_protocol::ServiceTier::new("flex").unwrap(),
					),
				},
			),
		};
		let mut foreign = result.clone();

		foreign.server_id = ServerId::new("foreign-server").unwrap();

		assert_eq!(
			conversations.route_query_result(1, &server, &foreign),
			ConversationRouteOutcome::Refused
		);
		assert!(!conversations.snapshot().model_settings_ready);

		conversations.lock().model_settings_requested = None;

		conversations.ensure_model_settings();

		let fresh = conversations.try_take_dispatch(1, &server).unwrap();

		result.query_id = fresh.query().unwrap().query_id.clone();

		assert_eq!(
			conversations.route_query_result(1, &server, &result),
			ConversationRouteOutcome::Fresh
		);

		let snapshot = conversations.snapshot();

		assert!(snapshot.can_submit && snapshot.model_settings_ready);
		assert_eq!(snapshot.execution.model, selected);
		assert_eq!(snapshot.execution.reasoning_effort, None);
		assert_eq!(snapshot.execution.effective_service_tier().as_str(), "flex");

		let saved = conversations.ordinary_draft("Owned choices").unwrap();

		assert!(saved.composer.creation_intent.model);
		assert!(cold.restore_ordinary_draft(&saved));
		assert_eq!(cold.snapshot().execution, snapshot.execution);
		assert!(
			!cold.snapshot().model_settings_ready,
			"observed defaults need a fresh read after restore"
		);
		assert!(take_ready_command(&conversations, &server).is_none());
	}

	#[test]
	fn native_resume_refusals_refresh_the_same_conversation_without_replacement() {
		for action in [
			ConversationRecoveryAction::WaitForThreadClose,
			ConversationRecoveryAction::RestoreArchivedThread,
			ConversationRecoveryAction::ReviewSandboxConfiguration,
			ConversationRecoveryAction::ReviewCodexConfiguration,
		] {
			let (conversations, server_id, mut task) = connected_conversations();

			task.state = ConversationState::ManualRecovery;
			task.recovery_action = Some(action);

			assert!(conversations::task_needs_reconciliation(&task));
			assert!(
				conversations::task_recovery_command(&task).is_none(),
				"no routing successor or replay"
			);

			conversations.lock().tasks = vec![task.clone()];

			conversations.refresh_selected().expect("explicit refresh");

			let dispatch =
				conversations.try_take_dispatch(1, &server_id).expect("refresh dispatch");

			assert!(matches!(&dispatch.command().expect("readback command").payload,
				CommandPayload::RefreshConversation { conversation_id } if conversation_id == &task.conversation_id));
		}
	}

	#[test]
	fn silent_background_reconciliation_never_claims_command_feedback() {
		let (conversations, _, task) = connected_conversations();

		assert_eq!(conversations.refresh_selected_silently(), Ok(()));

		let snapshot = conversations.snapshot();

		assert_eq!(snapshot.command, ConversationCommandState::Sending);
		assert_eq!(snapshot.selected, Some(task.conversation_id));
		assert_eq!(snapshot.command_conversation_id, None);
	}

	fn take_and_mark_command_sent(
		conversations: &Conversations,
		server_id: &ServerId,
	) -> ConversationDispatch {
		assert!(conversations.submit("possibly accepted").is_ok());

		let dispatch =
			conversations.try_take_dispatch(1, server_id).expect("queued command is dispatchable");

		assert!(matches!(&dispatch, ConversationDispatch::Command(_)));

		conversations.command_sent(&dispatch);

		assert_eq!(conversations.snapshot().command, ConversationCommandState::AwaitingResult);

		dispatch
	}

	fn send_routing_successor_and_reconnect_without_result(
		conversations: &Conversations,
		server_id: &ServerId,
		source: &ConversationSummary,
	) {
		{
			let mut state = conversations.lock();

			state.tasks = vec![source.clone()];
			state.selected = Some(source.conversation_id.clone());
		}

		assert_eq!(
			conversations.submit("must remain in the composer"),
			Err(ConversationInputError::NotReady)
		);
		assert_eq!(conversations.recover_selected(), Ok(()));

		let dispatch = conversations
			.try_take_dispatch(1, server_id)
			.expect("routing successor command is dispatchable");
		let command = dispatch.command().expect("recovery dispatch is a command");

		assert!(matches!(
			&command.payload,
			CommandPayload::CreateConversationRoutingSuccessor { conversation_id }
				if conversation_id == &source.conversation_id
		));

		conversations.command_sent(&dispatch);
		conversations.session_ended(1);
		conversations.bind_session(2, server_id.clone());
	}

	#[test]
	fn continuation_uses_selected_native_directory_without_changing_explicit_model() {
		for directory in [Some("/native/project"), None] {
			let (conversations, server, mut task) = connected_conversations();

			if directory.is_some() {
				task = native_settings_fixture().snapshot().selected_task().unwrap().clone();
			}

			{
				let mut state = conversations.lock();

				state.pending_query = None;

				state.upsert_task(task.clone());

				state.execution.model = ConversationModel::new("explicit-next-model").unwrap();
				state.creation_intent.model = true;
				state.creation_intent.reasoning = true;
			}

			conversations.submit("Continue in this thread").unwrap();

			let dispatch = conversations.try_take_dispatch(1, &server).unwrap();
			let CommandPayload::SubmitConversationTurn {
				conversation_id,
				working_directory,
				execution,
				message,
				..
			} = &dispatch.command().unwrap().payload
			else {
				panic!("continuation command")
			};

			assert_eq!(conversation_id, &task.conversation_id);
			assert_eq!(working_directory.as_str(), directory.unwrap_or("/saved/project"));
			assert_eq!(execution.model.as_str(), "explicit-next-model");
			assert_eq!(message.as_str(), "Continue in this thread");
		}
	}

	#[test]
	fn missing_saved_directory_never_uses_application_default_for_continuation() {
		let (conversations, _, _) = connected_conversations();

		{
			let mut state = conversations.lock();

			state.pending_query = None;
			state.tasks[0].original_working_directory = None;
		}

		assert!(conversations.inner.working_directory.is_some());
		assert_eq!(
			conversations.submit("Keep this draft"),
			Err(ConversationInputError::WorkingDirectoryUnavailable)
		);
		assert!(conversations.lock().pending_command.is_none());
	}

	#[test]
	fn unusable_native_directory_does_not_fall_back_to_another_workspace() {
		let conversations = native_settings_fixture();

		{
			let mut state = conversations.lock();

			state.pending_query = None;
			state.tasks[0].native_settings.as_mut().unwrap().cwd = "/".into();
		}

		assert_eq!(
			conversations.submit("Keep this draft"),
			Err(ConversationInputError::WorkingDirectoryUnavailable)
		);
		assert!(conversations.lock().pending_command.is_none());
	}

	#[test]
	fn native_observation_updates_preserve_explicit_execution_and_reject_older_results() {
		let conversations = native_settings_fixture();
		let mut state = conversations.lock();

		state.execution.model = ConversationModel::new("explicit-next-model").unwrap();
		state.creation_intent.model = true;
		state.creation_intent.reasoning = true;

		let execution = state.execution.clone();
		let current = state.selected_task().unwrap().clone();
		let mut changed = current.clone();

		changed.projection_updated_at_micros += 1;
		changed.native_settings.as_mut().unwrap().model_provider = "new-native-provider".into();

		state.upsert_task(changed.clone());
		state.upsert_task(current);

		assert_eq!(state.selected_task(), Some(&changed));
		assert_eq!(state.execution, execution);
		assert!(state.creation_intent.model);
		assert!(state.creation_intent.reasoning);
	}

	#[test]
	fn initial_catalog_is_read_only_and_discarded_after_selection_changes() {
		let (conversations, server_id, task) = catalog_conversations();
		let models = conversations.snapshot().catalog.expect("retained catalog");

		conversations.begin_new();

		assert!(conversations.refresh_catalog());

		let query = conversations
			.try_take_dispatch(1, &server_id)
			.expect("metadata dispatch")
			.query()
			.expect("query, not command")
			.clone();

		assert!(matches!(&query.payload, QueryPayload::GetInitialModelCatalog { request }
			if request.purpose == decodex_protocol::ModelCatalogPurpose::Conversation
			&& request.account_id.is_none()));

		let response = QueryResultEnvelope {
			version: CURRENT_VERSION,
			server_id: server_id.clone(),
			query_id: query.query_id,
			payload: QueryResultPayload::InitialModelCatalog(
				decodex_protocol::InitialModelCatalogResult::Available {
					account_id: EntityId::new("00000000-0000-4000-8000-000000000099")
						.expect("account"),
					account_revision: 1,
					working_directory: ConversationWorkingDirectory::new("/tmp")
						.expect("directory"),
					models,
					defaults: None,
				},
			),
		};

		assert_eq!(
			conversations.route_query_result(1, &server_id, &response),
			ConversationRouteOutcome::Fresh
		);
		assert!(conversations.snapshot().catalog.is_some());
		assert!(
			conversations.select_service_tier(
				decodex_protocol::ServiceTier::new("ultrafast").expect("tier")
			)
		);
		assert!(conversations.refresh_catalog());

		let query = conversations
			.try_take_dispatch(1, &server_id)
			.expect("refresh")
			.query()
			.expect("metadata query")
			.clone();

		assert!(conversations.select(task.conversation_id));

		let response = QueryResultEnvelope { query_id: query.query_id, ..response };

		assert_eq!(
			conversations.route_query_result(1, &server_id, &response),
			ConversationRouteOutcome::Fresh
		);
		assert!(conversations.snapshot().catalog.is_none());
		assert!(conversations.lock().pending_command.is_none());
	}

	#[test]
	fn configured_flex_survives_catalog_loss_and_reaches_create_or_continue() {
		for create in [false, true] {
			let (conversations, server_id, _) = catalog_conversations();

			assert!(
				!conversations
					.select_service_tier(decodex_protocol::ServiceTier::new("flex").unwrap()),
				"unadvertised new choices remain unavailable"
			);

			if create {
				conversations.begin_new();
			}

			{
				let mut state = conversations.lock();

				state.execution = state
					.execution
					.clone()
					.with_service_tier(decodex_protocol::ServiceTier::new("flex").unwrap());
				state.catalog = None;

				state.reconcile_catalog_tier();

				assert_eq!(state.execution.effective_service_tier().as_str(), "flex");
			}

			if create {
				assert_eq!(
					conversations.create("Preserve configured tier"),
					Err(ConversationInputError::NotReady)
				);

				let selection = conversations.snapshot().execution;

				creation_defaults_tests::install_defaults(
					&conversations,
					&server_id,
					decodex_protocol::InitialModelDefaults {
						configured: decodex_protocol::InitialExecutionDefaults {
							model: Some(selection.model),
							reasoning_effort: selection.reasoning_effort,
							service_tier: Some(selection.service_tier),
						},
						managed: Default::default(),
						catalog_model: None,
					},
				);

				conversations.create("Preserve configured tier").unwrap();
			} else {
				conversations.submit("Preserve configured tier").unwrap();
			}

			let command = dispatched_command(&conversations, &server_id);
			let execution = match command.payload {
				CommandPayload::CreateConversation { execution, .. }
				| CommandPayload::SubmitConversationTurn { execution, .. } => execution,
				_ => panic!("conversation dispatch"),
			};

			assert_eq!(execution.effective_service_tier().as_str(), "flex");
		}
	}

	#[test]
	fn catalog_tiers_are_bound_to_selected_projection_and_disconnect() {
		let (conversations, _server_id, task) = catalog_conversations();

		assert!(
			conversations
				.select_service_tier(decodex_protocol::ServiceTier::new("ultrafast").unwrap())
		);
		assert_eq!(
			conversations.snapshot().execution.effective_service_tier().as_str(),
			"ultrafast"
		);

		conversations.lock().tasks[0].runtime_session_revision = Some(EntityRevision(2));

		assert!(conversations.snapshot().catalog.is_none());
		assert!(
			!conversations
				.select_service_tier(decodex_protocol::ServiceTier::new("ultrafast").unwrap())
		);
		assert_eq!(conversations.submit("Continue"), Err(ConversationInputError::NotReady));

		conversations.session_ended(1);

		assert_eq!(
			conversations.snapshot().execution.effective_service_tier().as_str(),
			"ultrafast"
		);
		assert!(!conversations.snapshot().can_submit);
		assert_eq!(conversations.snapshot().selected, Some(task.conversation_id));
	}

	#[test]
	fn complete_list_refresh_removes_a_projection_missing_from_current_authority() {
		let (conversations, server_id, task) = connected_conversations();
		let list = conversations
			.try_take_dispatch(1, &server_id)
			.and_then(|dispatch| dispatch.query().cloned())
			.expect("session binding queues an authoritative list read");

		assert!(matches!(list.payload, QueryPayload::ListConversations { .. }));

		let result = QueryResultEnvelope {
			version: CURRENT_VERSION,
			server_id: server_id.clone(),
			query_id: list.query_id,
			payload: QueryResultPayload::Conversations(ConversationListResult::Available(
				ConversationListPage::new(Vec::new(), None).expect("empty list page is valid"),
			)),
		};

		assert_eq!(
			conversations.route_query_result(1, &server_id, &result),
			ConversationRouteOutcome::Fresh
		);

		let snapshot = conversations.snapshot();

		assert!(snapshot.tasks.is_empty());
		assert_eq!(snapshot.selected, None);
		assert_eq!(snapshot.load, ConversationsLoadState::Ready);
		assert_ne!(snapshot.selected, Some(task.conversation_id));
	}

	#[test]
	fn paginated_list_refresh_replaces_only_after_the_complete_readback() {
		let (conversations, server_id, selected) = connected_conversations();
		let first_page_task = conversation_summary(
			EntityId::new("00000000-0000-4000-8000-000000000003").expect("test ID is valid"),
			EntityRevision(1),
			2,
			Some(
				EntityId::new("00000000-0000-4000-8000-000000000004")
					.expect("test session ID is valid"),
			),
			Some(EntityRevision(1)),
			ConversationState::Ready,
			None,
			None,
		)
		.expect("test Conversation is valid");
		let cursor = ConversationListCursor::new(
			first_page_task.projection_updated_at_micros,
			first_page_task.conversation_id.clone(),
		)
		.expect("test list cursor is valid");
		let first_query = conversations
			.try_take_dispatch(1, &server_id)
			.and_then(|dispatch| dispatch.query().cloned())
			.expect("session binding queues the first list page");
		let first_result = QueryResultEnvelope {
			version: CURRENT_VERSION,
			server_id: server_id.clone(),
			query_id: first_query.query_id,
			payload: QueryResultPayload::Conversations(ConversationListResult::Available(
				ConversationListPage::new(vec![first_page_task.clone()], Some(cursor.clone()))
					.expect("first list page is valid"),
			)),
		};

		assert_eq!(
			conversations.route_query_result(1, &server_id, &first_result),
			ConversationRouteOutcome::Fresh
		);

		let partial = conversations.snapshot();

		assert_eq!(partial.tasks, vec![selected.clone()]);
		assert_eq!(partial.selected, Some(selected.conversation_id.clone()));

		let second_query = conversations
			.try_take_dispatch(1, &server_id)
			.and_then(|dispatch| dispatch.query().cloned())
			.expect("the cursor queues the second list page");

		assert!(matches!(
			second_query.payload,
			QueryPayload::ListConversations { after: Some(ref after), .. } if after == &cursor
		));

		let second_result = QueryResultEnvelope {
			version: CURRENT_VERSION,
			server_id: server_id.clone(),
			query_id: second_query.query_id,
			payload: QueryResultPayload::Conversations(ConversationListResult::Available(
				ConversationListPage::new(vec![selected.clone()], None)
					.expect("final list page is valid"),
			)),
		};

		assert_eq!(
			conversations.route_query_result(1, &server_id, &second_result),
			ConversationRouteOutcome::Fresh
		);

		let complete = conversations.snapshot();

		assert_eq!(complete.tasks, vec![first_page_task, selected.clone()]);
		assert_eq!(complete.selected, Some(selected.conversation_id));
		assert_eq!(complete.load, ConversationsLoadState::Ready);
	}

	#[test]
	fn archive_result_removes_the_exact_selected_task() {
		let (conversations, server_id, task) = connected_conversations();

		for index in 0..4 {
			conversations.lock().push_delta(ConversationLiveDelta {
				history_item_id: EntityId::new(format!("archived-item-{index}")).unwrap(),
				conversation_id: task.conversation_id.clone(),
				turn_id: EntityId::new("archived-turn").unwrap(),
				text: HistoryText::new("x".repeat(MAX_LIVE_DELTA_BYTES / 4)).unwrap(),
			});
		}

		assert_eq!(conversations.archive_selected(), Ok(()));

		let dispatch = conversations
			.try_take_dispatch(1, &server_id)
			.expect("archive command is dispatchable");
		let command = dispatch.command().expect("archive dispatch is a command");

		assert!(matches!(
			&command.payload,
			CommandPayload::ArchiveConversation { conversation_id }
				if conversation_id == &task.conversation_id
		));
		assert_eq!(command.expected_revision, Some(task.conversation_revision));

		conversations.command_sent(&dispatch);

		let result = CommandResultEnvelope {
			version: CURRENT_VERSION,
			server_id: server_id.clone(),
			client_command_id: command.client_command_id.clone(),
			idempotency_key: command.idempotency_key.clone(),
			outcome: CommandOutcome::Succeeded,
			entity_revision: Some(EntityRevision(2)),
			payload: Some(ResultPayload::ConversationArchived {
				conversation_id: task.conversation_id.clone(),
				conversation_revision: EntityRevision(2),
			}),
			error: None,
		};

		assert_eq!(
			conversations.route_command_result(1, &server_id, &result),
			ConversationRouteOutcome::Fresh
		);

		let snapshot = conversations.snapshot();

		assert!(snapshot.tasks.is_empty());
		assert_eq!(snapshot.selected, None);
		assert!(snapshot.live_deltas.is_empty());

		let next_delta = ConversationLiveDelta {
			history_item_id: EntityId::new("next-item").unwrap(),
			conversation_id: EntityId::new("next-conversation").unwrap(),
			turn_id: EntityId::new("next-turn").unwrap(),
			text: HistoryText::new("Next task output").unwrap(),
		};

		conversations.lock().push_delta(next_delta.clone());

		assert_eq!(conversations.snapshot().live_deltas, vec![next_delta]);
	}

	#[test]
	fn definite_working_directory_failure_can_be_reconciled_or_archived_explicitly() {
		let (conversations, server_id, existing) = connected_conversations();
		let failed = conversation_summary(
			existing.conversation_id.clone(),
			existing.conversation_revision,
			existing.projection_updated_at_micros,
			existing.runtime_session_id,
			existing.runtime_session_revision,
			ConversationState::ManualRecovery,
			None,
			Some(ConversationRecoveryAction::SelectWorkingDirectory),
		)
		.expect("working-directory failure projection is valid");

		{
			let mut state = conversations.lock();

			state.tasks = vec![failed.clone()];
			state.selected = Some(failed.conversation_id.clone());
		}

		assert_eq!(
			conversations.submit("this draft must not become a recovery command"),
			Err(ConversationInputError::NotReady)
		);
		assert_eq!(conversations.archive_selected(), Ok(()));

		let archive = conversations
			.try_take_dispatch(1, &server_id)
			.and_then(|dispatch| dispatch.command().cloned())
			.expect("the explicit archive is dispatchable");

		assert!(matches!(
			archive.payload,
			CommandPayload::ArchiveConversation { conversation_id }
				if conversation_id == failed.conversation_id
		));
	}

	fn complete_stale_establishment_refresh(
		conversations: &Conversations,
		server_id: &ServerId,
		establishing: &ConversationSummary,
	) {
		let fourth = conversations
			.try_take_dispatch(1, server_id)
			.expect("stale establishment refresh is attempted after live work");
		let fourth_command = fourth.command().expect("fourth refresh is a command");

		assert!(matches!(
			&fourth_command.payload,
			CommandPayload::RefreshConversation { conversation_id }
				if conversation_id == &establishing.conversation_id
		));

		conversations.command_sent(&fourth);

		let establishing_revision = EntityRevision(establishing.conversation_revision.0 + 1);
		let fourth_result = CommandResultEnvelope {
			version: CURRENT_VERSION,
			server_id: server_id.clone(),
			client_command_id: fourth_command.client_command_id.clone(),
			idempotency_key: fourth_command.idempotency_key.clone(),
			outcome: CommandOutcome::Succeeded,
			entity_revision: Some(establishing_revision),
			payload: Some(ResultPayload::ConversationArchived {
				conversation_id: establishing.conversation_id.clone(),
				conversation_revision: establishing_revision,
			}),
			error: None,
		};

		assert_eq!(
			conversations.route_command_result(1, server_id, &fourth_result),
			ConversationRouteOutcome::Fresh
		);
	}

	fn read_routing_successor_redirect(
		conversations: &Conversations,
		server_id: &ServerId,
		source: &ConversationSummary,
		successor_id: &EntityId,
		successor: &ConversationSummary,
	) -> QueryResultEnvelope {
		let source_query = match conversations
			.try_take_dispatch(2, server_id)
			.expect("complete list queues the exact source read")
		{
			ConversationDispatch::Query(query) => query,
			ConversationDispatch::Command(_) => {
				panic!("reconciliation must not resend the command")
			},
		};

		assert!(matches!(
			&source_query.payload,
			QueryPayload::GetConversation { conversation_id }
				if conversation_id == &source.conversation_id
		));

		let redirect_result = QueryResultEnvelope {
			version: CURRENT_VERSION,
			server_id: server_id.clone(),
			query_id: source_query.query_id,
			payload: QueryResultPayload::Conversation(
				ConversationResult::RoutingSuccessorRedirect {
					source_conversation_id: source.conversation_id.clone(),
					source_conversation_revision: EntityRevision(2),
					successor_conversation_id: successor_id.clone(),
					successor_conversation_revision: successor.conversation_revision,
				},
			),
		};

		assert_eq!(
			conversations.route_query_result(2, server_id, &redirect_result),
			ConversationRouteOutcome::Fresh
		);

		redirect_result
	}

	fn seed_refresh_batch(
		conversations: &Conversations,
		current: &ConversationSummary,
	) -> (ConversationSummary, ConversationSummary, ConversationSummary) {
		let archived = conversation_summary(
			EntityId::new("00000000-0000-4000-8000-000000000003").expect("test ID is valid"),
			EntityRevision(4),
			4,
			Some(
				EntityId::new("00000000-0000-4000-8000-000000000004")
					.expect("test session ID is valid"),
			),
			Some(EntityRevision(4)),
			ConversationState::Ready,
			None,
			None,
		)
		.expect("archived provider task is valid");
		let busy = conversation_summary(
			EntityId::new("00000000-0000-4000-8000-000000000005").expect("test ID is valid"),
			EntityRevision(2),
			2,
			Some(
				EntityId::new("00000000-0000-4000-8000-000000000006")
					.expect("test session ID is valid"),
			),
			Some(EntityRevision(2)),
			ConversationState::Running,
			Some(
				EntityId::new("00000000-0000-4000-8000-000000000007")
					.expect("test turn ID is valid"),
			),
			None,
		)
		.expect("busy provider task is valid");
		let establishing = conversation_summary(
			EntityId::new("00000000-0000-4000-8000-000000000008").expect("test ID is valid"),
			EntityRevision(2),
			2,
			Some(
				EntityId::new("00000000-0000-4000-8000-000000000009")
					.expect("test session ID is valid"),
			),
			Some(EntityRevision(2)),
			ConversationState::Establishing,
			None,
			Some(ConversationRecoveryAction::ResumeEstablishment),
		)
		.expect("establishing task is valid");

		{
			let mut state = conversations.lock();

			state.reset_pagination();

			state.load = ConversationsLoadState::Ready;
			state.tasks =
				vec![current.clone(), archived.clone(), busy.clone(), establishing.clone()];
		}

		(archived, busy, establishing)
	}

	fn verify_refresh_batch_readback(
		conversations: &Conversations,
		server_id: &ServerId,
		current: ConversationSummary,
		busy: ConversationSummary,
	) {
		let list = conversations
			.try_take_dispatch(1, server_id)
			.and_then(|dispatch| dispatch.query().cloned())
			.expect("the provider batch ends with authoritative local list readback");
		let list_result = QueryResultEnvelope {
			version: CURRENT_VERSION,
			server_id: server_id.clone(),
			query_id: list.query_id,
			payload: QueryResultPayload::Conversations(ConversationListResult::Available(
				ConversationListPage::new(vec![current.clone(), busy.clone()], None)
					.expect("final list page is valid"),
			)),
		};

		assert_eq!(
			conversations.route_query_result(1, server_id, &list_result),
			ConversationRouteOutcome::Fresh
		);

		let snapshot = conversations.snapshot();

		assert_eq!(snapshot.tasks, vec![current, busy]);
		assert_eq!(
			snapshot.refresh,
			ConversationRefreshState::Complete { checked: 4, archived: 2, failed: 1 }
		);
		assert!(snapshot.can_submit);
	}

	#[test]
	fn ambiguous_submission_results_keep_the_original_and_block_resubmission() {
		for case in ["server", "key", "payload", "target", "rejection", "legacy-unknown"] {
			let (conversations, server, task) = connected_conversations();

			conversations.submit("Possibly delivered").unwrap();

			let original = dispatched_command(&conversations, &server);
			let mut result = CommandResultEnvelope {
				version: CURRENT_VERSION,
				server_id: server.clone(),
				client_command_id: original.client_command_id.clone(),
				idempotency_key: original.idempotency_key.clone(),
				outcome: CommandOutcome::Succeeded,
				entity_revision: Some(task.conversation_revision),
				payload: Some(ResultPayload::ConversationAccepted { conversation: task.clone() }),
				error: None,
			};

			match case {
				"server" => result.server_id = ServerId::new("other-server").unwrap(),
				"key" => result.idempotency_key = IdempotencyKey::new("other-command").unwrap(),
				"payload" => result.payload = None,
				"target" => {
					let mut other = task.clone();

					other.conversation_id = EntityId::new("different-conversation").unwrap();
					result.payload =
						Some(ResultPayload::ConversationAccepted { conversation: other });
				},
				_ => {
					result.outcome = CommandOutcome::Rejected;
					result.payload = None;
					result.error =
						(case == "legacy-unknown").then_some(CommandError::AcceptanceUnknown);
				},
			}

			conversations.route_command_result(1, &server, &result);

			assert_eq!(
				conversations.snapshot().command,
				ConversationCommandState::OutcomeUnknown,
				"{case}"
			);
			assert!(!conversations.snapshot().can_submit, "{case}");
			assert_eq!(
				conversations.ordinary_draft("Possibly delivered").unwrap().unconfirmed,
				vec![original],
				"{case}"
			);
			assert!(conversations.confirmed_ordinary_commands().is_empty(), "{case}");

			let query =
				conversations.try_take_dispatch(1, &server).unwrap().query().unwrap().clone();

			conversations.route_query_result(
				1,
				&server,
				&QueryResultEnvelope {
					version: CURRENT_VERSION,
					server_id: server.clone(),
					query_id: query.query_id,
					payload: QueryResultPayload::Conversations(ConversationListResult::Available(
						ConversationListPage::new(vec![task], None).unwrap(),
					)),
				},
			);

			assert_eq!(
				conversations.submit("Possibly delivered"),
				Err(ConversationInputError::Busy),
				"{case}"
			);
		}
	}

	#[test]
	fn ordinary_refresh_preserves_original_after_mismatched_result() {
		let (conversations, server_id, current) = connected_conversations();

		seed_refresh_batch(&conversations, &current);

		conversations.refresh_all().expect("queue refresh");

		let dispatch = conversations.try_take_dispatch(1, &server_id).expect("refresh dispatch");
		let original = dispatch.command().expect("refresh command").clone();

		conversations.command_sent(&dispatch);

		let result = CommandResultEnvelope {
			version: CURRENT_VERSION,
			server_id: ServerId::new("other-server").expect("server ID"),
			client_command_id: original.client_command_id.clone(),
			idempotency_key: original.idempotency_key.clone(),
			outcome: CommandOutcome::Succeeded,
			entity_revision: Some(current.conversation_revision),
			payload: Some(ResultPayload::ConversationAccepted { conversation: current }),
			error: None,
		};

		assert_eq!(
			conversations.route_command_result(1, &server_id, &result),
			ConversationRouteOutcome::Refused
		);

		let draft = conversations.ordinary_draft("Unsent editor").expect("draft");

		assert_eq!(draft.unconfirmed, vec![original]);
		assert!(conversations.confirmed_ordinary_commands().is_empty());
	}

	#[test]
	fn sidebar_refresh_reconciles_each_provider_thread_then_reloads_the_local_list() {
		let (conversations, server_id, current) = connected_conversations();
		let (archived, busy, establishing) = seed_refresh_batch(&conversations, &current);

		assert_eq!(conversations.refresh_all(), Ok(()));
		assert_eq!(
			conversations.snapshot().refresh,
			ConversationRefreshState::Refreshing { completed: 0, total: 4, archived: 0, failed: 0 }
		);

		let first = conversations
			.try_take_dispatch(1, &server_id)
			.expect("first provider refresh is queued");
		let first_command = first.command().expect("first refresh is a command");

		assert!(matches!(
			&first_command.payload,
			CommandPayload::RefreshConversation { conversation_id }
				if conversation_id == &current.conversation_id
		));

		conversations.command_sent(&first);

		let first_result = CommandResultEnvelope {
			version: CURRENT_VERSION,
			server_id: server_id.clone(),
			client_command_id: first_command.client_command_id.clone(),
			idempotency_key: first_command.idempotency_key.clone(),
			outcome: CommandOutcome::Succeeded,
			entity_revision: Some(current.conversation_revision),
			payload: Some(ResultPayload::ConversationAccepted { conversation: current.clone() }),
			error: None,
		};

		assert_eq!(
			conversations.route_command_result(1, &server_id, &first_result),
			ConversationRouteOutcome::Fresh
		);

		let second = conversations
			.try_take_dispatch(1, &server_id)
			.expect("second provider refresh is queued");
		let second_command = second.command().expect("second refresh is a command");

		assert!(matches!(
			&second_command.payload,
			CommandPayload::RefreshConversation { conversation_id }
				if conversation_id == &archived.conversation_id
		));

		conversations.command_sent(&second);

		let archived_revision = EntityRevision(archived.conversation_revision.0 + 1);
		let second_result = CommandResultEnvelope {
			version: CURRENT_VERSION,
			server_id: server_id.clone(),
			client_command_id: second_command.client_command_id.clone(),
			idempotency_key: second_command.idempotency_key.clone(),
			outcome: CommandOutcome::Succeeded,
			entity_revision: Some(archived_revision),
			payload: Some(ResultPayload::ConversationArchived {
				conversation_id: archived.conversation_id.clone(),
				conversation_revision: archived_revision,
			}),
			error: None,
		};

		assert_eq!(
			conversations.route_command_result(1, &server_id, &second_result),
			ConversationRouteOutcome::Fresh
		);

		let third = conversations
			.try_take_dispatch(1, &server_id)
			.expect("busy provider refresh is still attempted");
		let third_command = third.command().expect("third refresh is a command");

		assert!(matches!(
			&third_command.payload,
			CommandPayload::RefreshConversation { conversation_id }
				if conversation_id == &busy.conversation_id
		));

		conversations.command_sent(&third);

		let third_result = CommandResultEnvelope {
			version: CURRENT_VERSION,
			server_id: server_id.clone(),
			client_command_id: third_command.client_command_id.clone(),
			idempotency_key: third_command.idempotency_key.clone(),
			outcome: CommandOutcome::Rejected,
			entity_revision: None,
			payload: None,
			error: Some(CommandError::ConversationRecoveryRequired {
				action: ConversationRecoveryAction::WaitForCurrentCommand,
			}),
		};

		assert_eq!(
			conversations.route_command_result(1, &server_id, &third_result),
			ConversationRouteOutcome::Fresh
		);

		complete_stale_establishment_refresh(&conversations, &server_id, &establishing);
		verify_refresh_batch_readback(&conversations, &server_id, current, busy);
	}

	#[test]
	fn selected_execution_controls_are_carried_by_each_subsequent_turn() {
		let (conversations, server_id, task) = connected_conversations();

		seed_execution_catalog(&conversations);
		conversations.cycle_model();
		conversations.cycle_reasoning_effort();
		conversations.toggle_fast();

		let selected = conversations.snapshot().execution;

		assert_eq!(selected.model.as_str(), "gpt-5.6-terra");
		assert_eq!(selected.reasoning_effort, Some(ConversationReasoningEffort::XHigh));
		assert_eq!(selected.service_tier.as_str(), "priority");
		assert!(conversations.submit("Use the selected execution settings.").is_ok());

		let command = conversations
			.try_take_dispatch(1, &server_id)
			.and_then(|dispatch| dispatch.command().cloned())
			.expect("turn command is dispatchable");

		assert_eq!(command.expected_revision, Some(task.conversation_revision));
		assert!(matches!(
			command.payload,
			CommandPayload::SubmitConversationTurn {
				conversation_id,
				execution,
				..
			} if conversation_id == task.conversation_id && execution == selected
		));
	}

	#[test]
	fn accepted_submission_advances_confirmation_and_requests_exact_history_reload() {
		let (conversations, server_id, task) = connected_conversations();

		assert!(conversations.submit("Keep this draft until accepted.").is_ok());

		let dispatch =
			conversations.try_take_dispatch(1, &server_id).expect("submission is dispatchable");
		let command = dispatch.command().expect("submission dispatch is a command").clone();
		let turn_id = match &command.payload {
			CommandPayload::SubmitConversationTurn { turn_id, .. } => turn_id.clone(),
			other => panic!("unexpected submission command: {other:?}"),
		};

		conversations.command_sent(&dispatch);

		let accepted = conversation_summary(
			task.conversation_id.clone(),
			EntityRevision(2),
			2,
			task.runtime_session_id.clone(),
			Some(EntityRevision(2)),
			ConversationState::Running,
			Some(turn_id),
			None,
		)
		.expect("accepted submission projection is valid");
		let result = CommandResultEnvelope {
			version: CURRENT_VERSION,
			server_id: server_id.clone(),
			client_command_id: command.client_command_id,
			idempotency_key: command.idempotency_key,
			outcome: CommandOutcome::Succeeded,
			entity_revision: Some(accepted.conversation_revision),
			payload: Some(ResultPayload::ConversationAccepted { conversation: accepted }),
			error: None,
		};

		assert_eq!(
			conversations.route_command_result(1, &server_id, &result),
			ConversationRouteOutcome::Fresh
		);

		let snapshot = conversations.snapshot();

		assert_eq!(snapshot.submission_result_generation, 1);
		assert!(snapshot.last_submission_accepted);
		assert_eq!(conversations.take_history_reload_request(), Some(task.conversation_id));
		assert_eq!(conversations.take_history_reload_request(), None);
	}

	#[test]
	fn archived_submission_rejection_keeps_confirmation_false_and_reloads_authority() {
		let (conversations, server_id, task) = connected_conversations();

		assert!(conversations.submit("Do not lose this draft.").is_ok());

		let dispatch =
			conversations.try_take_dispatch(1, &server_id).expect("submission is dispatchable");
		let command = dispatch.command().expect("submission dispatch is a command").clone();

		conversations.command_sent(&dispatch);

		let result = CommandResultEnvelope {
			version: CURRENT_VERSION,
			server_id: server_id.clone(),
			client_command_id: command.client_command_id,
			idempotency_key: command.idempotency_key,
			outcome: CommandOutcome::Rejected,
			entity_revision: None,
			payload: None,
			error: Some(CommandError::ConversationRecoveryRequired {
				action: ConversationRecoveryAction::StartNewConversation,
			}),
		};

		assert_eq!(
			conversations.route_command_result(1, &server_id, &result),
			ConversationRouteOutcome::Fresh
		);

		let snapshot = conversations.snapshot();

		assert_eq!(snapshot.submission_result_generation, 1);
		assert!(!snapshot.last_submission_accepted);
		assert_eq!(
			snapshot.command,
			ConversationCommandState::ManualRecovery(
				ConversationRecoveryAction::StartNewConversation
			)
		);
		assert_eq!(conversations.take_history_reload_request(), Some(task.conversation_id));
		assert!(matches!(
			conversations.try_take_dispatch(1, &server_id),
			Some(ConversationDispatch::Query(QueryEnvelope {
				payload: QueryPayload::ListConversations { .. },
				..
			}))
		));
	}

	#[test]
	fn definite_submission_receipt_refusal_retains_the_draft_without_waiting_for_a_result() {
		let (conversations, server_id, _) = connected_conversations();

		assert!(conversations.submit("Keep this refused draft.").is_ok());

		let dispatch =
			conversations.try_take_dispatch(1, &server_id).expect("submission is dispatchable");
		let command = dispatch.command().expect("submission dispatch is a command").clone();

		conversations.command_sent(&dispatch);

		let receipt = CommandReceipt {
			version: CURRENT_VERSION,
			server_id: server_id.clone(),
			client_command_id: command.client_command_id.clone(),
			idempotency_key: command.idempotency_key,
			disposition: ReceiptDisposition::Refused,
			original_client_command_id: command.client_command_id,
		};

		assert_eq!(
			conversations.route_receipt(1, &server_id, &receipt),
			ConversationRouteOutcome::Fresh
		);

		let snapshot = conversations.snapshot();

		assert_eq!(snapshot.command, ConversationCommandState::Refused);
		assert_eq!(snapshot.submission_result_generation, 1);
		assert!(!snapshot.last_submission_accepted);
		assert_eq!(conversations.take_history_reload_request(), None);
	}

	#[test]
	fn unknown_message_stays_blocked_after_reconnect_list_refresh() {
		let (conversations, server, task) = connected_conversations();

		conversations.submit("Possibly executed message").unwrap();

		let original = dispatched_command(&conversations, &server);

		conversations.session_ended(1);
		conversations.bind_session(2, server.clone());

		let query = conversations.try_take_dispatch(2, &server).unwrap().query().unwrap().clone();
		let reply = QueryResultEnvelope {
			version: CURRENT_VERSION,
			server_id: server.clone(),
			query_id: query.query_id,
			payload: QueryResultPayload::Conversations(ConversationListResult::Available(
				ConversationListPage::new(vec![task], None).unwrap(),
			)),
		};

		assert_eq!(
			conversations.route_query_result(2, &server, &reply),
			ConversationRouteOutcome::Fresh
		);
		assert_eq!(
			conversations.ordinary_draft("Possibly executed message").unwrap().unconfirmed,
			vec![original.clone()]
		);
		assert_eq!(conversations.snapshot().command, ConversationCommandState::OutcomeUnknown);
		assert!(!conversations.snapshot().can_submit);
		assert_eq!(
			conversations.submit("Possibly executed message"),
			Err(ConversationInputError::Busy)
		);
		assert!(conversations.check_ordinary_turn(&original));

		let query = conversations.try_take_dispatch(2, &server).unwrap().query().unwrap().clone();
		let CommandPayload::SubmitConversationTurn { conversation_id, turn_id, .. } =
			&original.payload
		else {
			panic!("original turn")
		};
		let outcome = decodex_protocol::ConversationTurnOutcomeState::NotSubmitted;
		let reply = QueryResultEnvelope {
			version: CURRENT_VERSION,
			server_id: server.clone(),
			query_id: query.query_id,
			payload: QueryResultPayload::ConversationTurnOutcome(
				decodex_protocol::ConversationTurnOutcomeResult::Observed {
					conversation_id: conversation_id.clone(),
					turn_id: turn_id.clone(),
					outcome,
				},
			),
		};

		assert_eq!(
			conversations.route_query_result(2, &server, &reply),
			ConversationRouteOutcome::Fresh
		);
		assert_eq!(
			conversations.snapshot().command,
			ConversationCommandState::OutcomeUnknown,
			"observation alone does not acknowledge the original"
		);
		assert_eq!(conversations.acknowledge_ordinary_turn(&original), Some(outcome));
		assert_eq!(conversations.snapshot().command, ConversationCommandState::Idle);
		assert!(conversations.submit("Explicit send after confirmed non-submission").is_ok());
	}

	#[test]
	fn unknown_creation_is_not_settled_by_an_empty_conversation_list() {
		let (conversations, server, _) = connected_conversations();

		conversations.create("Possibly created").unwrap();

		let original = dispatched_command(&conversations, &server);

		conversations.session_ended(1);
		conversations.bind_session(2, server.clone());

		let query = conversations.try_take_dispatch(2, &server).unwrap().query().unwrap().clone();
		let reply = QueryResultEnvelope {
			version: CURRENT_VERSION,
			server_id: server.clone(),
			query_id: query.query_id,
			payload: QueryResultPayload::Conversations(ConversationListResult::Available(
				ConversationListPage::new(vec![], None).unwrap(),
			)),
		};

		assert_eq!(
			conversations.route_query_result(2, &server, &reply),
			ConversationRouteOutcome::Fresh
		);
		assert_eq!(conversations.snapshot().command, ConversationCommandState::OutcomeUnknown);
		assert_eq!(
			conversations.ordinary_draft("Possibly created").unwrap().unconfirmed,
			vec![original]
		);
		assert_eq!(conversations.create("Possibly created"), Err(ConversationInputError::Busy));
	}

	#[test]
	fn sent_command_disconnect_requires_exact_message_outcome() {
		let (conversations, server_id, task) = connected_conversations();

		drop(take_and_mark_command_sent(&conversations, &server_id));

		conversations.session_ended(1);

		{
			let state = conversations.lock();

			assert_eq!(state.command, ConversationCommandState::OutcomeUnknown);
			assert!(state.pending_command.is_none());
			assert!(state.in_flight_command.is_none());
		}

		conversations.bind_session(2, server_id.clone());

		assert_eq!(conversations.snapshot().command, ConversationCommandState::OutcomeUnknown);
		assert_eq!(conversations.submit("retry explicitly"), Err(ConversationInputError::Busy));

		conversations.begin_new();

		assert_eq!(conversations.snapshot().command, ConversationCommandState::OutcomeUnknown);
		assert_eq!(conversations.create("new conversation"), Err(ConversationInputError::Busy));

		let query = match conversations
			.try_take_dispatch(2, &server_id)
			.expect("reconnect queues authoritative list readback")
		{
			ConversationDispatch::Query(query) => query,
			ConversationDispatch::Command(_) => panic!("unknown outcome must not auto-resubmit"),
		};
		let result = QueryResultEnvelope {
			version: CURRENT_VERSION,
			server_id: server_id.clone(),
			query_id: query.query_id,
			payload: QueryResultPayload::Conversations(ConversationListResult::Available(
				ConversationListPage::new(vec![task.clone()], None).expect("test page is valid"),
			)),
		};

		assert_eq!(
			conversations.route_query_result(2, &server_id, &result),
			ConversationRouteOutcome::Fresh
		);

		let reconciled = conversations.snapshot();

		assert_eq!(reconciled.command, ConversationCommandState::OutcomeUnknown);
		assert_eq!(reconciled.tasks, vec![task.clone()]);
		assert!(!reconciled.can_submit, "new creation still needs current defaults");
		assert!(conversations.select(task.conversation_id));
		assert_eq!(conversations.submit("retry explicitly"), Err(ConversationInputError::Busy));

		seed_execution_catalog(&conversations);
		conversations.cycle_model();
		conversations.cycle_reasoning_effort();

		assert!(conversations.select_service_tier(decodex_protocol::ServiceTier::standard()));
		assert_eq!(conversations.submit("retry explicitly"), Err(ConversationInputError::Busy));
	}

	#[test]
	fn send_failure_requires_exact_message_outcome() {
		let (conversations, server_id, task) = connected_conversations();

		assert!(conversations.submit("possibly accepted").is_ok());

		let dispatch =
			conversations.try_take_dispatch(1, &server_id).expect("queued command is dispatchable");

		assert!(matches!(&dispatch, ConversationDispatch::Command(_)));

		conversations.command_send_failed(&dispatch);

		{
			let state = conversations.lock();

			assert_eq!(state.command, ConversationCommandState::OutcomeUnknown);
			assert!(state.pending_command.is_none());
			assert!(state.in_flight_command.is_none());
		}

		conversations.session_ended(1);
		conversations.bind_session(2, server_id.clone());

		assert_eq!(conversations.submit("retry explicitly"), Err(ConversationInputError::Busy));

		let query = match conversations
			.try_take_dispatch(2, &server_id)
			.expect("reconnect queues authoritative list readback")
		{
			ConversationDispatch::Query(query) => query,
			ConversationDispatch::Command(_) => panic!("failed send must not auto-resubmit"),
		};
		let result = QueryResultEnvelope {
			version: CURRENT_VERSION,
			server_id: server_id.clone(),
			query_id: query.query_id,
			payload: QueryResultPayload::Conversations(ConversationListResult::Available(
				ConversationListPage::new(vec![task.clone()], None).expect("test page is valid"),
			)),
		};

		assert_eq!(
			conversations.route_query_result(2, &server_id, &result),
			ConversationRouteOutcome::Fresh
		);
		assert_eq!(conversations.snapshot().command, ConversationCommandState::OutcomeUnknown);
		assert!(conversations.select(task.conversation_id));
		assert_eq!(conversations.submit("retry explicitly"), Err(ConversationInputError::Busy));
	}

	#[test]
	fn acceptance_unknown_result_retains_the_readback_fence() {
		let (conversations, server_id, task) = connected_conversations();

		conversations.activate();

		let old_query =
			conversations.try_take_dispatch(1, &server_id).unwrap().query().unwrap().clone();
		let dispatch = take_and_mark_command_sent(&conversations, &server_id);
		let command = dispatch.command().expect("the sent dispatch is a command");
		let result = CommandResultEnvelope {
			version: CURRENT_VERSION,
			server_id: server_id.clone(),
			client_command_id: command.client_command_id.clone(),
			idempotency_key: command.idempotency_key.clone(),
			outcome: CommandOutcome::AcceptanceUnknown,
			entity_revision: None,
			payload: None,
			error: Some(CommandError::AcceptanceUnknown),
		};

		assert_eq!(
			conversations.route_command_result(1, &server_id, &result),
			ConversationRouteOutcome::Fresh
		);

		{
			let state = conversations.lock();

			assert_eq!(state.command, ConversationCommandState::OutcomeUnknown);
			assert!(state.pending_command.is_none());
			assert!(state.in_flight_command.is_none());
		}

		assert_eq!(conversations.submit("retry explicitly"), Err(ConversationInputError::Busy));

		conversations.begin_new();

		assert_eq!(conversations.snapshot().command, ConversationCommandState::OutcomeUnknown);

		conversations.route_query_result(
			1,
			&server_id,
			&QueryResultEnvelope {
				version: CURRENT_VERSION,
				server_id: server_id.clone(),
				query_id: old_query.query_id,
				payload: QueryResultPayload::Conversations(ConversationListResult::Available(
					ConversationListPage::new(vec![task.clone()], None).unwrap(),
				)),
			},
		);

		assert_eq!(conversations.snapshot().command, ConversationCommandState::OutcomeUnknown);

		let dispatch = conversations
			.try_take_dispatch(1, &server_id)
			.expect("unknown result queues readback on the current connection");
		let query = dispatch.query().expect("never replay the submission");

		conversations.route_query_result(
			1,
			&server_id,
			&QueryResultEnvelope {
				version: CURRENT_VERSION,
				server_id: server_id.clone(),
				query_id: query.query_id.clone(),
				payload: QueryResultPayload::Conversations(ConversationListResult::Available(
					ConversationListPage::new(vec![task], None).unwrap(),
				)),
			},
		);

		assert_eq!(conversations.snapshot().command, ConversationCommandState::OutcomeUnknown);
		assert!(!conversations.snapshot().last_submission_accepted);
		assert!(conversations.try_take_dispatch(1, &server_id).is_none());
	}

	#[test]
	fn waiting_recovery_replaces_the_archived_source_with_its_successor() {
		let (conversations, server_id, existing) = connected_conversations();
		let source = conversation_summary(
			existing.conversation_id.clone(),
			EntityRevision(1),
			1,
			None,
			None,
			ConversationState::QuotaExhausted,
			None,
			Some(ConversationRecoveryAction::CreateRoutingSuccessor),
		)
		.expect("waiting source projection is valid");

		{
			let mut state = conversations.lock();

			state.tasks = vec![source.clone()];
			state.selected = Some(source.conversation_id.clone());
		}

		assert_eq!(
			conversations.submit("must remain in the composer"),
			Err(ConversationInputError::NotReady)
		);
		assert_eq!(conversations.recover_selected(), Ok(()));

		let dispatch = conversations
			.try_take_dispatch(1, &server_id)
			.expect("routing successor command is dispatchable");
		let command = dispatch.command().expect("recovery dispatch is a command");

		assert!(matches!(
			&command.payload,
			CommandPayload::CreateConversationRoutingSuccessor { conversation_id }
				if conversation_id == &source.conversation_id
		));
		assert_eq!(command.expected_revision, Some(source.conversation_revision));

		conversations.command_sent(&dispatch);

		let successor_id =
			EntityId::new("00000000-0000-4000-8000-000000000003").expect("test ID is valid");
		let successor = conversation_summary(
			successor_id.clone(),
			EntityRevision(1),
			1,
			None,
			None,
			ConversationState::RoutingPending,
			None,
			Some(ConversationRecoveryAction::ResumeRouting),
		)
		.expect("successor projection is valid");
		let result = CommandResultEnvelope {
			version: CURRENT_VERSION,
			server_id: server_id.clone(),
			client_command_id: command.client_command_id.clone(),
			idempotency_key: command.idempotency_key.clone(),
			outcome: CommandOutcome::Succeeded,
			entity_revision: Some(successor.conversation_revision),
			payload: Some(ResultPayload::ConversationRoutingSuccessorAccepted {
				source_conversation_id: source.conversation_id.clone(),
				source_conversation_revision: EntityRevision(2),
				successor: successor.clone(),
			}),
			error: None,
		};

		assert_eq!(
			conversations.route_command_result(1, &server_id, &result),
			ConversationRouteOutcome::Fresh
		);

		let snapshot = conversations.snapshot();

		assert_eq!(snapshot.tasks, vec![successor]);
		assert_eq!(snapshot.selected, Some(successor_id));
		assert_eq!(snapshot.command, ConversationCommandState::Accepted);
	}

	#[test]
	fn routing_successor_lost_response_reconnect_selects_exact_redirect_and_removes_archived_source()
	 {
		assert_routing_successor_recovery(false);
	}

	fn restore_routing_controller(
		conversations: Conversations,
		server_id: &ServerId,
		cold: bool,
	) -> Conversations {
		if !cold {
			return conversations;
		}

		let draft = conversations.ordinary_draft("Preserved source text").expect("saved draft");
		let (restored, _, _) = connected_conversations();

		assert!(restored.restore_ordinary_draft(&draft));

		restored.session_ended(1);
		restored.bind_session(2, server_id.clone());

		restored
	}

	fn acknowledge_routing_redirect(
		controller: &Conversations,
		server: &ServerId,
		payload: &QueryResultPayload,
	) {
		let original = controller.ordinary_control_states()[0].0.clone();

		controller.lock().pending_query = None;

		assert!(controller.check_ordinary_control(&original));

		let dispatch = controller.try_take_dispatch(2, server).expect("query");
		let query = dispatch.query().expect("no replay");

		assert_eq!(
			controller.route_query_result(
				2,
				server,
				&QueryResultEnvelope {
					version: CURRENT_VERSION,
					server_id: server.clone(),
					query_id: query.query_id.clone(),
					payload: payload.clone(),
				}
			),
			ConversationRouteOutcome::Fresh
		);
		assert!(controller.acknowledge_ordinary_control(&original));
		assert!(controller.ordinary_control_states().is_empty());
	}

	fn assert_routing_successor_recovery(cold: bool) {
		let (conversations, server_id, existing) = connected_conversations();
		let source = conversation_summary(
			existing.conversation_id,
			EntityRevision(1),
			1,
			None,
			None,
			ConversationState::QuotaExhausted,
			None,
			Some(ConversationRecoveryAction::CreateRoutingSuccessor),
		)
		.expect("waiting source projection is valid");

		send_routing_successor_and_reconnect_without_result(&conversations, &server_id, &source);

		let conversations = restore_routing_controller(conversations, &server_id, cold);
		let successor_id =
			EntityId::new("00000000-0000-4000-8000-000000000003").expect("test ID is valid");
		let successor = conversation_summary(
			successor_id.clone(),
			EntityRevision(1),
			2,
			None,
			None,
			ConversationState::RoutingPending,
			None,
			Some(ConversationRecoveryAction::ResumeRouting),
		)
		.expect("successor projection is valid");
		let list_dispatch = conversations.try_take_dispatch(2, &server_id).expect("list readback");
		let list =
			list_dispatch.query().expect("unknown outcome must not resend the command").clone();

		assert!(matches!(&list.payload, QueryPayload::ListConversations { .. }));

		let list_result = QueryResultEnvelope {
			version: CURRENT_VERSION,
			server_id: server_id.clone(),
			query_id: list.query_id,
			payload: QueryResultPayload::Conversations(ConversationListResult::Available(
				ConversationListPage::new(vec![successor.clone()], None)
					.expect("test page is valid"),
			)),
		};

		assert_eq!(
			conversations.route_query_result(2, &server_id, &list_result),
			ConversationRouteOutcome::Fresh
		);

		let listed = conversations.snapshot();

		assert_eq!(listed.selected, Some(source.conversation_id.clone()));
		assert_eq!(listed.command, ConversationCommandState::OutcomeUnknown);
		assert!(!listed.can_submit);
		assert_eq!(conversations.submit("must remain fenced"), Err(ConversationInputError::Busy));

		let redirect_result = read_routing_successor_redirect(
			&conversations,
			&server_id,
			&source,
			&successor_id,
			&successor,
		);
		let successor_query = match conversations
			.try_take_dispatch(2, &server_id)
			.expect("exact redirect queues the successor projection read")
		{
			ConversationDispatch::Query(query) => query,
			ConversationDispatch::Command(_) => {
				panic!("reconciliation must not resend the command")
			},
		};

		assert!(matches!(
			&successor_query.payload,
			QueryPayload::GetConversation { conversation_id } if conversation_id == &successor_id
		));

		let mut successor = successor;

		successor.conversation_revision = EntityRevision(2);
		successor.projection_updated_at_micros = 3;

		let successor_result = QueryResultEnvelope {
			version: CURRENT_VERSION,
			server_id: server_id.clone(),
			query_id: successor_query.query_id,
			payload: QueryResultPayload::Conversation(ConversationResult::Available(
				successor.clone(),
			)),
		};

		assert_eq!(
			conversations.route_query_result(2, &server_id, &successor_result),
			ConversationRouteOutcome::Fresh
		);

		let reconciled = conversations.snapshot();

		assert_eq!(reconciled.tasks, vec![successor]);
		assert_eq!(reconciled.selected, Some(successor_id));
		assert_eq!(reconciled.command, ConversationCommandState::OutcomeUnknown);

		acknowledge_routing_redirect(&conversations, &server_id, &redirect_result.payload);

		assert!(!reconciled.can_submit, "successor settings must not come from the source editor");

		seed_execution_catalog(&conversations);
		conversations.cycle_model();
		conversations.cycle_reasoning_effort();

		assert!(conversations.select_service_tier(decodex_protocol::ServiceTier::standard()));
		assert!(conversations.snapshot().can_submit);
	}

	#[test]
	fn routing_reconciliation_does_not_unlock_unrelated_saved_input() {
		let (controller, _, original) =
			recorded_turn_fixture(decodex_protocol::ConversationTurnOutcomeState::Unknown);

		controller.lock().finish_routing_successor_reconciliation();

		assert_eq!(controller.snapshot().command, ConversationCommandState::OutcomeUnknown);
		assert_eq!(controller.submit("must remain blocked"), Err(ConversationInputError::Busy));
		assert!(
			controller.ordinary_draft("Later text").expect("draft").unconfirmed.contains(&original)
		);
	}

	#[test]
	fn routing_successor_cold_restore_selects_exact_redirect_without_replay() {
		assert_routing_successor_recovery(true);
	}

	#[test]
	fn routing_successor_mismatched_redirect_keeps_outcome_unknown_and_prohibits_resend() {
		let (conversations, server_id, existing) = connected_conversations();
		let source = conversation_summary(
			existing.conversation_id,
			EntityRevision(1),
			1,
			None,
			None,
			ConversationState::QuotaExhausted,
			None,
			Some(ConversationRecoveryAction::CreateRoutingSuccessor),
		)
		.expect("waiting source projection is valid");

		send_routing_successor_and_reconnect_without_result(&conversations, &server_id, &source);

		let list = conversations
			.try_take_dispatch(2, &server_id)
			.and_then(|dispatch| dispatch.query().cloned())
			.expect("reconnect queues list readback without resending the command");
		let list_result = QueryResultEnvelope {
			version: CURRENT_VERSION,
			server_id: server_id.clone(),
			query_id: list.query_id,
			payload: QueryResultPayload::Conversations(ConversationListResult::Available(
				ConversationListPage::new(Vec::new(), None).expect("test page is valid"),
			)),
		};

		assert_eq!(
			conversations.route_query_result(2, &server_id, &list_result),
			ConversationRouteOutcome::Fresh
		);

		let source_query = conversations
			.try_take_dispatch(2, &server_id)
			.and_then(|dispatch| dispatch.query().cloned())
			.expect("complete list queues the exact source read");
		let mismatched_source =
			EntityId::new("00000000-0000-4000-8000-000000000004").expect("test ID is valid");
		let successor_id =
			EntityId::new("00000000-0000-4000-8000-000000000003").expect("test ID is valid");
		let redirect_result = QueryResultEnvelope {
			version: CURRENT_VERSION,
			server_id: server_id.clone(),
			query_id: source_query.query_id,
			payload: QueryResultPayload::Conversation(
				ConversationResult::RoutingSuccessorRedirect {
					source_conversation_id: mismatched_source,
					source_conversation_revision: EntityRevision(2),
					successor_conversation_id: successor_id,
					successor_conversation_revision: EntityRevision(1),
				},
			),
		};

		assert_eq!(
			conversations.route_query_result(2, &server_id, &redirect_result),
			ConversationRouteOutcome::Refused
		);

		let snapshot = conversations.snapshot();

		assert_eq!(snapshot.selected, Some(source.conversation_id));
		assert_eq!(snapshot.command, ConversationCommandState::OutcomeUnknown);
		assert!(!snapshot.can_submit);
		assert_eq!(conversations.submit("must remain fenced"), Err(ConversationInputError::Busy));
		assert!(conversations.try_take_dispatch(2, &server_id).is_none());
	}

	#[test]
	fn model_review_refresh_requires_explicit_confirmation_and_ignores_stale_selection() {
		for stale in [false, true] {
			let (conversations, server_id, original) = catalog_conversations();
			let models = conversations.snapshot().catalog.expect("fixture catalog");
			let task = conversation_summary(
				original.conversation_id.clone(),
				EntityRevision(1),
				2,
				None,
				None,
				ConversationState::ModelSettingsReviewRequired,
				None,
				Some(ConversationRecoveryAction::ReviewModelSettings),
			)
			.expect("blocked task");

			{
				let mut state = conversations.lock();

				state.tasks = vec![task.clone()];

				state.clear_catalog();
			}

			assert!(matches!(
				conversations.confirm_model_review(),
				Err(ConversationInputError::NotReady)
			));
			assert!(conversations.refresh_catalog());

			let query = conversations
				.try_take_dispatch(1, &server_id)
				.expect("review dispatch")
				.query()
				.expect("review query")
				.clone();

			assert!(
				matches!(&query.payload, QueryPayload::GetConversationModelReview { conversation_id, expected_revision }
                if conversation_id == &task.conversation_id && *expected_revision == task.conversation_revision)
			);

			let execution = ConversationExecutionSettings::new(
				models[0].model.clone(),
				ConversationReasoningEffort::High,
				decodex_protocol::ServiceTier::standard(),
			);
			let source = decodex_protocol::InitialModelSource {
				account_id: EntityId::new("11234567-89ab-4def-8123-456789abcdef").expect("account"),
				account_revision: 7,
			};
			let result = QueryResultEnvelope {
				version: CURRENT_VERSION,
				server_id: server_id.clone(),
				query_id: query.query_id,
				payload: QueryResultPayload::ConversationModelReview(
					decodex_protocol::ConversationModelReviewResult::Available(Box::new(
						decodex_protocol::ConversationModelReview {
							conversation_id: task.conversation_id.clone(),
							conversation_revision: task.conversation_revision,
							message: HistoryText::new("Keep the original request")
								.expect("saved input"),
							execution: execution.clone(),
							catalog: decodex_protocol::InitialModelCatalogResult::Available {
								account_id: source.account_id.clone(),
								account_revision: source.account_revision,
								working_directory: ConversationWorkingDirectory::new(
									"/tmp/original-request",
								)
								.expect("original cwd"),
								models,
								defaults: None,
							},
						},
					)),
				),
			};

			if stale {
				conversations.begin_new();
			}

			conversations.route_query_result(1, &server_id, &result);

			assert!(
				conversations.try_take_dispatch(1, &server_id).is_none(),
				"refresh alone cannot send"
			);

			if stale {
				assert!(conversations.snapshot().model_review_message.is_none());
				assert!(conversations.confirm_model_review().is_err());

				continue;
			}

			assert_eq!(
				conversations.snapshot().model_review_message.as_deref(),
				Some("Keep the original request")
			);

			conversations.confirm_model_review().expect("explicit confirmation");

			let command = conversations
				.try_take_dispatch(1, &server_id)
				.expect("confirmation dispatch")
				.command()
				.expect("confirmation command")
				.clone();

			assert_eq!(command.expected_revision, Some(task.conversation_revision));
			assert!(matches!(command.payload, CommandPayload::ReviewConversationModelSettings {
                conversation_id, execution: selected, source: observed,
            } if conversation_id == task.conversation_id && selected == execution && observed == source));
		}
	}

	#[test]
	fn model_review_lost_response_reads_state_without_resending_or_clearing_later_drafts() {
		for stage in 0..3 {
			let (conversations, server_id, original) = catalog_conversations();
			let blocked = conversation_summary(
				original.conversation_id.clone(),
				EntityRevision(1),
				2,
				None,
				None,
				ConversationState::ModelSettingsReviewRequired,
				None,
				Some(ConversationRecoveryAction::ReviewModelSettings),
			)
			.expect("blocked task");

			{
				let mut state = conversations.lock();

				state.tasks = vec![blocked.clone()];
				state.catalog_source = Some(CatalogSource::Review {
					task: Box::new(blocked.clone()),
					source: decodex_protocol::InitialModelSource {
						account_id: EntityId::new("11234567-89ab-4def-8123-456789abcdef")
							.expect("account"),
						account_revision: 1,
					},
					message: HistoryText::new("Original saved message").expect("saved input"),
				});
			}

			let before = conversations.snapshot();

			conversations.confirm_model_review().expect("explicit confirmation");

			let dispatch =
				conversations.try_take_dispatch(1, &server_id).expect("confirmation dispatch");

			assert!(matches!(
				dispatch.command().expect("command").payload,
				CommandPayload::ReviewConversationModelSettings { .. }
			));

			conversations.command_sent(&dispatch);
			conversations.session_ended(1);
			conversations.bind_session(2, server_id.clone());

			assert_eq!(conversations.snapshot().command, ConversationCommandState::OutcomeUnknown);
			assert!(conversations.confirm_model_review().is_err());

			let query = conversations
				.try_take_dispatch(2, &server_id)
				.expect("readback")
				.query()
				.expect("read-only recovery")
				.clone();
			let current = match stage {
				0 => blocked,
				1 => conversation_summary(
					original.conversation_id.clone(),
					EntityRevision(2),
					3,
					None,
					None,
					ConversationState::RoutingPending,
					None,
					Some(ConversationRecoveryAction::ResumeRouting),
				)
				.expect("confirmed but unstarted"),
				_ => conversation_summary(
					original.conversation_id.clone(),
					EntityRevision(2),
					3,
					original.runtime_session_id.clone(),
					original.runtime_session_revision,
					ConversationState::Ready,
					None,
					None,
				)
				.expect("started task"),
			};

			conversations.route_query_result(
				2,
				&server_id,
				&QueryResultEnvelope {
					version: CURRENT_VERSION,
					server_id: server_id.clone(),
					query_id: query.query_id,
					payload: QueryResultPayload::Conversations(ConversationListResult::Available(
						ConversationListPage::new(vec![current.clone()], None)
							.expect("complete authoritative readback"),
					)),
				},
			);

			let after = conversations.snapshot();

			assert_eq!(after.command, ConversationCommandState::Idle);
			assert_eq!(after.selected_task(), Some(&current));
			assert_eq!(after.submission_result_generation, before.submission_result_generation);
			assert_eq!(after.last_submission_accepted, before.last_submission_accepted);
			assert!(
				after.model_review_message.is_none(),
				"old discovery is invalid after reconnect"
			);
			assert!(
				conversations.try_take_dispatch(2, &server_id).is_none(),
				"never replay confirmation or the saved prompt"
			);
		}
	}
}
#[cfg(test)]
#[path = "conversation_creation_defaults_tests.rs"]
pub(crate) mod creation_defaults_tests;
