//! Singleton daemon owner for native authorization and AccountService installation.

#[path = "account_login_native.rs"] mod native;

use std::{
	path::Path,
	sync::{
		Arc, MutexGuard, PoisonError,
		atomic::{AtomicBool, Ordering},
	},
	thread::{Builder, JoinHandle},
	time::Duration,
};

use serde::Serialize;
use tokio::{
	runtime::Handle,
	sync::{watch, watch::Sender},
	task, time,
};

use crate::{
	ApplicationPublication,
	account_observation::AccountObservationService,
	account_service::{AccountLifecycleError, AccountService},
	application::{self},
	native_preparation::NativePreparation,
};
use decodex_account_login::LoginHome;
use decodex_core::{AccountId, AccountOperationId};
use decodex_database::{
	AccountCommandKind, AccountCommandReceiptClaim, CommandIdentity, SqliteStore,
};
use decodex_protocol::{
	AccountCommandRejectionDto, AccountLoginFailure, AccountLoginInstallMode, AccountLoginMethod,
	AccountLoginPrompt, AccountLoginRequest, AccountLoginStart, AccountLoginState,
	AccountLoginStatus, AccountLoginUrl, CommandError, EntityId, ResultPayload,
};
use native::Authorization;

const INSTALL_DISPATCH_ATTEMPTS: usize = 3;
const INSTALL_REPLAY_DELAY: Duration = Duration::from_millis(100);
const LOGIN_INSTALL_IDENTITY_SCHEMA: &str = "decodex/account-login-install/1";

/// One daemon-lifetime owner that enforces a single global login session.
pub(crate) struct AccountLoginManager {
	operation: tokio::sync::Mutex<()>,
	session: std::sync::Mutex<Option<Session>>,
	closed: AtomicBool,
	authority: Option<AccountLoginInstallAuthority>,
	provider: Option<native::Provider>,
}
impl AccountLoginManager {
	pub(crate) fn new(
		store: SqliteStore,
		accounts: Arc<AccountService>,
		observations: Option<AccountObservationService>,
		preparation: Option<NativePreparation>,
		system_proxy_fallback: bool,
	) -> Self {
		let provider = decodex_account_login::cleanup_stale_login_homes()
			.ok()
			.and(preparation)
			.map(|preparation| native::Provider { preparation, system_proxy_fallback });

		Self {
			operation: tokio::sync::Mutex::new(()),
			session: std::sync::Mutex::new(None),
			closed: AtomicBool::new(false),
			authority: Some(AccountLoginInstallAuthority { store, accounts, observations }),
			provider,
		}
	}

	pub(crate) async fn handle(
		&self,
		request: &AccountLoginRequest,
		runtime: Handle,
	) -> AccountLoginStatus {
		let _operation = self.operation.lock().await;

		match request {
			AccountLoginRequest::Start { start } => self.start((**start).clone(), runtime).await,
			AccountLoginRequest::Status { session_id } => self.poll(session_id),
			AccountLoginRequest::Cancel { session_id } => self.cancel(session_id).await,
		}
	}

	async fn start(&self, start: AccountLoginStart, runtime: Handle) -> AccountLoginStatus {
		if self.closed.load(Ordering::Acquire) {
			return failed(start.session_id, AccountLoginFailure::ServiceUnavailable);
		}

		let previous_worker = {
			let mut slot = self.lock_session();

			if let Some(session) = slot.as_mut() {
				if session.start.session_id == start.session_id {
					return if session.start == start {
						session.shared.status()
					} else {
						failed(start.session_id, AccountLoginFailure::Busy)
					};
				}
				if !is_terminal(&session.shared.status()) {
					return failed(start.session_id, AccountLoginFailure::Busy);
				}

				session.worker.take()
			} else {
				None
			}
		};

		if let Some(worker) = previous_worker
			&& !join_worker(worker).await
		{
			return failed(start.session_id, AccountLoginFailure::ServiceUnavailable);
		}

		if self.closed.load(Ordering::Acquire) {
			return failed(start.session_id, AccountLoginFailure::ServiceUnavailable);
		}

		let shared = Arc::new(Shared::new(start.session_id.clone(), start.method));
		let worker_shared = Arc::clone(&shared);
		let worker_start = start.clone();
		let authority = self.authority.clone();
		let provider = self.provider.clone();
		let worker = Builder::new().name("decodex-account-login".to_owned()).spawn(move || {
			let result = run_login_session(
				&worker_shared,
				worker_start,
				runtime,
				authority.as_ref(),
				provider.as_ref(),
			);

			worker_shared.set_status(result);
		});
		let worker = match worker {
			Ok(worker) => Some(worker),
			Err(_) => {
				shared.set_status(failed(
					start.session_id.clone(),
					AccountLoginFailure::ServiceUnavailable,
				));

				None
			},
		};
		let current = shared.status();
		let mut slot = self.lock_session();

		*slot = Some(Session { start, shared, worker });

		if self.closed.load(Ordering::Acquire)
			&& let Some(session) = slot.as_ref()
		{
			session.shared.cancel();
		}

		current
	}

	fn poll(&self, session_id: &EntityId) -> AccountLoginStatus {
		self.lock_session()
			.as_ref()
			.filter(|session| &session.start.session_id == session_id)
			.map_or_else(
				|| failed(session_id.clone(), AccountLoginFailure::SessionNotFound),
				|session| session.shared.status(),
			)
	}

	async fn cancel(&self, session_id: &EntityId) -> AccountLoginStatus {
		let (shared, worker) = {
			let mut slot = self.lock_session();
			let Some(session) =
				slot.as_mut().filter(|session| &session.start.session_id == session_id)
			else {
				return failed(session_id.clone(), AccountLoginFailure::SessionNotFound);
			};

			session.shared.cancel();

			(Arc::clone(&session.shared), session.worker.take())
		};

		if let Some(worker) = worker
			&& !join_worker(worker).await
		{
			shared.set_status(failed(session_id.clone(), AccountLoginFailure::ServiceUnavailable));
		}

		let current = shared.status();

		if is_terminal(&current) {
			current
		} else {
			let terminal = failed(session_id.clone(), AccountLoginFailure::ServiceUnavailable);

			shared.set_status(terminal.clone());

			terminal
		}
	}

	pub(crate) fn begin_shutdown(&self) {
		self.closed.store(true, Ordering::Release);

		if let Some(session) = self.lock_session().as_ref() {
			session.shared.cancel();
		}
	}

	pub(crate) async fn wait_for_shutdown(&self) {
		self.begin_shutdown();

		let _operation = self.operation.lock().await;
		let (shared, session_id, worker) = {
			let mut slot = self.lock_session();
			let Some(session) = slot.as_mut() else {
				return;
			};

			(Arc::clone(&session.shared), session.start.session_id.clone(), session.worker.take())
		};

		if let Some(worker) = worker
			&& !join_worker(worker).await
		{
			shared.set_status(failed(session_id, AccountLoginFailure::ServiceUnavailable));
		}
	}

	fn lock_session(&self) -> MutexGuard<'_, Option<Session>> {
		self.session.lock().unwrap_or_else(PoisonError::into_inner)
	}

	#[cfg(test)]
	fn unavailable_for_test() -> Self {
		Self {
			operation: tokio::sync::Mutex::new(()),
			session: std::sync::Mutex::new(None),
			closed: AtomicBool::new(false),
			authority: None,
			provider: None,
		}
	}
}

impl Drop for AccountLoginManager {
	fn drop(&mut self) {
		self.closed.store(true, Ordering::Release);

		let worker =
			self.session.get_mut().unwrap_or_else(PoisonError::into_inner).as_mut().and_then(
				|session| {
					session.shared.cancel();

					session.worker.take()
				},
			);

		if let Some(worker) = worker {
			let _ = Builder::new().name("decodex-account-login-drop".to_owned()).spawn(move || {
				let _ = worker.join();
			});
		}
	}
}

struct Shared {
	status: std::sync::Mutex<AccountLoginStatus>,
	cancellation: Sender<bool>,
}
impl Shared {
	fn new(session_id: EntityId, method: AccountLoginMethod) -> Self {
		let state = match method {
			AccountLoginMethod::BrowserRedirect => AccountLoginState::OpeningBrowser,
			AccountLoginMethod::DeviceCode => AccountLoginState::RequestingCode,
		};

		Self {
			status: std::sync::Mutex::new(status(session_id, state, None, None, None, None)),
			cancellation: watch::channel(false).0,
		}
	}

	fn cancel(&self) {
		self.cancellation.send_replace(true);
	}

	fn is_cancelled(&self) -> bool {
		*self.cancellation.borrow()
	}

	async fn cancelled(&self) {
		let _ = self.cancellation.subscribe().wait_for(|cancelled| *cancelled).await;
	}

	/// Serialize the transition with cancellation. Once installation starts, report its
	/// actual receipt even if the user closes the sign-in sheet.
	fn begin_install(&self) -> bool {
		let cancelled = self.cancellation.borrow();

		if *cancelled {
			return false;
		}

		let mut current = self.lock_status();

		*current = status(
			current.session_id.clone(),
			AccountLoginState::Installing,
			None,
			None,
			None,
			None,
		);

		true
	}

	fn status(&self) -> AccountLoginStatus {
		self.lock_status().clone()
	}

	fn set_status(&self, status: AccountLoginStatus) {
		*self.lock_status() = status;
	}

	fn lock_status(&self) -> MutexGuard<'_, AccountLoginStatus> {
		self.status.lock().unwrap_or_else(PoisonError::into_inner)
	}
}

struct Session {
	start: AccountLoginStart,
	shared: Arc<Shared>,
	worker: Option<JoinHandle<()>>,
}

#[derive(Clone)]
struct AccountLoginInstallAuthority {
	store: SqliteStore,
	accounts: Arc<AccountService>,
	observations: Option<AccountObservationService>,
}
impl AccountLoginInstallAuthority {
	async fn install(
		&self,
		start: &AccountLoginStart,
		credential_path: &Path,
	) -> Result<EntityId, AccountLoginFailure> {
		for attempt in 0..INSTALL_DISPATCH_ATTEMPTS {
			match self.install_once(start, credential_path).await {
				Ok(publication) => {
					let resolved = resolved_account_id(start, &publication.result)?;

					if let Ok(account_id) = AccountId::new(resolved.as_str())
						&& let Some(observations) = &self.observations
					{
						observations.invalidate_account(&account_id).await;
						observations.request_refresh();
					}

					return Ok(resolved);
				},
				Err(CommandError::AcceptanceUnknown) if attempt + 1 < INSTALL_DISPATCH_ATTEMPTS => {
					time::sleep(INSTALL_REPLAY_DELAY).await;
				},
				Err(CommandError::AcceptanceUnknown) => {
					return Err(AccountLoginFailure::OutcomeUnknown);
				},
				Err(error) => return Err(map_install_error(&error)),
			}
		}

		Err(AccountLoginFailure::OutcomeUnknown)
	}

	async fn install_once(
		&self,
		start: &AccountLoginStart,
		credential_path: &Path,
	) -> Result<ApplicationPublication, CommandError> {
		let (identity, kind, entity_id, expected_revision) = install_identity(start)?;
		let request = serde_json::to_vec(&identity).map_err(|_| invalid_request())?;
		let idempotency_key = match &start.install_mode {
			AccountLoginInstallMode::Enroll { idempotency_key, .. }
			| AccountLoginInstallMode::Reauthenticate { idempotency_key, .. } => idempotency_key,
		};
		let identity = CommandIdentity::new(idempotency_key.as_str(), &request)
			.map_err(crate::application::map_account_store_command_error)?;
		let claim = self
			.store
			.reserve_account_command(&identity, kind, &entity_id, expected_revision)
			.await
			.map_err(crate::application::map_account_store_command_error)?;
		let lease = match claim {
			AccountCommandReceiptClaim::Owned(lease) => lease,
			AccountCommandReceiptClaim::Pending(value)
			| AccountCommandReceiptClaim::Replayed(value) => {
				return application::decode_account_command_receipt(value)
					.map_err(|_| CommandError::AcceptanceUnknown)?;
			},
		};
		let source = credential_path.to_str().ok_or_else(invalid_request)?;
		let value = match &start.install_mode {
			AccountLoginInstallMode::Enroll { operation_id, account_id, enabled, .. } => {
				let operation_id = AccountOperationId::new(operation_id.as_str())
					.map_err(|_| invalid_request())?;
				let account_id =
					AccountId::new(account_id.as_str()).map_err(|_| invalid_request())?;
				let requested_account_id = account_id.clone();

				self.accounts
					.enroll_from_credential_file_command(
						lease,
						operation_id,
						account_id,
						*enabled,
						source,
						move |result| {
							application::encode_account_command_receipt(
								&result
									.map_err(application::account_lifecycle_command_error)
									.and_then(|account| {
										application::account_enrollment_publication(
											&requested_account_id,
											account.clone(),
										)
									}),
							)
						},
					)
					.await
			},
			AccountLoginInstallMode::Reauthenticate {
				operation_id,
				account_id,
				expected_revision,
				recovery_operation_id,
				..
			} => {
				let operation_id = AccountOperationId::new(operation_id.as_str())
					.map_err(|_| invalid_request())?;
				let account_id =
					AccountId::new(account_id.as_str()).map_err(|_| invalid_request())?;
				let expected_revision = i64::try_from(expected_revision.0)
					.ok()
					.filter(|value| *value > 0)
					.ok_or_else(invalid_request)?;
				let recovery_operation_id = recovery_operation_id
					.as_ref()
					.map(|value| AccountOperationId::new(value.as_str()))
					.transpose()
					.map_err(|_| invalid_request())?;

				self.accounts
					.reauthenticate_from_credential_file_command(
						lease,
						operation_id,
						&account_id,
						expected_revision,
						recovery_operation_id.as_ref(),
						source,
						|result| {
							application::encode_account_command_receipt(
								&result
									.map_err(application::account_lifecycle_command_error)
									.and_then(|account| {
										application::account_changed_publication(account.clone())
									}),
							)
						},
					)
					.await
			},
		}
		.map_err(|_error: AccountLifecycleError| CommandError::AcceptanceUnknown)?;

		application::decode_account_command_receipt(value)
			.map_err(|_| CommandError::AcceptanceUnknown)?
	}
}

#[derive(Serialize)]
#[serde(tag = "mode", rename_all = "snake_case")]
enum DurableInstallIdentity<'a> {
	Enroll {
		schema: &'static str,
		operation_id: &'a str,
		account_id: &'a str,
		enabled: bool,
	},
	Reauthenticate {
		schema: &'static str,
		operation_id: &'a str,
		account_id: &'a str,
		expected_revision: u64,
		recovery_operation_id: Option<&'a str>,
	},
}

pub(crate) fn unavailable_status(request: &AccountLoginRequest) -> AccountLoginStatus {
	failed(request.session_id().clone(), AccountLoginFailure::ServiceUnavailable)
}

fn run_login_session(
	shared: &Shared,
	start: AccountLoginStart,
	runtime: Handle,
	authority: Option<&AccountLoginInstallAuthority>,
	provider: Option<&native::Provider>,
) -> AccountLoginStatus {
	let session_id = start.session_id.clone();
	let (Some(authority), Some(provider)) = (authority, provider) else {
		return failed(session_id, AccountLoginFailure::ServiceUnavailable);
	};
	let mut home =
		match LoginHome::create(start.session_id.as_str(), provider.system_proxy_fallback) {
			Ok(home) => home,
			Err(_) => return failed(session_id, AccountLoginFailure::ServiceUnavailable),
		};
	let result = runtime.block_on(provider.run(shared, &start, &home));
	let terminal = match result {
		Ok(Authorization::Completed) if !shared.is_cancelled() => match home.credential_path() {
			Ok(path) => install_login(shared, &start, &runtime, authority, &path),
			Err(_) => failed(session_id.clone(), AccountLoginFailure::LoginFailed),
		},
		Ok(_) => status(session_id.clone(), AccountLoginState::Cancelled, None, None, None, None),
		Err(error) => failed(session_id.clone(), error),
	};

	finalize_login_status(&mut home, session_id, terminal)
}

fn install_login(
	shared: &Shared,
	start: &AccountLoginStart,
	runtime: &Handle,
	authority: &AccountLoginInstallAuthority,
	credential_path: &Path,
) -> AccountLoginStatus {
	let session_id = start.session_id.clone();

	if !shared.begin_install() {
		return status(session_id, AccountLoginState::Cancelled, None, None, None, None);
	}

	match runtime.block_on(authority.install(start, credential_path)) {
		Ok(resolved_account_id) => status(
			session_id.clone(),
			AccountLoginState::Completed,
			None,
			None,
			None,
			Some(resolved_account_id),
		),
		Err(failure) => failed(session_id, failure),
	}
}

fn finalize_login_status(
	home: &mut LoginHome,
	session_id: EntityId,
	status: AccountLoginStatus,
) -> AccountLoginStatus {
	if home.cleanup().is_ok() {
		return status;
	}

	let failure = if status.state == AccountLoginState::Completed
		|| status.failure == Some(AccountLoginFailure::OutcomeUnknown)
	{
		AccountLoginFailure::OutcomeUnknown
	} else {
		AccountLoginFailure::ServiceUnavailable
	};

	failed(session_id, failure)
}

fn install_identity(
	start: &AccountLoginStart,
) -> Result<(DurableInstallIdentity<'_>, AccountCommandKind, String, Option<i64>), CommandError> {
	match &start.install_mode {
		AccountLoginInstallMode::Enroll { operation_id, account_id, enabled, .. } => Ok((
			DurableInstallIdentity::Enroll {
				schema: LOGIN_INSTALL_IDENTITY_SCHEMA,
				operation_id: operation_id.as_str(),
				account_id: account_id.as_str(),
				enabled: *enabled,
			},
			AccountCommandKind::Enroll,
			account_id.as_str().to_owned(),
			None,
		)),
		AccountLoginInstallMode::Reauthenticate {
			operation_id,
			account_id,
			expected_revision,
			recovery_operation_id,
			..
		} => {
			let expected = i64::try_from(expected_revision.0)
				.ok()
				.filter(|value| *value > 0)
				.ok_or_else(invalid_request)?;

			Ok((
				DurableInstallIdentity::Reauthenticate {
					schema: LOGIN_INSTALL_IDENTITY_SCHEMA,
					operation_id: operation_id.as_str(),
					account_id: account_id.as_str(),
					expected_revision: expected_revision.0,
					recovery_operation_id: recovery_operation_id.as_ref().map(EntityId::as_str),
				},
				AccountCommandKind::Refresh,
				account_id.as_str().to_owned(),
				Some(expected),
			))
		},
	}
}

fn resolved_account_id(
	start: &AccountLoginStart,
	result: &ResultPayload,
) -> Result<EntityId, AccountLoginFailure> {
	let requested = match &start.install_mode {
		AccountLoginInstallMode::Enroll { account_id, .. }
		| AccountLoginInstallMode::Reauthenticate { account_id, .. } => account_id,
	};

	match (&start.install_mode, result) {
		(AccountLoginInstallMode::Enroll { .. }, ResultPayload::AccountChanged { account })
			if &account.account_id == requested =>
			Ok(account.account_id.clone()),
		(
			AccountLoginInstallMode::Enroll { .. },
			ResultPayload::AccountRestored { requested_account_id, account },
		) if requested_account_id == requested && account.account_id != *requested =>
			Ok(account.account_id.clone()),
		(
			AccountLoginInstallMode::Reauthenticate { .. },
			ResultPayload::AccountChanged { account },
		) if &account.account_id == requested => Ok(account.account_id.clone()),
		_ => Err(AccountLoginFailure::ServiceUnavailable),
	}
}

fn map_install_error(error: &CommandError) -> AccountLoginFailure {
	match error {
		CommandError::ExpectedRevisionMismatch { .. } => AccountLoginFailure::AccountChanged,
		CommandError::AccountCommandRejected { rejection, .. } => match rejection {
			AccountCommandRejectionDto::ProviderMismatch => AccountLoginFailure::AccountMismatch,
			AccountCommandRejectionDto::ProviderAlreadyEnrolled =>
				AccountLoginFailure::ProviderAlreadyEnrolled,
			AccountCommandRejectionDto::StaleAccount => AccountLoginFailure::AccountChanged,
			AccountCommandRejectionDto::CredentialStoreUnavailable =>
				AccountLoginFailure::CredentialStoreUnavailable,
			AccountCommandRejectionDto::OperationNotFound
			| AccountCommandRejectionDto::ManualRecoveryRequired => AccountLoginFailure::RecoveryChanged,
			AccountCommandRejectionDto::AccountNotFound
			| AccountCommandRejectionDto::UnsupportedPlan
			| AccountCommandRejectionDto::CredentialAbsent
			| AccountCommandRejectionDto::LifecycleUnready
			| AccountCommandRejectionDto::OperationUnsettled
			| AccountCommandRejectionDto::InvalidRequest
			| AccountCommandRejectionDto::AccountInUse
			| AccountCommandRejectionDto::RoutingOrderInvalid => AccountLoginFailure::AccountUnavailable,
			AccountCommandRejectionDto::StaleRoutingControl => AccountLoginFailure::AccountChanged,
			AccountCommandRejectionDto::CodexIsRunning
			| AccountCommandRejectionDto::AccountDisabled
			| AccountCommandRejectionDto::CredentialMissing
			| AccountCommandRejectionDto::CredentialNeedsLogin
			| AccountCommandRejectionDto::CredentialRefreshRejected
			| AccountCommandRejectionDto::CredentialRefreshUnavailable
			| AccountCommandRejectionDto::AuthSourceAccountUnknown
			| AccountCommandRejectionDto::AuthCredentialConflict
			| AccountCommandRejectionDto::AuthFileUnreadable
			| AccountCommandRejectionDto::AuthFileChanged
			| AccountCommandRejectionDto::AuthWriteFailed
			| AccountCommandRejectionDto::AuthReadbackMismatch => AccountLoginFailure::AccountUnavailable,
		},
		CommandError::AcceptanceUnknown => AccountLoginFailure::OutcomeUnknown,
		CommandError::IdempotencyConflict
		| CommandError::IdempotencyCapacityExceeded { .. }
		| CommandError::ApplicationUnavailable { .. }
		| CommandError::ConversationUnavailable { .. }
		| CommandError::SharedLoginReplacementRequired { .. }
		| CommandError::ConversationRecoveryRequired { .. } => AccountLoginFailure::ServiceUnavailable,
	}
}

fn invalid_request() -> CommandError {
	CommandError::AccountCommandRejected {
		rejection: AccountCommandRejectionDto::InvalidRequest,
		actual_revision: None,
	}
}

fn status(
	session_id: EntityId,
	state: AccountLoginState,
	prompt: Option<AccountLoginPrompt>,
	authorization_url: Option<AccountLoginUrl>,
	failure: Option<AccountLoginFailure>,
	resolved_account_id: Option<EntityId>,
) -> AccountLoginStatus {
	let status = AccountLoginStatus {
		session_id,
		state,
		prompt,
		authorization_url,
		failure,
		resolved_account_id,
	};

	debug_assert!(status.validate().is_ok());

	status
}

fn failed(session_id: EntityId, failure: AccountLoginFailure) -> AccountLoginStatus {
	status(session_id, AccountLoginState::Failed, None, None, Some(failure), None)
}

fn is_terminal(status: &AccountLoginStatus) -> bool {
	matches!(
		status.state,
		AccountLoginState::Completed | AccountLoginState::Failed | AccountLoginState::Cancelled
	)
}

async fn join_worker(worker: JoinHandle<()>) -> bool {
	task::spawn_blocking(move || worker.join().is_ok()).await.unwrap_or(false)
}

#[cfg(test)]
mod tests {
	use std::{sync::atomic::AtomicBool, thread};

	use tokio::{sync::oneshot, task, time};

	use crate::account_login::{
		self, AccountLoginFailure, AccountLoginInstallMode, AccountLoginManager,
		AccountLoginMethod, AccountLoginStart, AccountLoginState, Arc, Duration, EntityId, Handle,
		Ordering, ResultPayload, Session, Shared,
	};
	use decodex_protocol::{EntityRevision, IdempotencyKey, WireText};

	fn entity(value: &str) -> EntityId {
		EntityId::new(value).expect("fixture identity")
	}

	fn start(session_id: &str, method: AccountLoginMethod) -> AccountLoginStart {
		AccountLoginStart {
			session_id: entity(session_id),
			method,
			install_mode: AccountLoginInstallMode::Reauthenticate {
				operation_id: entity("028f0f9e-7b6e-4a31-8f4c-1d2e3f405163"),
				account_id: entity("038f0f9e-7b6e-4a31-8f4c-1d2e3f405164"),
				expected_revision: EntityRevision(7),
				recovery_operation_id: Some(entity("048f0f9e-7b6e-4a31-8f4c-1d2e3f405165")),
				idempotency_key: IdempotencyKey::new("account-login-fixture")
					.expect("fixture idempotency key"),
			},
		}
	}

	#[test]
	fn both_methods_start_in_distinct_closed_states() {
		let browser = Shared::new(
			entity("018f0f9e-7b6e-4a31-8f4c-1d2e3f405162"),
			AccountLoginMethod::BrowserRedirect,
		)
		.status();
		let device = Shared::new(
			entity("028f0f9e-7b6e-4a31-8f4c-1d2e3f405163"),
			AccountLoginMethod::DeviceCode,
		)
		.status();

		assert_eq!(browser.state, AccountLoginState::OpeningBrowser);
		assert_eq!(device.state, AccountLoginState::RequestingCode);
	}

	#[test]
	fn cancellation_before_install_prevents_the_credential_handoff() {
		let session_id = entity("018f0f9e-7b6e-4a31-8f4c-1d2e3f405162");
		let early = Shared::new(session_id.clone(), AccountLoginMethod::DeviceCode);

		early.cancel();

		assert!(!early.begin_install());

		let late = Shared::new(session_id, AccountLoginMethod::DeviceCode);

		assert!(late.begin_install());

		late.cancel();

		assert_eq!(late.status().state, AccountLoginState::Installing);
	}

	#[test]
	fn manager_drop_cancels_and_reaps_its_worker_off_thread() {
		let manager = AccountLoginManager::unavailable_for_test();
		let start = start("078f0f9e-7b6e-4a31-8f4c-1d2e3f405168", AccountLoginMethod::DeviceCode);
		let shared = Arc::new(Shared::new(start.session_id.clone(), start.method));
		let worker_shared = Arc::clone(&shared);
		let settled = Arc::new(AtomicBool::new(false));
		let worker_settled = Arc::clone(&settled);
		let worker = thread::spawn(move || {
			while !worker_shared.is_cancelled() {
				thread::yield_now();
			}

			worker_settled.store(true, Ordering::Release);
		});

		*manager.lock_session() = Some(Session { start, shared, worker: Some(worker) });

		drop(manager);

		let deadline = std::time::Instant::now() + Duration::from_secs(1);

		while !settled.load(Ordering::Acquire) && std::time::Instant::now() < deadline {
			thread::yield_now();
		}

		assert!(settled.load(Ordering::Acquire));
	}

	#[test]
	fn restored_enrollment_resolves_the_original_account_uuid() {
		let start = AccountLoginStart {
			session_id: entity("018f0f9e-7b6e-4a31-8f4c-1d2e3f405162"),
			method: AccountLoginMethod::BrowserRedirect,
			install_mode: AccountLoginInstallMode::Enroll {
				operation_id: entity("028f0f9e-7b6e-4a31-8f4c-1d2e3f405163"),
				account_id: entity("038f0f9e-7b6e-4a31-8f4c-1d2e3f405164"),
				enabled: true,
				idempotency_key: IdempotencyKey::new("restore-fixture")
					.expect("fixture idempotency key"),
			},
		};
		let restored = entity("048f0f9e-7b6e-4a31-8f4c-1d2e3f405165");
		let result = ResultPayload::AccountRestored {
			requested_account_id: entity("038f0f9e-7b6e-4a31-8f4c-1d2e3f405164"),
			account: Box::new(decodex_protocol::AccountDto {
				account_id: restored.clone(),
				alias: WireText::new("restored").expect("fixture alias"),
				enabled: true,
				account_revision: EntityRevision(3),
				observed_state: decodex_protocol::AccountObservedStateDto::Unknown,
				lifecycle_readiness: decodex_protocol::AccountLifecycleReadinessDto::Ready,
				credential_binding: None,
				unsettled_operation: None,
				credits: None,
				five_hour_quota: decodex_protocol::AccountQuotaWindowDto {
					duration_minutes: 300,
					observed_at_unix_micros: None,
					result: decodex_protocol::AccountQuotaStateDto::Unknown,
				},
				seven_day_quota: decodex_protocol::AccountQuotaWindowDto {
					duration_minutes: 10_080,
					observed_at_unix_micros: None,
					result: decodex_protocol::AccountQuotaStateDto::Unknown,
				},
			}),
		};

		assert_eq!(account_login::resolved_account_id(&start, &result), Ok(restored));
	}

	#[tokio::test(flavor = "current_thread")]
	async fn singleton_returns_same_session_and_rejects_another_active_session() {
		let manager = AccountLoginManager::unavailable_for_test();
		let first =
			start("018f0f9e-7b6e-4a31-8f4c-1d2e3f405162", AccountLoginMethod::BrowserRedirect);
		let shared = Arc::new(Shared::new(first.session_id.clone(), first.method));

		*manager.lock_session() =
			Some(Session { start: first.clone(), shared: Arc::clone(&shared), worker: None });

		let runtime = Handle::current();

		assert_eq!(manager.start(first.clone(), runtime.clone()).await, shared.status());

		let second = start("058f0f9e-7b6e-4a31-8f4c-1d2e3f405166", AccountLoginMethod::DeviceCode);

		assert_eq!(
			manager.start(second.clone(), runtime).await.failure,
			Some(AccountLoginFailure::Busy)
		);
	}

	#[tokio::test(flavor = "current_thread")]
	async fn cancel_joins_off_runtime_after_terminal_cleanup() {
		let manager = AccountLoginManager::unavailable_for_test();
		let start =
			start("068f0f9e-7b6e-4a31-8f4c-1d2e3f405167", AccountLoginMethod::BrowserRedirect);
		let shared = Arc::new(Shared::new(start.session_id.clone(), start.method));
		let worker_shared = Arc::clone(&shared);
		let worker_session_id = start.session_id.clone();
		let runtime = Handle::current();
		let (release_sender, release_receiver) = oneshot::channel();
		let worker = thread::spawn(move || {
			while !worker_shared.is_cancelled() {
				thread::yield_now();
			}

			runtime.block_on(async {
				let _ = release_receiver.await;
			});

			worker_shared.set_status(account_login::status(
				worker_session_id,
				AccountLoginState::Cancelled,
				None,
				None,
				None,
				None,
			));
		});

		*manager.lock_session() =
			Some(Session { start: start.clone(), shared, worker: Some(worker) });
		tokio::spawn(async move {
			task::yield_now().await;

			let _ = release_sender.send(());
		});

		let result = time::timeout(Duration::from_secs(1), manager.cancel(&start.session_id))
			.await
			.expect("current-thread cancellation must not deadlock");

		assert_eq!(result.state, AccountLoginState::Cancelled);
		assert!(manager.lock_session().as_ref().is_some_and(|session| session.worker.is_none()));
	}

	#[tokio::test(flavor = "current_thread")]
	async fn shutdown_signals_then_joins_off_runtime() {
		let manager = AccountLoginManager::unavailable_for_test();
		let start = start("088f0f9e-7b6e-4a31-8f4c-1d2e3f405169", AccountLoginMethod::DeviceCode);
		let shared = Arc::new(Shared::new(start.session_id.clone(), start.method));
		let worker_shared = Arc::clone(&shared);
		let runtime = Handle::current();
		let (release_sender, release_receiver) = oneshot::channel();
		let worker = thread::spawn(move || {
			while !worker_shared.is_cancelled() {
				thread::yield_now();
			}

			runtime.block_on(async {
				let _ = release_receiver.await;
			});
		});

		*manager.lock_session() = Some(Session { start, shared, worker: Some(worker) });

		manager.begin_shutdown();

		tokio::spawn(async move {
			task::yield_now().await;

			let _ = release_sender.send(());
		});

		time::timeout(Duration::from_secs(1), manager.wait_for_shutdown())
			.await
			.expect("current-thread shutdown must not deadlock");

		assert!(manager.lock_session().as_ref().is_some_and(|session| session.worker.is_none()));
	}
}
