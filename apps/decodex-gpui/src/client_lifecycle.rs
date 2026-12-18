//! Private bounded composition of the retained session and disposable client cache.

#[path = "account_observation_wait.rs"] mod account_observation;

#[cfg(target_os = "macos")] use std::os::unix::fs::MetadataExt as _;
use std::{
	collections::{HashMap, HashSet},
	env,
	path::{Path, PathBuf},
	sync::{
		Arc,
		atomic::{AtomicBool, Ordering},
	},
	time::Duration,
};

use tokio::{
	sync::{
		Notify, mpsc,
		mpsc::{UnboundedReceiver, UnboundedSender},
		watch::Receiver,
	},
	time,
};

use crate::{
	account_profile::{AccountProfileController, AccountProfileRouteOutcome},
	accounts::{AccountDispatch, AccountRouteOutcome, AccountsController},
	client_cache::{
		CacheAuthority, CacheError, CacheLimits, ClientCache, GenerationInspection,
		ObjectCertainty, ObjectInput,
	},
	component_runtime::Snapshot,
	conversations::{ConversationDispatch, ConversationRouteOutcome, Conversations},
	desktop_settings::{
		DesktopSettingsController, DesktopSettingsDispatch, DesktopSettingsRouteOutcome,
	},
	health_query::{HealthDispatch, HealthQuery, HealthRouteOutcome},
	history_pager::{HistoryDispatch, HistoryPager, HistoryRouteOutcome},
};
use account_observation::Wait;
use decodex_protocol::{
	AccountObservationSignal, ApplicationConfirmation, CURRENT_VERSION, ClientFailure,
	CommandEnvelope, CommandReceipt, CommandResultEnvelope, Cursor, EntityId, EntityRevision,
	EventEnvelope, EventPayload, QueryEnvelope, QueryPayload, QueryResultEnvelope, RetainedSession,
	RetainedSessionConfig, RetainedSessionFailure, ServerId, SessionCancellation,
	SessionCheckpoint, SessionDelivery, SnapshotEnvelope, SnapshotItem,
};

const RETRY_DELAYS: [Duration; 4] = [
	Duration::from_millis(100),
	Duration::from_millis(250),
	Duration::from_millis(500),
	Duration::from_secs(1),
];
const MAX_CONNECTION_ATTEMPTS: u8 = 5;
const PRODUCTION_CACHE_BYTES: u64 = 64 * 1_024 * 1_024;
const PRODUCTION_CACHE_OBJECTS: usize = 2_048;
const PRODUCTION_CACHE_GENERATIONS: usize = 16;
const CLIENT_CACHE_SCHEMA_GENERATION: u64 = 1;
const HISTORY_PAGE_CACHE_SCHEMA_GENERATION: u32 = 1;

pub(crate) trait LocalServiceLauncher: Send + Sync {
	fn start(&mut self) -> ServiceStartup;
	fn listening(&self) -> Option<&Notify> {
		None
	}
}

/// The single private seam around retained-session operations and retry time.
trait LifecycleIo {
	type Confirmation;

	async fn connect(
		&mut self,
		config: &RetainedSessionConfig,
		checkpoint: Option<SessionCheckpoint>,
		cancellation: &LifecycleCancellation,
	) -> Result<Option<SessionCheckpoint>, RetainedSessionFailure>;
	async fn next(&mut self) -> Result<Delivery<Self::Confirmation>, RetainedSessionFailure>;
	async fn send_command(
		&mut self,
		command: CommandEnvelope,
	) -> Result<(), RetainedSessionFailure>;
	async fn send_query(&mut self, query: QueryEnvelope) -> Result<(), RetainedSessionFailure>;
	fn confirm_applied(
		&mut self,
		confirmation: Self::Confirmation,
	) -> Result<SessionCheckpoint, RetainedSessionFailure>;
	async fn close(&mut self) -> Result<(), RetainedSessionFailure>;

	async fn backoff(
		&mut self,
		delay: Duration,
		cancellation: &LifecycleCancellation,
	) -> Result<(), RetainedSessionFailure>;
}

pub(crate) enum ServiceStartup {
	Connecting,
	Preparing { failed: bool, updates: Receiver<Snapshot> },
}

/// State rendered by the later shell without exposing transport or cache internals.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum ConnectionView {
	/// Runtime setup is separate from connection retries and remains manually retryable.
	PreparingComponents { failed: bool },
	/// One caller-owned connection attempt is in progress.
	Connecting { attempt: u8 },
	/// A verified retained session is online.
	Online { generation: u64, applied: Option<Cursor> },
	/// A transient failure is waiting for its deterministic retry.
	OfflineRetrying { next_attempt: u8, delay: Duration },
	/// Protocol compatibility is closed until client or server replacement.
	Incompatible(CompatibilityReason),
	/// Data or identity is isolated under an explicit recovery lifetime.
	Quarantined { reason: QuarantineReason, recovery: QuarantineRecovery },
	/// Cooperative terminal shutdown is closing the owned session.
	ShuttingDown,
	/// No connection attempt or retained session remains owned.
	Stopped,
}

/// Closed compatibility states that deterministic retry cannot repair.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum CompatibilityReason {
	Startup(ClientFailure),
	InvalidEndpoint,
	ProtocolMinor,
	PublicationIdentityUnavailable,
}

/// Why checkpoint and cache reuse lost authority.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum QuarantineReason {
	StableServerIdentity,
	AuthorityChanged,
	PublicationInstanceChanged,
	CheckpointMismatch,
	CacheCorrupt,
	CacheRootUnsafe,
	ContentAttestation,
	ApplicationOrder,
	ApplicationConfirmation,
	StaleConnectionGeneration,
}

/// Exact lifetime and replacement rule for quarantined material.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum QuarantineRecovery {
	/// Keep the old immutable generation for inspection, but never reuse its checkpoint.
	VerifiedSnapshotReplacement,
	/// The complete disposable cache was removed before an empty rebuild.
	DisposedBeforeRebuild,
	/// The filesystem root or stable identity is unsafe and requires operator replacement.
	OperatorRequired,
}

/// Terminal result of the caller-owned lifecycle future.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum RunResult {
	Stopped,
	RetryExhausted,
	Incompatible,
	Quarantined,
}

/// Construction failures that occur before any connection attempt.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum LifecycleBuildError {
	Cache(CacheError),
}

enum Delivery<C> {
	Snapshot { snapshot: SnapshotEnvelope, confirmation: C },
	Event { event: EventEnvelope, confirmation: C },
	QueryResult(QueryResultEnvelope),
	CommandReceipt(CommandReceipt),
	CommandResult(CommandResultEnvelope),
}

enum SessionStep<C> {
	Delivery(Box<Result<Delivery<C>, RetainedSessionFailure>>),
	Account(AccountDispatch),
	AccountProfile(QueryEnvelope),
	AccountObservation((QueryEnvelope, Result<AccountObservationSignal, ClientFailure>)),
	DesktopSettings(DesktopSettingsDispatch),
	Health(HealthDispatch),
	History(HistoryDispatch),
	Conversation(ConversationDispatch),
}

/// Cloneable cooperative shutdown handle for the one caller-owned run future.
#[derive(Clone, Debug)]
pub(crate) struct LifecycleCancellation {
	inner: Arc<CancellationInner>,
}
impl LifecycleCancellation {
	fn new() -> Self {
		Self {
			inner: Arc::new(CancellationInner {
				cancelled: AtomicBool::new(false),
				notify: Notify::new(),
				session: SessionCancellation::new(),
			}),
		}
	}

	/// Request terminal shutdown during connect, receive, or backoff.
	pub(crate) fn cancel(&self) {
		if !self.inner.cancelled.swap(true, Ordering::AcqRel) {
			self.inner.session.cancel();
			self.inner.notify.notify_waiters();
		}
	}

	fn is_cancelled(&self) -> bool {
		self.inner.cancelled.load(Ordering::Acquire)
	}

	fn session(&self) -> SessionCancellation {
		self.inner.session.clone()
	}

	async fn cancelled(&self) {
		loop {
			let notified = self.inner.notify.notified();

			if self.is_cancelled() {
				return;
			}

			notified.await;
		}
	}
}

/// Private lifecycle owner retained by the production shell.
pub(crate) struct ClientLifecycle {
	config: RetainedSessionConfig,
	server_id: ServerId,
	cache_parent: PathBuf,
	cache_limits: CacheLimits,
	cache_authority: CacheAuthority,
	cache: Option<ClientCache>,
	accounts: AccountsController,
	account_profile: AccountProfileController,
	desktop_settings: DesktopSettingsController,
	health_query: HealthQuery,
	history_pager: HistoryPager,
	conversations: Conversations,
	state: HashMap<String, AppliedEntity>,
	last_cursor: Option<Cursor>,
	binding: Option<CacheBinding>,
	quarantine: Option<Quarantine>,
	connection_generation: u64,
	view: ConnectionView,
	view_observer: Option<UnboundedSender<ConnectionView>>,
	first_online: Option<Box<dyn FnOnce(u64) + Send>>,
	cancellation: LifecycleCancellation,
	service_launcher: Option<Box<dyn LocalServiceLauncher>>,
}
impl ClientLifecycle {
	/// Construct the production lifecycle without exposing disposable-cache policy to the shell.
	pub(crate) fn production(config: RetainedSessionConfig) -> Result<Self, LifecycleBuildError> {
		Self::production_with_temp_dir(config, &env::temp_dir())
	}

	fn production_with_temp_dir(
		config: RetainedSessionConfig,
		temp_dir: &Path,
	) -> Result<Self, LifecycleBuildError> {
		let cache_limits = CacheLimits::new(
			PRODUCTION_CACHE_BYTES,
			PRODUCTION_CACHE_OBJECTS,
			PRODUCTION_CACHE_GENERATIONS,
		)
		.expect("fixed production cache limits are valid");
		let cache_parent = production_cache_parent(temp_dir)?;

		Self::new(config, cache_parent, cache_limits, CLIENT_CACHE_SCHEMA_GENERATION)
	}

	/// Bind the lifecycle to one exact stable server, protocol/schema generation, and cache parent.
	fn new(
		config: RetainedSessionConfig,
		cache_parent: impl Into<PathBuf>,
		cache_limits: CacheLimits,
		schema_generation: u64,
	) -> Result<Self, LifecycleBuildError> {
		let server_id = config.expected_server_id().clone();
		let cache_authority = CacheAuthority::new(&server_id, CURRENT_VERSION, schema_generation)
			.map_err(LifecycleBuildError::Cache)?;
		let cache_parent = cache_parent.into();
		let client_cache_root = cache_parent.join("client-cache");
		let (cache, quarantine) =
			initialize_cache(&client_cache_root, cache_limits, cache_authority.clone());
		let history_pager =
			HistoryPager::production(&cache_parent, HISTORY_PAGE_CACHE_SCHEMA_GENERATION);
		// A disposable cache rebuild is preparation, not a connection failure.
		// Keep its quarantine internally until a fresh snapshot is verified.
		let view = quarantine
			.filter(|q| q.recovery == QuarantineRecovery::OperatorRequired)
			.map_or(ConnectionView::Connecting { attempt: 1 }, |quarantine| {
				ConnectionView::Quarantined {
					reason: quarantine.reason,
					recovery: quarantine.recovery,
				}
			});

		Ok(Self {
			config,
			server_id,
			cache_parent,
			cache_limits,
			cache_authority,
			cache,
			accounts: AccountsController::production(),
			account_profile: AccountProfileController::production(),
			desktop_settings: DesktopSettingsController::production(),
			health_query: HealthQuery::production(),
			history_pager,
			conversations: Conversations::production(),
			state: HashMap::new(),
			last_cursor: None,
			binding: None,
			quarantine,
			connection_generation: 0,
			view,
			view_observer: None,
			first_online: None,
			cancellation: LifecycleCancellation::new(),
			service_launcher: None,
		})
	}

	pub(crate) fn set_service_launcher(&mut self, launcher: impl LocalServiceLauncher + 'static) {
		self.service_launcher = Some(Box::new(launcher));
	}

	pub(crate) fn on_first_online(&mut self, callback: impl FnOnce(u64) + Send + 'static) {
		self.first_online = Some(Box::new(callback));
	}

	/// Current narrow shell-facing state.
	pub(crate) const fn view(&self) -> ConnectionView {
		self.view
	}

	/// Observe every subsequent shell-facing state transition from one bounded run.
	pub(crate) fn observe_views(&mut self) -> UnboundedReceiver<ConnectionView> {
		let (sender, receiver) = mpsc::unbounded_channel();
		let _ = sender.send(self.view());

		self.view_observer = Some(sender);

		receiver
	}

	/// Cooperative handle that can terminate the caller-owned run future.
	pub(crate) fn cancellation(&self) -> LifecycleCancellation {
		self.cancellation.clone()
	}

	/// Clone the presentation-neutral history controller before moving the lifecycle task.
	pub(crate) fn history_pager(&self) -> HistoryPager {
		self.history_pager.clone()
	}

	/// Clone the presentation-neutral Health controller before moving the lifecycle task.
	pub(crate) fn health_query(&self) -> HealthQuery {
		self.health_query.clone()
	}

	/// Clone the presentation-neutral account-pool controller.
	pub(crate) fn accounts(&self) -> AccountsController {
		self.accounts.clone()
	}

	/// Clone the presentation-neutral selected account-profile controller.
	pub(crate) fn account_profile(&self) -> AccountProfileController {
		self.account_profile.clone()
	}

	/// Clone the presentation-neutral persistent desktop settings controller.
	pub(crate) fn desktop_settings(&self) -> DesktopSettingsController {
		self.desktop_settings.clone()
	}

	/// Clone the presentation-neutral ordinary Conversations controller.
	pub(crate) fn conversations(&self) -> Conversations {
		self.conversations.clone()
	}

	/// Run the bounded lifecycle without spawning or detaching any work.
	pub(crate) async fn run(&mut self) -> RunResult {
		self.run_with_io(&mut TokioIo { session: None }).await
	}

	async fn start_local_service(&mut self) -> bool {
		while let Some(ServiceStartup::Preparing { failed, mut updates }) =
			self.service_launcher.as_mut().map(|launcher| launcher.start())
		{
			let view = ConnectionView::PreparingComponents { failed };

			if self.view != view {
				self.set_view(view);
			}

			tokio::select! {
				() = self.cancellation.cancelled() => return false,
				change = updates.changed() => if change.is_err() { return false; },
			}
		}

		true
	}

	async fn run_with_io<I>(&mut self, io: &mut I) -> RunResult
	where
		I: LifecycleIo,
	{
		if self.cache.is_none() {
			return RunResult::Quarantined;
		}
		if self.cancellation.is_cancelled() {
			return self.finish_shutdown().await;
		}

		for attempt in 1..=MAX_CONNECTION_ATTEMPTS {
			let generation = match self.begin_attempt(attempt) {
				Ok(generation) => generation,
				Err(()) => return RunResult::Quarantined,
			};
			let checkpoint = self.reusable_checkpoint();
			let requested_checkpoint = checkpoint.clone();
			let connected_checkpoint =
				io.connect(&self.config, checkpoint, &self.cancellation).await;

			if self.ensure_generation(generation).is_err() {
				return RunResult::Quarantined;
			}

			let connected_checkpoint = match connected_checkpoint {
				Ok(checkpoint) => checkpoint,
				Err(failure) => {
					if let Some(result) = self.closed_failure(failure) {
						return result;
					}

					let local_endpoint =
						failure == RetainedSessionFailure::LocalEndpointUnavailable;

					if local_endpoint && !self.start_local_service().await {
						return self.finish_shutdown().await;
					}
					if !self.retry(io, attempt, generation, local_endpoint).await {
						return self.retry_terminal(attempt);
					}

					continue;
				},
			};

			self.connection_established(
				generation,
				requested_checkpoint.is_some(),
				connected_checkpoint.as_ref(),
			);
			self.accounts.bind_session(generation, self.server_id.clone());
			self.account_profile.bind_session(generation, self.server_id.clone());
			self.desktop_settings.bind_session(generation, self.server_id.clone());
			self.health_query.bind_session(generation, self.server_id.clone());
			self.history_pager.bind_session(generation, self.server_id.clone());
			self.conversations.bind_session(generation, self.server_id.clone());

			let failure =
				self.run_connected_session(io, generation, connected_checkpoint.is_none()).await;

			self.accounts.session_ended(generation);
			self.account_profile.session_ended(generation);
			self.desktop_settings.session_ended(generation);
			self.health_query.session_ended(generation);
			self.history_pager.session_ended(generation);
			self.conversations.session_ended(generation);

			if self.quarantine.is_none() {
				self.set_view(ConnectionView::ShuttingDown);
			}

			let _ = io.close().await;

			if self.ensure_generation(generation).is_err() {
				return RunResult::Quarantined;
			}

			if let Some(result) = self.closed_failure(failure) {
				return result;
			}

			if !self.retry(io, attempt, generation, false).await {
				return self.retry_terminal(attempt);
			}
		}

		if self.quarantine.is_some() {
			RunResult::Quarantined
		} else {
			self.set_view(ConnectionView::Stopped);

			RunResult::RetryExhausted
		}
	}

	async fn next_session_step<I>(
		&self,
		io: &mut I,
		generation: u64,
		requires_snapshot: bool,
		observation: &mut Option<Wait>,
	) -> SessionStep<I::Confirmation>
	where
		I: LifecycleIo,
	{
		// The server reads queries in order. Send small local preferences before
		// account or conversation queries that can wait for native provider work.
		if !requires_snapshot
			&& let Some(dispatch) =
				self.desktop_settings.try_take_dispatch(generation, &self.server_id)
		{
			return SessionStep::DesktopSettings(dispatch);
		}

		let accounts = self.accounts.clone();
		let account_profile = self.account_profile.clone();
		let desktop_settings = self.desktop_settings.clone();
		let health_query = self.health_query.clone();
		let history_pager = self.history_pager.clone();
		let conversations = self.conversations.clone();
		let server_id = self.server_id.clone();

		tokio::select! {
			delivery = io.next() => SessionStep::Delivery(Box::new(delivery)),
			result = account_observation::poll(observation) => SessionStep::AccountObservation(result),
			dispatch = accounts.next_dispatch(generation, &server_id),
				if !requires_snapshot => SessionStep::Account(dispatch),
			dispatch = account_profile.next_dispatch(generation, &server_id),
				if !requires_snapshot => SessionStep::AccountProfile(dispatch),
			dispatch = desktop_settings.next_dispatch(generation, &server_id),
				if !requires_snapshot => SessionStep::DesktopSettings(dispatch),
			dispatch = health_query.next_dispatch(generation, &server_id),
				if !requires_snapshot => SessionStep::Health(dispatch),
			dispatch = history_pager.next_dispatch(generation, &server_id),
				if !requires_snapshot => SessionStep::History(dispatch),
			dispatch = conversations.next_dispatch(generation, &server_id),
				if !requires_snapshot => SessionStep::Conversation(dispatch),
		}
	}

	async fn run_connected_session<I>(
		&mut self,
		io: &mut I,
		generation: u64,
		mut requires_snapshot: bool,
	) -> RetainedSessionFailure
	where
		I: LifecycleIo,
	{
		let mut observation: Option<Wait> = None;

		loop {
			let step =
				self.next_session_step(io, generation, requires_snapshot, &mut observation).await;

			if self.ensure_generation(generation).is_err() {
				return RetainedSessionFailure::PublicationOrder;
			}

			match step {
				SessionStep::Account(dispatch) =>
					if let Some(command) = dispatch.command() {
						let send_result = io.send_command(command.clone()).await;

						if let Err(failure) = send_result {
							self.accounts.command_send_failed(&dispatch);

							return failure;
						}

						self.accounts.command_sent(&dispatch);
					} else if let Some(query) = dispatch.query()
						&& let Err(failure) = io.send_query(query.clone()).await
					{
						return failure;
					},
				SessionStep::DesktopSettings(dispatch) => {
					if let Some(command) = dispatch.command() {
						let send_result = io.send_command(command.clone()).await;

						if let Err(failure) = send_result {
							self.desktop_settings.command_send_failed(&dispatch);

							return failure;
						}

						self.desktop_settings.command_sent(&dispatch);
					} else if let Some(query) = dispatch.query()
						&& let Err(failure) = io.send_query(query.clone()).await
					{
						return failure;
					}
				},
				SessionStep::AccountObservation((query, result)) => {
					observation = None;

					if self.account_profile.finish_observation(
						generation,
						&self.server_id,
						query,
						result,
					) {
						self.accounts.refresh_observed_accounts();
					}
				},
				SessionStep::AccountProfile(query) => {
					if matches!(query.payload, QueryPayload::WaitForAccountObservation { .. }) {
						observation =
							Some(account_observation::start(self.config.account_client(), query));

						continue;
					}

					if let Err(failure) = io.send_query(query).await {
						return failure;
					}
				},
				SessionStep::Health(dispatch) => {
					if let Err(failure) = io.send_query(dispatch.envelope().clone()).await {
						return failure;
					}
				},
				SessionStep::History(dispatch) => {
					let Some(send_token) = self.history_pager.begin_send(&dispatch) else {
						continue;
					};
					let send_result = io.send_query(dispatch.envelope().clone()).await;
					let remains_current = self.history_pager.finish_send(&send_token);

					if let Err(failure) = send_result {
						return failure;
					}

					if remains_current {
						self.history_pager.lookup_sent_request(&send_token);
					}
				},
				SessionStep::Conversation(dispatch) =>
					if let Some(command) = dispatch.command() {
						let send_result = io.send_command(command.clone()).await;

						if let Err(failure) = send_result {
							self.conversations.command_send_failed(&dispatch);

							return failure;
						}

						self.conversations.command_sent(&dispatch);
					} else if let Some(query) = dispatch.query()
						&& let Err(failure) = io.send_query(query.clone()).await
					{
						return failure;
					},
				SessionStep::Delivery(delivery) => {
					match self.apply_delivery(io, generation, requires_snapshot, *delivery) {
						Ok(required) => requires_snapshot = required,
						Err(failure) => return failure,
					}
				},
			}
		}
	}

	fn apply_delivery<I>(
		&mut self,
		io: &mut I,
		generation: u64,
		mut requires_snapshot: bool,
		delivery: Result<Delivery<I::Confirmation>, RetainedSessionFailure>,
	) -> Result<bool, RetainedSessionFailure>
	where
		I: LifecycleIo,
	{
		match delivery {
			Ok(Delivery::Snapshot { snapshot, confirmation }) => {
				let cursor = snapshot.cursor;
				let inspection = self.apply_snapshot(generation, snapshot)?;
				let checkpoint = match io.confirm_applied(confirmation) {
					Ok(checkpoint) => checkpoint,
					Err(_) => return Err(self.confirmation_failure()),
				};

				if self.bind_checkpoint(generation, cursor, checkpoint, inspection).is_err() {
					return Err(RetainedSessionFailure::ApplicationConfirmationMismatch);
				}

				requires_snapshot = false;
			},
			Ok(Delivery::Event { event, confirmation }) => {
				if requires_snapshot {
					self.enter_quarantine(
						QuarantineReason::ApplicationOrder,
						QuarantineRecovery::VerifiedSnapshotReplacement,
					);

					return Err(RetainedSessionFailure::PublicationOrder);
				}

				let cursor = event.cursor;
				let conversation_event = event.clone();
				let inspection = self.apply_event(generation, event)?;

				match &conversation_event.payload {
					EventPayload::ConversationTurnFinished { conversation, .. }
					| EventPayload::ConversationChanged { conversation } => {
						let _ = self.history_pager.reload_if_open(&conversation.conversation_id);
					},
					EventPayload::ConversationHistoryChanged { conversation_id } => {
						let _ = self.history_pager.reload_if_open(conversation_id);
					},
					_ => {},
				}

				self.conversations.apply_event(&conversation_event);
				self.accounts.apply_event(&conversation_event);
				self.desktop_settings.apply_event(&conversation_event);

				let checkpoint = match io.confirm_applied(confirmation) {
					Ok(checkpoint) => checkpoint,
					Err(_) => return Err(self.confirmation_failure()),
				};

				if self.bind_checkpoint(generation, cursor, checkpoint, inspection).is_err() {
					return Err(RetainedSessionFailure::ApplicationConfirmationMismatch);
				}
			},
			Ok(Delivery::QueryResult(result)) => {
				self.route_query_result(generation, result)?;
			},
			Ok(Delivery::CommandReceipt(receipt)) => {
				self.route_command_receipt(generation, &receipt);
			},
			Ok(Delivery::CommandResult(result)) => {
				self.route_command_delivery(generation, &result);
			},
			Err(failure) => return Err(failure),
		}

		Ok(requires_snapshot)
	}

	fn route_command_receipt(&self, generation: u64, receipt: &CommandReceipt) {
		let _ = self.accounts.route_receipt(generation, &self.server_id, receipt);
		let _ = self.desktop_settings.route_receipt(generation, &self.server_id, receipt);
		let _ = self.conversations.route_receipt(generation, &self.server_id, receipt);
	}

	fn route_command_delivery(&self, generation: u64, result: &CommandResultEnvelope) {
		let _ = self.accounts.route_command_result(generation, &self.server_id, result);
		let _ = self.desktop_settings.route_command_result(generation, &self.server_id, result);
		let _ = self.conversations.route_command_result(generation, &self.server_id, result);

		if let Some(conversation_id) = self.conversations.take_history_reload_request() {
			let _ = self.history_pager.reload_if_open(&conversation_id);
		}
	}

	fn begin_attempt(&mut self, attempt: u8) -> Result<u64, ()> {
		self.connection_generation =
			self.connection_generation.checked_add(1).ok_or_else(|| {
				self.enter_quarantine(
					QuarantineReason::StaleConnectionGeneration,
					QuarantineRecovery::OperatorRequired,
				);
			})?;

		if self.quarantine.is_none() {
			self.set_view(ConnectionView::Connecting { attempt });
		}

		Ok(self.connection_generation)
	}

	fn connection_established(
		&mut self,
		generation: u64,
		requested_checkpoint: bool,
		connected_checkpoint: Option<&SessionCheckpoint>,
	) {
		if requested_checkpoint && connected_checkpoint.is_none() {
			self.enter_quarantine(
				QuarantineReason::PublicationInstanceChanged,
				QuarantineRecovery::VerifiedSnapshotReplacement,
			);
		}
		if self.quarantine.is_none() {
			self.set_view(ConnectionView::Online {
				generation,
				applied: connected_checkpoint.map(SessionCheckpoint::cursor),
			});
		}
	}

	fn reusable_checkpoint(&mut self) -> Option<SessionCheckpoint> {
		let binding = self.binding.clone()?;
		let inspection = self.cache.as_ref()?.inspect_current();

		match inspection {
			Ok(Some(inspection))
				if inspection.generation == binding.generation
					&& inspection.authority == self.cache_authority =>
				Some(binding.checkpoint),
			_ => {
				self.enter_quarantine(
					QuarantineReason::ContentAttestation,
					QuarantineRecovery::VerifiedSnapshotReplacement,
				);

				None
			},
		}
	}

	fn route_history_result(
		&mut self,
		generation: u64,
		result: QueryResultEnvelope,
	) -> Result<(), RetainedSessionFailure> {
		match self.history_pager.route_result(generation, &self.server_id, result) {
			HistoryRouteOutcome::Fresh => {
				let snapshot = self.history_pager.snapshot();

				if let (Some(conversation_id), Some(page)) =
					(snapshot.conversation_id.as_ref(), snapshot.visible.as_ref())
				{
					self.conversations.reconcile_durable_history(conversation_id, page);
				}

				Ok(())
			},
			HistoryRouteOutcome::Unavailable
			| HistoryRouteOutcome::Closed
			| HistoryRouteOutcome::Stale
			| HistoryRouteOutcome::Unmatched
			| HistoryRouteOutcome::ProtocolMismatch => Ok(()),
		}
	}

	fn route_query_result(
		&mut self,
		generation: u64,
		result: QueryResultEnvelope,
	) -> Result<(), RetainedSessionFailure> {
		match self.accounts.route_query_result(generation, &self.server_id, &result) {
			AccountRouteOutcome::Fresh | AccountRouteOutcome::Refused => return Ok(()),
			AccountRouteOutcome::Unmatched => {},
		}
		match self.account_profile.route_result(generation, &self.server_id, &result) {
			AccountProfileRouteOutcome::Fresh | AccountProfileRouteOutcome::Refused => {
				return Ok(());
			},
			AccountProfileRouteOutcome::Unmatched => {},
		}
		match self.desktop_settings.route_query_result(generation, &self.server_id, &result) {
			DesktopSettingsRouteOutcome::Fresh | DesktopSettingsRouteOutcome::Refused => {
				return Ok(());
			},
			DesktopSettingsRouteOutcome::Unmatched => {},
		}
		match self.conversations.route_query_result(generation, &self.server_id, &result) {
			ConversationRouteOutcome::Fresh | ConversationRouteOutcome::Refused => return Ok(()),
			ConversationRouteOutcome::Unmatched => {},
		}
		match self.health_query.route_result(generation, &self.server_id, &result) {
			HealthRouteOutcome::Unmatched => self.route_history_result(generation, result),
			HealthRouteOutcome::Fresh | HealthRouteOutcome::Refused | HealthRouteOutcome::Stale =>
				Ok(()),
		}
	}

	fn apply_snapshot(
		&mut self,
		generation: u64,
		snapshot: SnapshotEnvelope,
	) -> Result<GenerationInspection, RetainedSessionFailure> {
		self.ensure_generation(generation)?;

		if snapshot.version != CURRENT_VERSION || snapshot.server_id != self.server_id {
			return self.application_failure(QuarantineReason::ApplicationOrder);
		}

		let mut seen = HashSet::new();
		let mut next_state = HashMap::new();
		let mut facts = Vec::with_capacity(snapshot.items.len());

		for item in snapshot.items {
			let (entity_id, revision) = snapshot_identity(&item);

			if !seen.insert(entity_id.as_str().to_owned()) {
				return self.application_failure(QuarantineReason::ApplicationOrder);
			}

			let bytes = serde_json::to_vec(&item).map_err(|_| RetainedSessionFailure::Malformed)?;

			next_state.insert(
				entity_id.as_str().to_owned(),
				AppliedEntity { entity_id: entity_id.clone(), revision, bytes: bytes.clone() },
			);
			facts.push(CachedFact { entity_id, revision, bytes });
		}

		let inspection = self.publish(&facts)?;

		self.state = next_state;
		self.last_cursor = Some(snapshot.cursor);

		Ok(inspection)
	}

	fn apply_event(
		&mut self,
		generation: u64,
		event: EventEnvelope,
	) -> Result<GenerationInspection, RetainedSessionFailure> {
		self.ensure_generation(generation)?;

		if event.version != CURRENT_VERSION
			|| event.server_id != self.server_id
			|| self.last_cursor.and_then(next_cursor) != Some(event.cursor)
			|| self
				.state
				.get(event.entity_id.as_str())
				.is_some_and(|current| event.entity_revision <= current.revision)
		{
			return self.application_failure(QuarantineReason::ApplicationOrder);
		}

		let bytes =
			serde_json::to_vec(&event.payload).map_err(|_| RetainedSessionFailure::Malformed)?;
		let mut next_state = self.state.clone();

		next_state.insert(
			event.entity_id.as_str().to_owned(),
			AppliedEntity { entity_id: event.entity_id, revision: event.entity_revision, bytes },
		);

		let facts = next_state
			.values()
			.map(|entity| CachedFact {
				entity_id: entity.entity_id.clone(),
				revision: entity.revision,
				bytes: entity.bytes.clone(),
			})
			.collect::<Vec<_>>();
		let inspection = self.publish(&facts)?;

		self.state = next_state;
		self.last_cursor = Some(event.cursor);

		Ok(inspection)
	}

	fn publish(
		&mut self,
		facts: &[CachedFact],
	) -> Result<GenerationInspection, RetainedSessionFailure> {
		let inputs = facts
			.iter()
			.map(|fact| {
				ObjectInput::new(
					&fact.entity_id,
					fact.revision,
					&fact.bytes,
					ObjectCertainty::Authoritative,
				)
			})
			.collect::<Vec<_>>();
		let result =
			self.cache.as_ref().ok_or(RetainedSessionFailure::Closed)?.publish(&inputs, &[]);

		match result {
			Ok(inspection) => Ok(inspection),
			Err(error) => {
				self.handle_cache_failure(error);

				Err(RetainedSessionFailure::Malformed)
			},
		}
	}

	fn bind_checkpoint(
		&mut self,
		generation: u64,
		cursor: Cursor,
		checkpoint: SessionCheckpoint,
		inspection: GenerationInspection,
	) -> Result<(), RetainedSessionFailure> {
		self.ensure_generation(generation)?;

		if checkpoint.server_id() != &self.server_id
			|| checkpoint.cursor() != cursor
			|| inspection.authority != self.cache_authority
			|| self
				.cache
				.as_ref()
				.and_then(|cache| cache.inspect_current().ok().flatten())
				.as_ref()
				.is_none_or(|current| current.generation != inspection.generation)
		{
			return self.application_failure(QuarantineReason::ContentAttestation);
		}

		self.binding = Some(CacheBinding { checkpoint, generation: inspection.generation });
		self.quarantine = None;

		self.set_view(ConnectionView::Online { generation, applied: Some(cursor) });

		Ok(())
	}

	fn ensure_generation(&mut self, generation: u64) -> Result<(), RetainedSessionFailure> {
		if generation == self.connection_generation {
			return Ok(());
		}

		self.enter_quarantine(
			QuarantineReason::StaleConnectionGeneration,
			QuarantineRecovery::VerifiedSnapshotReplacement,
		);

		Err(RetainedSessionFailure::PublicationOrder)
	}

	fn application_failure<T>(
		&mut self,
		reason: QuarantineReason,
	) -> Result<T, RetainedSessionFailure> {
		self.enter_quarantine(reason, QuarantineRecovery::VerifiedSnapshotReplacement);

		Err(RetainedSessionFailure::PublicationOrder)
	}

	fn confirmation_failure(&mut self) -> RetainedSessionFailure {
		self.enter_quarantine(
			QuarantineReason::ApplicationConfirmation,
			QuarantineRecovery::VerifiedSnapshotReplacement,
		);

		RetainedSessionFailure::ApplicationConfirmationMismatch
	}

	fn enter_quarantine(&mut self, reason: QuarantineReason, recovery: QuarantineRecovery) {
		self.binding = None;
		self.quarantine = Some(Quarantine { reason, recovery });

		self.set_view(ConnectionView::Quarantined { reason, recovery });
	}

	fn handle_cache_failure(&mut self, error: CacheError) {
		let cache_root = self.cache_parent.join("client-cache");
		let recovery = if is_disposable_corruption(error)
			&& ClientCache::dispose_all(&cache_root).is_ok()
		{
			match ClientCache::open(&cache_root, self.cache_limits, self.cache_authority.clone()) {
				Ok(cache) => {
					self.cache = Some(cache);

					QuarantineRecovery::DisposedBeforeRebuild
				},
				Err(_) => {
					self.cache = None;

					QuarantineRecovery::OperatorRequired
				},
			}
		} else {
			self.cache = None;

			QuarantineRecovery::OperatorRequired
		};

		self.enter_quarantine(QuarantineReason::CacheCorrupt, recovery);
	}

	fn closed_failure(&mut self, failure: RetainedSessionFailure) -> Option<RunResult> {
		match failure {
			RetainedSessionFailure::Cancelled => Some(self.finish_shutdown_now()),
			RetainedSessionFailure::LocalTransportDisabled
			| RetainedSessionFailure::RemoteTransportDisabled
			| RetainedSessionFailure::LocalTransportUnsupported
			| RetainedSessionFailure::UnsafeLocalEndpoint
			| RetainedSessionFailure::LocalPeerIdentityUnavailable
			| RetainedSessionFailure::LocalPeerUidMismatch => {
				self.set_view(ConnectionView::Incompatible(CompatibilityReason::InvalidEndpoint));

				Some(RunResult::Incompatible)
			},
			RetainedSessionFailure::ServiceVersionMismatch => {
				self.set_view(ConnectionView::Incompatible(CompatibilityReason::ProtocolMinor));

				Some(RunResult::Incompatible)
			},
			RetainedSessionFailure::PublicationIdentityUnavailable => {
				self.set_view(ConnectionView::Incompatible(
					CompatibilityReason::PublicationIdentityUnavailable,
				));

				Some(RunResult::Incompatible)
			},
			RetainedSessionFailure::ServerIdentityMismatch => {
				self.enter_quarantine(
					QuarantineReason::StableServerIdentity,
					QuarantineRecovery::OperatorRequired,
				);

				Some(RunResult::Quarantined)
			},
			RetainedSessionFailure::CheckpointIdentityMismatch => {
				self.enter_quarantine(
					QuarantineReason::CheckpointMismatch,
					QuarantineRecovery::VerifiedSnapshotReplacement,
				);

				None
			},
			RetainedSessionFailure::Malformed
			| RetainedSessionFailure::ProtocolViolation
			| RetainedSessionFailure::PublicationOrder
			| RetainedSessionFailure::ApplicationConfirmationRequired
			| RetainedSessionFailure::ApplicationConfirmationMismatch => {
				if self.quarantine.is_none() {
					self.enter_quarantine(
						QuarantineReason::ApplicationOrder,
						QuarantineRecovery::VerifiedSnapshotReplacement,
					);
				}

				None
			},
			RetainedSessionFailure::LocalEndpointUnavailable
			| RetainedSessionFailure::OperationTimeout
			| RetainedSessionFailure::Closed
			| RetainedSessionFailure::Disconnected
			| RetainedSessionFailure::Backpressure => None,
		}
	}

	async fn retry<I>(
		&mut self,
		io: &mut I,
		attempt: u8,
		generation: u64,
		local_endpoint: bool,
	) -> bool
	where
		I: LifecycleIo,
	{
		if attempt >= MAX_CONNECTION_ATTEMPTS {
			return false;
		}

		let delay = RETRY_DELAYS[usize::from(attempt - 1)];

		if self.quarantine.is_none() {
			self.set_view(ConnectionView::OfflineRetrying { next_attempt: attempt + 1, delay });
		}

		let backoff = io.backoff(delay, &self.cancellation);
		let proceed = match self.service_launcher.as_ref().and_then(|launcher| launcher.listening())
		{
			Some(bound) if local_endpoint => tokio::select! {
				biased;

				() = bound.notified() => !self.cancellation.is_cancelled(),
				result = backoff => result.is_ok(),
			},
			_ => backoff.await.is_ok(),
		};

		proceed && self.ensure_generation(generation).is_ok()
	}

	fn retry_terminal(&mut self, attempt: u8) -> RunResult {
		if self.cancellation.is_cancelled() {
			return self.finish_shutdown_now();
		}
		if self.quarantine.is_some() {
			return RunResult::Quarantined;
		}
		if attempt >= MAX_CONNECTION_ATTEMPTS {
			self.set_view(ConnectionView::Stopped);

			return RunResult::RetryExhausted;
		}

		RunResult::Quarantined
	}

	async fn finish_shutdown(&mut self) -> RunResult {
		self.finish_shutdown_now()
	}

	fn finish_shutdown_now(&mut self) -> RunResult {
		if self.quarantine.is_some() {
			return RunResult::Quarantined;
		}

		self.set_view(ConnectionView::ShuttingDown);
		self.set_view(ConnectionView::Stopped);

		RunResult::Stopped
	}

	fn set_view(&mut self, view: ConnectionView) {
		if let ConnectionView::Online { generation, .. } = view {
			crate::startup_once!("service-online");

			if let Some(callback) = self.first_online.take() {
				callback(generation);
			}
		}

		self.view = view;

		if let Some(observer) = &self.view_observer {
			let _ = observer.send(view);
		}
	}
}

#[derive(Debug)]
struct CancellationInner {
	cancelled: AtomicBool,
	notify: Notify,
	session: SessionCancellation,
}

#[derive(Clone, Debug, Eq, PartialEq)]
struct AppliedEntity {
	entity_id: EntityId,
	revision: EntityRevision,
	bytes: Vec<u8>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
struct CacheBinding {
	checkpoint: SessionCheckpoint,
	generation: String,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct Quarantine {
	reason: QuarantineReason,
	recovery: QuarantineRecovery,
}

struct CachedFact {
	entity_id: EntityId,
	revision: EntityRevision,
	bytes: Vec<u8>,
}

struct TokioIo {
	session: Option<RetainedSession>,
}
impl LifecycleIo for TokioIo {
	type Confirmation = ApplicationConfirmation;

	async fn connect(
		&mut self,
		config: &RetainedSessionConfig,
		checkpoint: Option<SessionCheckpoint>,
		cancellation: &LifecycleCancellation,
	) -> Result<Option<SessionCheckpoint>, RetainedSessionFailure> {
		let session =
			RetainedSession::connect(config.clone(), checkpoint, cancellation.session()).await?;
		let checkpoint = session.checkpoint().cloned();

		self.session = Some(session);

		Ok(checkpoint)
	}

	async fn next(&mut self) -> Result<Delivery<Self::Confirmation>, RetainedSessionFailure> {
		match self.session.as_mut().ok_or(RetainedSessionFailure::Closed)?.next().await? {
			SessionDelivery::Snapshot { snapshot, confirmation } =>
				Ok(Delivery::Snapshot { snapshot, confirmation }),
			SessionDelivery::Event { event, confirmation } =>
				Ok(Delivery::Event { event, confirmation }),
			SessionDelivery::QueryResult(result) => Ok(Delivery::QueryResult(result)),
			SessionDelivery::CommandReceipt(receipt) => Ok(Delivery::CommandReceipt(receipt)),
			SessionDelivery::CommandResult(result) => Ok(Delivery::CommandResult(result)),
		}
	}

	async fn send_command(
		&mut self,
		command: CommandEnvelope,
	) -> Result<(), RetainedSessionFailure> {
		self.session.as_mut().ok_or(RetainedSessionFailure::Closed)?.send_command(command).await
	}

	async fn send_query(&mut self, query: QueryEnvelope) -> Result<(), RetainedSessionFailure> {
		self.session.as_mut().ok_or(RetainedSessionFailure::Closed)?.send_query(query).await
	}

	fn confirm_applied(
		&mut self,
		confirmation: Self::Confirmation,
	) -> Result<SessionCheckpoint, RetainedSessionFailure> {
		self.session
			.as_mut()
			.ok_or(RetainedSessionFailure::Closed)?
			.confirm_applied(confirmation)
			.cloned()
	}

	async fn close(&mut self) -> Result<(), RetainedSessionFailure> {
		let Some(session) = self.session.take() else {
			return Ok(());
		};

		session.close().await
	}

	async fn backoff(
		&mut self,
		delay: Duration,
		cancellation: &LifecycleCancellation,
	) -> Result<(), RetainedSessionFailure> {
		tokio::select! {
			() = time::sleep(delay) => Ok(()),
			() = cancellation.cancelled() => Err(RetainedSessionFailure::Cancelled),
		}
	}
}

fn production_cache_parent(os_temp_dir: &Path) -> Result<PathBuf, LifecycleBuildError> {
	#[cfg(target_os = "macos")]
	let platform_temp_dir = normalize_macos_var_prefix(os_temp_dir, validate_macos_var_mapping)?;
	#[cfg(not(target_os = "macos"))]
	let platform_temp_dir = os_temp_dir.to_path_buf();

	Ok(platform_temp_dir.join("box.acg.decodex"))
}

#[cfg(target_os = "macos")]
fn normalize_macos_var_prefix(
	os_temp_dir: &Path,
	validate_var_mapping: fn() -> Result<(), CacheError>,
) -> Result<PathBuf, LifecycleBuildError> {
	let Ok(relative_temp_dir) = os_temp_dir.strip_prefix("/var") else {
		return Ok(os_temp_dir.to_path_buf());
	};

	validate_var_mapping().map_err(LifecycleBuildError::Cache)?;

	Ok(Path::new("/private/var").join(relative_temp_dir))
}

#[cfg(target_os = "macos")]
fn validate_macos_var_mapping() -> Result<(), CacheError> {
	let alias_metadata = std::fs::symlink_metadata("/var")?;

	if alias_metadata.uid() != 0
		|| !alias_metadata.file_type().is_symlink()
		|| std::fs::read_link("/var")? != Path::new("private/var")
	{
		return Err(CacheError::UnsafeRoot);
	}

	let physical_metadata = std::fs::symlink_metadata("/private/var")?;

	if physical_metadata.uid() != 0
		|| !physical_metadata.is_dir()
		|| physical_metadata.mode() & 0o022 != 0
	{
		return Err(CacheError::UnsafeRoot);
	}

	Ok(())
}

fn initialize_cache(
	root: &Path,
	limits: CacheLimits,
	authority: CacheAuthority,
) -> (Option<ClientCache>, Option<Quarantine>) {
	match ClientCache::open(root, limits, authority.clone()) {
		Ok(cache) => (Some(cache), None),
		Err(CacheError::AuthorityMismatch) => {
			match ClientCache::prepare_authority_switch(root, limits, authority) {
				Ok(cache) => (
					Some(cache),
					Some(Quarantine {
						reason: QuarantineReason::AuthorityChanged,
						recovery: QuarantineRecovery::VerifiedSnapshotReplacement,
					}),
				),
				Err(_) => unsafe_cache_quarantine(),
			}
		},
		Err(error) if is_disposable_corruption(error) =>
			if ClientCache::dispose_all(root).is_ok() {
				match ClientCache::open(root, limits, authority) {
					Ok(cache) => (
						Some(cache),
						Some(Quarantine {
							reason: QuarantineReason::CacheCorrupt,
							recovery: QuarantineRecovery::DisposedBeforeRebuild,
						}),
					),
					Err(_) => unsafe_cache_quarantine(),
				}
			} else {
				unsafe_cache_quarantine()
			},
		Err(_) => unsafe_cache_quarantine(),
	}
}

fn unsafe_cache_quarantine() -> (Option<ClientCache>, Option<Quarantine>) {
	(
		None,
		Some(Quarantine {
			reason: QuarantineReason::CacheRootUnsafe,
			recovery: QuarantineRecovery::OperatorRequired,
		}),
	)
}

fn is_disposable_corruption(error: CacheError) -> bool {
	matches!(
		error,
		CacheError::CrashRemnant
			| CacheError::InvalidMetadata
			| CacheError::IntegrityMismatch
			| CacheError::OrphanGeneration
	)
}

fn snapshot_identity(item: &SnapshotItem) -> (EntityId, EntityRevision) {
	match item {
		SnapshotItem::SystemState { entity_id, revision, .. } => (entity_id.clone(), *revision),
	}
}

fn next_cursor(cursor: Cursor) -> Option<Cursor> {
	cursor.0.checked_add(1).map(Cursor)
}
#[cfg(test)]
#[path = "client_lifecycle/tests.rs"]
mod tests;
