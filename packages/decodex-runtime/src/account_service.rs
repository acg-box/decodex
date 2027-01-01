//! Sole service coordinator for durable account state and credential effects.

mod deferred_switch;
mod oauth;
mod personal_access_token;

pub(crate) use oauth::OpenAiCredentialRefresher;
#[cfg(test)] pub(crate) use tests::{connected_quota_fixture, generation_with_successor};

use std::{
	collections::{HashMap, HashSet},
	error::Error,
	fmt::{Debug, Display, Formatter, Write as _},
	sync::{
		Arc, Weak,
		atomic::{AtomicBool, AtomicU64, Ordering},
	},
	time::{Duration, SystemTime, UNIX_EPOCH},
};

use serde_json::Value;
use sha2::{Digest as _, Sha256};
use tokio::{
	sync::{
		OwnedMutexGuard, watch,
		watch::{Receiver, Sender},
	},
	task,
};
use zeroize::{Zeroize, ZeroizeOnDrop, Zeroizing};

use crate::{
	account_import::{self, CredentialImportError, CredentialSource, ImportedCredential},
	auth_projection::{CodexAuthProjectionError, SharedCodexAuthSnapshot, SharedCodexAuthVersion},
	host_credentials::{
		CredentialSecretBundle, CredentialStoreError, HostCredentialStore, StoredCredential,
	},
	shared_auth_coordinator::{CodexLiveness, SharedAuthCoordinator, StableSharedAuthRead},
};
use decodex_codex::app_server_client::AppServerClient;
use decodex_core::{
	AccountId, AccountLifecycleReadiness, AccountOperation, AccountOperationId,
	AccountOperationKind, AccountOperationPhase, AccountProvider, AccountQuotaDisposition,
	AccountQuotaObservationError, AccountQuotaWindow, AccountQuotaWindowObservation, AccountRecord,
	AccountRoutingControl, AccountSelectionRecovery, AccountUsageObservation, BlobHash,
	CredentialBinding, CredentialStoreSchemaVersion, CredentialVersion,
	ProcessGenerationAccountBinding, ProcessGenerationId, ProcessGenerationState, ProviderIdentity,
};
use decodex_database::{
	AccountAdministrationOutcome, AccountCommandReceiptLease, AccountEnrollmentResolution,
	AccountLifecycleMutationOutcome, AccountLifecycleRejection, AccountOperationPreparation,
	AccountStoreObservation, CodexAccountCapabilityAttestation, RoutingControlOutcome, SqliteStore,
	StoreError,
};
use deferred_switch::SwitchIntent;
#[cfg(test)]
use oauth::{
	MAX_REFRESH_ERROR_BODY_BYTES, RefreshResponse, classify_refresh_http_failure,
	classify_refresh_http_response, credential_refresh_result,
};
#[cfg(all(test, not(all(feature = "process-acceptance-fixture", debug_assertions))))]
use oauth::{REFRESH_ENDPOINT, refresh_endpoint};

#[cfg(all(feature = "process-acceptance-fixture", debug_assertions))]
pub(crate) const PROCESS_TEST_REFRESH_ENDPOINT_ENV: &str = "DECODEX_PROCESS_TEST_REFRESH_ENDPOINT";

const MAX_ACCOUNT_READ: u16 = 512;
const MAX_UNSETTLED_ACCOUNT_OPERATION_READ: u16 = 1_024;
const SWITCH_MINIMUM_ACCESS_TOKEN_VALIDITY: Duration = Duration::from_secs(20);
const MAX_USAGE_OBSERVATION_AGE_MICROS: i64 = 300_000_000;
const PROVIDER_REFRESH_OUTCOME_UNKNOWN: &str = "provider_refresh_outcome_unknown";
const CODEX_AUTH_PROJECTION_DOMAIN: &[u8] = b"decodex/codex-auth-projection/v1\0";
const SHARED_AUTH_IMPORT_OPERATION_DOMAIN: &[u8] = b"decodex/shared-auth-import-operation/v1\0";

/// Provider refresh boundary. Implementations receive secrets only in short-lived memory.
pub(crate) trait CredentialRefreshPort: Send + Sync {
	/// Exchange one exact refresh token for a replacement identity and complete bundle.
	fn refresh(
		&self,
		current: &CredentialSecretBundle,
	) -> Result<CredentialRefreshResult, CredentialRefreshError>;
}

pub(crate) struct CredentialRefreshResult {
	returned_provider: ProviderIdentity,
	bundle: CredentialSecretBundle,
}

/// Confirmed shared Codex sign-in, with no effect on Decodex account selection.
#[derive(Clone)]
pub(crate) struct CodexAccountSwitchResult {
	pub(crate) account: AccountRecord,
	pub(crate) projection_digest: String,
}

/// Short-lived credential projection for authenticated account reads and reset.
///
/// This projection intentionally has no Codex executable, callback, or process-generation
/// requirement.  The account lock remains held until the provider request owner drops it, so one
/// account cannot refresh or rotate credentials concurrently with an API observation.
pub(crate) struct AccountApiCredential {
	/// Short-lived exact host-store read.
	pub(crate) stored: StoredCredential,
	/// Exact credential-negative provider binding.
	pub(crate) binding: CredentialBinding,
	/// Registry revision read together with the binding.
	pub(crate) account_revision: i64,
	/// The retained process can revoke this source during a read, before taking the lock.
	pub(crate) quota_source: Option<Receiver<Option<ConnectedQuota>>>,
	/// A failed renewal may still have usable access. Only a successful read clears it.
	recovery_probe: Option<AccountOperationId>,
	/// Per-account lifecycle lock retained across the bounded provider request.
	pub(crate) _launch_guard: OwnedMutexGuard<()>,
}
impl AccountApiCredential {
	pub(crate) fn is_recovery_probe(&self) -> bool {
		self.recovery_probe.is_some()
	}

	pub(crate) fn usage_user(&self) -> Option<Zeroizing<String>> {
		let bundle = self.stored.bundle();

		bundle.personal_access_token_user_id().map(|id| Zeroizing::new(id.to_owned())).or_else(
			|| {
				account_import::usage_user_id(
					bundle.id_token()?,
					self.binding.provider.account_id(),
				)
			},
		)
	}
}

impl Debug for AccountApiCredential {
	fn fmt(&self, formatter: &mut Formatter<'_>) -> std::fmt::Result {
		formatter
			.debug_struct("AccountApiCredential")
			.field("stored", &"[REDACTED]")
			.field("binding", &self.binding)
			.field("account_revision", &self.account_revision)
			.finish()
	}
}

/// Non-secret launch evidence for the retained Agent connection.
#[derive(Clone)]
pub(crate) struct ConnectedQuota {
	pub(crate) account_id: AccountId,
	pub(crate) generation_id: ProcessGenerationId,
	pub(crate) binding: ProcessGenerationAccountBinding,
	pub(crate) client: Weak<AppServerClient>,
}

/// Account projection paired with its current exact host-store readiness.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AccountInspection {
	/// Current credential-negative account projection.
	pub account: AccountRecord,
	/// Current exact host-store readiness.
	pub readiness: AccountLifecycleReadiness,
}

/// Exact selected account for one initial process generation.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AccountSelectionResult {
	/// Exact selected account projection.
	pub account: AccountRecord,
	/// Exact attested refresh-callback profile digest.
	pub callback_profile_sha256: String,
}

/// One short-lived secret projection paired with the immutable non-secret process binding.
pub struct AccountProcessCredential {
	/// Short-lived exact host-store read.
	pub stored: StoredCredential,
	/// Immutable credential-negative process binding.
	pub binding: ProcessGenerationAccountBinding,
	pub(crate) launch_guard: OwnedMutexGuard<()>,
}
impl AccountProcessCredential {
	/// Only subscribe to a child that projects the same user as the account API.
	pub(crate) fn matches_quota_user(&self) -> bool {
		let bundle = self.stored.bundle();
		let account = self.binding.credential.provider.account_id();

		// A PAT already carries the verified whoami user. For external OAuth, Codex
		// f8cc658d4616 reads the access token user in login/src/auth/manager.rs.
		bundle.is_personal_access_token()
			|| quota_users_match(account, bundle.id_token(), bundle.access_token())
	}
}

impl Debug for AccountProcessCredential {
	fn fmt(&self, formatter: &mut Formatter<'_>) -> std::fmt::Result {
		formatter
			.debug_struct("AccountProcessCredential")
			.field("stored", &"[REDACTED]")
			.field("binding", &self.binding)
			.finish()
	}
}

/// Typed explicit recovery when initial selection cannot proceed.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AccountSelectionFailure {
	/// Account that requires recovery, when one can be selected.
	pub account_id: Option<AccountId>,
	/// Stable explicit recovery action.
	pub recovery: AccountSelectionRecovery,
}

/// Secret response used only to answer one Codex refresh callback or login projection.
#[derive(Zeroize, ZeroizeOnDrop)]
pub struct ChatgptTokenProjection {
	access_token: String,
	#[zeroize(skip)]
	provider_account_id: String,
	#[zeroize(skip)]
	plan_type: Option<String>,
	#[zeroize(skip)]
	binding: CredentialBinding,
}
impl ChatgptTokenProjection {
	/// Borrow the short-lived access token.
	pub fn access_token(&self) -> &str {
		&self.access_token
	}

	/// Borrow the non-secret provider account identity.
	pub fn provider_account_id(&self) -> &str {
		&self.provider_account_id
	}

	/// Borrow the optional non-secret plan hint.
	pub fn plan_type(&self) -> Option<&str> {
		self.plan_type.as_deref()
	}

	/// Borrow the exact credential-negative binding.
	pub fn binding(&self) -> &CredentialBinding {
		&self.binding
	}
}

impl Debug for ChatgptTokenProjection {
	fn fmt(&self, formatter: &mut Formatter<'_>) -> std::fmt::Result {
		formatter
			.debug_struct("ChatgptTokenProjection")
			.field("provider_account_id", &self.provider_account_id)
			.field("plan_type", &self.plan_type)
			.field("binding", &self.binding)
			.field("access_token", &"[REDACTED]")
			.finish()
	}
}

/// Startup reconciliation summary. Manual items remain admission-blocking.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct StartupAccountReconciliation {
	/// Operations proved applied and committed.
	pub committed: u32,
	/// Operations proved effect-free and cancelled.
	pub cancelled: u32,
	/// Account and operation pairs that require explicit recovery.
	pub manual_recovery: Vec<(AccountId, AccountOperationId)>,
}

/// Sole account lifecycle coordinator in `decodex serve`.
pub struct AccountService {
	store: SqliteStore,
	credentials: Arc<dyn HostCredentialStore>,
	refresher: Arc<dyn CredentialRefreshPort>,
	shared_auth: Arc<SharedAuthCoordinator>,
	routing_lock: tokio::sync::Mutex<()>,
	codex_switch_lock: tokio::sync::Mutex<()>,
	deferred_switch_wake: tokio::sync::Notify,
	account_locks: std::sync::Mutex<HashMap<AccountId, Arc<tokio::sync::Mutex<()>>>>,
	callback_ready: AtomicBool,
	callback_profile_sha256: std::sync::Mutex<Option<String>>,
	quota_changes: Sender<()>,
	connected_quota: Sender<Option<ConnectedQuota>>,
}
impl AccountService {
	/// Assemble one coordinator from its three narrow infrastructure ports.
	pub(crate) fn new(
		store: SqliteStore,
		credentials: Arc<dyn HostCredentialStore>,
		refresher: Arc<dyn CredentialRefreshPort>,
	) -> Self {
		Self {
			store,
			credentials,
			refresher,
			shared_auth: Arc::new(SharedAuthCoordinator::production()),
			routing_lock: tokio::sync::Mutex::new(()),
			codex_switch_lock: tokio::sync::Mutex::new(()),
			deferred_switch_wake: tokio::sync::Notify::new(),
			account_locks: std::sync::Mutex::new(HashMap::new()),
			callback_ready: AtomicBool::new(false),
			callback_profile_sha256: std::sync::Mutex::new(None),
			quota_changes: watch::channel(()).0,
			connected_quota: watch::channel(None).0,
		}
	}

	#[cfg(test)]
	fn with_shared_auth_coordinator(mut self, coordinator: Arc<SharedAuthCoordinator>) -> Self {
		self.shared_auth = coordinator;

		self
	}

	fn set_callback_capability(&self, profile_sha256: String, ready: bool) {
		if let Ok(mut profile) = self.callback_profile_sha256.lock() {
			*profile = ready.then_some(profile_sha256);

			self.callback_ready.store(ready, Ordering::Release);
		} else {
			self.callback_ready.store(false, Ordering::Release);
		}
	}

	/// Persist and activate callback evidence generated from the user's current Codex executable.
	/// Incompatible runtime capabilities stay closed.
	pub async fn attest_callback_capability(
		&self,
		attestation: CodexAccountCapabilityAttestation,
	) -> Result<bool, AccountLifecycleError> {
		let profile = attestation.callback_profile_sha256.clone();
		let ready = self.store.attest_codex_account_capability(&attestation).await?;

		self.set_callback_capability(profile, ready);

		Ok(ready)
	}

	/// List account registry state with admission readiness for the exact current credential.
	pub async fn list(&self) -> Result<Vec<AccountInspection>, AccountLifecycleError> {
		let accounts = self.store.read_account_registry(None, MAX_ACCOUNT_READ).await?;

		Ok(accounts.into_iter().map(Self::inspect_record).collect())
	}

	/// Inspect one account without exposing credential material.
	pub async fn inspect(
		&self,
		account_id: &AccountId,
	) -> Result<AccountInspection, AccountLifecycleError> {
		let account = self.load_account(account_id).await?;

		Ok(Self::inspect_record(account))
	}

	fn inspect_record(account: AccountRecord) -> AccountInspection {
		AccountInspection { readiness: account.lifecycle_readiness, account }
	}

	/// Read only the credential-negative deterministic routing controls.
	pub async fn routing_control(&self) -> Result<AccountRoutingControl, AccountLifecycleError> {
		Ok(self.store.read_account_routing_control().await?)
	}

	/// Resolve a shared PAT against an exact imported credential, without polling whoami.
	/// Unknown or externally replaced PATs require explicit import/reauthentication.
	async fn resolve_shared_pat(
		&self,
		snapshot: SharedCodexAuthSnapshot,
	) -> Result<SharedCodexAuthSnapshot, AccountLifecycleError> {
		let SharedCodexAuthSnapshot::PersonalAccessToken { version, token } = snapshot else {
			return Ok(snapshot);
		};

		for account in self.store.read_account_registry(None, MAX_ACCOUNT_READ).await? {
			if account.tombstoned {
				continue;
			}

			let Some(binding) = account
				.credential
				.as_ref()
				.filter(|binding| binding.schema_version == CredentialStoreSchemaVersion::V2)
			else {
				continue;
			};
			let Ok(stored) = self.credentials.read_exact(&account.account_id, binding) else {
				continue;
			};

			if stored.bundle().is_personal_access_token()
				&& stored.bundle().access_token() == token.as_str()
			{
				return Ok(SharedCodexAuthSnapshot::Managed {
					version,
					credential: Box::new(ImportedCredential {
						provider: binding.provider.clone(),
						bundle: stored.into_bundle(),
					}),
				});
			}
		}

		Ok(SharedCodexAuthSnapshot::PersonalAccessToken { version, token })
	}

	async fn current_shared_credential(
		&self,
	) -> Result<Box<ImportedCredential>, CodexAuthProjectionInspection> {
		let StableSharedAuthRead::Ready(snapshot) = self.shared_auth.read_current_stable() else {
			return Err(CodexAuthProjectionInspection::Unavailable);
		};

		match self.resolve_shared_pat(*snapshot).await {
			Ok(SharedCodexAuthSnapshot::Managed { credential, .. }) => Ok(credential),
			Ok(_) => Err(CodexAuthProjectionInspection::Unmanaged),
			Err(_) => Err(CodexAuthProjectionInspection::Unavailable),
		}
	}

	/// Activity affects polling only. Do not acquire a busy account's credential lock
	/// or grant routing authority based on the shared sign-in.
	pub(crate) async fn active_observation_accounts(
		&self,
		accounts: &[AccountInspection],
	) -> HashSet<AccountId> {
		if accounts.is_empty() {
			return HashSet::new();
		}

		let mut active = self.store.ready_process_accounts().await.unwrap_or_default();

		if let Ok(credential) = self.current_shared_credential().await
			&& let Some(current) = accounts.iter().find(|item| {
				item.account
					.credential
					.as_ref()
					.is_some_and(|binding| binding.provider == credential.provider)
					&& !self.shared_user_differs(&item.account, &credential)
			}) {
			active.insert(current.account.account_id.clone());
		}

		active
	}

	fn shared_user_differs(&self, account: &AccountRecord, shared: &ImportedCredential) -> bool {
		account.credential.as_ref().is_some_and(|binding| {
			self.credentials.read_exact(&account.account_id, binding).is_ok_and(|stored| {
				different_credential_users(
					shared.provider.account_id(),
					stored.bundle(),
					&shared.bundle,
				)
			})
		})
	}

	/// Match the safe shared Codex auth identity against current credential-negative bindings.
	pub(crate) async fn codex_auth_projection(&self) -> CodexAuthProjectionInspection {
		let credential = match self.current_shared_credential().await {
			Ok(credential) => credential,
			Err(status) => return status,
		};
		let provider_account_id = credential.provider.account_id();
		let candidate = match self.store.account_by_provider(&credential.provider).await {
			Ok(Some(account)) if !account.tombstoned => account,
			Ok(_) => return CodexAuthProjectionInspection::Unmanaged,
			Err(_) => return CodexAuthProjectionInspection::Unavailable,
		};
		let account_id = candidate.account_id;
		let Ok(lock) = self.lock_for(&account_id) else {
			return CodexAuthProjectionInspection::Unavailable;
		};
		let _guard = lock.lock().await;
		let Ok(account) = self.load_account(&account_id).await else {
			return CodexAuthProjectionInspection::Unavailable;
		};

		if account.tombstoned || account.revision <= 0 {
			return CodexAuthProjectionInspection::Unavailable;
		}

		let Some(binding) = account.credential.as_ref() else {
			return CodexAuthProjectionInspection::Unmanaged;
		};

		if binding.provider.provider() != AccountProvider::Chatgpt
			|| binding.provider.account_id() != provider_account_id
		{
			return CodexAuthProjectionInspection::Unmanaged;
		}

		let Ok(stored) = self.credentials.read_exact(&account.account_id, binding) else {
			return CodexAuthProjectionInspection::Unavailable;
		};

		if !same_refresh_bundle(stored.bundle(), &credential.bundle) {
			return CodexAuthProjectionInspection::Unmanaged;
		}

		CodexAuthProjectionInspection::Current {
			account_id: account.account_id.clone(),
			account_revision: account.revision,
			projection_digest: codex_auth_projection_digest(&account, binding),
		}
	}

	async fn codex_switch_source(
		&self,
		snapshot: SharedCodexAuthSnapshot,
	) -> Result<CodexSwitchSource, AccountLifecycleError> {
		let credential = match self.resolve_shared_pat(snapshot).await? {
			SharedCodexAuthSnapshot::Managed { credential, .. } => credential,
			SharedCodexAuthSnapshot::PersonalAccessToken { .. } => {
				return Err(AccountLifecycleError::AuthSourceAccountUnknown);
			},
			SharedCodexAuthSnapshot::Unmanaged { version } if version.sha256.is_none() => {
				return Ok(CodexSwitchSource::NoChatgptLogin);
			},
			SharedCodexAuthSnapshot::Unmanaged { .. } => {
				return Ok(CodexSwitchSource::External("Unrecognized Codex sign-in".to_owned()));
			},
		};
		let Some(account) = self.store.account_by_provider(&credential.provider).await? else {
			return Ok(CodexSwitchSource::External(stable_account_alias(&credential.provider)));
		};

		if account.tombstoned {
			return Ok(CodexSwitchSource::External(account.label));
		}
		if self.shared_user_differs(&account, &credential) {
			return Ok(CodexSwitchSource::External("another ChatGPT user".to_owned()));
		}

		Ok(CodexSwitchSource::Enrolled(CodexSwitchSourceAccount {
			account_id: account.account_id,
			credential,
		}))
	}

	async fn reconcile_codex_switch_source(
		&self,
		source: CodexSwitchSourceAccount,
	) -> Result<(), AccountLifecycleError> {
		let lock = self.lock_for(&source.account_id)?;
		let _guard = lock.lock().await;

		self.reconcile_codex_switch_source_while_locked(source).await
	}

	async fn reconcile_codex_switch_source_while_locked(
		&self,
		source: CodexSwitchSourceAccount,
	) -> Result<(), AccountLifecycleError> {
		let source_account_id = &source.account_id;
		let account = self.load_account(source_account_id).await?;

		if account.tombstoned {
			return Err(AccountLifecycleError::NotReady(AccountLifecycleReadiness::Tombstoned));
		}
		if account.unsettled_operation.is_some() {
			return Err(AccountLifecycleError::NotReady(
				AccountLifecycleReadiness::OperationUnsettled,
			));
		}

		let binding = account.credential.as_ref().ok_or(AccountLifecycleError::CredentialAbsent)?;
		let stored = self.credentials.read_exact(source_account_id, binding)?;

		if binding.provider != source.credential.provider {
			return Err(AccountLifecycleError::ProviderMismatch);
		}
		if same_refresh_bundle(stored.bundle(), &source.credential.bundle) {
			return Ok(());
		}

		let supplied_refresh = matching_shared_refresh(
			binding,
			stored.bundle(),
			current_unix_micros()?,
			Ok(*source.credential),
		)
		.ok_or(AccountLifecycleError::CoordinatorUnavailable)?;
		// Save the native successor even if the source no longer qualifies for new work.
		let operation_id = refresh_journal_operation_id(source_account_id)?;
		let target = refreshed_credential_target(
			binding,
			source_account_id,
			&operation_id,
			&supplied_refresh,
		)?;
		let preparation = AccountOperationPreparation {
			operation_id: operation_id.clone(),
			account_id: source_account_id.clone(),
			kind: AccountOperationKind::Refresh,
			display_label: None,
			enabled: None,
			expected_account_revision: Some(account.revision),
			expected: Some(binding.clone()),
			target: Some(target.clone()),
			provider: binding.provider.clone(),
		};

		accepted_phase(self.store.prepare_account_operation(&preparation).await?)?;

		if let Err(error) = self.rotate_prepared_credential(
			source_account_id,
			binding,
			&target,
			supplied_refresh.bundle,
		) {
			self.recover_or_cancel(
				&operation_id,
				AccountOperationPhase::Prepared,
				"credential_rotate_failed",
				store_effect_may_be_ambiguous(error),
			)
			.await?;

			return Err(error.into());
		}

		accepted_phase(
			self.store
				.advance_account_operation(
					&operation_id,
					AccountOperationPhase::Prepared,
					AccountOperationPhase::StoreApplied,
					None,
				)
				.await?,
		)?;

		self.commit_store_applied(&operation_id).await
	}

	/// Refresh and project one shared Codex sign-in under a durable command receipt.
	pub(crate) async fn switch_codex_account_command<F>(
		&self,
		lease: AccountCommandReceiptLease,
		account_id: &AccountId,
		replace_shared_login: Option<&str>,
		build_response: F,
	) -> Result<Value, AccountLifecycleError>
	where
		F: FnOnce(
				Result<CodexAccountSwitchResult, CodexAccountSwitchFailure>,
			) -> Result<Value, StoreError>
			+ Send
			+ 'static,
	{
		let result = self
			.switch_codex_account(lease, account_id, replace_shared_login, None, build_response)
			.await;

		self.deferred_switch_wake.notify_one();

		result
	}

	async fn switch_codex_account<F>(
		&self,
		lease: AccountCommandReceiptLease,
		account_id: &AccountId,
		replace_shared_login: Option<&str>,
		deferred: Option<&SwitchIntent>,
		build_response: F,
	) -> Result<Value, AccountLifecycleError>
	where
		F: FnOnce(
				Result<CodexAccountSwitchResult, CodexAccountSwitchFailure>,
			) -> Result<Value, StoreError>
			+ Send
			+ 'static,
	{
		let _switch_guard = self.codex_switch_lock.lock().await;
		let lock = self.lock_for(account_id)?;
		let _guard = lock.lock().await;
		let target_account = match self.load_account(account_id).await {
			Ok(account) => account,
			Err(error) => {
				return self
					.complete_codex_account_switch_failure(
						lease,
						CodexAccountSwitchFailure::Lifecycle(error),
						build_response,
					)
					.await;
			},
		};
		let expected_account_revision = target_account.revision;
		let command = CodexAccountSwitch {
			lease,
			account_id,
			replace_shared_login,
			deferred,
			expected_account_revision,
			build_response,
		};

		self.confirm_codex_account_switch(command, target_account).await
	}

	async fn confirm_codex_account_switch<F>(
		&self,
		command: CodexAccountSwitch<'_, F>,
		target_account: AccountRecord,
	) -> Result<Value, AccountLifecycleError>
	where
		F: FnOnce(
				Result<CodexAccountSwitchResult, CodexAccountSwitchFailure>,
			) -> Result<Value, StoreError>
			+ Send
			+ 'static,
	{
		let target = projection_binding(&target_account, command.expected_account_revision)
			.and_then(|binding| {
				let stored = self.credentials.read_exact(command.account_id, binding)?;

				Ok((binding, stored))
			});
		let (target_binding, target_credential) = match target {
			Ok(target) => target,
			Err(error) =>
				return self
					.finish_codex_switch_error(command.lease, error, command.build_response)
					.await,
		};

		if command.deferred.is_some_and(|intent| !intent.matches_target(&target_binding.provider)) {
			return self
				.finish_codex_switch_error(
					command.lease,
					AccountLifecycleError::StaleAccount,
					command.build_response,
				)
				.await;
		}

		let initial_auth = self.shared_auth.read_current_exact();
		let already_current = initial_auth.as_ref().is_ok_and(|snapshot| {
			shared_auth_matches(target_binding, &target_credential, snapshot)
		});

		drop(target_credential);

		if command.replace_shared_login.is_none() && already_current {
			let digest = codex_auth_projection_digest(&target_account, target_binding);
			let revision = target_account.revision;

			return self
				.complete_codex_account_switch(command, target_account, revision, digest)
				.await;
		}
		if !already_current && self.shared_auth.liveness() != CodexLiveness::Quiescent {
			return self
				.finish_codex_switch_error(
					command.lease,
					AccountLifecycleError::CodexIsRunning,
					command.build_response,
				)
				.await;
		}

		self.resolve_codex_account_switch_source(command, target_binding, initial_auth).await
	}

	async fn resolve_codex_account_switch_source<F>(
		&self,
		command: CodexAccountSwitch<'_, F>,
		target_binding: &CredentialBinding,
		initial_auth: Result<Box<SharedCodexAuthSnapshot>, CodexAuthProjectionError>,
	) -> Result<Value, AccountLifecycleError>
	where
		F: FnOnce(
				Result<CodexAccountSwitchResult, CodexAccountSwitchFailure>,
			) -> Result<Value, StoreError>
			+ Send
			+ 'static,
	{
		let stable = match initial_auth {
			Ok(snapshot) => *snapshot,
			Err(error) => {
				return self
					.finish_codex_switch_auth_error(
						command.lease,
						"initial_read",
						projection_error(error),
						format!("{error:?}"),
						command.build_response,
					)
					.await;
			},
		};
		let stable = match command.deferred {
			Some(intent) => match self.resolve_shared_pat(stable).await {
				Ok(snapshot) if intent.matches_source(&snapshot) => snapshot,
				Ok(_) => {
					return self
						.finish_codex_switch_error(
							command.lease,
							AccountLifecycleError::AuthSourceAccountUnknown,
							command.build_response,
						)
						.await;
				},
				Err(error) => {
					return self
						.finish_codex_switch_error(command.lease, error, command.build_response)
						.await;
				},
			},
			None => stable,
		};
		let version = stable.version().clone();
		let source = self
			.codex_switch_source(stable)
			.await
			.map_err(CodexAccountSwitchFailure::Lifecycle)
			.and_then(|source| command.confirm_source(&version, source));
		let source = match source {
			Ok(source) => source,
			Err(failure) => {
				return self
					.complete_codex_account_switch_failure(
						command.lease,
						failure,
						command.build_response,
					)
					.await;
			},
		};
		let source_is_target =
			source.as_ref().is_some_and(|source| &source.account_id == command.account_id);
		let liveness = self.shared_auth.liveness_observation();

		if !source_is_target && liveness.state() != CodexLiveness::Quiescent {
			return self
				.finish_codex_switch_error(
					command.lease,
					AccountLifecycleError::CodexIsRunning,
					command.build_response,
				)
				.await;
		}

		if let Some(source) = source {
			let result = if source_is_target {
				self.reconcile_codex_switch_source_while_locked(source).await
			} else {
				self.reconcile_codex_switch_source(source).await
			};

			if let Err(error) = result {
				return self
					.finish_codex_switch_auth_error(
						command.lease,
						"source_credential_reconcile",
						AccountLifecycleError::AuthCredentialConflict,
						error.to_string(),
						command.build_response,
					)
					.await;
			}
		}

		self.refresh_codex_account_switch_target(
			command,
			target_binding,
			&version,
			source_is_target,
		)
		.await
	}

	async fn refresh_codex_account_switch_target<F>(
		&self,
		command: CodexAccountSwitch<'_, F>,
		target_binding: &CredentialBinding,
		source_version: &SharedCodexAuthVersion,
		source_is_target: bool,
	) -> Result<Value, AccountLifecycleError>
	where
		F: FnOnce(
				Result<CodexAccountSwitchResult, CodexAccountSwitchFailure>,
			) -> Result<Value, StoreError>
			+ Send
			+ 'static,
	{
		let target_needs_refresh = if source_is_target {
			false
		} else {
			let stored = match self.credentials.read_exact(command.account_id, target_binding) {
				Ok(stored) => stored,
				Err(error) => {
					return self
						.complete_codex_account_switch_failure(
							command.lease,
							CodexAccountSwitchFailure::Lifecycle(error.into()),
							command.build_response,
						)
						.await;
				},
			};
			let now = match current_unix_micros() {
				Ok(now) => now,
				Err(error) => {
					return self
						.complete_codex_account_switch_failure(
							command.lease,
							CodexAccountSwitchFailure::Lifecycle(error),
							command.build_response,
						)
						.await;
				},
			};

			match access_token_needs_refresh(
				stored.bundle().access_token_expires_at_unix_micros(),
				now,
				SWITCH_MINIMUM_ACCESS_TOKEN_VALIDITY,
			) {
				Ok(needs_refresh) => needs_refresh,
				Err(error) => {
					return self
						.complete_codex_account_switch_failure(
							command.lease,
							CodexAccountSwitchFailure::Lifecycle(error),
							command.build_response,
						)
						.await;
				},
			}
		};

		if target_needs_refresh {
			let target_operation_id = match refresh_journal_operation_id(command.account_id) {
				Ok(operation_id) => operation_id,
				Err(error) => {
					return self
						.complete_codex_account_switch_failure(
							command.lease,
							CodexAccountSwitchFailure::Lifecycle(error),
							command.build_response,
						)
						.await;
				},
			};

			if let Err(error) = self
				.refresh_while_locked(
					target_operation_id,
					command.account_id,
					Some(command.expected_account_revision),
					None,
					None,
					RefreshPlan::CODEX_SIGN_IN,
				)
				.await
			{
				return self
					.complete_codex_account_switch_failure(
						command.lease,
						CodexAccountSwitchFailure::Lifecycle(error),
						command.build_response,
					)
					.await;
			}
		}

		self.verify_codex_account_switch_source(command, source_version, source_is_target).await
	}

	async fn verify_codex_account_switch_source<F>(
		&self,
		command: CodexAccountSwitch<'_, F>,
		source_version: &SharedCodexAuthVersion,
		source_is_target: bool,
	) -> Result<Value, AccountLifecycleError>
	where
		F: FnOnce(
				Result<CodexAccountSwitchResult, CodexAccountSwitchFailure>,
			) -> Result<Value, StoreError>
			+ Send
			+ 'static,
	{
		let target_account = match self.load_account(command.account_id).await {
			Ok(account) => account,
			Err(error) => {
				return self
					.complete_codex_account_switch_failure(
						command.lease,
						CodexAccountSwitchFailure::Lifecycle(error),
						command.build_response,
					)
					.await;
			},
		};
		let liveness = self.shared_auth.liveness_observation();

		if !source_is_target && liveness.state() != CodexLiveness::Quiescent {
			return self
				.finish_codex_switch_error(
					command.lease,
					AccountLifecycleError::CodexIsRunning,
					command.build_response,
				)
				.await;
		}

		let final_source = match self.shared_auth.read_current_exact() {
			Ok(snapshot) if snapshot.version() == source_version => *snapshot,
			Ok(_) => {
				return self
					.finish_codex_switch_error(
						command.lease,
						AccountLifecycleError::AuthFileChanged,
						command.build_response,
					)
					.await;
			},
			Err(error) => {
				return self
					.finish_codex_switch_auth_error(
						command.lease,
						"final_read",
						projection_error(error),
						format!("{error:?}"),
						command.build_response,
					)
					.await;
			},
		};

		self.project_codex_account_switch(command, source_is_target, target_account, &final_source)
			.await
	}

	async fn project_codex_account_switch<F>(
		&self,
		command: CodexAccountSwitch<'_, F>,
		source_is_target: bool,
		target_account: AccountRecord,
		final_source: &SharedCodexAuthSnapshot,
	) -> Result<Value, AccountLifecycleError>
	where
		F: FnOnce(
				Result<CodexAccountSwitchResult, CodexAccountSwitchFailure>,
			) -> Result<Value, StoreError>
			+ Send
			+ 'static,
	{
		let (projected_revision, projection_digest) = if source_is_target {
			match self
				.confirm_shared_auth_target_locked(
					command.account_id,
					target_account.revision,
					final_source,
				)
				.await
			{
				Ok(Some(projection)) => projection,
				Ok(None) => {
					return self
						.finish_codex_switch_error(
							command.lease,
							AccountLifecycleError::AuthFileChanged,
							command.build_response,
						)
						.await;
				},
				Err(AccountLifecycleError::CoordinatorUnavailable) => {
					return self
						.finish_codex_switch_auth_error(
							command.lease,
							"target_confirmation",
							AccountLifecycleError::AuthCredentialConflict,
							"coordinator_unavailable".to_owned(),
							command.build_response,
						)
						.await;
				},
				Err(error) => {
					return self
						.complete_codex_account_switch_failure(
							command.lease,
							CodexAccountSwitchFailure::Lifecycle(error),
							command.build_response,
						)
						.await;
				},
			}
		} else {
			match self
				.project_shared_auth_locked(
					command.account_id,
					target_account.revision,
					final_source.version(),
				)
				.await
			{
				Ok(projection) => projection,
				Err(SharedAuthProjectionError::OutcomeUnknown) => {
					return self
						.finish_codex_switch_error(
							command.lease,
							AccountLifecycleError::AuthReadbackMismatch,
							command.build_response,
						)
						.await;
				},
				Err(SharedAuthProjectionError::Rejected(
					AccountLifecycleError::CoordinatorUnavailable,
				)) => {
					return self
						.finish_codex_switch_auth_error(
							command.lease,
							"projection_readback",
							AccountLifecycleError::AuthCredentialConflict,
							"coordinator_unavailable".to_owned(),
							command.build_response,
						)
						.await;
				},
				Err(SharedAuthProjectionError::Rejected(error)) => {
					return self
						.complete_codex_account_switch_failure(
							command.lease,
							CodexAccountSwitchFailure::Lifecycle(error),
							command.build_response,
						)
						.await;
				},
			}
		};

		self.complete_codex_account_switch(
			command,
			target_account,
			projected_revision,
			projection_digest,
		)
		.await
	}

	async fn complete_codex_account_switch<F>(
		&self,
		command: CodexAccountSwitch<'_, F>,
		target_account: AccountRecord,
		projected_revision: i64,
		projection_digest: String,
	) -> Result<Value, AccountLifecycleError>
	where
		F: FnOnce(
				Result<CodexAccountSwitchResult, CodexAccountSwitchFailure>,
			) -> Result<Value, StoreError>
			+ Send
			+ 'static,
	{
		if projected_revision != target_account.revision {
			return self
				.complete_codex_account_switch_failure(
					command.lease,
					CodexAccountSwitchFailure::Lifecycle(AccountLifecycleError::StaleAccount),
					command.build_response,
				)
				.await;
		}

		let response = (command.build_response)(Ok(CodexAccountSwitchResult {
			account: target_account,
			projection_digest,
		}))?;

		self.store.complete_account_command(command.lease, &response).await?;

		Ok(response)
	}

	async fn confirm_shared_auth_target_locked(
		&self,
		account_id: &AccountId,
		expected_revision: i64,
		snapshot: &SharedCodexAuthSnapshot,
	) -> Result<Option<(i64, String)>, AccountLifecycleError> {
		let account = self.load_account(account_id).await?;
		let binding = projection_binding(&account, expected_revision)?;
		let stored = self.credentials.read_exact(account_id, binding)?;

		if !shared_auth_matches(binding, &stored, snapshot) {
			return Ok(None);
		}

		Ok(Some((account.revision, codex_auth_projection_digest(&account, binding))))
	}

	async fn project_shared_auth_locked(
		&self,
		account_id: &AccountId,
		expected_revision: i64,
		expected_source: &SharedCodexAuthVersion,
	) -> Result<(i64, String), SharedAuthProjectionError> {
		let account =
			self.load_account(account_id).await.map_err(SharedAuthProjectionError::Rejected)?;
		let binding = projection_binding(&account, expected_revision)
			.map_err(SharedAuthProjectionError::Rejected)?
			.clone();
		let stored = self
			.credentials
			.read_exact(account_id, &binding)
			.map_err(AccountLifecycleError::from)
			.map_err(SharedAuthProjectionError::Rejected)?;

		if !stored.bundle().is_personal_access_token() {
			let id_token = stored
				.bundle()
				.id_token()
				.ok_or(AccountLifecycleError::CredentialAbsent)
				.map_err(SharedAuthProjectionError::Rejected)?;
			let identity = account_import::decode_chatgpt_identity(id_token)
				.map_err(AccountLifecycleError::from)
				.map_err(SharedAuthProjectionError::Rejected)?;

			if identity.provider != binding.provider
				|| account_import::credential_user(binding.provider.account_id(), stored.bundle())
					.is_err()
			{
				return Err(SharedAuthProjectionError::Rejected(
					AccountLifecycleError::ProviderMismatch,
				));
			}
		}

		let latest =
			self.load_account(account_id).await.map_err(SharedAuthProjectionError::Rejected)?;

		if latest.revision != account.revision
			|| latest.enabled != account.enabled
			|| latest.lifecycle_readiness != account.lifecycle_readiness
			|| latest.tombstoned != account.tombstoned
			|| latest.credential.as_ref() != Some(&binding)
		{
			return Err(SharedAuthProjectionError::Rejected(AccountLifecycleError::StaleAccount));
		}
		if self.shared_auth.liveness() != CodexLiveness::Quiescent {
			return Err(SharedAuthProjectionError::Rejected(AccountLifecycleError::CodexIsRunning));
		}

		match self.shared_auth.project_exact_source(
			stored.bundle(),
			binding.provider.account_id(),
			expected_source,
		) {
			Ok(()) => {},
			Err(CodexAuthProjectionError::OutcomeUnknown) => {
				return Err(SharedAuthProjectionError::OutcomeUnknown);
			},
			Err(error) => return Err(SharedAuthProjectionError::Rejected(projection_error(error))),
		}

		Ok((account.revision, codex_auth_projection_digest(&account, &binding)))
	}

	/// Enroll through the logical-command journal and commit the terminal registry projection with
	/// its exact public result in one product-store transaction.
	pub(crate) async fn enroll_from_shared_codex_command<F>(
		&self,
		lease: AccountCommandReceiptLease,
		operation_id: AccountOperationId,
		account_id: AccountId,
		enabled: bool,
		build_response: F,
	) -> Result<Value, AccountLifecycleError>
	where
		F: FnOnce(Result<&AccountRecord, AccountLifecycleError>) -> Result<Value, StoreError>
			+ Send
			+ 'static,
	{
		let imported = match personal_access_token::resolve_import(
			account_import::read_shared_codex_credential(),
		)
		.await
		{
			Ok(imported) => imported,
			Err(error) => {
				return self
					.complete_account_command_error(lease, error.into(), build_response)
					.await;
			},
		};
		let alias = stable_account_alias(&imported.provider);

		self.install_credentials_command(
			lease,
			operation_id,
			account_id,
			AccountOperationKind::Enroll,
			alias,
			enabled,
			imported.provider,
			imported.bundle,
			build_response,
		)
		.await
	}

	/// Enroll from one owner-private Codex login file and retain the terminal result in
	/// the logical-command journal.
	#[allow(clippy::too_many_arguments)] // The journal, operation, account, source, and response owner are independent authority inputs.
	pub(crate) async fn enroll_from_credential_file_command<F>(
		&self,
		lease: AccountCommandReceiptLease,
		operation_id: AccountOperationId,
		account_id: AccountId,
		enabled: bool,
		source_descriptor: &str,
		build_response: F,
	) -> Result<Value, AccountLifecycleError>
	where
		F: FnOnce(Result<&AccountRecord, AccountLifecycleError>) -> Result<Value, StoreError>
			+ Send
			+ 'static,
	{
		let imported = match account_import::read_login_credential_file(source_descriptor) {
			Ok(imported) => imported,
			Err(error) => {
				return self
					.complete_account_command_error(lease, error.into(), build_response)
					.await;
			},
		};
		let alias = stable_account_alias(&imported.provider);

		self.install_credentials_command(
			lease,
			operation_id,
			account_id,
			AccountOperationKind::Enroll,
			alias,
			enabled,
			imported.provider,
			imported.bundle,
			build_response,
		)
		.await
	}

	/// Import through the logical-command journal and atomically retain the final registry result.
	#[allow(clippy::too_many_arguments)] // The journal, operation, account, input, and response owner are independent authority inputs.
	pub(crate) async fn import_credential_file_command<F>(
		&self,
		lease: AccountCommandReceiptLease,
		operation_id: AccountOperationId,
		account_id: AccountId,
		enabled: bool,
		source_descriptor: &str,
		build_response: F,
	) -> Result<Value, AccountLifecycleError>
	where
		F: FnOnce(Result<&AccountRecord, AccountLifecycleError>) -> Result<Value, StoreError>
			+ Send
			+ 'static,
	{
		let imported = match personal_access_token::resolve_import(
			account_import::read_explicit_credential_file(source_descriptor),
		)
		.await
		{
			Ok(imported) => imported,
			Err(error) => {
				return self
					.complete_account_command_error(lease, error.into(), build_response)
					.await;
			},
		};
		let alias = stable_account_alias(&imported.provider);

		self.install_credentials_command(
			lease,
			operation_id,
			account_id,
			AccountOperationKind::Import,
			alias,
			enabled,
			imported.provider,
			imported.bundle,
			build_response,
		)
		.await
	}

	#[allow(clippy::too_many_arguments)] // The receipt, enrollment identity, credential bundle, and response builder are independent inputs.
	async fn install_credentials_command<F>(
		&self,
		lease: AccountCommandReceiptLease,
		operation_id: AccountOperationId,
		account_id: AccountId,
		kind: AccountOperationKind,
		alias: String,
		enabled: bool,
		provider: ProviderIdentity,
		bundle: CredentialSecretBundle,
		build_response: F,
	) -> Result<Value, AccountLifecycleError>
	where
		F: FnOnce(Result<&AccountRecord, AccountLifecycleError>) -> Result<Value, StoreError>
			+ Send
			+ 'static,
	{
		let resolution = self.store.resolve_account_enrollment(&account_id, &provider).await?;
		let (resolved_account_id, expected_account_revision, previous_credential) =
			match &resolution {
				AccountEnrollmentResolution::Fresh { account_id } =>
					(account_id.clone(), None, None),
				AccountEnrollmentResolution::Restore {
					account_id,
					account_revision,
					previous_credential,
				} =>
					(account_id.clone(), Some(*account_revision), Some(previous_credential.clone())),
				AccountEnrollmentResolution::AlreadyEnrolled { .. } =>
					(account_id.clone(), None, None),
			};
		let lock = self.lock_for(&resolved_account_id)?;
		let _guard = lock.lock().await;

		if self.store.resolve_account_enrollment(&account_id, &provider).await? != resolution {
			return self
				.complete_account_command_error(
					lease,
					AccountLifecycleError::StaleAccount,
					build_response,
				)
				.await;
		}

		let target_version = match previous_credential.as_ref() {
			Some(previous) =>
				previous.version.successor().map_err(|_| AccountLifecycleError::InvalidOperation)?,
			None =>
				CredentialVersion::new(1).map_err(|_| AccountLifecycleError::InvalidOperation)?,
		};
		let target =
			bundle.binding_for(&resolved_account_id, &operation_id, target_version, &provider)?;
		let preparation = AccountOperationPreparation {
			operation_id: operation_id.clone(),
			account_id: resolved_account_id,
			kind,
			display_label: Some(alias),
			enabled: Some(enabled),
			expected_account_revision,
			expected: None,
			target: Some(target.clone()),
			provider,
		};
		let phase = match self.store.prepare_account_operation(&preparation).await? {
			AccountLifecycleMutationOutcome::Applied(mutation)
			| AccountLifecycleMutationOutcome::Replayed(mutation) => mutation.phase,
			AccountLifecycleMutationOutcome::Rejected { rejection, .. } => {
				return self
					.complete_account_command_error(
						lease,
						AccountLifecycleError::OperationRejected(rejection),
						build_response,
					)
					.await;
			},
		};

		if phase == AccountOperationPhase::Prepared {
			let store_result = match previous_credential.as_ref() {
				Some(previous) => self.credentials.restore_absent(
					&preparation.account_id,
					previous,
					&target,
					bundle,
				),
				None => self.credentials.create(&preparation.account_id, &target, bundle),
			};

			if let Err(error) = store_result
				&& (error != CredentialStoreError::AlreadyExists
					|| self.credentials.read_exact(&preparation.account_id, &target).is_err())
			{
				let ambiguous = store_effect_may_be_ambiguous(error);
				let terminal = if ambiguous {
					AccountOperationPhase::RecoveryRequired
				} else {
					AccountOperationPhase::Cancelled
				};

				return self
					.complete_account_operation_error(
						lease,
						&operation_id,
						AccountOperationPhase::Prepared,
						terminal,
						ambiguous.then_some(if previous_credential.is_some() {
							"credential_restore_failed"
						} else {
							"credential_create_failed"
						}),
						error.into(),
						build_response,
					)
					.await;
			}

			accepted_phase(
				self.store
					.advance_account_operation(
						&operation_id,
						AccountOperationPhase::Prepared,
						AccountOperationPhase::StoreApplied,
						None,
					)
					.await?,
			)?;
		}

		self.complete_credential_install(lease, &operation_id, phase, build_response).await
	}

	async fn complete_credential_install<F>(
		&self,
		lease: AccountCommandReceiptLease,
		operation_id: &AccountOperationId,
		phase: AccountOperationPhase,
		build_response: F,
	) -> Result<Value, AccountLifecycleError>
	where
		F: FnOnce(Result<&AccountRecord, AccountLifecycleError>) -> Result<Value, StoreError>
			+ Send
			+ 'static,
	{
		match phase {
			AccountOperationPhase::Prepared
			| AccountOperationPhase::StoreApplied
			| AccountOperationPhase::Committed =>
				self.complete_account_operation_success(
					lease,
					operation_id,
					AccountOperationPhase::StoreApplied,
					AccountOperationPhase::Committed,
					build_response,
				)
				.await,
			AccountOperationPhase::Cancelled =>
				self.complete_account_operation_error(
					lease,
					operation_id,
					AccountOperationPhase::Cancelled,
					AccountOperationPhase::Cancelled,
					None,
					AccountLifecycleError::InvalidOperation,
					build_response,
				)
				.await,
			AccountOperationPhase::RecoveryRequired
			| AccountOperationPhase::ProviderEffectPending =>
				self.complete_account_operation_error(
					lease,
					operation_id,
					phase,
					phase,
					None,
					AccountLifecycleError::NotReady(AccountLifecycleReadiness::OperationUnsettled),
					build_response,
				)
				.await,
		}
	}

	/// Refresh a live process using its immutable launch evidence and latest supplied credential.
	pub(crate) async fn refresh_for_process(
		&self,
		operation_id: AccountOperationId,
		account_id: &AccountId,
		callback_generation: (&ProcessGenerationId, &ProcessGenerationAccountBinding),
		previous_provider_account_id: Option<&str>,
		last_projected: &CredentialBinding,
	) -> Result<ChatgptTokenProjection, AccountLifecycleError> {
		// The callback and quota replies use the same bridge. Revoke this connection
		// before waiting for a quota reader that may hold the account lock.
		self.connected_quota.send_if_modified(|source| {
			if source.as_ref().is_some_and(|source| {
				source.generation_id == *callback_generation.0
					&& source.account_id == *account_id
					&& source.binding == *callback_generation.1
			}) {
				*source = None;

				return true;
			}

			false
		});

		let lock = self.lock_for(account_id)?;
		let _guard = lock.lock().await;

		self.refresh_while_locked(
			operation_id,
			account_id,
			None,
			Some(callback_generation),
			previous_provider_account_id,
			RefreshPlan {
				consumer_credential: Some(last_projected.clone()),
				..RefreshPlan::ADMISSION
			},
		)
		.await
	}

	/// Refresh one exact account for daemon-owned provider observation.
	pub(crate) async fn refresh_for_observation(
		&self,
		operation_id: AccountOperationId,
		account_id: &AccountId,
		expected_account_revision: i64,
	) -> Result<ChatgptTokenProjection, AccountLifecycleError> {
		let lock = self.lock_for(account_id)?;
		let _guard = lock.lock().await;

		self.refresh_while_locked(
			operation_id,
			account_id,
			Some(expected_account_revision),
			None,
			None,
			RefreshPlan::OBSERVATION,
		)
		.await
	}

	/// Persist a targetless login requirement after refreshed access remains unauthorized.
	pub(crate) async fn require_observation_reauthentication(
		&self,
		operation_id: AccountOperationId,
		account_id: &AccountId,
		expected_account_revision: i64,
	) -> Result<(), AccountLifecycleError> {
		let lock = self.lock_for(account_id)?;
		let _guard = lock.lock().await;
		let account = self.load_account(account_id).await?;

		if account.revision != expected_account_revision {
			return Err(AccountLifecycleError::StaleAccount);
		}
		if account.unsettled_operation.is_some() {
			return Err(AccountLifecycleError::NotReady(
				AccountLifecycleReadiness::OperationUnsettled,
			));
		}

		let current = account.credential.ok_or(AccountLifecycleError::CredentialAbsent)?;
		let preparation = AccountOperationPreparation {
			operation_id: operation_id.clone(),
			account_id: account_id.clone(),
			kind: AccountOperationKind::Refresh,
			display_label: None,
			enabled: None,
			expected_account_revision: Some(expected_account_revision),
			expected: Some(current.clone()),
			target: None,
			provider: current.provider,
		};
		let phase = accepted_phase(self.store.prepare_account_operation(&preparation).await?)?;

		if phase != AccountOperationPhase::Prepared {
			return Err(AccountLifecycleError::InvalidOperation);
		}

		accepted_phase(
			self.store
				.advance_account_operation(
					&operation_id,
					AccountOperationPhase::Prepared,
					AccountOperationPhase::RecoveryRequired,
					Some("provider_access_rejected_after_refresh"),
				)
				.await?,
		)?;

		Ok(())
	}

	async fn refresh_or_reconcile_shared(
		&self,
		account_id: &AccountId,
		current: &CredentialBinding,
		stored: StoredCredential,
		shared_family: SharedFamilyRefreshPolicy,
	) -> Result<RefreshResolution, CredentialRefreshError> {
		if stored.bundle().is_personal_access_token() {
			return Self::refresh_personal_access_token(current, stored).await;
		}

		let now_unix_micros =
			current_unix_micros().map_err(|_| CredentialRefreshError::Unavailable)?;
		let shared = match self.shared_auth.read_current_exact() {
			Ok(snapshot) => Some(*snapshot),
			Err(_) if matches!(shared_family, SharedFamilyRefreshPolicy::ProvedInactive) => None,
			Err(_) => return Err(CredentialRefreshError::OwnerBusy),
		};
		let shared_is_other_managed_account = matches!(
			&shared,
			Some(SharedCodexAuthSnapshot::Managed { credential, .. })
				if credential.provider != current.provider
					|| different_credential_users(
						current.provider.account_id(),
						stored.bundle(),
						&credential.bundle,
					)
		);
		let shared_is_unmanaged = matches!(
			&shared,
			Some(
				SharedCodexAuthSnapshot::Unmanaged { .. }
					| SharedCodexAuthSnapshot::PersonalAccessToken { .. }
			)
		);
		let mut projected_source = None;

		if let Some(SharedCodexAuthSnapshot::Managed { version, mut credential }) = shared
			&& !shared_is_other_managed_account
		{
			if !same_refresh_bundle(stored.bundle(), &credential.bundle) {
				if let Some(previous) = self.refresh_predecessor(account_id, current).await?
					&& bundle_matches_binding(account_id, &previous, &credential.bundle)
				{
					if !account_import::matches_credential_user(
						current.provider.account_id(),
						&credential.bundle,
						stored.bundle(),
					) {
						return Err(CredentialRefreshError::OwnerBusy);
					}

					let _ = self.shared_auth.project_exact_source(
						stored.bundle(),
						current.provider.account_id(),
						&version,
					);
					let latest = self
						.shared_auth
						.read_current_exact()
						.map_err(|_| CredentialRefreshError::OwnerBusy)?;
					let SharedCodexAuthSnapshot::Managed { credential: latest, .. } = *latest
					else {
						return Err(CredentialRefreshError::OwnerBusy);
					};

					if latest.provider != current.provider {
						return Err(CredentialRefreshError::OwnerBusy);
					}
					if same_refresh_bundle(stored.bundle(), &latest.bundle) {
						return Ok(RefreshResolution::Current);
					}

					credential = latest;
				}

				let refreshed = matching_shared_refresh(
					current,
					stored.bundle(),
					now_unix_micros,
					Ok(*credential),
				)
				.ok_or(CredentialRefreshError::OwnerBusy)?;

				return Ok(RefreshResolution::Rotate { refreshed, projected_source: None });
			}

			projected_source = Some(version);
		}

		let independently_owned_observation =
			if matches!(shared_family, SharedFamilyRefreshPolicy::Observation) {
				// The caller retains this account's lifecycle lock, which fences a future launch.
				// An empty durable nonterminal-generation read also rules out a prior live owner.
				let target_has_no_generation = self
					.store
					.read_bound_process_generations(Some(account_id), false, 1)
					.await
					.map_err(|_| CredentialRefreshError::OwnerBusy)?
					.is_empty();

				target_has_no_generation
					&& (shared_is_other_managed_account
						|| shared_is_unmanaged
							&& self.shared_auth.liveness() == CodexLiveness::Quiescent)
			} else {
				false
			};

		if refresh_owner_is_busy(
			shared_family,
			projected_source.is_some(),
			independently_owned_observation,
			self.shared_auth.liveness(),
		) {
			return Err(CredentialRefreshError::OwnerBusy);
		}

		self.refresh_provider_or_recover_shared(current, stored, projected_source).await
	}

	async fn refresh_provider_or_recover_shared(
		&self,
		current: &CredentialBinding,
		stored: StoredCredential,
		projected_source: Option<SharedCodexAuthVersion>,
	) -> Result<RefreshResolution, CredentialRefreshError> {
		let refresher = Arc::clone(&self.refresher);
		let (result, stored) = task::spawn_blocking(move || {
			let result = refresher.refresh(stored.bundle());

			(result, stored)
		})
		.await
		.map_err(|_| CredentialRefreshError::Ambiguous)?;

		match result {
			// A refresh can consume the old token. If its replacement changes users,
			// preserve the original grant and require recovery without replaying it.
			Ok(refreshed)
				if refreshed.returned_provider == current.provider
					&& !account_import::matches_credential_user(
						current.provider.account_id(),
						stored.bundle(),
						&refreshed.bundle,
					) =>
				Err(CredentialRefreshError::Ambiguous),
			Ok(refreshed) => Ok(RefreshResolution::Rotate { refreshed, projected_source }),
			Err(error @ (CredentialRefreshError::Rejected | CredentialRefreshError::Ambiguous)) =>
				recover_failed_refresh_from_shared(
					error,
					current,
					stored.bundle(),
					current_unix_micros().map_err(|_| error)?,
					self.exact_shared_auth_credential(),
				)
				.map(|refreshed| RefreshResolution::Rotate { refreshed, projected_source: None }),
			Err(error) => Err(error),
		}
	}

	async fn refresh_personal_access_token(
		current: &CredentialBinding,
		stored: StoredCredential,
	) -> Result<RefreshResolution, CredentialRefreshError> {
		let imported =
			personal_access_token::resolve_import(Ok(CredentialSource::PersonalAccessToken(
				Zeroizing::new(stored.bundle().access_token().to_owned()),
			)))
			.await
			.map_err(|error| match error {
				CredentialImportError::InvalidCredential
				| CredentialImportError::ProviderMismatch => CredentialRefreshError::Rejected,
				_ => CredentialRefreshError::Unavailable,
			})?;

		if imported.provider != current.provider
			|| imported.bundle.personal_access_token_user_id()
				!= stored.bundle().personal_access_token_user_id()
		{
			return Err(CredentialRefreshError::Rejected);
		}

		Ok(if same_refresh_bundle(stored.bundle(), &imported.bundle) {
			RefreshResolution::Current
		} else {
			RefreshResolution::Rotate {
				refreshed: CredentialRefreshResult {
					returned_provider: imported.provider,
					bundle: imported.bundle,
				},
				projected_source: None,
			}
		})
	}

	async fn refresh_predecessor(
		&self,
		account_id: &AccountId,
		current: &CredentialBinding,
	) -> Result<Option<CredentialBinding>, CredentialRefreshError> {
		let operation = self
			.store
			.read_account_operation(&current.writer_operation_id)
			.await
			.map_err(|_| CredentialRefreshError::OwnerBusy)?;

		Ok(operation.and_then(|operation| {
			(operation.account_id == *account_id
				&& operation.kind == AccountOperationKind::Refresh
				&& operation.target.as_ref() == Some(current)
				&& matches!(
					operation.phase,
					AccountOperationPhase::StoreApplied | AccountOperationPhase::Committed
				))
			.then_some(operation.expected)
			.flatten()
		}))
	}

	fn exact_shared_auth_credential(&self) -> Result<ImportedCredential, CredentialImportError> {
		match *self
			.shared_auth
			.read_current_exact()
			.map_err(|_| CredentialImportError::Unavailable)?
		{
			SharedCodexAuthSnapshot::Managed { credential, .. } => Ok(*credential),
			SharedCodexAuthSnapshot::Unmanaged { .. }
			| SharedCodexAuthSnapshot::PersonalAccessToken { .. } => Err(CredentialImportError::Unavailable),
		}
	}

	async fn refresh_while_locked(
		&self,
		operation_id: AccountOperationId,
		account_id: &AccountId,
		expected_account_revision: Option<i64>,
		callback_generation: Option<(&ProcessGenerationId, &ProcessGenerationAccountBinding)>,
		previous_provider_account_id: Option<&str>,
		plan: RefreshPlan,
	) -> Result<ChatgptTokenProjection, AccountLifecycleError> {
		let RefreshPlan { allow_disabled, shared_family, supplied_refresh, consumer_credential } =
			plan;

		if let Some((generation_id, process_binding)) = callback_generation {
			self.require_active_callback_generation(account_id, generation_id, process_binding)
				.await?;
		}

		let account = self.load_account(account_id).await?;
		let current = account.credential.as_ref().ok_or(AccountLifecycleError::CredentialAbsent)?;

		if current.writer_operation_id == operation_id {
			return self
				.project_committed_refresh_result(&operation_id, account_id, callback_generation)
				.await;
		}
		if previous_provider_account_id.is_some_and(|value| value != current.provider.account_id())
		{
			return Err(AccountLifecycleError::ProviderMismatch);
		}

		if let Some((_, process_binding)) = callback_generation
			&& callback_uses_current_successor(
				account.revision,
				process_binding,
				consumer_credential.as_ref().unwrap_or(&process_binding.credential),
				current,
			)? {
			let stored = self.read_exact_for_bound_callback(&account).await?;

			if !access_token_needs_refresh(
				stored.bundle().access_token_expires_at_unix_micros(),
				current_unix_micros()?,
				Duration::ZERO,
			)? {
				return self.project_refresh_result(account_id, current, callback_generation).await;
			}
		}
		if let Some(operation) = self.store.read_account_operation(&operation_id).await? {
			self.require_operation_identity(&operation, account_id, AccountOperationKind::Refresh)?;

			return match self.reconcile_operation(&operation).await? {
				ReconciliationDisposition::Committed =>
					self.project_committed_refresh_result(
						&operation_id,
						account_id,
						callback_generation,
					)
					.await,
				ReconciliationDisposition::Cancelled =>
					Err(AccountLifecycleError::InvalidOperation),
				ReconciliationDisposition::Manual => Err(AccountLifecycleError::NotReady(
					AccountLifecycleReadiness::OperationUnsettled,
				)),
			};
		}

		if expected_account_revision.is_some_and(|expected| expected != account.revision) {
			return Err(AccountLifecycleError::StaleAccount);
		}

		let stored = if callback_generation.is_some() {
			self.read_exact_for_bound_callback(&account).await?
		} else if matches!(shared_family, SharedFamilyRefreshPolicy::Observation) {
			self.read_exact_for_api(&account).await?
		} else if allow_disabled {
			self.read_exact_for_existing_work(&account).await?
		} else {
			self.read_exact_for_admission(&account).await?
		};
		let preparation = AccountOperationPreparation {
			operation_id: operation_id.clone(),
			account_id: account_id.clone(),
			kind: AccountOperationKind::Refresh,
			display_label: None,
			enabled: None,
			expected_account_revision: Some(expected_account_revision.unwrap_or(account.revision)),
			expected: Some(current.clone()),
			target: None,
			provider: current.provider.clone(),
		};
		let phase = accepted_phase(self.store.prepare_account_operation(&preparation).await?)?;

		if phase == AccountOperationPhase::Committed {
			return self
				.project_committed_refresh_result(&operation_id, account_id, callback_generation)
				.await;
		}
		if phase == AccountOperationPhase::Prepared {
			accepted_phase(
				self.store
					.advance_account_operation(
						&operation_id,
						AccountOperationPhase::Prepared,
						AccountOperationPhase::ProviderEffectPending,
						None,
					)
					.await?,
			)?;
		}

		let refreshed = match supplied_refresh {
			Some(refreshed) => Ok(RefreshResolution::Rotate { refreshed, projected_source: None }),
			None =>
				self.refresh_or_reconcile_shared(account_id, current, stored, shared_family).await,
		};

		self.complete_refresh_while_locked(
			&operation_id,
			account_id,
			current,
			callback_generation,
			refreshed,
		)
		.await
	}

	async fn complete_refresh_while_locked(
		&self,
		operation_id: &AccountOperationId,
		account_id: &AccountId,
		current: &CredentialBinding,
		callback_generation: Option<(&ProcessGenerationId, &ProcessGenerationAccountBinding)>,
		refreshed: Result<RefreshResolution, CredentialRefreshError>,
	) -> Result<ChatgptTokenProjection, AccountLifecycleError> {
		let resolution = match refreshed {
			Ok(refreshed) => refreshed,
			Err(CredentialRefreshError::Rejected) => {
				self.recover_or_cancel(
					operation_id,
					AccountOperationPhase::ProviderEffectPending,
					"provider_refresh_rejected",
					true,
				)
				.await?;

				return Err(AccountLifecycleError::Refresh(CredentialRefreshError::Rejected));
			},
			Err(CredentialRefreshError::OwnerBusy) => {
				self.recover_or_cancel(
					operation_id,
					AccountOperationPhase::ProviderEffectPending,
					"shared_auth_owner_busy",
					false,
				)
				.await?;

				return Err(AccountLifecycleError::Refresh(CredentialRefreshError::OwnerBusy));
			},
			Err(error @ CredentialRefreshError::Unavailable) => {
				self.recover_or_cancel(
					operation_id,
					AccountOperationPhase::ProviderEffectPending,
					"provider_refresh_unavailable",
					false,
				)
				.await?;

				return Err(AccountLifecycleError::Refresh(error));
			},
			Err(error @ CredentialRefreshError::Ambiguous) => {
				self.recover_or_cancel(
					operation_id,
					AccountOperationPhase::ProviderEffectPending,
					"provider_refresh_ambiguous",
					true,
				)
				.await?;

				return Err(AccountLifecycleError::Refresh(error));
			},
		};
		let (refreshed, projected_source) = match resolution {
			RefreshResolution::Rotate { refreshed, projected_source } =>
				(refreshed, projected_source),
			RefreshResolution::Current => {
				self.recover_or_cancel(
					operation_id,
					AccountOperationPhase::ProviderEffectPending,
					"shared_auth_predecessor_repaired",
					false,
				)
				.await?;

				return self.project_refresh_result(account_id, current, callback_generation).await;
			},
		};
		let target =
			match refreshed_credential_target(current, account_id, operation_id, &refreshed) {
				Ok(target) => target,
				Err(AccountLifecycleError::ProviderMismatch) => {
					self.recover_or_cancel(
						operation_id,
						AccountOperationPhase::ProviderEffectPending,
						PROVIDER_REFRESH_OUTCOME_UNKNOWN,
						true,
					)
					.await?;

					return Err(AccountLifecycleError::ProviderMismatch);
				},
				Err(error) => return Err(error),
			};

		accepted_phase(self.store.set_account_operation_target(operation_id, &target).await?)?;

		if let Err(error) =
			self.credentials.compare_and_swap_rotate(account_id, current, &target, refreshed.bundle)
		{
			self.recover_or_cancel(
				operation_id,
				AccountOperationPhase::ProviderEffectPending,
				"credential_rotate_failed",
				true,
			)
			.await?;

			return Err(error.into());
		}

		accepted_phase(
			self.store
				.advance_account_operation(
					operation_id,
					AccountOperationPhase::ProviderEffectPending,
					AccountOperationPhase::StoreApplied,
					None,
				)
				.await?,
		)?;

		self.commit_and_project_refresh_result(
			operation_id,
			account_id,
			callback_generation,
			projected_source,
		)
		.await
	}

	/// Replace one exact account credential from a private Codex auth file.
	#[allow(clippy::too_many_arguments)] // The receipt, operation, account fence, private source, and response owner are independent inputs.
	pub(crate) async fn reauthenticate_from_credential_file_command<F>(
		&self,
		lease: AccountCommandReceiptLease,
		operation_id: AccountOperationId,
		account_id: &AccountId,
		expected_account_revision: i64,
		recovery_operation_id: Option<&AccountOperationId>,
		source_descriptor: &str,
		build_response: F,
	) -> Result<Value, AccountLifecycleError>
	where
		F: FnOnce(Result<&AccountRecord, AccountLifecycleError>) -> Result<Value, StoreError>
			+ Send
			+ 'static,
	{
		let lock = self.lock_for(account_id)?;
		let _guard = lock.lock().await;
		let account = match self.load_account(account_id).await {
			Ok(account) => account,
			Err(error) => {
				return self.complete_account_command_error(lease, error, build_response).await;
			},
		};

		if let Some(operation) = self.store.read_account_operation(&operation_id).await? {
			return self
				.complete_reauthentication_replay(
					lease,
					&operation_id,
					account_id,
					expected_account_revision,
					recovery_operation_id,
					&operation,
					build_response,
				)
				.await;
		}

		let input = ReauthenticationCommandInput {
			operation_id,
			account_id,
			expected_account_revision,
			recovery_operation_id,
			source_descriptor,
			account: &account,
		};

		self.continue_reauthentication_command(lease, input, build_response).await
	}

	#[allow(clippy::too_many_arguments)] // Replay needs the receipt, operation identity, account fence, recovery identity, and response owner together.
	async fn complete_reauthentication_replay<F>(
		&self,
		lease: AccountCommandReceiptLease,
		operation_id: &AccountOperationId,
		account_id: &AccountId,
		expected_account_revision: i64,
		recovery_operation_id: Option<&AccountOperationId>,
		operation: &AccountOperation,
		build_response: F,
	) -> Result<Value, AccountLifecycleError>
	where
		F: FnOnce(Result<&AccountRecord, AccountLifecycleError>) -> Result<Value, StoreError>
			+ Send
			+ 'static,
	{
		let disposition = match self.reauthentication_replay_disposition(
			operation,
			account_id,
			expected_account_revision,
			recovery_operation_id,
		) {
			Ok(disposition) => disposition,
			Err(error) => {
				return self.complete_account_command_error(lease, error, build_response).await;
			},
		};

		match disposition {
			ReauthenticationReplayDisposition::Complete => {
				if !matches!(
					operation.phase,
					AccountOperationPhase::StoreApplied | AccountOperationPhase::Committed
				) {
					accepted_phase(
						self.store
							.advance_account_operation(
								operation_id,
								operation.phase,
								AccountOperationPhase::StoreApplied,
								None,
							)
							.await?,
					)?;
				}

				self.complete_account_operation_success(
					lease,
					operation_id,
					AccountOperationPhase::StoreApplied,
					AccountOperationPhase::Committed,
					build_response,
				)
				.await
			},
			ReauthenticationReplayDisposition::Cancel =>
				self.complete_account_operation_error(
					lease,
					operation_id,
					operation.phase,
					AccountOperationPhase::Cancelled,
					None,
					AccountLifecycleError::InvalidOperation,
					build_response,
				)
				.await,
			ReauthenticationReplayDisposition::Recover =>
				self.complete_account_operation_error(
					lease,
					operation_id,
					operation.phase,
					AccountOperationPhase::RecoveryRequired,
					Some("credential_reauthentication_reconciliation"),
					AccountLifecycleError::NotReady(AccountLifecycleReadiness::OperationUnsettled),
					build_response,
				)
				.await,
		}
	}

	fn reauthentication_replay_disposition(
		&self,
		operation: &AccountOperation,
		account_id: &AccountId,
		expected_account_revision: i64,
		recovery_operation_id: Option<&AccountOperationId>,
	) -> Result<ReauthenticationReplayDisposition, AccountLifecycleError> {
		self.require_operation_identity(operation, account_id, AccountOperationKind::Refresh)?;

		if operation.expected_account_revision != Some(expected_account_revision) {
			return Err(AccountLifecycleError::StaleAccount);
		}
		if operation.recovery_operation_id.as_ref() != recovery_operation_id
			|| operation.superseded_by_operation_id.is_some()
		{
			return Err(AccountLifecycleError::InvalidOperation);
		}

		Ok(classify_reauthentication_replay(
			operation.phase,
			operation.expected.as_ref(),
			operation.target.as_ref(),
			|binding| self.credentials.read_exact(account_id, binding).map(|_| ()),
		))
	}

	async fn continue_reauthentication_command<F>(
		&self,
		lease: AccountCommandReceiptLease,
		input: ReauthenticationCommandInput<'_>,
		build_response: F,
	) -> Result<Value, AccountLifecycleError>
	where
		F: FnOnce(Result<&AccountRecord, AccountLifecycleError>) -> Result<Value, StoreError>
			+ Send
			+ 'static,
	{
		let ReauthenticationCommandInput {
			operation_id,
			account_id,
			expected_account_revision,
			recovery_operation_id,
			source_descriptor,
			account,
		} = input;
		let (current, imported, target) = match self.reauthentication_material(
			account,
			expected_account_revision,
			account_id,
			&operation_id,
			source_descriptor,
		) {
			Ok(material) => material,
			Err(error) => {
				return self.complete_account_command_error(lease, error, build_response).await;
			},
		};
		let preparation = AccountOperationPreparation {
			operation_id: operation_id.clone(),
			account_id: account_id.clone(),
			kind: AccountOperationKind::Refresh,
			display_label: None,
			enabled: None,
			expected_account_revision: Some(expected_account_revision),
			expected: Some(current.clone()),
			target: Some(target.clone()),
			provider: imported.provider.clone(),
		};
		let preparation_outcome = match recovery_operation_id {
			Some(recovery_operation_id) =>
				self.store
					.prepare_account_recovery_takeover(&preparation, recovery_operation_id)
					.await?,
			None => self.store.prepare_account_operation(&preparation).await?,
		};
		let phase = match preparation_outcome {
			AccountLifecycleMutationOutcome::Applied(mutation)
			| AccountLifecycleMutationOutcome::Replayed(mutation) => mutation.phase,
			AccountLifecycleMutationOutcome::Rejected { rejection, .. } => {
				return self
					.complete_account_command_error(
						lease,
						AccountLifecycleError::OperationRejected(rejection),
						build_response,
					)
					.await;
			},
		};

		if phase != AccountOperationPhase::Prepared {
			return self
				.complete_account_command_error(
					lease,
					AccountLifecycleError::InvalidOperation,
					build_response,
				)
				.await;
		}

		if let Err(error) =
			self.rotate_prepared_credential(account_id, &current, &target, imported.bundle)
		{
			let ambiguous = store_effect_may_be_ambiguous(error);

			return self
				.complete_account_operation_error(
					lease,
					&operation_id,
					AccountOperationPhase::Prepared,
					if ambiguous {
						AccountOperationPhase::RecoveryRequired
					} else {
						AccountOperationPhase::Cancelled
					},
					ambiguous.then_some("credential_reauthentication_reconciliation"),
					error.into(),
					build_response,
				)
				.await;
		}

		accepted_phase(
			self.store
				.advance_account_operation(
					&operation_id,
					AccountOperationPhase::Prepared,
					AccountOperationPhase::StoreApplied,
					None,
				)
				.await?,
		)?;

		self.complete_account_operation_success(
			lease,
			&operation_id,
			AccountOperationPhase::StoreApplied,
			AccountOperationPhase::Committed,
			build_response,
		)
		.await
	}

	fn rotate_prepared_credential(
		&self,
		account_id: &AccountId,
		current: &CredentialBinding,
		target: &CredentialBinding,
		bundle: CredentialSecretBundle,
	) -> Result<(), CredentialStoreError> {
		let rotation =
			self.credentials.compare_and_swap_rotate(account_id, current, target, bundle);
		let target_is_exact =
			rotation.is_err() && self.credentials.read_exact(account_id, target).is_ok();

		resolve_reauthentication_store_effect(rotation, target_is_exact)
	}

	fn reauthentication_material(
		&self,
		account: &AccountRecord,
		expected_account_revision: i64,
		account_id: &AccountId,
		operation_id: &AccountOperationId,
		source_descriptor: &str,
	) -> Result<(CredentialBinding, ImportedCredential, CredentialBinding), AccountLifecycleError>
	{
		let current = reauthentication_current(account, expected_account_revision)?;
		let imported = account_import::read_login_credential_file(source_descriptor)?;
		let stored = self.credentials.read_exact(account_id, &current)?;
		let target = reauthentication_target(
			&current,
			stored.bundle(),
			account_id,
			operation_id,
			&imported,
		)?;

		Ok((current, imported, target))
	}

	/// Refresh one account and atomically commit the exact final registry result with its logical
	/// command receipt.
	pub(crate) async fn refresh_command<F>(
		&self,
		lease: AccountCommandReceiptLease,
		operation_id: AccountOperationId,
		account_id: &AccountId,
		expected_account_revision: i64,
		build_response: F,
	) -> Result<Value, AccountLifecycleError>
	where
		F: FnOnce(Result<&AccountRecord, AccountLifecycleError>) -> Result<Value, StoreError>
			+ Send
			+ 'static,
	{
		let lock = self.lock_for(account_id)?;
		let _guard = lock.lock().await;
		let account = match self.load_account(account_id).await {
			Ok(account) => account,
			Err(error) => {
				return self.complete_account_command_error(lease, error, build_response).await;
			},
		};
		let current = match account.credential.clone() {
			Some(current) => current,
			None => {
				return self
					.complete_account_command_error(
						lease,
						AccountLifecycleError::CredentialAbsent,
						build_response,
					)
					.await;
			},
		};

		if let Some(operation) = self.store.read_account_operation(&operation_id).await? {
			if let Err(error) = self.require_operation_identity(
				&operation,
				account_id,
				AccountOperationKind::Refresh,
			) {
				return self.complete_account_command_error(lease, error, build_response).await;
			}

			return self
				.replay_refresh_command(
					lease,
					&operation_id,
					account_id,
					&operation,
					build_response,
				)
				.await;
		}

		if account.revision != expected_account_revision {
			return self
				.complete_account_command_error(
					lease,
					AccountLifecycleError::StaleAccount,
					build_response,
				)
				.await;
		}

		let stored = match self.read_exact_for_admission(&account).await {
			Ok(stored) => stored,
			Err(error) => {
				return self.complete_account_command_error(lease, error, build_response).await;
			},
		};
		let preparation = AccountOperationPreparation {
			operation_id: operation_id.clone(),
			account_id: account_id.clone(),
			kind: AccountOperationKind::Refresh,
			display_label: None,
			enabled: None,
			expected_account_revision: Some(expected_account_revision),
			expected: Some(current.clone()),
			target: None,
			provider: current.provider.clone(),
		};

		self.prepare_refresh_command(lease, &preparation, &current, stored, build_response).await
	}

	async fn replay_refresh_command<F>(
		&self,
		lease: AccountCommandReceiptLease,
		operation_id: &AccountOperationId,
		account_id: &AccountId,
		operation: &AccountOperation,
		build_response: F,
	) -> Result<Value, AccountLifecycleError>
	where
		F: FnOnce(Result<&AccountRecord, AccountLifecycleError>) -> Result<Value, StoreError>
			+ Send
			+ 'static,
	{
		match operation.phase {
			AccountOperationPhase::Committed | AccountOperationPhase::StoreApplied => {
				if operation.phase == AccountOperationPhase::StoreApplied {
					self.commit_and_project_refresh_result(operation_id, account_id, None, None)
						.await?;
				} else {
					self.project_committed_refresh_result(operation_id, account_id, None).await?;
				}

				self.complete_account_operation_success(
					lease,
					operation_id,
					AccountOperationPhase::StoreApplied,
					AccountOperationPhase::Committed,
					build_response,
				)
				.await
			},
			AccountOperationPhase::Cancelled =>
				self.complete_account_operation_error(
					lease,
					operation_id,
					operation.phase,
					operation.phase,
					None,
					AccountLifecycleError::InvalidOperation,
					build_response,
				)
				.await,
			AccountOperationPhase::RecoveryRequired =>
				self.complete_account_operation_error(
					lease,
					operation_id,
					operation.phase,
					operation.phase,
					None,
					AccountLifecycleError::NotReady(AccountLifecycleReadiness::OperationUnsettled),
					build_response,
				)
				.await,
			AccountOperationPhase::Prepared =>
				self.complete_account_operation_error(
					lease,
					operation_id,
					operation.phase,
					AccountOperationPhase::Cancelled,
					None,
					AccountLifecycleError::InvalidOperation,
					build_response,
				)
				.await,
			AccountOperationPhase::ProviderEffectPending =>
				self.reconcile_pending_refresh_command(
					lease,
					operation_id,
					account_id,
					operation,
					build_response,
				)
				.await,
		}
	}

	async fn reconcile_pending_refresh_command<F>(
		&self,
		lease: AccountCommandReceiptLease,
		operation_id: &AccountOperationId,
		account_id: &AccountId,
		operation: &AccountOperation,
		build_response: F,
	) -> Result<Value, AccountLifecycleError>
	where
		F: FnOnce(Result<&AccountRecord, AccountLifecycleError>) -> Result<Value, StoreError>
			+ Send
			+ 'static,
	{
		let Some(target) = operation.target.as_ref() else {
			return self
				.complete_account_operation_error(
					lease,
					operation_id,
					operation.phase,
					AccountOperationPhase::RecoveryRequired,
					Some(PROVIDER_REFRESH_OUTCOME_UNKNOWN),
					AccountLifecycleError::NotReady(AccountLifecycleReadiness::OperationUnsettled),
					build_response,
				)
				.await;
		};

		if self.credentials.read_exact(account_id, target).is_err() {
			return self
				.complete_account_operation_error(
					lease,
					operation_id,
					operation.phase,
					AccountOperationPhase::RecoveryRequired,
					Some("credential_refresh_reconciliation"),
					AccountLifecycleError::NotReady(AccountLifecycleReadiness::OperationUnsettled),
					build_response,
				)
				.await;
		}

		accepted_phase(
			self.store
				.advance_account_operation(
					operation_id,
					operation.phase,
					AccountOperationPhase::StoreApplied,
					None,
				)
				.await?,
		)?;

		self.commit_and_project_refresh_result(operation_id, account_id, None, None).await?;

		self.complete_account_operation_success(
			lease,
			operation_id,
			AccountOperationPhase::StoreApplied,
			AccountOperationPhase::Committed,
			build_response,
		)
		.await
	}

	async fn prepare_refresh_command<F>(
		&self,
		lease: AccountCommandReceiptLease,
		preparation: &AccountOperationPreparation,
		current: &CredentialBinding,
		stored: StoredCredential,
		build_response: F,
	) -> Result<Value, AccountLifecycleError>
	where
		F: FnOnce(Result<&AccountRecord, AccountLifecycleError>) -> Result<Value, StoreError>
			+ Send
			+ 'static,
	{
		let operation_id = &preparation.operation_id;
		let account_id = &preparation.account_id;

		match self.store.prepare_account_operation(preparation).await? {
			AccountLifecycleMutationOutcome::Applied(mutation)
			| AccountLifecycleMutationOutcome::Replayed(mutation)
				if mutation.phase == AccountOperationPhase::Prepared => {},
			AccountLifecycleMutationOutcome::Rejected { rejection, .. } => {
				return self
					.complete_account_command_error(
						lease,
						AccountLifecycleError::OperationRejected(rejection),
						build_response,
					)
					.await;
			},
			_ => {
				return self
					.complete_account_command_error(
						lease,
						AccountLifecycleError::InvalidOperation,
						build_response,
					)
					.await;
			},
		}

		accepted_phase(
			self.store
				.advance_account_operation(
					operation_id,
					AccountOperationPhase::Prepared,
					AccountOperationPhase::ProviderEffectPending,
					None,
				)
				.await?,
		)?;

		let refreshed = self
			.refresh_or_reconcile_shared(
				account_id,
				current,
				stored,
				SharedFamilyRefreshPolicy::Guard,
			)
			.await;

		self.resolve_refresh_command(
			lease,
			operation_id,
			account_id,
			current,
			refreshed,
			build_response,
		)
		.await
	}

	async fn resolve_refresh_command<F>(
		&self,
		lease: AccountCommandReceiptLease,
		operation_id: &AccountOperationId,
		account_id: &AccountId,
		current: &CredentialBinding,
		refreshed: Result<RefreshResolution, CredentialRefreshError>,
		build_response: F,
	) -> Result<Value, AccountLifecycleError>
	where
		F: FnOnce(Result<&AccountRecord, AccountLifecycleError>) -> Result<Value, StoreError>
			+ Send
			+ 'static,
	{
		let resolution = match refreshed {
			Ok(refreshed) => refreshed,
			Err(error @ CredentialRefreshError::Rejected) => {
				return self
					.complete_account_operation_error(
						lease,
						operation_id,
						AccountOperationPhase::ProviderEffectPending,
						AccountOperationPhase::RecoveryRequired,
						Some("provider_refresh_rejected"),
						AccountLifecycleError::Refresh(error),
						build_response,
					)
					.await;
			},
			Err(error @ CredentialRefreshError::OwnerBusy) => {
				return self
					.complete_account_operation_error(
						lease,
						operation_id,
						AccountOperationPhase::ProviderEffectPending,
						AccountOperationPhase::Cancelled,
						None,
						AccountLifecycleError::Refresh(error),
						build_response,
					)
					.await;
			},
			Err(error @ CredentialRefreshError::Unavailable) => {
				return self
					.complete_account_operation_error(
						lease,
						operation_id,
						AccountOperationPhase::ProviderEffectPending,
						AccountOperationPhase::Cancelled,
						None,
						AccountLifecycleError::Refresh(error),
						build_response,
					)
					.await;
			},
			Err(error @ CredentialRefreshError::Ambiguous) => {
				return self
					.complete_account_operation_error(
						lease,
						operation_id,
						AccountOperationPhase::ProviderEffectPending,
						AccountOperationPhase::RecoveryRequired,
						Some("provider_refresh_ambiguous"),
						AccountLifecycleError::Refresh(error),
						build_response,
					)
					.await;
			},
		};

		self.commit_refresh_command(
			lease,
			operation_id,
			account_id,
			current,
			resolution,
			build_response,
		)
		.await
	}

	async fn commit_refresh_command<F>(
		&self,
		lease: AccountCommandReceiptLease,
		operation_id: &AccountOperationId,
		account_id: &AccountId,
		current: &CredentialBinding,
		resolution: RefreshResolution,
		build_response: F,
	) -> Result<Value, AccountLifecycleError>
	where
		F: FnOnce(Result<&AccountRecord, AccountLifecycleError>) -> Result<Value, StoreError>
			+ Send
			+ 'static,
	{
		let (refreshed, projected_source) = match resolution {
			RefreshResolution::Rotate { refreshed, projected_source } =>
				(refreshed, projected_source),
			RefreshResolution::Current => {
				return self
					.complete_account_operation_success(
						lease,
						operation_id,
						AccountOperationPhase::ProviderEffectPending,
						AccountOperationPhase::Cancelled,
						build_response,
					)
					.await;
			},
		};
		let target =
			match refreshed_credential_target(current, account_id, operation_id, &refreshed) {
				Ok(target) => target,
				Err(AccountLifecycleError::ProviderMismatch) => {
					return self
						.complete_account_operation_error(
							lease,
							operation_id,
							AccountOperationPhase::ProviderEffectPending,
							AccountOperationPhase::RecoveryRequired,
							Some(PROVIDER_REFRESH_OUTCOME_UNKNOWN),
							AccountLifecycleError::ProviderMismatch,
							build_response,
						)
						.await;
				},
				Err(error) => return Err(error),
			};

		accepted_phase(self.store.set_account_operation_target(operation_id, &target).await?)?;

		if let Err(error) =
			self.credentials.compare_and_swap_rotate(account_id, current, &target, refreshed.bundle)
		{
			return self
				.complete_account_operation_error(
					lease,
					operation_id,
					AccountOperationPhase::ProviderEffectPending,
					AccountOperationPhase::RecoveryRequired,
					Some("credential_rotate_failed"),
					error.into(),
					build_response,
				)
				.await;
		}

		accepted_phase(
			self.store
				.advance_account_operation(
					operation_id,
					AccountOperationPhase::ProviderEffectPending,
					AccountOperationPhase::StoreApplied,
					None,
				)
				.await?,
		)?;

		self.commit_and_project_refresh_result(operation_id, account_id, None, projected_source)
			.await?;

		self.complete_account_operation_success(
			lease,
			operation_id,
			AccountOperationPhase::StoreApplied,
			AccountOperationPhase::Committed,
			build_response,
		)
		.await
	}

	async fn project_refresh_result(
		&self,
		account_id: &AccountId,
		binding: &CredentialBinding,
		callback_generation: Option<(&ProcessGenerationId, &ProcessGenerationAccountBinding)>,
	) -> Result<ChatgptTokenProjection, AccountLifecycleError> {
		let stored = self.credentials.read_exact(account_id, binding)?;

		// The refresh state machine mirrors a successor only when it proved that this exact
		// account bundle was the shared source. This projection helper itself stays file-agnostic.
		if let Some((generation_id, process_binding)) = callback_generation {
			self.require_active_callback_generation(account_id, generation_id, process_binding)
				.await?;
		}

		Ok(projection(binding, stored.bundle()))
	}

	async fn commit_and_project_refresh_result(
		&self,
		operation_id: &AccountOperationId,
		account_id: &AccountId,
		callback_generation: Option<(&ProcessGenerationId, &ProcessGenerationAccountBinding)>,
		projected_source: Option<SharedCodexAuthVersion>,
	) -> Result<ChatgptTokenProjection, AccountLifecycleError> {
		self.commit_store_applied(operation_id).await?;

		self.project_committed_refresh_result_with_source(
			operation_id,
			account_id,
			callback_generation,
			projected_source,
		)
		.await
	}

	async fn project_committed_refresh_result(
		&self,
		operation_id: &AccountOperationId,
		account_id: &AccountId,
		callback_generation: Option<(&ProcessGenerationId, &ProcessGenerationAccountBinding)>,
	) -> Result<ChatgptTokenProjection, AccountLifecycleError> {
		self.project_committed_refresh_result_with_source(
			operation_id,
			account_id,
			callback_generation,
			None,
		)
		.await
	}

	async fn project_committed_refresh_result_with_source(
		&self,
		operation_id: &AccountOperationId,
		account_id: &AccountId,
		callback_generation: Option<(&ProcessGenerationId, &ProcessGenerationAccountBinding)>,
		projected_source: Option<SharedCodexAuthVersion>,
	) -> Result<ChatgptTokenProjection, AccountLifecycleError> {
		let operation = self
			.store
			.read_account_operation(operation_id)
			.await?
			.ok_or(AccountLifecycleError::InvalidOperation)?;

		self.require_operation_identity(&operation, account_id, AccountOperationKind::Refresh)?;

		let expected =
			operation.expected.as_ref().ok_or(AccountLifecycleError::InvalidOperation)?;
		let target = operation.target.as_ref().ok_or(AccountLifecycleError::InvalidOperation)?;
		let account = self.load_account(account_id).await?;
		let binding = account.credential.as_ref().ok_or(AccountLifecycleError::CredentialAbsent)?;

		if binding != target {
			return Err(AccountLifecycleError::StaleAccount);
		}

		let stored = self.credentials.read_exact(account_id, binding)?;

		if let Some(source) = projected_source {
			let _ = self.shared_auth.project_exact_source(
				stored.bundle(),
				binding.provider.account_id(),
				&source,
			);
		}

		self.resolve_shared_refresh_convergence(
			account_id,
			expected,
			binding,
			stored.bundle(),
			callback_generation,
			true,
		)
		.await
	}

	#[allow(clippy::too_many_arguments)] // Both durable bindings, current secret, callback fence, and one retry boundary define the arbitration proof.
	async fn resolve_shared_refresh_convergence(
		&self,
		account_id: &AccountId,
		expected: &CredentialBinding,
		target: &CredentialBinding,
		target_bundle: &CredentialSecretBundle,
		callback_generation: Option<(&ProcessGenerationId, &ProcessGenerationAccountBinding)>,
		allow_previous_projection: bool,
	) -> Result<ChatgptTokenProjection, AccountLifecycleError> {
		let snapshot = self
			.shared_auth
			.read_current_exact()
			.map_err(|_| AccountLifecycleError::CoordinatorUnavailable)?;

		match classify_shared_refresh_convergence(
			account_id,
			expected,
			target,
			target_bundle,
			*snapshot,
			current_unix_micros()?,
		) {
			SharedRefreshConvergence::Current | SharedRefreshConvergence::Unrelated =>
				self.project_refresh_result(account_id, target, callback_generation).await,
			SharedRefreshConvergence::Winner(winner) =>
				self.adopt_shared_refresh_winner(account_id, target, winner, callback_generation)
					.await,
			SharedRefreshConvergence::Previous(version) if allow_previous_projection => {
				let _ = self.shared_auth.project_exact_source(
					target_bundle,
					target.provider.account_id(),
					&version,
				);

				Box::pin(self.resolve_shared_refresh_convergence(
					account_id,
					expected,
					target,
					target_bundle,
					callback_generation,
					false,
				))
				.await
			},
			SharedRefreshConvergence::Previous(_) | SharedRefreshConvergence::Conflict =>
				Err(AccountLifecycleError::Refresh(CredentialRefreshError::OwnerBusy)),
		}
	}

	async fn adopt_shared_refresh_winner(
		&self,
		account_id: &AccountId,
		current: &CredentialBinding,
		winner: CredentialRefreshResult,
		callback_generation: Option<(&ProcessGenerationId, &ProcessGenerationAccountBinding)>,
	) -> Result<ChatgptTokenProjection, AccountLifecycleError> {
		let operation_id = shared_auth_import_operation_id(account_id, current, &winner.bundle)?;
		let account = self.load_account(account_id).await?;

		if account.credential.as_ref() != Some(current) {
			return Err(AccountLifecycleError::StaleAccount);
		}

		let projection = Box::pin(self.refresh_while_locked(
			operation_id,
			account_id,
			Some(account.revision),
			None,
			None,
			RefreshPlan::adopt_winner(winner),
		))
		.await?;

		if let Some((generation_id, process_binding)) = callback_generation {
			self.require_active_callback_generation(account_id, generation_id, process_binding)
				.await?;
		}

		Ok(projection)
	}

	async fn require_active_callback_generation(
		&self,
		account_id: &AccountId,
		generation_id: &ProcessGenerationId,
		expected: &ProcessGenerationAccountBinding,
	) -> Result<(), AccountLifecycleError> {
		let generation = self
			.store
			.read_bound_process_generations(Some(account_id), false, 256)
			.await?
			.into_iter()
			.find(|candidate| candidate.generation.generation_id == *generation_id)
			.ok_or(AccountLifecycleError::StaleAccount)?;

		if !matches!(
			generation.generation.state,
			ProcessGenerationState::Starting | ProcessGenerationState::Ready
		) || generation.account_binding.as_ref() != Some(expected)
		{
			return Err(AccountLifecycleError::StaleAccount);
		}

		Ok(())
	}

	/// Delete an exact credential bundle, then tombstone its account projection.
	pub async fn logout(
		&self,
		operation_id: AccountOperationId,
		account_id: &AccountId,
		expected_revision: i64,
	) -> Result<AccountRecord, AccountLifecycleError> {
		let lock = self.lock_for(account_id)?;
		let _guard = lock.lock().await;

		if let Some(operation) = self.store.read_account_operation(&operation_id).await? {
			self.require_operation_identity(&operation, account_id, AccountOperationKind::Logout)?;

			return match self.reconcile_operation(&operation).await? {
				ReconciliationDisposition::Committed => self.load_account(account_id).await,
				ReconciliationDisposition::Cancelled =>
					Err(AccountLifecycleError::InvalidOperation),
				ReconciliationDisposition::Manual => Err(AccountLifecycleError::NotReady(
					AccountLifecycleReadiness::OperationUnsettled,
				)),
			};
		}

		let account = self.load_account(account_id).await?;
		let expected = account.credential.clone().ok_or(AccountLifecycleError::CredentialAbsent)?;
		let preparation = AccountOperationPreparation {
			operation_id: operation_id.clone(),
			account_id: account_id.clone(),
			kind: AccountOperationKind::Logout,
			display_label: None,
			enabled: None,
			expected_account_revision: Some(expected_revision),
			expected: Some(expected.clone()),
			target: None,
			provider: expected.provider.clone(),
		};
		let phase = accepted_phase(self.prepare_logout(&account, &preparation).await?)?;

		if phase == AccountOperationPhase::Prepared {
			match self.credentials.delete(account_id, &expected) {
				Ok(()) | Err(CredentialStoreError::NotFound) => {},
				Err(error) => {
					self.recover_or_cancel(
						&operation_id,
						AccountOperationPhase::Prepared,
						"credential_delete_failed",
						true,
					)
					.await?;

					return Err(error.into());
				},
			}

			accepted_phase(
				self.store
					.advance_account_operation(
						&operation_id,
						AccountOperationPhase::Prepared,
						AccountOperationPhase::StoreApplied,
						None,
					)
					.await?,
			)?;
		}

		self.commit_store_applied(&operation_id).await?;

		self.load_account(account_id).await
	}

	/// Delete one exact host bundle and atomically commit the tombstone with its command result.
	pub(crate) async fn logout_command<F>(
		&self,
		lease: AccountCommandReceiptLease,
		operation_id: AccountOperationId,
		account_id: &AccountId,
		expected_revision: i64,
		build_response: F,
	) -> Result<Value, AccountLifecycleError>
	where
		F: FnOnce(Result<&AccountRecord, AccountLifecycleError>) -> Result<Value, StoreError>
			+ Send
			+ 'static,
	{
		let lock = self.lock_for(account_id)?;
		let _guard = lock.lock().await;
		let mut phase = None;
		let mut expected = None;

		if let Some(operation) = self.store.read_account_operation(&operation_id).await? {
			if let Err(error) = self.require_operation_identity(
				&operation,
				account_id,
				AccountOperationKind::Logout,
			) {
				return self.complete_account_command_error(lease, error, build_response).await;
			}

			phase = Some(operation.phase);
			expected = operation.expected;
		}

		if phase.is_none() {
			let account = match self.load_account(account_id).await {
				Ok(account) => account,
				Err(error) => {
					return self.complete_account_command_error(lease, error, build_response).await;
				},
			};
			let credential = match account.credential.clone() {
				Some(credential) => credential,
				None => {
					return self
						.complete_account_command_error(
							lease,
							AccountLifecycleError::CredentialAbsent,
							build_response,
						)
						.await;
				},
			};
			let preparation = AccountOperationPreparation {
				operation_id: operation_id.clone(),
				account_id: account_id.clone(),
				kind: AccountOperationKind::Logout,
				display_label: None,
				enabled: None,
				expected_account_revision: Some(expected_revision),
				expected: Some(credential.clone()),
				target: None,
				provider: credential.provider.clone(),
			};

			match self.prepare_logout(&account, &preparation).await? {
				AccountLifecycleMutationOutcome::Applied(mutation)
				| AccountLifecycleMutationOutcome::Replayed(mutation) => phase = Some(mutation.phase),
				AccountLifecycleMutationOutcome::Rejected { rejection, .. } => {
					return self
						.complete_account_command_error(
							lease,
							AccountLifecycleError::OperationRejected(rejection),
							build_response,
						)
						.await;
				},
			}

			expected = Some(credential);
		}

		let phase = phase.expect("logout preparation or replay has one phase");

		self.complete_logout_command(
			lease,
			&operation_id,
			account_id,
			phase,
			expected,
			build_response,
		)
		.await
	}

	async fn prepare_logout(
		&self,
		account: &AccountRecord,
		preparation: &AccountOperationPreparation,
	) -> Result<AccountLifecycleMutationOutcome, AccountLifecycleError> {
		if let Some(recovery) = account.unsettled_operation.as_ref()
			&& recovery.kind == AccountOperationKind::Refresh
			&& recovery.phase == AccountOperationPhase::RecoveryRequired
			&& matches!(
				recovery.recovery_code.as_deref(),
				Some("provider_refresh_rejected" | "provider_access_rejected_after_refresh")
			) {
			return Ok(self
				.store
				.prepare_account_recovery_takeover(preparation, &recovery.operation_id)
				.await?);
		}

		Ok(self.store.prepare_account_operation(preparation).await?)
	}

	async fn complete_logout_command<F>(
		&self,
		lease: AccountCommandReceiptLease,
		operation_id: &AccountOperationId,
		account_id: &AccountId,
		phase: AccountOperationPhase,
		expected: Option<CredentialBinding>,
		build_response: F,
	) -> Result<Value, AccountLifecycleError>
	where
		F: FnOnce(Result<&AccountRecord, AccountLifecycleError>) -> Result<Value, StoreError>
			+ Send
			+ 'static,
	{
		match phase {
			AccountOperationPhase::Committed | AccountOperationPhase::StoreApplied => {
				return self
					.complete_account_operation_success(
						lease,
						operation_id,
						AccountOperationPhase::StoreApplied,
						AccountOperationPhase::Committed,
						build_response,
					)
					.await;
			},
			AccountOperationPhase::Cancelled => {
				return self
					.complete_account_operation_error(
						lease,
						operation_id,
						phase,
						phase,
						None,
						AccountLifecycleError::InvalidOperation,
						build_response,
					)
					.await;
			},
			AccountOperationPhase::RecoveryRequired
			| AccountOperationPhase::ProviderEffectPending => {
				return self
					.complete_account_operation_error(
						lease,
						operation_id,
						phase,
						phase,
						None,
						AccountLifecycleError::NotReady(
							AccountLifecycleReadiness::OperationUnsettled,
						),
						build_response,
					)
					.await;
			},
			AccountOperationPhase::Prepared => {},
		}

		let Some(expected) = expected else {
			return self
				.complete_account_operation_error(
					lease,
					operation_id,
					AccountOperationPhase::Prepared,
					AccountOperationPhase::RecoveryRequired,
					Some("credential_logout_reconciliation"),
					AccountLifecycleError::InvalidOperation,
					build_response,
				)
				.await;
		};

		if let Err(error) = self.credentials.delete(account_id, &expected)
			&& error != CredentialStoreError::NotFound
		{
			return self
				.complete_account_operation_error(
					lease,
					operation_id,
					AccountOperationPhase::Prepared,
					AccountOperationPhase::RecoveryRequired,
					Some("credential_delete_failed"),
					error.into(),
					build_response,
				)
				.await;
		}

		accepted_phase(
			self.store
				.advance_account_operation(
					operation_id,
					AccountOperationPhase::Prepared,
					AccountOperationPhase::StoreApplied,
					None,
				)
				.await?,
		)?;

		self.complete_account_operation_success(
			lease,
			operation_id,
			AccountOperationPhase::StoreApplied,
			AccountOperationPhase::Committed,
			build_response,
		)
		.await
	}

	/// Apply one enablement command and its durable public result in one SQLite transaction.
	pub async fn set_account_enabled_command<F>(
		&self,
		lease: AccountCommandReceiptLease,
		account_id: &AccountId,
		expected_revision: i64,
		enabled: bool,
		build_response: F,
	) -> Result<Value, AccountLifecycleError>
	where
		F: FnOnce(
				&AccountAdministrationOutcome,
				Option<&AccountRecord>,
			) -> Result<Value, StoreError>
			+ Send
			+ 'static,
	{
		let lock = self.lock_for(account_id)?;
		let _guard = lock.lock().await;
		let response = self
			.store
			.set_account_enabled_command(
				lease,
				account_id,
				expected_revision,
				enabled,
				build_response,
			)
			.await?;

		// Re-evaluate admission after the commit, even when no quota fact changed.
		self.quota_changes.send_replace(());

		Ok(response)
	}

	/// Apply one balanced-selection command and its durable result in one SQLite transaction.
	pub async fn set_balanced_selection_command<F>(
		&self,
		lease: AccountCommandReceiptLease,
		expected_routing_revision: i64,
		build_response: F,
	) -> Result<Value, AccountLifecycleError>
	where
		F: FnOnce(&RoutingControlOutcome) -> Result<Value, StoreError> + Send + 'static,
	{
		let _routing_guard = self.routing_lock.lock().await;

		Ok(self
			.store
			.set_balanced_account_selection_command(
				lease,
				expected_routing_revision,
				build_response,
			)
			.await?)
	}

	/// Apply one account-order command and its durable result in one SQLite transaction.
	pub async fn set_account_order_command<F>(
		&self,
		lease: AccountCommandReceiptLease,
		expected_routing_revision: i64,
		order: &[AccountId],
		build_response: F,
	) -> Result<Value, AccountLifecycleError>
	where
		F: FnOnce(&RoutingControlOutcome) -> Result<Value, StoreError> + Send + 'static,
	{
		let _routing_guard = self.routing_lock.lock().await;

		Ok(self
			.store
			.set_account_order_command(lease, expected_routing_revision, order, build_response)
			.await?)
	}

	async fn complete_account_command_error<F>(
		&self,
		lease: AccountCommandReceiptLease,
		error: AccountLifecycleError,
		build_response: F,
	) -> Result<Value, AccountLifecycleError>
	where
		F: FnOnce(Result<&AccountRecord, AccountLifecycleError>) -> Result<Value, StoreError>
			+ Send
			+ 'static,
	{
		let response = build_response(Err(error))?;

		self.store.complete_account_command(lease, &response).await?;

		Ok(response)
	}

	async fn complete_codex_account_switch_failure<F>(
		&self,
		lease: AccountCommandReceiptLease,
		failure: CodexAccountSwitchFailure,
		build_response: F,
	) -> Result<Value, AccountLifecycleError>
	where
		F: FnOnce(
				Result<CodexAccountSwitchResult, CodexAccountSwitchFailure>,
			) -> Result<Value, StoreError>
			+ Send
			+ 'static,
	{
		let response = build_response(Err(failure))?;

		self.store.complete_account_command(lease, &response).await?;

		Ok(response)
	}

	async fn finish_codex_switch_auth_error<F>(
		&self,
		lease: AccountCommandReceiptLease,
		stage: &'static str,
		error: AccountLifecycleError,
		cause: String,
		build_response: F,
	) -> Result<Value, AccountLifecycleError>
	where
		F: FnOnce(
				Result<CodexAccountSwitchResult, CodexAccountSwitchFailure>,
			) -> Result<Value, StoreError>
			+ Send
			+ 'static,
	{
		let response = build_response(Err(CodexAccountSwitchFailure::Lifecycle(error)))?;

		self.store
			.complete_account_command_with_diagnostic(lease, &response, Some((stage, cause)))
			.await?;

		Ok(response)
	}

	async fn finish_codex_switch_error<F>(
		&self,
		lease: AccountCommandReceiptLease,
		error: AccountLifecycleError,
		build_response: F,
	) -> Result<Value, AccountLifecycleError>
	where
		F: FnOnce(
				Result<CodexAccountSwitchResult, CodexAccountSwitchFailure>,
			) -> Result<Value, StoreError>
			+ Send
			+ 'static,
	{
		let response = build_response(Err(CodexAccountSwitchFailure::Lifecycle(error)))?;

		self.store.complete_account_command(lease, &response).await?;

		Ok(response)
	}

	async fn complete_account_operation_success<F>(
		&self,
		lease: AccountCommandReceiptLease,
		operation_id: &AccountOperationId,
		expected: AccountOperationPhase,
		target: AccountOperationPhase,
		build_response: F,
	) -> Result<Value, AccountLifecycleError>
	where
		F: FnOnce(Result<&AccountRecord, AccountLifecycleError>) -> Result<Value, StoreError>
			+ Send
			+ 'static,
	{
		Ok(self
			.store
			.complete_account_operation_command(
				lease,
				operation_id,
				expected,
				target,
				None,
				move |outcome, _, account| {
					let result = match outcome {
						AccountLifecycleMutationOutcome::Applied(mutation)
						| AccountLifecycleMutationOutcome::Replayed(mutation)
							if mutation.phase == target =>
							account.ok_or(AccountLifecycleError::AccountMissing),
						AccountLifecycleMutationOutcome::Rejected { rejection, .. } =>
							Err(AccountLifecycleError::OperationRejected(*rejection)),
						_ => Err(AccountLifecycleError::InvalidOperation),
					};

					build_response(result)
				},
			)
			.await?)
	}

	#[allow(clippy::too_many_arguments)]
	async fn complete_account_operation_error<F>(
		&self,
		lease: AccountCommandReceiptLease,
		operation_id: &AccountOperationId,
		expected: AccountOperationPhase,
		target: AccountOperationPhase,
		recovery_code: Option<&str>,
		error: AccountLifecycleError,
		build_response: F,
	) -> Result<Value, AccountLifecycleError>
	where
		F: FnOnce(Result<&AccountRecord, AccountLifecycleError>) -> Result<Value, StoreError>
			+ Send
			+ 'static,
	{
		Ok(self
			.store
			.complete_account_operation_command(
				lease,
				operation_id,
				expected,
				target,
				recovery_code,
				move |outcome, _, _| {
					let error = match outcome {
						AccountLifecycleMutationOutcome::Applied(mutation)
						| AccountLifecycleMutationOutcome::Replayed(mutation)
							if mutation.phase == target =>
							error,
						AccountLifecycleMutationOutcome::Rejected { rejection, .. } =>
							AccountLifecycleError::OperationRejected(*rejection),
						_ => AccountLifecycleError::InvalidOperation,
					};

					build_response(Err(error))
				},
			)
			.await?)
	}

	async fn complete_recovery_command_error<F>(
		&self,
		lease: AccountCommandReceiptLease,
		error: AccountLifecycleError,
		build_response: F,
	) -> Result<Value, AccountLifecycleError>
	where
		F: FnOnce(
				Result<(AccountManualRecoveryOutcome, &AccountRecord), AccountLifecycleError>,
			) -> Result<Value, StoreError>
			+ Send
			+ 'static,
	{
		let response = build_response(Err(error))?;

		self.store.complete_account_command(lease, &response).await?;

		Ok(response)
	}

	#[allow(clippy::too_many_arguments)]
	async fn complete_recovery_operation_command<F>(
		&self,
		lease: AccountCommandReceiptLease,
		operation_id: &AccountOperationId,
		expected: AccountOperationPhase,
		target: AccountOperationPhase,
		recovery_code: Option<&str>,
		result: AccountManualRecoveryOutcome,
		build_response: F,
	) -> Result<Value, AccountLifecycleError>
	where
		F: FnOnce(
				Result<(AccountManualRecoveryOutcome, &AccountRecord), AccountLifecycleError>,
			) -> Result<Value, StoreError>
			+ Send
			+ 'static,
	{
		Ok(self
			.store
			.complete_account_operation_command(
				lease,
				operation_id,
				expected,
				target,
				recovery_code,
				move |outcome, _, account| {
					let value = match outcome {
						AccountLifecycleMutationOutcome::Applied(mutation)
						| AccountLifecycleMutationOutcome::Replayed(mutation)
							if mutation.phase == target =>
							account
								.ok_or(AccountLifecycleError::AccountMissing)
								.map(|account| (result, account)),
						AccountLifecycleMutationOutcome::Rejected { rejection, .. } =>
							Err(AccountLifecycleError::OperationRejected(*rejection)),
						_ => Err(AccountLifecycleError::InvalidOperation),
					};

					build_response(value)
				},
			)
			.await?)
	}

	/// Persist one accepted 300-minute or 10080-minute quota fact.
	pub async fn observe_quota(
		&self,
		account_id: &AccountId,
		fact: AccountQuotaWindow,
		observed_at_unix_micros: i64,
	) -> Result<(), AccountLifecycleError> {
		self.store.observe_account_quota(account_id, fact, observed_at_unix_micros).await?;
		self.quota_changes.send_replace(());

		Ok(())
	}

	pub(crate) fn quota_changes(&self) -> Receiver<()> {
		self.quota_changes.subscribe()
	}

	pub(crate) fn bind_connected_quota(
		&self,
		account_id: AccountId,
		generation_id: ProcessGenerationId,
		binding: ProcessGenerationAccountBinding,
		client: &Arc<AppServerClient>,
	) {
		self.connected_quota.send_replace(Some(ConnectedQuota {
			account_id,
			generation_id,
			binding,
			client: Arc::downgrade(client),
		}));
	}

	pub(crate) fn connected_quota(&self) -> Receiver<Option<ConnectedQuota>> {
		self.connected_quota.subscribe()
	}

	// A refreshed or replaced credential is independent of this process's original proof.
	fn quota_source(
		&self,
		account_id: &AccountId,
		revision: i64,
		credential: &CredentialBinding,
	) -> Option<Receiver<Option<ConnectedQuota>>> {
		let mut active = self.connected_quota();
		let matches = active.borrow_and_update().as_ref().is_some_and(|source| {
			source.account_id == *account_id
				&& source.binding.account_revision == revision
				&& source.binding.credential == *credential
				&& source.client.strong_count() > 0
		});

		matches.then_some(active)
	}

	/// Persist one authenticated usage response with an atomic account revision fence.
	pub(crate) async fn observe_usage(
		&self,
		account_id: &AccountId,
		observation: AccountUsageObservation,
		windows: [Option<AccountQuotaWindowObservation>; 2],
	) -> Result<bool, AccountLifecycleError> {
		let accepted = self.store.observe_account_usage(account_id, observation, windows).await?;

		if accepted {
			self.quota_changes.send_replace(());
		}

		Ok(accepted)
	}

	/// Persist one bounded row-scoped quota observation error for both list and Reset Card reads.
	pub async fn observe_quota_error(
		&self,
		account_id: &AccountId,
		duration_minutes: u32,
		error: AccountQuotaObservationError,
		observed_at_unix_micros: i64,
	) -> Result<(), AccountLifecycleError> {
		Ok(self
			.store
			.observe_account_quota_error(
				account_id,
				duration_minutes,
				error,
				observed_at_unix_micros,
			)
			.await?)
	}

	/// Reuse a persisted observation only while the exact account remains eligible.
	pub(crate) async fn reusable_agent_observation(
		&self,
		account_id: &AccountId,
		now: i64,
		minimum_validity: Duration,
	) -> bool {
		let Ok(account) = self.load_account(account_id).await else { return false };
		let Ok(minimum) = i64::try_from(minimum_validity.as_micros()) else { return false };

		account
			.usage_observation
			.and_then(|observation| {
				observation.observed_at_unix_micros.checked_add(MAX_USAGE_OBSERVATION_AGE_MICROS)
			})
			.is_some_and(|expires| expires >= now.saturating_add(minimum))
			&& self.selection_candidate(&account, now).is_ok()
	}

	/// Keep a usable Agent account; otherwise choose the least utilized eligible account.
	/// This selects process admission only. It does not project shared desktop credentials.
	pub(crate) async fn select_agent_route(
		&self,
		preferred: Option<&AccountId>,
		now: i64,
	) -> Result<AccountSelectionResult, AccountSelectionFailure> {
		let callback_profile_sha256 = self.callback_profile().map_err(|recovery| {
			AccountSelectionFailure { account_id: preferred.cloned(), recovery }
		})?;
		let (accounts, order) =
			self.store.read_account_registry_snapshot(MAX_ACCOUNT_READ).await.map_err(|_| {
				AccountSelectionFailure {
					account_id: preferred.cloned(),
					recovery: AccountSelectionRecovery::ResolveCredentialOperation,
				}
			})?;
		// Keep the actionable reason when no account can be selected. A disabled
		// or signed-out account is not a quota refresh failure.
		let unavailable = preferred
			.and_then(|id| accounts.iter().find(|a| &a.account_id == id))
			.or_else(|| accounts.first())
			.map(|account| AccountSelectionFailure {
				account_id: Some(account.account_id.clone()),
				recovery: self
					.selection_candidate(account, now)
					.err()
					.unwrap_or(AccountSelectionRecovery::RefreshQuota),
			})
			.unwrap_or(AccountSelectionFailure {
				account_id: preferred.cloned(),
				recovery: AccountSelectionRecovery::EnrollCredentials,
			});
		let mut available = accounts;

		while let Some(account) =
			self.agent_route_candidate(&available, &order.order, preferred, now)
		{
			let account = account.clone();
			let occupied = self
				.store
				.read_bound_process_generations(Some(&account.account_id), false, 1)
				.await
				.map_err(|_| AccountSelectionFailure {
					account_id: Some(account.account_id.clone()),
					recovery: AccountSelectionRecovery::ResolveCredentialOperation,
				})?;

			if occupied.is_empty() {
				return Ok(AccountSelectionResult { account, callback_profile_sha256 });
			}

			available.retain(|entry| entry.account_id != account.account_id);
		}

		Err(unavailable)
	}

	fn agent_route_candidate<'a>(
		&self,
		accounts: &'a [AccountRecord],
		order: &[AccountId],
		preferred: Option<&AccountId>,
		now: i64,
	) -> Option<&'a AccountRecord> {
		if accounts.iter().find(|account| Some(&account.account_id) == preferred).is_some_and(
			|account| {
				self.selection_candidate(account, now)
					== Err(AccountSelectionRecovery::RefreshQuota)
					&& !account_quota_exhausted(account, now)
			},
		) {
			// An unavailable observation is not evidence that the retained account is spent.
			return None;
		}

		accounts
			.iter()
			.filter_map(|account| {
				let score = self.selection_candidate(account, now).ok()?;
				let position =
					order.iter().position(|id| id == &account.account_id).unwrap_or(usize::MAX);

				Some((Some(&account.account_id) != preferred, score, position, account))
			})
			.min_by_key(|(switch, score, position, _)| (*switch, *score, *position))
			.map(|(_, _, _, account)| account)
	}

	/// Select one initial account. This never creates automatic same-thread fallback or wake work.
	pub async fn select_initial(
		&self,
		now_unix_micros: i64,
	) -> Result<AccountSelectionResult, AccountSelectionFailure> {
		let callback_profile_sha256 = self
			.callback_profile()
			.map_err(|recovery| AccountSelectionFailure { account_id: None, recovery })?;
		let (accounts, control) =
			self.store.read_account_registry_snapshot(MAX_ACCOUNT_READ).await.map_err(|_| {
				AccountSelectionFailure {
					account_id: None,
					recovery: AccountSelectionRecovery::ResolveCredentialOperation,
				}
			})?;
		let by_id = accounts
			.into_iter()
			.map(|account| (account.account_id.clone(), account))
			.collect::<HashMap<_, _>>();
		let mut first_failure = None;

		for account_id in &control.order {
			let account = by_id.get(account_id).ok_or(AccountSelectionFailure {
				account_id: Some(account_id.clone()),
				recovery: AccountSelectionRecovery::ResolveCredentialOperation,
			})?;

			match self.selection_candidate(account, now_unix_micros) {
				Ok(_) => {
					return Ok(AccountSelectionResult {
						account: account.clone(),
						callback_profile_sha256,
					});
				},
				Err(recovery) if first_failure.is_none() => {
					first_failure = Some((account.account_id.clone(), recovery));
				},
				Err(_) => {},
			}
		}

		let (account_id, recovery) = first_failure.map_or(
			(None, AccountSelectionRecovery::EnrollCredentials),
			|(account_id, recovery)| (Some(account_id), recovery),
		);

		Err(AccountSelectionFailure { account_id, recovery })
	}

	/// Reconcile every admission-blocking operation before serving account work.
	pub async fn reconcile_startup(
		&self,
	) -> Result<StartupAccountReconciliation, AccountLifecycleError> {
		let operations = self
			.store
			.read_unsettled_account_operations(MAX_UNSETTLED_ACCOUNT_OPERATION_READ)
			.await?;
		let mut summary = StartupAccountReconciliation::default();

		for discovered in operations {
			let Some(operation) =
				self.store.read_account_operation(&discovered.operation_id).await?
			else {
				continue;
			};

			if operation.superseded_by_operation_id.is_some()
				|| matches!(
					operation.phase,
					AccountOperationPhase::Committed | AccountOperationPhase::Cancelled
				) {
				continue;
			}

			let lock = self.lock_for(&operation.account_id)?;
			let _guard = lock.lock().await;

			match self.reconcile_operation(&operation).await? {
				ReconciliationDisposition::Committed => summary.committed += 1,
				ReconciliationDisposition::Cancelled => summary.cancelled += 1,
				ReconciliationDisposition::Manual => summary
					.manual_recovery
					.push((operation.account_id.clone(), operation.operation_id.clone())),
			}
		}
		for account in self.store.read_account_registry(None, MAX_ACCOUNT_READ).await? {
			if let Some(binding) = account.credential.as_ref() {
				self.observe_exact_store(&account, binding).await?;
			}
		}

		Ok(summary)
	}

	/// Apply one typed manual recovery action after re-reading the exact host-store state.
	pub async fn recover_operation(
		&self,
		operation_id: &AccountOperationId,
		expected_account_revision: i64,
		action: AccountManualRecoveryAction,
	) -> Result<(AccountManualRecoveryOutcome, AccountRecord), AccountLifecycleError> {
		let operation = self
			.store
			.read_account_operation(operation_id)
			.await?
			.ok_or(AccountLifecycleError::InvalidOperation)?;

		if operation.superseded_by_operation_id.is_some() {
			return Err(AccountLifecycleError::InvalidOperation);
		}

		let lock = self.lock_for(&operation.account_id)?;
		let _guard = lock.lock().await;
		let operation = self
			.store
			.read_account_operation(operation_id)
			.await?
			.ok_or(AccountLifecycleError::InvalidOperation)?;

		if operation.superseded_by_operation_id.is_some() {
			return Err(AccountLifecycleError::InvalidOperation);
		}

		let replayed = match (operation.phase, action) {
			(
				AccountOperationPhase::Committed,
				AccountManualRecoveryAction::ReconcileExactStoreState,
			) => Some(AccountManualRecoveryOutcome::Committed),
			(AccountOperationPhase::Cancelled, AccountManualRecoveryAction::CancelBeforeEffect) =>
				Some(AccountManualRecoveryOutcome::Cancelled),
			(AccountOperationPhase::Committed | AccountOperationPhase::Cancelled, _) => {
				return Err(AccountLifecycleError::InvalidOperation);
			},
			_ => None,
		};

		if let Some(outcome) = replayed {
			let account = self.load_account(&operation.account_id).await?;

			return Ok((outcome, account));
		}

		if self.load_account(&operation.account_id).await?.revision != expected_account_revision {
			return Err(AccountLifecycleError::StaleAccount);
		}

		let outcome = match action {
			AccountManualRecoveryAction::ReconcileExactStoreState =>
				self.recover_from_exact_store(&operation).await?,
			AccountManualRecoveryAction::CancelBeforeEffect =>
				self.cancel_proven_before_effect(&operation).await?,
		};
		let account = self.load_account(&operation.account_id).await?;

		Ok((outcome, account))
	}

	/// Apply one manual recovery command and commit its phase/result projection atomically.
	pub(crate) async fn recover_operation_command<F>(
		&self,
		lease: AccountCommandReceiptLease,
		operation_id: &AccountOperationId,
		expected_account_revision: i64,
		action: AccountManualRecoveryAction,
		build_response: F,
	) -> Result<Value, AccountLifecycleError>
	where
		F: FnOnce(
				Result<(AccountManualRecoveryOutcome, &AccountRecord), AccountLifecycleError>,
			) -> Result<Value, StoreError>
			+ Send
			+ 'static,
	{
		let Some(initial) = self.store.read_account_operation(operation_id).await? else {
			return self
				.complete_recovery_command_error(
					lease,
					AccountLifecycleError::InvalidOperation,
					build_response,
				)
				.await;
		};
		let lock = self.lock_for(&initial.account_id)?;
		let _guard = lock.lock().await;
		let Some(operation) = self.store.read_account_operation(operation_id).await? else {
			return self
				.complete_recovery_command_error(
					lease,
					AccountLifecycleError::InvalidOperation,
					build_response,
				)
				.await;
		};

		if operation.superseded_by_operation_id.is_some() {
			return self
				.complete_recovery_command_error(
					lease,
					AccountLifecycleError::InvalidOperation,
					build_response,
				)
				.await;
		}

		let terminal_replay = match (operation.phase, action) {
			(
				AccountOperationPhase::Committed,
				AccountManualRecoveryAction::ReconcileExactStoreState,
			) => Some(AccountManualRecoveryOutcome::Committed),
			(AccountOperationPhase::Cancelled, AccountManualRecoveryAction::CancelBeforeEffect) =>
				Some(AccountManualRecoveryOutcome::Cancelled),
			(AccountOperationPhase::Committed | AccountOperationPhase::Cancelled, _) => {
				return self
					.complete_recovery_command_error(
						lease,
						AccountLifecycleError::InvalidOperation,
						build_response,
					)
					.await;
			},
			_ => None,
		};

		if let Some(outcome) = terminal_replay {
			return self
				.complete_recovery_operation_command(
					lease,
					operation_id,
					operation.phase,
					operation.phase,
					None,
					outcome,
					build_response,
				)
				.await;
		}

		let account = self.load_account(&operation.account_id).await?;

		if account.revision != expected_account_revision {
			return self
				.complete_recovery_command_error(
					lease,
					AccountLifecycleError::StaleAccount,
					build_response,
				)
				.await;
		}
		if action == AccountManualRecoveryAction::CancelBeforeEffect {
			return self
				.cancel_recovery_before_effect(lease, operation_id, &operation, build_response)
				.await;
		}
		if operation.phase == AccountOperationPhase::StoreApplied {
			return self
				.complete_recovery_operation_command(
					lease,
					operation_id,
					operation.phase,
					AccountOperationPhase::Committed,
					None,
					AccountManualRecoveryOutcome::Committed,
					build_response,
				)
				.await;
		}

		self.reconcile_recovery_command(lease, operation_id, &operation, build_response).await
	}

	async fn cancel_recovery_before_effect<F>(
		&self,
		lease: AccountCommandReceiptLease,
		operation_id: &AccountOperationId,
		operation: &AccountOperation,
		build_response: F,
	) -> Result<Value, AccountLifecycleError>
	where
		F: FnOnce(
				Result<(AccountManualRecoveryOutcome, &AccountRecord), AccountLifecycleError>,
			) -> Result<Value, StoreError>
			+ Send
			+ 'static,
	{
		let proven = match (operation.phase, operation.kind) {
			(
				AccountOperationPhase::Prepared,
				AccountOperationKind::Enroll | AccountOperationKind::Import,
			)
			| (
				AccountOperationPhase::RecoveryRequired,
				AccountOperationKind::Enroll | AccountOperationKind::Import,
			) => operation.target.as_ref().is_some_and(|target| {
				matches!(
					self.credentials.read_exact(&operation.account_id, target),
					Err(CredentialStoreError::NotFound)
				)
			}),
			(
				AccountOperationPhase::Prepared,
				AccountOperationKind::Refresh | AccountOperationKind::Logout,
			) => operation.expected.as_ref().is_some_and(|expected| {
				self.credentials.read_exact(&operation.account_id, expected).is_ok()
			}),
			(AccountOperationPhase::RecoveryRequired, AccountOperationKind::Logout) =>
				operation.expected.as_ref().is_some_and(|expected| {
					self.credentials.read_exact(&operation.account_id, expected).is_ok()
				}),
			(AccountOperationPhase::RecoveryRequired, AccountOperationKind::Refresh)
				if operation.recovery_operation_id.is_some() =>
				operation.expected.as_ref().is_some_and(|expected| {
					self.credentials.read_exact(&operation.account_id, expected).is_ok()
				}),
			_ => false,
		};
		let (target, outcome) = if proven {
			(AccountOperationPhase::Cancelled, AccountManualRecoveryOutcome::Cancelled)
		} else {
			(operation.phase, AccountManualRecoveryOutcome::StillRequiresRecovery)
		};

		self.complete_recovery_operation_command(
			lease,
			operation_id,
			operation.phase,
			target,
			None,
			outcome,
			build_response,
		)
		.await
	}

	async fn reconcile_recovery_command<F>(
		&self,
		lease: AccountCommandReceiptLease,
		operation_id: &AccountOperationId,
		operation: &AccountOperation,
		build_response: F,
	) -> Result<Value, AccountLifecycleError>
	where
		F: FnOnce(
				Result<(AccountManualRecoveryOutcome, &AccountRecord), AccountLifecycleError>,
			) -> Result<Value, StoreError>
			+ Send
			+ 'static,
	{
		let (proven_applied, proven_not_applied) = match operation.kind {
			AccountOperationKind::Refresh if operation.phase == AccountOperationPhase::Prepared =>
				match classify_prepared_refresh_reconciliation(
					operation.expected.as_ref(),
					operation.target.as_ref(),
					|binding| {
						self.credentials.read_exact(&operation.account_id, binding).map(|_| ())
					},
				) {
					PreparedRefreshReconciliation::StoreApplied => (true, false),
					PreparedRefreshReconciliation::NotApplied => (false, true),
					PreparedRefreshReconciliation::RecoveryRequired => (false, false),
				},
			AccountOperationKind::Enroll | AccountOperationKind::Import => {
				let target =
					operation.target.as_ref().ok_or(AccountLifecycleError::InvalidOperation)?;

				match self.credentials.read_exact(&operation.account_id, target) {
					Ok(_) => (true, false),
					Err(CredentialStoreError::NotFound) =>
						(false, operation.phase == AccountOperationPhase::Prepared),
					Err(_) => (false, false),
				}
			},
			AccountOperationKind::Refresh => (
				operation.target.as_ref().is_some_and(|target| {
					self.credentials.read_exact(&operation.account_id, target).is_ok()
				}),
				false,
			),
			AccountOperationKind::Logout => (
				operation.expected.as_ref().is_some_and(|expected| {
					matches!(
						self.credentials.read_exact(&operation.account_id, expected),
						Err(CredentialStoreError::NotFound)
					)
				}),
				false,
			),
		};

		if proven_applied {
			accepted_phase(
				self.store
					.advance_account_operation(
						operation_id,
						operation.phase,
						AccountOperationPhase::StoreApplied,
						None,
					)
					.await?,
			)?;

			return self
				.complete_recovery_operation_command(
					lease,
					operation_id,
					AccountOperationPhase::StoreApplied,
					AccountOperationPhase::Committed,
					None,
					AccountManualRecoveryOutcome::Committed,
					build_response,
				)
				.await;
		}

		self.complete_unproved_recovery(
			lease,
			operation_id,
			operation,
			proven_not_applied,
			build_response,
		)
		.await
	}

	async fn complete_unproved_recovery<F>(
		&self,
		lease: AccountCommandReceiptLease,
		operation_id: &AccountOperationId,
		operation: &AccountOperation,
		proven_not_applied: bool,
		build_response: F,
	) -> Result<Value, AccountLifecycleError>
	where
		F: FnOnce(
				Result<(AccountManualRecoveryOutcome, &AccountRecord), AccountLifecycleError>,
			) -> Result<Value, StoreError>
			+ Send
			+ 'static,
	{
		if operation.kind == AccountOperationKind::Logout {
			let Some(expected) = operation.expected.as_ref() else {
				return self
					.complete_recovery_command_error(
						lease,
						AccountLifecycleError::InvalidOperation,
						build_response,
					)
					.await;
			};

			match self.credentials.delete(&operation.account_id, expected) {
				Ok(()) | Err(CredentialStoreError::NotFound) => {
					accepted_phase(
						self.store
							.advance_account_operation(
								operation_id,
								operation.phase,
								AccountOperationPhase::StoreApplied,
								None,
							)
							.await?,
					)?;

					return self
						.complete_recovery_operation_command(
							lease,
							operation_id,
							AccountOperationPhase::StoreApplied,
							AccountOperationPhase::Committed,
							None,
							AccountManualRecoveryOutcome::Committed,
							build_response,
						)
						.await;
				},
				Err(_) => {},
			}
		}
		if proven_not_applied {
			return self
				.complete_recovery_operation_command(
					lease,
					operation_id,
					operation.phase,
					AccountOperationPhase::Cancelled,
					None,
					AccountManualRecoveryOutcome::Cancelled,
					build_response,
				)
				.await;
		}

		let recovery_code = match operation.kind {
			AccountOperationKind::Enroll | AccountOperationKind::Import =>
				"credential_import_reconciliation",
			AccountOperationKind::Refresh if operation.target.is_none() =>
				PROVIDER_REFRESH_OUTCOME_UNKNOWN,
			AccountOperationKind::Refresh => "credential_refresh_reconciliation",
			AccountOperationKind::Logout => "credential_logout_reconciliation",
		};
		let target = if operation.phase == AccountOperationPhase::RecoveryRequired {
			operation.phase
		} else {
			AccountOperationPhase::RecoveryRequired
		};

		self.complete_recovery_operation_command(
			lease,
			operation_id,
			operation.phase,
			target,
			(target == AccountOperationPhase::RecoveryRequired
				&& operation.phase != AccountOperationPhase::RecoveryRequired)
				.then_some(recovery_code),
			AccountManualRecoveryOutcome::StillRequiresRecovery,
			build_response,
		)
		.await
	}

	/// Exact secret projection for process launch after registry and store agreement.
	pub async fn credential_for_launch(
		&self,
		account_id: &AccountId,
		expected_revision: i64,
		expected: &CredentialBinding,
	) -> Result<StoredCredential, AccountLifecycleError> {
		let account = self.load_account(account_id).await?;

		if account.revision != expected_revision || account.credential.as_ref() != Some(expected) {
			return Err(AccountLifecycleError::StaleAccount);
		}

		self.read_exact_for_admission(&account).await
	}

	/// Acquire one exact, account-ready process projection without exposing secret payloads.
	pub async fn process_credential(
		&self,
		account_id: &AccountId,
		expected_revision: i64,
	) -> Result<AccountProcessCredential, AccountLifecycleError> {
		let launch_guard = self.lock_for(account_id)?.lock_owned().await;
		let account = self.load_account(account_id).await?;

		if account.revision != expected_revision {
			return Err(AccountLifecycleError::StaleAccount);
		}

		let credential =
			account.credential.clone().ok_or(AccountLifecycleError::CredentialAbsent)?;
		let stored = self.read_exact_for_admission(&account).await?;
		let callback_profile = self.callback_profile().map_err(|_| {
			AccountLifecycleError::NotReady(AccountLifecycleReadiness::CallbackCapabilityUnready)
		})?;
		let binding =
			ProcessGenerationAccountBinding::new(account.revision, credential, callback_profile)
				.map_err(|_| AccountLifecycleError::InvalidOperation)?;

		Ok(AccountProcessCredential { stored, binding, launch_guard })
	}

	/// Acquire one exact credential projection for the direct provider backend API.
	///
	/// API health and usage observation are allowed to run when the optional Codex app-server
	/// callback capability is absent.  This is the boundary that prevents provider account health
	/// from inheriting an executable/protocol-version gate.
	pub(crate) async fn api_credential_for_observation(
		&self,
		account_id: &AccountId,
		minimum_validity: Duration,
	) -> Result<AccountApiCredential, AccountLifecycleError> {
		let launch_guard = self.lock_for(account_id)?.lock_owned().await;
		let account = self.load_account(account_id).await?;
		let (account, stored, recovery_probe) =
			self.observation_credential(account_id, minimum_validity, account).await?;
		let binding = account.credential.clone().ok_or(AccountLifecycleError::CredentialAbsent)?;

		Ok(AccountApiCredential {
			stored,
			quota_source: self.quota_source(account_id, account.revision, &binding),
			binding,
			account_revision: account.revision,
			recovery_probe,
			_launch_guard: launch_guard,
		})
	}

	async fn observation_credential(
		&self,
		account_id: &AccountId,
		minimum_validity: Duration,
		account: AccountRecord,
	) -> Result<(AccountRecord, StoredCredential, Option<AccountOperationId>), AccountLifecycleError>
	{
		let Some(recovery) = rejected_refresh_recovery(&account) else {
			let stored = self.read_exact_for_api(&account).await?;
			let (account, stored) = self
				.refresh_observation_credential(account_id, minimum_validity, account, stored)
				.await?;

			return Ok((account, stored, None));
		};
		let operation = self
			.store
			.read_account_operation(recovery)
			.await?
			.ok_or(AccountLifecycleError::InvalidOperation)?;
		let binding = account.credential.as_ref().ok_or(AccountLifecycleError::CredentialAbsent)?;

		// A rejected renewal has no replacement to reconcile. Uncertain writes and
		// superseded operations must keep their existing recovery authority.
		if operation.expected.as_ref() != Some(binding)
			|| operation.expected_account_revision != Some(account.revision)
			|| operation.target.is_some()
			|| operation.superseded_by_operation_id.is_some()
		{
			return Err(AccountLifecycleError::NotReady(
				AccountLifecycleReadiness::OperationUnsettled,
			));
		}

		let stored = self.read_and_observe_exact_credential(&account, binding).await?;
		let now = current_unix_micros()?;

		if let Some(winner) = matching_shared_refresh(
			binding,
			stored.bundle(),
			now,
			self.exact_shared_auth_credential(),
		) && !access_token_needs_refresh(
			winner.bundle.access_token_expires_at_unix_micros(),
			now,
			minimum_validity,
		)? {
			self.cancel_rejected_observation_refresh(recovery).await?;
			self.refresh_while_locked(
				AccountOperationId::generate()
					.map_err(|_| AccountLifecycleError::InvalidOperation)?,
				account_id,
				Some(account.revision),
				None,
				None,
				RefreshPlan { supplied_refresh: Some(winner), ..RefreshPlan::OBSERVATION },
			)
			.await?;

			let account = self.load_account(account_id).await?;
			let stored = self.read_exact_for_api(&account).await?;

			return Ok((account, stored, None));
		}

		if access_token_needs_refresh(
			stored.bundle().access_token_expires_at_unix_micros(),
			now,
			minimum_validity,
		)? {
			return Err(AccountLifecycleError::NotReady(
				AccountLifecycleReadiness::OperationUnsettled,
			));
		}

		let recovery = recovery.clone();

		Ok((account, stored, Some(recovery)))
	}

	async fn cancel_rejected_observation_refresh(
		&self,
		operation: &AccountOperationId,
	) -> Result<(), AccountLifecycleError> {
		accepted_phase(
			self.store
				.advance_account_operation(
					operation,
					AccountOperationPhase::RecoveryRequired,
					AccountOperationPhase::Cancelled,
					None,
				)
				.await?,
		)?;

		Ok(())
	}

	/// The credential retains the account lock throughout the successful provider reads.
	pub(crate) async fn accept_observation_recovery(
		&self,
		credential: &AccountApiCredential,
	) -> Result<(), AccountLifecycleError> {
		if let Some(recovery) = &credential.recovery_probe {
			require_refreshed_access_token_for_observation(
				credential.stored.bundle().access_token_expires_at_unix_micros(),
				current_unix_micros()?,
				Duration::ZERO,
			)?;

			self.cancel_rejected_observation_refresh(recovery).await?;
		}

		Ok(())
	}

	async fn refresh_observation_credential(
		&self,
		account_id: &AccountId,
		minimum_validity: Duration,
		mut account: AccountRecord,
		mut stored: StoredCredential,
	) -> Result<(AccountRecord, StoredCredential), AccountLifecycleError> {
		let now_unix_micros = current_unix_micros()?;

		if access_token_needs_refresh(
			stored.bundle().access_token_expires_at_unix_micros(),
			now_unix_micros,
			minimum_validity,
		)? {
			let operation_id = AccountOperationId::generate()
				.map_err(|_| AccountLifecycleError::InvalidOperation)?;

			self.refresh_while_locked(
				operation_id,
				account_id,
				Some(account.revision),
				None,
				None,
				RefreshPlan::OBSERVATION,
			)
			.await?;

			account = self.load_account(account_id).await?;
			stored = self.read_exact_for_api(&account).await?;

			let refreshed_at_unix_micros = current_unix_micros()?;

			require_refreshed_access_token_for_observation(
				stored.bundle().access_token_expires_at_unix_micros(),
				refreshed_at_unix_micros,
				minimum_validity,
			)?;
		}

		Ok((account, stored))
	}

	/// Hold the selected account's mutation lock through a manual reset. Never refresh or
	/// switch credentials after the user's revision-bound confirmation.
	pub(crate) async fn api_credential_for_reset(
		&self,
		account_id: &AccountId,
		expected_revision: i64,
	) -> Result<AccountApiCredential, AccountLifecycleError> {
		let launch_guard = self.lock_for(account_id)?.lock_owned().await;
		let account = self.load_account(account_id).await?;

		if account.revision != expected_revision {
			return Err(AccountLifecycleError::StaleAccount);
		}
		if !account.enabled {
			return Err(AccountLifecycleError::AccountDisabled);
		}

		decodex_core::admit_manual_reset_card_use(account.observed_state)
			.map_err(|_| AccountLifecycleError::InvalidOperation)?;

		let stored = self.read_exact_for_api(&account).await?;

		if access_token_needs_refresh(
			stored.bundle().access_token_expires_at_unix_micros(),
			current_unix_micros()?,
			Duration::from_secs(40),
		)? {
			return Err(AccountLifecycleError::CredentialAbsent);
		}

		let binding = account.credential.ok_or(AccountLifecycleError::CredentialAbsent)?;

		Ok(AccountApiCredential {
			stored,
			quota_source: self.quota_source(account_id, account.revision, &binding),
			binding,
			account_revision: account.revision,
			recovery_probe: None,
			_launch_guard: launch_guard,
		})
	}

	fn selection_candidate(
		&self,
		account: &AccountRecord,
		now_unix_micros: i64,
	) -> Result<(u8, u8), AccountSelectionRecovery> {
		if !account.enabled {
			return Err(AccountSelectionRecovery::EnableAccount);
		}

		match account.lifecycle_readiness {
			AccountLifecycleReadiness::Ready => {},
			AccountLifecycleReadiness::CredentialAbsent => {
				return Err(AccountSelectionRecovery::EnrollCredentials);
			},
			AccountLifecycleReadiness::OperationUnsettled => {
				return Err(AccountSelectionRecovery::ResolveCredentialOperation);
			},
			AccountLifecycleReadiness::CallbackCapabilityUnready => {
				return Err(AccountSelectionRecovery::UpgradeCodex);
			},
			AccountLifecycleReadiness::ProviderMismatch => {
				return Err(AccountSelectionRecovery::RestoreProviderAgreement);
			},
			_ => return Err(AccountSelectionRecovery::RepairCredentialStore),
		}

		let binding =
			account.credential.as_ref().ok_or(AccountSelectionRecovery::EnrollCredentials)?;

		self.credentials
			.read_exact(&account.account_id, binding)
			.map_err(|_| AccountSelectionRecovery::RepairCredentialStore)?;

		quota_selection_score(account, now_unix_micros)
	}

	async fn read_exact_for_admission(
		&self,
		account: &AccountRecord,
	) -> Result<StoredCredential, AccountLifecycleError> {
		self.read_exact_with_gate(account, true).await
	}

	async fn read_exact_for_existing_work(
		&self,
		account: &AccountRecord,
	) -> Result<StoredCredential, AccountLifecycleError> {
		self.read_exact_with_gate(account, false).await
	}

	async fn read_exact_for_api(
		&self,
		account: &AccountRecord,
	) -> Result<StoredCredential, AccountLifecycleError> {
		if account.tombstoned {
			return Err(AccountLifecycleError::NotReady(AccountLifecycleReadiness::Tombstoned));
		}
		if account.unsettled_operation.is_some() {
			return Err(AccountLifecycleError::NotReady(
				AccountLifecycleReadiness::OperationUnsettled,
			));
		}

		let binding = account
			.credential
			.as_ref()
			.ok_or(AccountLifecycleError::NotReady(AccountLifecycleReadiness::CredentialAbsent))?;

		self.read_and_observe_exact_credential(account, binding).await
	}

	async fn read_exact_for_bound_callback(
		&self,
		account: &AccountRecord,
	) -> Result<StoredCredential, AccountLifecycleError> {
		if account.tombstoned {
			return Err(AccountLifecycleError::NotReady(AccountLifecycleReadiness::Tombstoned));
		}

		let binding = account.credential.as_ref().ok_or(AccountLifecycleError::CredentialAbsent)?;

		self.read_and_observe_exact_credential(account, binding).await
	}

	async fn read_exact_with_gate(
		&self,
		account: &AccountRecord,
		require_enabled: bool,
	) -> Result<StoredCredential, AccountLifecycleError> {
		if account.tombstoned {
			return Err(AccountLifecycleError::NotReady(AccountLifecycleReadiness::Tombstoned));
		}
		if require_enabled && !account.enabled {
			return Err(AccountLifecycleError::AccountDisabled);
		}
		if account.unsettled_operation.is_some() {
			return Err(AccountLifecycleError::NotReady(
				AccountLifecycleReadiness::OperationUnsettled,
			));
		}
		if !self.callback_ready.load(Ordering::Acquire) {
			return Err(AccountLifecycleError::NotReady(
				AccountLifecycleReadiness::CallbackCapabilityUnready,
			));
		}

		let binding = account
			.credential
			.as_ref()
			.ok_or(AccountLifecycleError::NotReady(AccountLifecycleReadiness::CredentialAbsent))?;

		self.read_and_observe_exact_credential(account, binding).await
	}

	async fn read_and_observe_exact_credential(
		&self,
		account: &AccountRecord,
		binding: &CredentialBinding,
	) -> Result<StoredCredential, AccountLifecycleError> {
		match self.credentials.read_exact(&account.account_id, binding) {
			Ok(stored) => {
				self.store
					.observe_account_store(
						&account.account_id,
						account.revision,
						binding,
						AccountStoreObservation::Exact,
					)
					.await?;

				Ok(stored)
			},
			Err(error) => {
				let (observation, readiness) = store_error_observation(error);

				self.store
					.observe_account_store(
						&account.account_id,
						account.revision,
						binding,
						observation,
					)
					.await?;

				Err(AccountLifecycleError::NotReady(readiness))
			},
		}
	}

	async fn observe_exact_store(
		&self,
		account: &AccountRecord,
		binding: &CredentialBinding,
	) -> Result<(), AccountLifecycleError> {
		let observation = match self.credentials.read_exact(&account.account_id, binding) {
			Ok(_) => AccountStoreObservation::Exact,
			Err(error) => store_error_observation(error).0,
		};

		self.store
			.observe_account_store(&account.account_id, account.revision, binding, observation)
			.await?;

		Ok(())
	}

	async fn recover_from_exact_store(
		&self,
		operation: &AccountOperation,
	) -> Result<AccountManualRecoveryOutcome, AccountLifecycleError> {
		if operation.phase != AccountOperationPhase::RecoveryRequired {
			return Ok(match self.reconcile_operation(operation).await? {
				ReconciliationDisposition::Committed => AccountManualRecoveryOutcome::Committed,
				ReconciliationDisposition::Cancelled => AccountManualRecoveryOutcome::Cancelled,
				ReconciliationDisposition::Manual =>
					AccountManualRecoveryOutcome::StillRequiresRecovery,
			});
		}

		let proven_applied = match operation.kind {
			AccountOperationKind::Enroll
			| AccountOperationKind::Import
			| AccountOperationKind::Refresh => operation.target.as_ref().is_some_and(|target| {
				self.credentials.read_exact(&operation.account_id, target).is_ok()
			}),
			AccountOperationKind::Logout => operation.expected.as_ref().is_some_and(|expected| {
				matches!(
					self.credentials.read_exact(&operation.account_id, expected),
					Err(CredentialStoreError::NotFound)
				)
			}),
		};

		if !proven_applied {
			return Ok(AccountManualRecoveryOutcome::StillRequiresRecovery);
		}

		accepted_phase(
			self.store
				.advance_account_operation(
					&operation.operation_id,
					AccountOperationPhase::RecoveryRequired,
					AccountOperationPhase::StoreApplied,
					None,
				)
				.await?,
		)?;

		self.commit_store_applied(&operation.operation_id).await?;

		Ok(AccountManualRecoveryOutcome::Committed)
	}

	fn require_operation_identity(
		&self,
		operation: &AccountOperation,
		account_id: &AccountId,
		kind: AccountOperationKind,
	) -> Result<(), AccountLifecycleError> {
		if operation.account_id != *account_id || operation.kind != kind {
			return Err(AccountLifecycleError::InvalidOperation);
		}

		Ok(())
	}

	async fn cancel_proven_before_effect(
		&self,
		operation: &AccountOperation,
	) -> Result<AccountManualRecoveryOutcome, AccountLifecycleError> {
		let proven = match (operation.phase, operation.kind) {
			(
				AccountOperationPhase::Prepared,
				AccountOperationKind::Enroll | AccountOperationKind::Import,
			) => operation.target.as_ref().is_some_and(|target| {
				matches!(
					self.credentials.read_exact(&operation.account_id, target),
					Err(CredentialStoreError::NotFound)
				)
			}),
			(
				AccountOperationPhase::Prepared,
				AccountOperationKind::Refresh | AccountOperationKind::Logout,
			) => operation.expected.as_ref().is_some_and(|expected| {
				self.credentials.read_exact(&operation.account_id, expected).is_ok()
			}),
			(
				AccountOperationPhase::RecoveryRequired,
				AccountOperationKind::Enroll | AccountOperationKind::Import,
			) => operation.target.as_ref().is_some_and(|target| {
				matches!(
					self.credentials.read_exact(&operation.account_id, target),
					Err(CredentialStoreError::NotFound)
				)
			}),
			(AccountOperationPhase::RecoveryRequired, AccountOperationKind::Logout) =>
				operation.expected.as_ref().is_some_and(|expected| {
					self.credentials.read_exact(&operation.account_id, expected).is_ok()
				}),
			(AccountOperationPhase::RecoveryRequired, AccountOperationKind::Refresh)
				if operation.recovery_operation_id.is_some() =>
				operation.expected.as_ref().is_some_and(|expected| {
					self.credentials.read_exact(&operation.account_id, expected).is_ok()
				}),
			_ => false,
		};

		if !proven {
			return Ok(AccountManualRecoveryOutcome::StillRequiresRecovery);
		}

		accepted_phase(
			self.store
				.advance_account_operation(
					&operation.operation_id,
					operation.phase,
					AccountOperationPhase::Cancelled,
					None,
				)
				.await?,
		)?;

		Ok(AccountManualRecoveryOutcome::Cancelled)
	}

	async fn reconcile_operation(
		&self,
		operation: &AccountOperation,
	) -> Result<ReconciliationDisposition, AccountLifecycleError> {
		if let Some(disposition) = self.reconcile_terminal_phase(operation).await? {
			return Ok(disposition);
		}

		match operation.kind {
			AccountOperationKind::Enroll | AccountOperationKind::Import =>
				self.reconcile_import_operation(operation).await,
			AccountOperationKind::Refresh => self.reconcile_refresh_operation(operation).await,
			AccountOperationKind::Logout => self.reconcile_logout_operation(operation).await,
		}
	}

	async fn reconcile_terminal_phase(
		&self,
		operation: &AccountOperation,
	) -> Result<Option<ReconciliationDisposition>, AccountLifecycleError> {
		match operation.phase {
			AccountOperationPhase::Committed => Ok(Some(ReconciliationDisposition::Committed)),
			AccountOperationPhase::Cancelled => Ok(Some(ReconciliationDisposition::Cancelled)),
			AccountOperationPhase::RecoveryRequired => Ok(Some(ReconciliationDisposition::Manual)),
			AccountOperationPhase::StoreApplied => {
				self.commit_store_applied(&operation.operation_id).await?;

				Ok(Some(ReconciliationDisposition::Committed))
			},
			AccountOperationPhase::Prepared | AccountOperationPhase::ProviderEffectPending =>
				Ok(None),
		}
	}

	async fn reconcile_import_operation(
		&self,
		operation: &AccountOperation,
	) -> Result<ReconciliationDisposition, AccountLifecycleError> {
		let target = operation.target.as_ref().ok_or(AccountLifecycleError::InvalidOperation)?;

		match self.credentials.read_exact(&operation.account_id, target) {
			Ok(_) => self.commit_reconciled_operation(operation).await,
			Err(CredentialStoreError::NotFound)
				if operation.phase == AccountOperationPhase::Prepared =>
				self.cancel_reconciled_operation(operation).await,
			Err(_) => self.mark_manual(operation, "credential_import_reconciliation").await,
		}
	}

	async fn reconcile_refresh_operation(
		&self,
		operation: &AccountOperation,
	) -> Result<ReconciliationDisposition, AccountLifecycleError> {
		if operation.phase == AccountOperationPhase::Prepared {
			return match classify_prepared_refresh_reconciliation(
				operation.expected.as_ref(),
				operation.target.as_ref(),
				|binding| self.credentials.read_exact(&operation.account_id, binding).map(|_| ()),
			) {
				PreparedRefreshReconciliation::StoreApplied =>
					self.commit_reconciled_operation(operation).await,
				PreparedRefreshReconciliation::NotApplied =>
					self.cancel_reconciled_operation(operation).await,
				PreparedRefreshReconciliation::RecoveryRequired =>
					self.mark_manual(operation, "credential_reauthentication_reconciliation").await,
			};
		}

		let Some(target) = operation.target.as_ref() else {
			return self.mark_manual(operation, PROVIDER_REFRESH_OUTCOME_UNKNOWN).await;
		};

		match self.credentials.read_exact(&operation.account_id, target) {
			Ok(_) => self.commit_reconciled_operation(operation).await,
			Err(_) => self.mark_manual(operation, "credential_refresh_reconciliation").await,
		}
	}

	async fn reconcile_logout_operation(
		&self,
		operation: &AccountOperation,
	) -> Result<ReconciliationDisposition, AccountLifecycleError> {
		let expected =
			operation.expected.as_ref().ok_or(AccountLifecycleError::InvalidOperation)?;

		match self.credentials.delete(&operation.account_id, expected) {
			Ok(()) | Err(CredentialStoreError::NotFound) =>
				self.commit_reconciled_operation(operation).await,
			Err(_) => self.mark_manual(operation, "credential_logout_reconciliation").await,
		}
	}

	async fn commit_reconciled_operation(
		&self,
		operation: &AccountOperation,
	) -> Result<ReconciliationDisposition, AccountLifecycleError> {
		accepted_phase(
			self.store
				.advance_account_operation(
					&operation.operation_id,
					operation.phase,
					AccountOperationPhase::StoreApplied,
					None,
				)
				.await?,
		)?;

		self.commit_store_applied(&operation.operation_id).await?;

		Ok(ReconciliationDisposition::Committed)
	}

	async fn cancel_reconciled_operation(
		&self,
		operation: &AccountOperation,
	) -> Result<ReconciliationDisposition, AccountLifecycleError> {
		accepted_phase(
			self.store
				.advance_account_operation(
					&operation.operation_id,
					operation.phase,
					AccountOperationPhase::Cancelled,
					None,
				)
				.await?,
		)?;

		Ok(ReconciliationDisposition::Cancelled)
	}

	async fn mark_manual(
		&self,
		operation: &AccountOperation,
		code: &'static str,
	) -> Result<ReconciliationDisposition, AccountLifecycleError> {
		accepted_phase(
			self.store
				.advance_account_operation(
					&operation.operation_id,
					operation.phase,
					AccountOperationPhase::RecoveryRequired,
					Some(code),
				)
				.await?,
		)?;

		Ok(ReconciliationDisposition::Manual)
	}

	async fn recover_or_cancel(
		&self,
		operation_id: &AccountOperationId,
		expected: AccountOperationPhase,
		code: &'static str,
		ambiguous: bool,
	) -> Result<(), AccountLifecycleError> {
		let target = if ambiguous {
			AccountOperationPhase::RecoveryRequired
		} else {
			AccountOperationPhase::Cancelled
		};

		accepted_phase(
			self.store
				.advance_account_operation(
					operation_id,
					expected,
					target,
					ambiguous.then_some(code),
				)
				.await?,
		)?;

		Ok(())
	}

	async fn commit_store_applied(
		&self,
		operation_id: &AccountOperationId,
	) -> Result<(), AccountLifecycleError> {
		accepted_phase(
			self.store
				.advance_account_operation(
					operation_id,
					AccountOperationPhase::StoreApplied,
					AccountOperationPhase::Committed,
					None,
				)
				.await?,
		)?;

		Ok(())
	}

	async fn load_account(
		&self,
		account_id: &AccountId,
	) -> Result<AccountRecord, AccountLifecycleError> {
		self.store
			.read_account_registry(Some(account_id), 1)
			.await?
			.into_iter()
			.next()
			.ok_or(AccountLifecycleError::AccountMissing)
	}

	fn lock_for(
		&self,
		account_id: &AccountId,
	) -> Result<Arc<tokio::sync::Mutex<()>>, AccountLifecycleError> {
		account_lock_for(&self.account_locks, account_id)
	}

	fn callback_profile(&self) -> Result<String, AccountSelectionRecovery> {
		if !self.callback_ready.load(Ordering::Acquire) {
			return Err(AccountSelectionRecovery::UpgradeCodex);
		}

		self.callback_profile_sha256
			.lock()
			.ok()
			.and_then(|profile| profile.clone())
			.ok_or(AccountSelectionRecovery::UpgradeCodex)
	}
}

struct RefreshPlan {
	allow_disabled: bool,
	shared_family: SharedFamilyRefreshPolicy,
	supplied_refresh: Option<CredentialRefreshResult>,
	consumer_credential: Option<CredentialBinding>,
}
impl RefreshPlan {
	const ADMISSION: Self = Self {
		allow_disabled: false,
		shared_family: SharedFamilyRefreshPolicy::Guard,
		supplied_refresh: None,
		consumer_credential: None,
	};
	const CODEX_SIGN_IN: Self = Self {
		allow_disabled: true,
		shared_family: SharedFamilyRefreshPolicy::ProvedInactive,
		supplied_refresh: None,
		consumer_credential: None,
	};
	const OBSERVATION: Self = Self {
		allow_disabled: true,
		shared_family: SharedFamilyRefreshPolicy::Observation,
		supplied_refresh: None,
		consumer_credential: None,
	};

	fn adopt_winner(supplied_refresh: CredentialRefreshResult) -> Self {
		Self {
			allow_disabled: true,
			shared_family: SharedFamilyRefreshPolicy::Guard,
			supplied_refresh: Some(supplied_refresh),
			consumer_credential: None,
		}
	}
}

struct CodexAccountSwitch<'a, F> {
	lease: AccountCommandReceiptLease,
	account_id: &'a AccountId,
	replace_shared_login: Option<&'a str>,
	deferred: Option<&'a SwitchIntent>,
	expected_account_revision: i64,
	build_response: F,
}
impl<F> CodexAccountSwitch<'_, F> {
	fn confirm_source(
		&self,
		version: &SharedCodexAuthVersion,
		source: CodexSwitchSource,
	) -> Result<Option<CodexSwitchSourceAccount>, CodexAccountSwitchFailure> {
		match source {
			CodexSwitchSource::External(source_label) => {
				let evidence = (
					"decodex/replace-shared-login/2",
					self.account_id.as_str(),
					self.expected_account_revision,
					version,
				);
				let confirmation = BlobHash::digest(
					&serde_json::to_vec(&evidence)
						.expect("sign-in confirmation evidence is serializable"),
				)
				.to_hex();

				match self.replace_shared_login {
					None => Err(CodexAccountSwitchFailure::ReplaceSharedLogin {
						source_label,
						confirmation,
					}),
					Some(expected) if expected == confirmation => Ok(None),
					Some(_) => Err(CodexAccountSwitchFailure::Lifecycle(
						AccountLifecycleError::AuthFileChanged,
					)),
				}
			},
			_ if self.replace_shared_login.is_some() =>
				Err(CodexAccountSwitchFailure::Lifecycle(AccountLifecycleError::AuthFileChanged)),
			CodexSwitchSource::NoChatgptLogin => Ok(None),
			CodexSwitchSource::Enrolled(source) => Ok(Some(source)),
		}
	}
}

struct CodexSwitchSourceAccount {
	account_id: AccountId,
	credential: Box<ImportedCredential>,
}

struct ReauthenticationCommandInput<'a> {
	operation_id: AccountOperationId,
	account_id: &'a AccountId,
	expected_account_revision: i64,
	recovery_operation_id: Option<&'a AccountOperationId>,
	source_descriptor: &'a str,
	account: &'a AccountRecord,
}

/// Credential-negative readback of the normal shared Codex auth projection.
pub(crate) enum CodexAuthProjectionInspection {
	Current { account_id: AccountId, account_revision: i64, projection_digest: String },
	Unmanaged,
	Unavailable,
}

/// Closed failure passed to the switch publication builder before its receipt commits.
pub(crate) enum CodexAccountSwitchFailure {
	ReplaceSharedLogin { source_label: String, confirmation: String },
	Lifecycle(AccountLifecycleError),
}

/// Provider refresh result classification without response bodies or tokens.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CredentialRefreshError {
	/// A live or uncertain Codex owner may still hold the same refresh-token family.
	OwnerBusy,
	/// The provider adapter could not complete before an effect.
	Unavailable,
	/// The provider rejected the refresh request.
	Rejected,
	/// The provider effect outcome cannot be proved.
	Ambiguous,
}
impl Error for CredentialRefreshError {}

impl Display for CredentialRefreshError {
	fn fmt(&self, formatter: &mut Formatter<'_>) -> std::fmt::Result {
		formatter.write_str(match self {
			Self::OwnerBusy => "shared Codex auth owner is still active",
			Self::Unavailable => "credential refresh adapter unavailable",
			Self::Rejected => "credential refresh rejected",
			Self::Ambiguous => "credential refresh outcome ambiguous",
		})
	}
}

/// Explicit action accepted for one unsettled credential operation.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AccountManualRecoveryAction {
	/// Re-read exact account and credential state and settle only proved effects.
	ReconcileExactStoreState,
	/// Cancel only when the external effect is proved absent.
	CancelBeforeEffect,
}

/// Closed disposition of one explicit manual recovery request.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AccountManualRecoveryOutcome {
	/// The exact external effect was proved and committed.
	Committed,
	/// The operation was proved effect-free and cancelled.
	Cancelled,
	/// Exact state still requires operator recovery.
	StillRequiresRecovery,
}

/// Closed Account Service failure. No variant contains credential material.
#[derive(Debug)]
pub enum AccountLifecycleError {
	/// Durable account authority failed.
	Persistence(StoreError),
	/// The exact host credential store operation failed.
	CredentialStore(CredentialStoreError),
	/// The provider refresh adapter failed.
	Refresh(CredentialRefreshError),
	/// The product store rejected a finite lifecycle transition.
	OperationRejected(AccountLifecycleRejection),
	/// A derived lifecycle gate is not ready.
	NotReady(AccountLifecycleReadiness),
	/// Administrative disablement blocks new work.
	AccountDisabled,
	/// The requested account does not exist.
	AccountMissing,
	/// The account has no current credential binding.
	CredentialAbsent,
	/// Provider identities do not agree.
	ProviderMismatch,
	/// Account revision or credential binding changed.
	StaleAccount,
	/// The requested operation conflicts with its finite state machine.
	InvalidOperation,
	/// The in-process single-writer coordinator is unavailable.
	CoordinatorUnavailable,
	/// Credential import input is unsafe or malformed.
	CredentialImport,
	/// Official Codex or ChatGPT is running.
	CodexIsRunning,
	/// The shared auth file cannot be read safely.
	AuthFileUnreadable,
	/// The current shared login is not in the account pool.
	AuthSourceAccountUnknown,

	/// The current shared credential could not be reconciled with the saved account.
	AuthCredentialConflict,
	/// The shared auth source changed before projection.
	AuthFileChanged,
	/// Atomic shared auth replacement failed.
	AuthWriteFailed,
	/// Exact shared auth readback did not match.
	AuthReadbackMismatch,
}
impl Error for AccountLifecycleError {}

impl Display for AccountLifecycleError {
	fn fmt(&self, formatter: &mut Formatter<'_>) -> std::fmt::Result {
		formatter.write_str(match self {
			Self::Persistence(_) => "account persistence unavailable",
			Self::CredentialStore(_) => "host credential store operation failed",
			Self::Refresh(_) => "provider credential refresh failed",
			Self::OperationRejected(_) => "account lifecycle operation rejected",
			Self::NotReady(_) => "account lifecycle is not ready",
			Self::AccountDisabled => "account is administratively disabled",
			Self::AccountMissing => "account not found",
			Self::CredentialAbsent => "account credential binding absent",
			Self::ProviderMismatch => "account provider mismatch",
			Self::StaleAccount => "account binding changed",
			Self::InvalidOperation => "account lifecycle operation invalid",
			Self::CoordinatorUnavailable => "account lifecycle coordinator unavailable",
			Self::CredentialImport => "account credential source unavailable",
			Self::CodexIsRunning => "Codex or ChatGPT is running",
			Self::AuthFileUnreadable => "shared auth file is unreadable",
			Self::AuthSourceAccountUnknown => "shared login account is not enrolled",
			Self::AuthCredentialConflict => "shared and saved credentials could not be reconciled",
			Self::AuthFileChanged => "shared auth file changed",
			Self::AuthWriteFailed => "shared auth file write failed",
			Self::AuthReadbackMismatch => "shared auth file readback mismatch",
		})
	}
}

impl From<StoreError> for AccountLifecycleError {
	fn from(value: StoreError) -> Self {
		Self::Persistence(value)
	}
}

impl From<CredentialStoreError> for AccountLifecycleError {
	fn from(value: CredentialStoreError) -> Self {
		Self::CredentialStore(value)
	}
}

impl From<CredentialImportError> for AccountLifecycleError {
	fn from(_value: CredentialImportError) -> Self {
		Self::CredentialImport
	}
}

enum CodexSwitchSource {
	NoChatgptLogin,
	Enrolled(CodexSwitchSourceAccount),
	External(String),
}

#[allow(clippy::large_enum_variant)] // The secret-bearing result is matched immediately and remains zeroizing in one owner.
enum RefreshResolution {
	Rotate { refreshed: CredentialRefreshResult, projected_source: Option<SharedCodexAuthVersion> },
	Current,
}

enum SharedRefreshConvergence {
	Current,
	Previous(SharedCodexAuthVersion),
	Winner(CredentialRefreshResult),
	Unrelated,
	Conflict,
}

#[derive(Clone, Copy)]
enum SharedFamilyRefreshPolicy {
	Guard,
	Observation,
	ProvedInactive,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum ReauthenticationReplayDisposition {
	Complete,
	Cancel,
	Recover,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum PreparedRefreshReconciliation {
	StoreApplied,
	NotApplied,
	RecoveryRequired,
}

enum SharedAuthProjectionError {
	Rejected(AccountLifecycleError),
	OutcomeUnknown,
}

enum ReconciliationDisposition {
	Committed,
	Cancelled,
	Manual,
}

pub(crate) fn stable_account_alias(provider: &ProviderIdentity) -> String {
	decodex_core::account_alias_candidate(provider, 0)
}

#[cfg(all(feature = "process-acceptance-fixture", debug_assertions))]
pub(crate) fn process_acceptance_fixture_endpoint() -> Option<String> {
	std::env::var_os(PROCESS_TEST_REFRESH_ENDPOINT_ENV)
		.and_then(|value| value.into_string().ok())
		.filter(|endpoint| oauth::process_test_refresh_endpoint_is_safe(endpoint))
}

pub(crate) fn rejected_refresh_recovery(account: &AccountRecord) -> Option<&AccountOperationId> {
	if account.tombstoned {
		return None;
	}

	account
		.unsettled_operation
		.as_ref()
		.filter(|operation| {
			operation.kind == AccountOperationKind::Refresh
				&& operation.phase == AccountOperationPhase::RecoveryRequired
				&& matches!(
					operation.recovery_code.as_deref(),
					Some("provider_refresh_rejected" | "provider_access_rejected_after_refresh")
				)
		})
		.map(|operation| &operation.operation_id)
}

pub(crate) fn account_quota_exhausted(account: &AccountRecord, now: i64) -> bool {
	match ordinary_request_permission(account, now) {
		Ok(Some(allowed)) => return !allowed,
		Err(_) => return false,
		Ok(None) => {},
	}

	[&account.five_hour_quota, &account.seven_day_quota].iter().any(|window| {
		window
			.current()
			.is_some_and(|fact| fact.used_percent >= 100 && fact.resets_at_unix_micros > now)
	})
}

pub(crate) fn account_quota_observed_after(account: &AccountRecord, after: i64, now: i64) -> bool {
	if ordinary_request_permission(account, now).is_err() {
		return false;
	}

	if let Some(observation) = account.usage_observation
		&& observation
			.conditions
			.ordinary_requests_allowed(observation.ordinary_usage_allowed)
			.is_some()
	{
		return observation.observed_at_unix_micros > after;
	}

	[&account.five_hour_quota, &account.seven_day_quota].iter().all(|window| {
		window.observed_at_unix_micros.is_some_and(|at| at > after && at <= now)
			&& matches!(
				window.disposition,
				AccountQuotaDisposition::Current(_) | AccountQuotaDisposition::NotApplicable
			)
	})
}

fn quota_users_match(account: &str, id: Option<&str>, access: &str) -> bool {
	let Some(user) = id.and_then(|token| account_import::usage_user_id(token, account)) else {
		return false;
	};

	account_import::usage_user_id(access, account).as_ref() == Some(&user)
}

fn codex_auth_projection_digest(account: &AccountRecord, binding: &CredentialBinding) -> String {
	let digest = Sha256::new()
		.chain_update(CODEX_AUTH_PROJECTION_DOMAIN)
		.chain_update(account.account_id.as_str().as_bytes())
		.chain_update(b"\0")
		.chain_update((account.revision as u64).to_be_bytes())
		.chain_update(binding.version.get().to_be_bytes())
		.chain_update(binding.fingerprint.as_str().as_bytes())
		.finalize();
	let mut encoded = String::with_capacity(64);

	for byte in digest {
		write!(&mut encoded, "{byte:02x}").expect("writing to a String cannot fail");
	}

	encoded
}

fn refresh_journal_operation_id(
	account_id: &AccountId,
) -> Result<AccountOperationId, AccountLifecycleError> {
	static SEQUENCE: AtomicU64 = AtomicU64::new(0);

	let now = current_unix_micros()?;
	let digest = Sha256::new()
		.chain_update(b"decodex/credential-refresh-journal/v1\0")
		.chain_update(now.to_be_bytes())
		.chain_update(SEQUENCE.fetch_add(1, Ordering::Relaxed).to_be_bytes())
		.chain_update(b"\0")
		.chain_update(account_id.as_str().as_bytes())
		.finalize();

	operation_id_from_digest(&digest)
}

fn shared_auth_import_operation_id(
	account_id: &AccountId,
	current: &CredentialBinding,
	bundle: &CredentialSecretBundle,
) -> Result<AccountOperationId, AccountLifecycleError> {
	let digest = Sha256::new()
		.chain_update(SHARED_AUTH_IMPORT_OPERATION_DOMAIN)
		.chain_update(account_id.as_str().as_bytes())
		.chain_update(b"\0")
		.chain_update(current.fingerprint.as_str().as_bytes())
		.chain_update(b"\0")
		.chain_update(bundle.access_token().as_bytes())
		.chain_update(b"\0")
		.chain_update(
			bundle.refresh_token().ok_or(AccountLifecycleError::InvalidOperation)?.as_bytes(),
		)
		.chain_update(b"\0")
		.chain_update(bundle.id_token().unwrap_or_default().as_bytes())
		.chain_update(b"\0")
		.chain_update(
			bundle
				.access_token_expires_at_unix_micros()
				.ok_or(AccountLifecycleError::InvalidOperation)?
				.to_be_bytes(),
		)
		.finalize();

	operation_id_from_digest(&digest)
}

fn operation_id_from_digest(digest: &[u8]) -> Result<AccountOperationId, AccountLifecycleError> {
	let mut bytes = [0_u8; 16];

	bytes.copy_from_slice(&digest[..16]);

	bytes[6] = (bytes[6] & 0x0f) | 0x50;
	bytes[8] = (bytes[8] & 0x3f) | 0x80;

	AccountOperationId::new(format!(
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
	.map_err(|_| AccountLifecycleError::InvalidOperation)
}

fn ordinary_request_permission(
	account: &AccountRecord,
	now: i64,
) -> Result<Option<bool>, AccountSelectionRecovery> {
	let allowed = if let Some(observation) = account.usage_observation {
		if observation.account_revision != account.revision
			|| observation.observed_at_unix_micros <= 0
			|| observation.observed_at_unix_micros > now
			|| now.saturating_sub(observation.observed_at_unix_micros)
				> MAX_USAGE_OBSERVATION_AGE_MICROS
		{
			return Err(AccountSelectionRecovery::RefreshQuota);
		}

		observation.conditions.ordinary_requests_allowed(observation.ordinary_usage_allowed)
	} else {
		None
	};

	Ok(allowed)
}

fn quota_selection_score(
	account: &AccountRecord,
	now: i64,
) -> Result<(u8, u8), AccountSelectionRecovery> {
	let allowed = ordinary_request_permission(account, now)?;

	if allowed == Some(false) {
		return Err(AccountSelectionRecovery::RefreshQuota);
	}
	if allowed == Some(true) {
		// Authoritative permission can outlive a displayed window or accompany credits-only
		// accounts. Missing utilization ranks last; it must not veto known permission.
		let five = match account.five_hour_quota.disposition {
			AccountQuotaDisposition::NotApplicable => 0,
			_ => account.five_hour_quota.current().map_or(100, |fact| fact.used_percent),
		};
		let seven = account.seven_day_quota.current().map_or(100, |fact| fact.used_percent);

		return Ok((five.max(seven), five));
	}

	// All callers use the store's fresh AccountRecord projection: expired absence
	// is returned as Unknown, just as expired numerical facts are returned as Stale.
	let seven = account
		.seven_day_quota
		.current()
		.filter(|fact| fact.resets_at_unix_micros > now)
		.ok_or(AccountSelectionRecovery::RefreshQuota)?;
	let five = match account.five_hour_quota.disposition {
		AccountQuotaDisposition::Current(fact) if fact.resets_at_unix_micros > now => Some(fact),
		AccountQuotaDisposition::NotApplicable
			if account
				.five_hour_quota
				.observed_at_unix_micros
				.is_some_and(|at| at > 0 && at <= now) =>
			None,
		_ => return Err(AccountSelectionRecovery::RefreshQuota),
	};

	if seven.used_percent >= 100 || five.is_some_and(|fact| fact.used_percent >= 100) {
		return Err(AccountSelectionRecovery::RefreshQuota);
	}

	// An absent limit has no utilization to rank; weekly utilization still counts.
	let five_usage = five.map_or(0, |fact| fact.used_percent);

	Ok((five_usage.max(seven.used_percent), five_usage))
}

const fn refresh_owner_is_busy(
	policy: SharedFamilyRefreshPolicy,
	has_projected_source: bool,
	independently_owned_observation: bool,
	liveness: CodexLiveness,
) -> bool {
	if has_projected_source {
		return false;
	}

	match policy {
		SharedFamilyRefreshPolicy::Observation => !independently_owned_observation,
		SharedFamilyRefreshPolicy::Guard => matches!(liveness, CodexLiveness::MayBeRunning),
		SharedFamilyRefreshPolicy::ProvedInactive => false,
	}
}

fn account_lock_for(
	locks: &std::sync::Mutex<HashMap<AccountId, Arc<tokio::sync::Mutex<()>>>>,
	account_id: &AccountId,
) -> Result<Arc<tokio::sync::Mutex<()>>, AccountLifecycleError> {
	let mut locks = locks.lock().map_err(|_| AccountLifecycleError::CoordinatorUnavailable)?;

	Ok(Arc::clone(
		locks.entry(account_id.clone()).or_insert_with(|| Arc::new(tokio::sync::Mutex::new(()))),
	))
}

fn projection(
	binding: &CredentialBinding,
	bundle: &CredentialSecretBundle,
) -> ChatgptTokenProjection {
	ChatgptTokenProjection {
		access_token: bundle.access_token().to_owned(),
		provider_account_id: binding.provider.account_id().to_owned(),
		plan_type: bundle.plan_type().map(str::to_owned),
		binding: binding.clone(),
	}
}

fn callback_uses_current_successor(
	account_revision: i64,
	initial: &ProcessGenerationAccountBinding,
	last_projected: &CredentialBinding,
	current: &CredentialBinding,
) -> Result<bool, AccountLifecycleError> {
	if initial.credential.provider != current.provider
		|| last_projected.provider != current.provider
	{
		return Err(AccountLifecycleError::ProviderMismatch);
	}
	if account_revision < initial.account_revision
		|| last_projected.version.get() < initial.credential.version.get()
		|| current.version.get() < last_projected.version.get()
		|| (current.version == last_projected.version && current != last_projected)
	{
		return Err(AccountLifecycleError::StaleAccount);
	}

	Ok(current != last_projected)
}

fn current_unix_micros() -> Result<i64, AccountLifecycleError> {
	SystemTime::now()
		.duration_since(UNIX_EPOCH)
		.ok()
		.and_then(|duration| i64::try_from(duration.as_micros()).ok())
		.ok_or(AccountLifecycleError::InvalidOperation)
}

fn access_token_needs_refresh(
	expires_at_unix_micros: Option<i64>,
	now_unix_micros: i64,
	minimum_validity: Duration,
) -> Result<bool, AccountLifecycleError> {
	let minimum_validity_micros = i64::try_from(minimum_validity.as_micros())
		.map_err(|_| AccountLifecycleError::InvalidOperation)?;
	let required_until = now_unix_micros
		.checked_add(minimum_validity_micros)
		.ok_or(AccountLifecycleError::InvalidOperation)?;

	Ok(expires_at_unix_micros.is_some_and(|expiry| expiry <= required_until))
}

fn require_refreshed_access_token_for_observation(
	expires_at_unix_micros: Option<i64>,
	now_unix_micros: i64,
	minimum_validity: Duration,
) -> Result<(), AccountLifecycleError> {
	if access_token_needs_refresh(expires_at_unix_micros, now_unix_micros, minimum_validity)? {
		return Err(AccountLifecycleError::Refresh(CredentialRefreshError::Unavailable));
	}

	Ok(())
}

fn refreshed_credential_target(
	current: &CredentialBinding,
	account_id: &AccountId,
	operation_id: &AccountOperationId,
	refreshed: &CredentialRefreshResult,
) -> Result<CredentialBinding, AccountLifecycleError> {
	if refreshed.returned_provider != current.provider {
		return Err(AccountLifecycleError::ProviderMismatch);
	}

	let version =
		current.version.successor().map_err(|_| AccountLifecycleError::InvalidOperation)?;

	refreshed
		.bundle
		.binding_for(account_id, operation_id, version, &refreshed.returned_provider)
		.map_err(Into::into)
}

fn reauthentication_current(
	account: &AccountRecord,
	expected_account_revision: i64,
) -> Result<CredentialBinding, AccountLifecycleError> {
	if account.revision != expected_account_revision {
		return Err(AccountLifecycleError::StaleAccount);
	}

	account.credential.clone().ok_or(AccountLifecycleError::CredentialAbsent)
}

fn reauthentication_target(
	current: &CredentialBinding,
	current_bundle: &CredentialSecretBundle,
	account_id: &AccountId,
	operation_id: &AccountOperationId,
	imported: &ImportedCredential,
) -> Result<CredentialBinding, AccountLifecycleError> {
	if imported.provider != current.provider
		|| !account_import::matches_credential_user(
			current.provider.account_id(),
			current_bundle,
			&imported.bundle,
		) {
		return Err(AccountLifecycleError::ProviderMismatch);
	}

	imported
		.bundle
		.binding_for(
			account_id,
			operation_id,
			current.version.successor().map_err(|_| AccountLifecycleError::InvalidOperation)?,
			&imported.provider,
		)
		.map_err(Into::into)
}

const fn resolve_reauthentication_store_effect(
	rotation: Result<(), CredentialStoreError>,
	target_is_exact: bool,
) -> Result<(), CredentialStoreError> {
	match rotation {
		Ok(()) => Ok(()),
		Err(_) if target_is_exact => Ok(()),
		Err(error) => Err(error),
	}
}

fn bundle_matches_binding(
	account_id: &AccountId,
	binding: &CredentialBinding,
	bundle: &CredentialSecretBundle,
) -> bool {
	bundle
		.binding_for(account_id, &binding.writer_operation_id, binding.version, &binding.provider)
		.is_ok_and(|derived| derived == *binding)
}

fn classify_shared_refresh_convergence(
	account_id: &AccountId,
	expected: &CredentialBinding,
	target: &CredentialBinding,
	target_bundle: &CredentialSecretBundle,
	snapshot: SharedCodexAuthSnapshot,
	now_unix_micros: i64,
) -> SharedRefreshConvergence {
	let SharedCodexAuthSnapshot::Managed { version, credential } = snapshot else {
		return SharedRefreshConvergence::Unrelated;
	};

	if credential.provider != target.provider {
		return SharedRefreshConvergence::Unrelated;
	}
	if bundle_matches_binding(account_id, target, &credential.bundle) {
		return SharedRefreshConvergence::Current;
	}
	if bundle_matches_binding(account_id, expected, &credential.bundle) {
		// Older journal entries can predate the user check at rotation. Do not
		// mirror one user's successor over another user's shared credential.
		if !account_import::matches_credential_user(
			target.provider.account_id(),
			&credential.bundle,
			target_bundle,
		) {
			return SharedRefreshConvergence::Conflict;
		}

		return SharedRefreshConvergence::Previous(version);
	}
	if different_credential_users(target.provider.account_id(), target_bundle, &credential.bundle) {
		return SharedRefreshConvergence::Unrelated;
	}

	matching_shared_refresh(target, target_bundle, now_unix_micros, Ok(*credential))
		.map_or(SharedRefreshConvergence::Conflict, SharedRefreshConvergence::Winner)
}

// Missing or inconsistent subject claims cannot prove that a grant has a separate owner.
fn different_credential_users(
	workspace: &str,
	first: &CredentialSecretBundle,
	second: &CredentialSecretBundle,
) -> bool {
	matches!(
		(
			account_import::credential_user(workspace, first),
			account_import::credential_user(workspace, second),
		),
		(Ok(Some(first)), Ok(Some(second))) if first != second
	)
}

fn matching_shared_refresh(
	current: &CredentialBinding,
	current_bundle: &CredentialSecretBundle,
	now_unix_micros: i64,
	shared: Result<ImportedCredential, CredentialImportError>,
) -> Option<CredentialRefreshResult> {
	match shared {
		Ok(imported)
			if imported.provider == current.provider
				&& !current_bundle.is_personal_access_token()
				&& imported
					.bundle
					.access_token_expires_at_unix_micros()
					.is_some_and(|expiry| expiry > now_unix_micros)
				&& imported.bundle.access_token_expires_at_unix_micros()
					>= current_bundle.access_token_expires_at_unix_micros()
				&& !same_refresh_bundle(current_bundle, &imported.bundle)
				&& account_import::matches_credential_user(
					current.provider.account_id(),
					current_bundle,
					&imported.bundle,
				) =>
			Some(CredentialRefreshResult {
				returned_provider: imported.provider,
				bundle: imported.bundle,
			}),
		Ok(_) | Err(_) => None,
	}
}

fn recover_failed_refresh_from_shared(
	error: CredentialRefreshError,
	current: &CredentialBinding,
	current_bundle: &CredentialSecretBundle,
	now_unix_micros: i64,
	shared: Result<ImportedCredential, CredentialImportError>,
) -> Result<CredentialRefreshResult, CredentialRefreshError> {
	matching_shared_refresh(current, current_bundle, now_unix_micros, shared).ok_or(error)
}

fn same_refresh_bundle(first: &CredentialSecretBundle, second: &CredentialSecretBundle) -> bool {
	first.access_token() == second.access_token()
		&& first.native_login == second.native_login
		&& first.refresh_token() == second.refresh_token()
		&& first.id_token() == second.id_token()
		&& first.plan_type() == second.plan_type()
		&& first.provider_email() == second.provider_email()
		&& first.token_type() == second.token_type()
		&& first.personal_access_token_user_id() == second.personal_access_token_user_id()
		&& first.access_token_expires_at_unix_micros()
			== second.access_token_expires_at_unix_micros()
}

fn classify_prepared_refresh_reconciliation<F>(
	expected: Option<&CredentialBinding>,
	target: Option<&CredentialBinding>,
	mut read_exact: F,
) -> PreparedRefreshReconciliation
where
	F: FnMut(&CredentialBinding) -> Result<(), CredentialStoreError>,
{
	// Ordinary refresh reaches ProviderEffectPending before it records a target. A target-backed
	// Prepared refresh is reauthentication and can have completed its store CAS before a crash.
	let Some(target) = target else {
		return PreparedRefreshReconciliation::NotApplied;
	};

	match read_exact(target) {
		Ok(()) => PreparedRefreshReconciliation::StoreApplied,
		Err(CredentialStoreError::Unavailable) => PreparedRefreshReconciliation::RecoveryRequired,
		Err(_) => match expected {
			Some(expected) if read_exact(expected).is_ok() =>
				PreparedRefreshReconciliation::NotApplied,
			Some(_) | None => PreparedRefreshReconciliation::RecoveryRequired,
		},
	}
}

fn classify_reauthentication_replay<F>(
	phase: AccountOperationPhase,
	expected: Option<&CredentialBinding>,
	target: Option<&CredentialBinding>,
	mut read_exact: F,
) -> ReauthenticationReplayDisposition
where
	F: FnMut(&CredentialBinding) -> Result<(), CredentialStoreError>,
{
	match phase {
		AccountOperationPhase::Committed | AccountOperationPhase::StoreApplied =>
			ReauthenticationReplayDisposition::Complete,
		AccountOperationPhase::Cancelled => ReauthenticationReplayDisposition::Cancel,
		AccountOperationPhase::Prepared => {
			match classify_prepared_refresh_reconciliation(expected, target, read_exact) {
				PreparedRefreshReconciliation::StoreApplied =>
					ReauthenticationReplayDisposition::Complete,
				PreparedRefreshReconciliation::NotApplied =>
					ReauthenticationReplayDisposition::Cancel,
				PreparedRefreshReconciliation::RecoveryRequired =>
					ReauthenticationReplayDisposition::Recover,
			}
		},
		AccountOperationPhase::ProviderEffectPending | AccountOperationPhase::RecoveryRequired =>
			if target.is_some_and(|target| read_exact(target).is_ok()) {
				ReauthenticationReplayDisposition::Complete
			} else {
				ReauthenticationReplayDisposition::Recover
			},
	}
}

fn shared_auth_matches(
	binding: &CredentialBinding,
	stored: &StoredCredential,
	snapshot: &SharedCodexAuthSnapshot,
) -> bool {
	match snapshot {
		SharedCodexAuthSnapshot::Managed { credential, .. } =>
			binding.provider == credential.provider
				&& same_refresh_bundle(stored.bundle(), &credential.bundle),
		SharedCodexAuthSnapshot::PersonalAccessToken { token, .. } =>
			stored.bundle().is_personal_access_token()
				&& stored.bundle().access_token() == token.as_str(),
		SharedCodexAuthSnapshot::Unmanaged { .. } => false,
	}
}

fn projection_binding(
	account: &AccountRecord,
	expected_revision: i64,
) -> Result<&CredentialBinding, AccountLifecycleError> {
	if expected_revision <= 0 || account.revision != expected_revision {
		return Err(AccountLifecycleError::StaleAccount);
	}
	if account.tombstoned {
		return Err(AccountLifecycleError::NotReady(AccountLifecycleReadiness::Tombstoned));
	}
	if account.unsettled_operation.is_some() {
		return Err(AccountLifecycleError::NotReady(AccountLifecycleReadiness::OperationUnsettled));
	}
	if !matches!(
		account.lifecycle_readiness,
		AccountLifecycleReadiness::Ready | AccountLifecycleReadiness::CallbackCapabilityUnready
	) {
		return Err(AccountLifecycleError::NotReady(account.lifecycle_readiness));
	}

	account.credential.as_ref().ok_or(AccountLifecycleError::CredentialAbsent)
}

const fn projection_error(error: CodexAuthProjectionError) -> AccountLifecycleError {
	match error {
		CodexAuthProjectionError::UnsafePath | CodexAuthProjectionError::Unavailable =>
			AccountLifecycleError::AuthFileUnreadable,
		CodexAuthProjectionError::InvalidCredential => AccountLifecycleError::CredentialImport,
		CodexAuthProjectionError::MissingIdentityToken => AccountLifecycleError::CredentialAbsent,
		CodexAuthProjectionError::SourceChanged => AccountLifecycleError::AuthFileChanged,
		CodexAuthProjectionError::OutcomeUnknown => AccountLifecycleError::AuthWriteFailed,
	}
}

fn accepted_phase(
	outcome: AccountLifecycleMutationOutcome,
) -> Result<AccountOperationPhase, AccountLifecycleError> {
	match outcome {
		AccountLifecycleMutationOutcome::Applied(mutation)
		| AccountLifecycleMutationOutcome::Replayed(mutation) => Ok(mutation.phase),
		AccountLifecycleMutationOutcome::Rejected { rejection, .. } =>
			Err(AccountLifecycleError::OperationRejected(rejection)),
	}
}

const fn store_effect_may_be_ambiguous(error: CredentialStoreError) -> bool {
	matches!(error, CredentialStoreError::Unavailable)
}

const fn store_error_observation(
	error: CredentialStoreError,
) -> (AccountStoreObservation, AccountLifecycleReadiness) {
	match error {
		CredentialStoreError::Unavailable =>
			(AccountStoreObservation::Unavailable, AccountLifecycleReadiness::StoreUnavailable),
		CredentialStoreError::ProviderMismatch =>
			(AccountStoreObservation::ProviderMismatch, AccountLifecycleReadiness::ProviderMismatch),
		CredentialStoreError::NotFound =>
			(AccountStoreObservation::Missing, AccountLifecycleReadiness::StoreMismatch),
		_ => (AccountStoreObservation::Mismatch, AccountLifecycleReadiness::StoreMismatch),
	}
}

#[cfg(test)]
mod tests {
	mod credential_identity;
	mod plan_scope;
	mod startup_cache;

	use std::{
		collections::HashMap,
		fs,
		io::{Read as _, Write as _},
		net::TcpListener,
		os::unix::fs::PermissionsExt as _,
		path::{Path, PathBuf},
		sync::{
			Arc,
			atomic::{AtomicUsize, Ordering},
		},
		thread,
		time::Duration,
	};

	use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
	use reqwest::blocking::{self, Response};
	use serde_json::Value;
	use tempfile::TempDir;
	use tokio::{sync::watch, time};
	use zeroize::Zeroizing;

	#[cfg(not(all(feature = "process-acceptance-fixture", debug_assertions)))]
	use crate::account_service::REFRESH_ENDPOINT;
	use crate::{
		account_observation::AccountObservationService,
		account_service::{
			self, AccountLifecycleError, AccountService, CodexAuthProjectionError,
			CredentialImportError, CredentialRefreshError, CredentialRefreshPort,
			CredentialRefreshResult, CredentialSecretBundle, CredentialStoreError,
			HostCredentialStore, ImportedCredential, PROVIDER_REFRESH_OUTCOME_UNKNOWN,
			PreparedRefreshReconciliation, ReauthenticationReplayDisposition, RefreshResponse,
			deferred_switch::{self},
		},
		auth_projection::{
			SharedCodexAuthFileStamp, SharedCodexAuthSnapshot, SharedCodexAuthVersion,
		},
		conversation,
		host_credentials::SqliteCredentialStore,
		shared_auth_coordinator::{
			CodexLiveness, CodexLivenessObservation, CodexLivenessPort, SharedAuthCoordinator,
			SharedAuthFilePort, StableSharedAuthRead,
		},
	};
	use decodex_codex::AccountApiUsage;
	use decodex_core::{
		AccountId, AccountLifecycleReadiness, AccountOperationId, AccountOperationKind,
		AccountOperationPhase, AccountProvider, AccountQuotaDisposition,
		AccountQuotaObservationError, AccountQuotaWindow, AccountQuotaWindowObservation,
		AccountRecord, AccountSelectionRecovery, AccountState, AccountUsageObservation,
		CredentialBinding, CredentialFingerprint, CredentialStoreSchemaVersion, CredentialVersion,
		DecodexRoot, ProcessBootIdentity, ProcessControlKind, ProcessExecutionAuthorization,
		ProcessExecutionEpochId, ProcessGenerationAccountBinding, ProcessGenerationId,
		ProcessGenerationIntent, ProcessIsolationKind, ProcessRunnerIdentity, ProviderIdentity,
	};
	use decodex_database::{
		AccountCommandKind, AccountCommandReceiptClaim, AccountLifecycleMutationOutcome,
		AccountOperationPreparation, AgentDispatchState, AgentWorkItem, AgentWorkKind,
		AgentWorkStatus, CommandIdentity, SqliteStore,
	};
	use decodex_protocol::{
		AccountCommandRejectionDto, AccountRecoveryAction, AccountRecoveryDestination,
		AccountRecoveryPreparation, DeferredCodexAccountSwitchState, EntityId, EntityRevision,
		IdempotencyKey, ServerId,
	};

	type ObservationFixture =
		(tempfile::TempDir, SqliteStore, AccountService, AccountId, Arc<RefreshRaceSharedAuthFile>);

	const OBSERVED_AT_MICROS: i64 = 1_000_000;

	struct UnusedCredentialRefresher;

	struct OneRefresh(
		std::sync::Mutex<Option<Result<CredentialRefreshResult, CredentialRefreshError>>>,
	);

	struct FixedLiveness(CodexLiveness);

	struct RefreshRaceState {
		provider: ProviderIdentity,
		bundle: CredentialSecretBundle,
		sequence: u64,
		next_read_error: Option<CodexAuthProjectionError>,
		winner_on_project: Option<CredentialSecretBundle>,
	}

	struct RefreshRaceSharedAuthFile {
		state: std::sync::Mutex<RefreshRaceState>,
		project_attempts: AtomicUsize,
	}

	struct UnmanagedSharedAuthFile;

	impl CredentialRefreshPort for UnusedCredentialRefresher {
		fn refresh(
			&self,
			_current: &CredentialSecretBundle,
		) -> Result<CredentialRefreshResult, CredentialRefreshError> {
			panic!("verified reauthentication must not call the provider refresh adapter")
		}
	}

	impl CredentialRefreshPort for OneRefresh {
		fn refresh(
			&self,
			_current: &CredentialSecretBundle,
		) -> Result<CredentialRefreshResult, CredentialRefreshError> {
			self.0.lock().expect("refresh result").take().expect("one provider refresh")
		}
	}

	impl CodexLivenessPort for FixedLiveness {
		fn observe(&self) -> CodexLivenessObservation {
			CodexLivenessObservation::from_state(self.0)
		}
	}

	impl SharedAuthFilePort for UnmanagedSharedAuthFile {
		fn stamp(&self) -> Result<SharedCodexAuthFileStamp, CodexAuthProjectionError> {
			Ok(SharedCodexAuthFileStamp::Absent)
		}

		fn read(
			&self,
			expected: &SharedCodexAuthFileStamp,
		) -> Result<SharedCodexAuthSnapshot, CodexAuthProjectionError> {
			if expected != &SharedCodexAuthFileStamp::Absent {
				return Err(CodexAuthProjectionError::SourceChanged);
			}

			Ok(SharedCodexAuthSnapshot::Unmanaged {
				version: SharedCodexAuthVersion {
					stamp: SharedCodexAuthFileStamp::Absent,
					sha256: None,
				},
			})
		}

		fn project(
			&self,
			_bundle: &CredentialSecretBundle,
			_provider_account_id: &str,
			_expected: &SharedCodexAuthVersion,
		) -> Result<(), CodexAuthProjectionError> {
			panic!("independent observation must not project shared auth")
		}
	}

	impl RefreshRaceSharedAuthFile {
		fn new(provider_account_id: &str, bundle: CredentialSecretBundle) -> Self {
			Self {
				state: std::sync::Mutex::new(RefreshRaceState {
					provider: ProviderIdentity::new(AccountProvider::Chatgpt, provider_account_id)
						.expect("provider identity"),
					bundle,
					sequence: 1,
					next_read_error: None,
					winner_on_project: None,
				}),
				project_attempts: AtomicUsize::new(0),
			}
		}

		fn version(sequence: u64) -> SharedCodexAuthVersion {
			SharedCodexAuthVersion {
				stamp: SharedCodexAuthFileStamp::Present {
					device: 41,
					inode: 42,
					length: sequence,
					modified_seconds: 43,
					modified_nanoseconds: i64::try_from(sequence).expect("test sequence fits i64"),
				},
				sha256: Some([u8::try_from(sequence).expect("test sequence fits u8"); 32]),
			}
		}

		fn current_tokens(&self) -> (String, String) {
			let state = self.state.lock().expect("shared auth state");

			(
				state.bundle.access_token().to_owned(),
				state.bundle.refresh_token().expect("OAuth fixture").to_owned(),
			)
		}
	}

	impl SharedAuthFilePort for RefreshRaceSharedAuthFile {
		fn stamp(&self) -> Result<SharedCodexAuthFileStamp, CodexAuthProjectionError> {
			let state = self.state.lock().map_err(|_| CodexAuthProjectionError::Unavailable)?;

			Ok(Self::version(state.sequence).stamp)
		}

		fn read(
			&self,
			expected: &SharedCodexAuthFileStamp,
		) -> Result<SharedCodexAuthSnapshot, CodexAuthProjectionError> {
			let mut state = self.state.lock().map_err(|_| CodexAuthProjectionError::Unavailable)?;

			if let Some(error) = state.next_read_error.take() {
				return Err(error);
			}

			let version = Self::version(state.sequence);

			if &version.stamp != expected {
				return Err(CodexAuthProjectionError::SourceChanged);
			}
			if state.bundle.is_personal_access_token() {
				return Ok(SharedCodexAuthSnapshot::PersonalAccessToken {
					version,
					token: Zeroizing::new(state.bundle.access_token().to_owned()),
				});
			}

			Ok(SharedCodexAuthSnapshot::Managed {
				version,
				credential: Box::new(ImportedCredential {
					provider: state.provider.clone(),
					bundle: state.bundle.clone(),
				}),
			})
		}

		fn project(
			&self,
			bundle: &CredentialSecretBundle,
			provider_account_id: &str,
			expected: &SharedCodexAuthVersion,
		) -> Result<(), CodexAuthProjectionError> {
			let mut state = self.state.lock().map_err(|_| CodexAuthProjectionError::Unavailable)?;

			if expected != &Self::version(state.sequence) {
				return Err(CodexAuthProjectionError::SourceChanged);
			}

			let provider = ProviderIdentity::new(AccountProvider::Chatgpt, provider_account_id)
				.map_err(|_| CodexAuthProjectionError::InvalidCredential)?;

			self.project_attempts.fetch_add(1, Ordering::Relaxed);

			state.sequence += 1;

			if let Some(winner) = state.winner_on_project.take() {
				state.bundle = winner;

				return Err(CodexAuthProjectionError::SourceChanged);
			}

			state.provider = provider;
			state.bundle = bundle.clone();

			Ok(())
		}
	}

	pub(crate) async fn connected_quota_fixture()
	-> (TempDir, SqliteStore, Arc<AccountService>, AccountId, AccountId) {
		let directory = tempfile::tempdir().expect("isolated quota fixture");
		let root =
			DecodexRoot::new(directory.path().canonicalize().expect("fixture path")).expect("root");
		let store = SqliteStore::open(&root.paths()).expect("isolated store");
		let accounts = Arc::new(
			AccountService::new(
				store.clone(),
				Arc::new(SqliteCredentialStore::new(store.clone())),
				Arc::new(UnusedCredentialRefresher),
			)
			.with_shared_auth_coordinator(test_coordinator(
				Arc::new(UnmanagedSharedAuthFile),
				CodexLiveness::Quiescent,
			)),
		);
		let id = install_route_pat_account(&store, &accounts, 1).await;
		let other = install_route_pat_account(&store, &accounts, 2).await;

		(directory, store, accounts, id, other)
	}

	// Keep a newer credential available for both a live and a retiring process.
	pub(crate) async fn generation_with_successor(
		provider: &str,
		successor: &str,
		stopping: bool,
	) -> (TempDir, crate::account_launch::process::AccountBinding) {
		let refresh = CredentialRefreshResult {
			returned_provider: ProviderIdentity::new(AccountProvider::Chatgpt, provider).unwrap(),
			bundle: shared_bundle(provider, successor, i64::MAX),
		};
		let (directory, store, service, account_id, _) =
			observation_service_for_provider(Ok(refresh), 1, provider).await;
		let service = Arc::new(service.with_shared_auth_coordinator(test_coordinator(
			Arc::new(UnmanagedSharedAuthFile),
			CodexLiveness::Quiescent,
		)));
		let account = service.inspect(&account_id).await.unwrap().account;
		let (generation, initial) = prepare_refresh_process(&store, &account).await;

		mark_refresh_process_ready(&store, &generation).await;

		let binding = crate::account_launch::process::AccountBinding::shared_home_bound(
			account_id.clone(),
			initial.clone(),
			conversation::generation_refresh_callback(service.clone(), generation.clone()),
		)
		.unwrap();
		let rotated = service
			.refresh_for_process(
				AccountOperationId::generate().unwrap(),
				&account_id,
				(&generation, &initial),
				Some(provider),
				&initial.credential,
			)
			.await
			.unwrap();

		assert_eq!(rotated.binding().version.get(), 2);

		if stopping {
			assert!(matches!(
				store.mark_process_generation_stopping(&generation, 3).await.unwrap(),
				decodex_database::ProcessGenerationMutationOutcome::Applied(_)
			));
		}

		(directory, binding)
	}

	fn test_coordinator(
		file: Arc<dyn SharedAuthFilePort>,
		liveness: CodexLiveness,
	) -> Arc<SharedAuthCoordinator> {
		test_coordinator_with_liveness(file, Arc::new(FixedLiveness(liveness)))
	}

	fn test_coordinator_with_liveness(
		file: Arc<dyn SharedAuthFilePort>,
		liveness: Arc<dyn CodexLivenessPort>,
	) -> Arc<SharedAuthCoordinator> {
		Arc::new(SharedAuthCoordinator::with_ports(liveness, file))
	}

	#[test]
	fn only_successful_exact_readbacks_count_toward_a_stable_shared_sign_in() {
		let file = Arc::new(RefreshRaceSharedAuthFile::new("pat-provider-1", route_pat_bundle(1)));
		let auth = test_coordinator(file.clone(), CodexLiveness::Quiescent);

		file.state.lock().unwrap().next_read_error = Some(CodexAuthProjectionError::SourceChanged);

		assert!(auth.read_current_exact().is_err());
		assert!(matches!(auth.read_current_stable(), StableSharedAuthRead::Waiting));

		file.state.lock().unwrap().sequence += 1;

		assert!(auth.read_current_exact().is_ok());
		assert!(matches!(auth.read_current_stable(), StableSharedAuthRead::Ready(_)));

		// A later external change still needs two matching observations.
		file.state.lock().unwrap().sequence += 1;

		assert!(matches!(auth.read_current_stable(), StableSharedAuthRead::Waiting));
		assert!(matches!(auth.read_current_stable(), StableSharedAuthRead::Ready(_)));
	}

	#[test]
	fn quota_source_requires_the_same_account_and_user_in_both_oauth_tokens() {
		let token = |account: &str, user: &str| {
			let payload = URL_SAFE_NO_PAD.encode(
				serde_json::json!({
					"https://api.openai.com/auth": {"chatgpt_account_id":account, "chatgpt_user_id":user}
				})
				.to_string(),
			);

			format!("header.{payload}.signature")
		};
		let id = token("workspace", "user");
		let matches = |access: &str| super::quota_users_match("workspace", Some(&id), access);

		assert!(matches(&token("workspace", "user")));
		assert!(!matches(&token("workspace", "other")));
		assert!(!matches(&token("other", "user")));
		assert!(!matches("opaque"));
		assert!(!super::quota_users_match("workspace", None, &id));
	}

	#[test]
	fn observation_refreshes_only_when_the_access_token_cannot_cover_the_process_deadline() {
		let now = 1_000_000_i64;
		let minimum_validity = Duration::from_micros(500);

		assert!(
			account_service::access_token_needs_refresh(Some(now - 1), now, minimum_validity)
				.unwrap()
		);
		assert!(
			account_service::access_token_needs_refresh(Some(now + 500), now, minimum_validity)
				.unwrap()
		);
		assert!(
			!account_service::access_token_needs_refresh(Some(now + 501), now, minimum_validity)
				.unwrap()
		);
		assert!(!account_service::access_token_needs_refresh(None, now, minimum_validity).unwrap());
		assert!(matches!(
			account_service::access_token_needs_refresh(Some(i64::MAX), i64::MAX, minimum_validity),
			Err(AccountLifecycleError::InvalidOperation)
		));
		assert!(matches!(
			account_service::require_refreshed_access_token_for_observation(
				Some(now + 500),
				now,
				minimum_validity
			),
			Err(AccountLifecycleError::Refresh(CredentialRefreshError::Unavailable))
		));
		assert!(
			account_service::require_refreshed_access_token_for_observation(
				Some(now + 501),
				now,
				minimum_validity
			)
			.is_ok()
		);
	}

	#[test]
	fn observation_refresh_never_ignores_an_unproved_generation_owner() {
		for liveness in [CodexLiveness::Quiescent, CodexLiveness::MayBeRunning] {
			assert!(account_service::refresh_owner_is_busy(
				super::SharedFamilyRefreshPolicy::Observation,
				false,
				false,
				liveness,
			));
			assert!(!account_service::refresh_owner_is_busy(
				super::SharedFamilyRefreshPolicy::Observation,
				false,
				true,
				liveness,
			));
		}
	}

	#[test]
	fn oauth_refresh_rejection_codes_match_native_envelopes_without_using_prose() {
		for code in [
			"invalid_grant",
			"INVALID_GRANT",
			"refresh_token_expired",
			"refresh_token_reused",
			"refresh_token_invalidated",
		] {
			for value in [
				serde_json::json!({"error":code}),
				serde_json::json!({"error":{"code":code}}),
				serde_json::json!({"code":code}),
			] {
				assert_eq!(
					account_service::classify_refresh_http_failure(
						reqwest::StatusCode::BAD_REQUEST,
						value.to_string().as_bytes()
					),
					CredentialRefreshError::Rejected,
					"{value}"
				);
			}
		}
		for body in [
			br#"{"error":"invalid_request","code":"invalid_grant"}"#.as_slice(),
			br#"{"error_description":"invalid_grant"}"#.as_slice(),
			br#"{"error":{"message":"refresh_token_reused"}}"#.as_slice(),
			b"invalid_grant".as_slice(),
			br#"{"error":"invalid_grant""#.as_slice(),
		] {
			assert_eq!(
				account_service::classify_refresh_http_failure(
					reqwest::StatusCode::BAD_REQUEST,
					body
				),
				CredentialRefreshError::Unavailable
			);
		}

		assert_eq!(
			account_service::classify_refresh_http_failure(
				reqwest::StatusCode::BAD_GATEWAY,
				br#"{"error":"invalid_grant"}"#
			),
			CredentialRefreshError::Unavailable
		);

		let oversized = format!(
			r#"{{"error":"invalid_grant","padding":"{}"}}"#,
			"x".repeat(super::MAX_REFRESH_ERROR_BODY_BYTES as usize)
		);

		assert_eq!(
			account_service::classify_refresh_http_failure(
				reqwest::StatusCode::BAD_REQUEST,
				oversized.as_bytes()
			),
			CredentialRefreshError::Unavailable
		);
	}

	#[test]
	fn oauth_http_failures_distinguish_invalid_login_from_temporary_responses() {
		assert_eq!(
			account_service::classify_refresh_http_failure(
				reqwest::StatusCode::BAD_REQUEST,
				br#"{"error":"invalid_grant"}"#,
			),
			CredentialRefreshError::Rejected
		);
		assert_eq!(
			account_service::classify_refresh_http_failure(reqwest::StatusCode::UNAUTHORIZED, b""),
			CredentialRefreshError::Rejected
		);

		for (status, body) in [
			(reqwest::StatusCode::TOO_MANY_REQUESTS, br#"{"error":"rate_limit"}"#.as_slice()),
			(reqwest::StatusCode::BAD_REQUEST, br#"{"error":"invalid_request"}"#.as_slice()),
		] {
			assert_eq!(
				account_service::classify_refresh_http_failure(status, body),
				CredentialRefreshError::Unavailable
			);
		}
		for status in [
			reqwest::StatusCode::BAD_GATEWAY,
			reqwest::StatusCode::SERVICE_UNAVAILABLE,
			reqwest::StatusCode::GATEWAY_TIMEOUT,
		] {
			assert_eq!(
				account_service::classify_refresh_http_failure(status, b"upstream outcome unknown"),
				CredentialRefreshError::Unavailable
			);
		}
	}

	#[test]
	fn scripted_oauth_responses_drive_the_adapter_classification_boundary() {
		fn response(status: &str, body: &str) -> Response {
			let listener = TcpListener::bind("127.0.0.1:0").expect("scripted response listener");
			let address = listener.local_addr().expect("scripted response address");
			let status = status.to_owned();
			let body = body.to_owned();
			let server = thread::spawn(move || {
				let (mut stream, _) = listener.accept().expect("accept scripted request");
				let mut request = [0_u8; 1_024];
				let _ = stream.read(&mut request).expect("read scripted request");

				write!(
					stream,
					"HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
					body.len(),
				)
				.expect("write scripted response");
			});
			let response = blocking::get(format!("http://{address}/oauth/token"))
				.expect("read scripted response");

			server.join().expect("scripted response server");

			response
		}

		assert_eq!(
			account_service::classify_refresh_http_response(response(
				"400 Bad Request",
				r#"{"error":{"code":"INVALID_GRANT"}}"#,
			)),
			CredentialRefreshError::Rejected
		);
		assert_eq!(
			account_service::classify_refresh_http_response(response(
				"429 Too Many Requests",
				r#"{"error":"rate_limit"}"#,
			)),
			CredentialRefreshError::Unavailable
		);
		assert_eq!(
			account_service::classify_refresh_http_response(response(
				"504 Gateway Timeout",
				"upstream timeout"
			)),
			CredentialRefreshError::Unavailable
		);
	}

	#[test]
	fn exact_reauthentication_builds_only_the_immediate_same_provider_successor() {
		let account_id = AccountId::new("20000000-0000-4000-8000-000000000097").unwrap();
		let operation_id = AccountOperationId::new("10000000-0000-4000-8000-000000000097").unwrap();
		let current = binding("reauth-provider", 7);
		let imported = imported("reauth-provider", "new-access", 3_000_000);
		let target = account_service::reauthentication_target(
			&current,
			&shared_bundle("reauth-provider", "old-access", 2_000_000),
			&account_id,
			&operation_id,
			&imported,
		)
		.unwrap();

		assert_eq!(target.version.get(), 8);
		assert_eq!(target.provider, current.provider);
		assert_eq!(target.writer_operation_id, operation_id);
		assert_ne!(target.fingerprint, current.fingerprint);
		assert_eq!(account_service::resolve_reauthentication_store_effect(Ok(()), false), Ok(()));
		assert_eq!(
			account_service::resolve_reauthentication_store_effect(
				Err(super::CredentialStoreError::VersionConflict),
				true
			),
			Ok(())
		);
	}

	#[test]
	fn provider_mismatch_and_stale_revision_stop_before_a_reauthentication_target_exists() {
		let account_id = AccountId::new("20000000-0000-4000-8000-000000000096").unwrap();
		let operation_id = AccountOperationId::new("10000000-0000-4000-8000-000000000096").unwrap();
		let current = binding("expected-provider", 3);
		let mismatched = imported("other-provider", "new-access", 3_000_000);

		assert!(matches!(
			account_service::reauthentication_target(
				&current,
				&shared_bundle("expected-provider", "old-access", 2_000_000),
				&account_id,
				&operation_id,
				&mismatched
			),
			Err(AccountLifecycleError::ProviderMismatch)
		));

		let account = projection_account(Some(current.clone()));

		assert!(matches!(
			account_service::reauthentication_current(&account, account.revision + 1),
			Err(AccountLifecycleError::StaleAccount)
		));
		assert_eq!(account.credential.as_ref(), Some(&current));
	}

	#[test]
	fn same_operation_replay_after_source_cleanup_uses_only_persisted_target_evidence() {
		let expected = binding("reauth-provider", 7);
		let target = binding("reauth-provider", 8);

		for phase in [
			AccountOperationPhase::Prepared,
			AccountOperationPhase::ProviderEffectPending,
			AccountOperationPhase::RecoveryRequired,
			AccountOperationPhase::StoreApplied,
			AccountOperationPhase::Committed,
		] {
			assert_eq!(
				account_service::classify_reauthentication_replay(
					phase,
					Some(&expected),
					Some(&target),
					|binding| {
						assert_eq!(binding, &target);

						Ok(())
					},
				),
				ReauthenticationReplayDisposition::Complete
			);
		}

		assert_eq!(
			account_service::classify_reauthentication_replay(
				AccountOperationPhase::Prepared,
				Some(&expected),
				Some(&target),
				|binding| {
					if binding == &expected {
						Ok(())
					} else {
						Err(super::CredentialStoreError::NotFound)
					}
				},
			),
			ReauthenticationReplayDisposition::Cancel
		);
		assert_eq!(
			account_service::classify_reauthentication_replay(
				AccountOperationPhase::Cancelled,
				Some(&expected),
				Some(&target),
				|_| panic!("cancelled replay does not read credentials"),
			),
			ReauthenticationReplayDisposition::Cancel
		);
		assert_eq!(
			account_service::classify_reauthentication_replay(
				AccountOperationPhase::RecoveryRequired,
				Some(&expected),
				Some(&target),
				|_| Err(super::CredentialStoreError::Unavailable),
			),
			ReauthenticationReplayDisposition::Recover
		);
		assert_eq!(
			account_service::classify_reauthentication_replay(
				AccountOperationPhase::Prepared,
				Some(&expected),
				Some(&target),
				|_| Err(super::CredentialStoreError::Unavailable),
			),
			ReauthenticationReplayDisposition::Recover
		);
	}

	#[test]
	fn prepared_target_backed_refresh_startup_commits_an_exact_applied_target() {
		let expected = binding("reauth-provider", 7);
		let target = binding("reauth-provider", 8);
		let mut reads = 0_u8;
		let disposition = account_service::classify_prepared_refresh_reconciliation(
			Some(&expected),
			Some(&target),
			|binding| {
				reads += 1;

				assert_eq!(binding, &target);

				Ok(())
			},
		);

		assert_eq!(disposition, PreparedRefreshReconciliation::StoreApplied);
		assert_eq!(reads, 1);
	}

	#[test]
	fn prepared_target_backed_refresh_startup_cancels_when_the_target_was_not_applied() {
		let expected = binding("reauth-provider", 7);
		let target = binding("reauth-provider", 8);
		let mut reads = Vec::new();
		let exact_expected = account_service::classify_prepared_refresh_reconciliation(
			Some(&expected),
			Some(&target),
			|binding| {
				reads.push(binding.version.get());

				if binding == &target {
					Err(super::CredentialStoreError::VersionConflict)
				} else {
					Ok(())
				}
			},
		);

		assert_eq!(exact_expected, PreparedRefreshReconciliation::NotApplied);
		assert_eq!(reads, vec![8, 7]);

		let absent = account_service::classify_prepared_refresh_reconciliation(
			Some(&expected),
			Some(&target),
			|_| Err(super::CredentialStoreError::NotFound),
		);

		assert_eq!(absent, PreparedRefreshReconciliation::RecoveryRequired);
	}

	#[test]
	fn prepared_target_backed_refresh_startup_requires_recovery_for_ambiguous_or_unavailable_store()
	{
		let expected = binding("reauth-provider", 7);
		let target = binding("reauth-provider", 8);
		let ambiguous = account_service::classify_prepared_refresh_reconciliation(
			Some(&expected),
			Some(&target),
			|binding| {
				if binding == &target {
					Err(super::CredentialStoreError::VersionConflict)
				} else {
					Err(super::CredentialStoreError::FingerprintMismatch)
				}
			},
		);

		assert_eq!(ambiguous, PreparedRefreshReconciliation::RecoveryRequired);

		let unavailable = account_service::classify_prepared_refresh_reconciliation(
			Some(&expected),
			Some(&target),
			|_| Err(super::CredentialStoreError::Unavailable),
		);

		assert_eq!(unavailable, PreparedRefreshReconciliation::RecoveryRequired);
	}

	#[test]
	fn ordinary_prepared_refresh_startup_still_cancels_without_reading_the_store() {
		let expected = binding("refresh-provider", 7);
		let disposition = account_service::classify_prepared_refresh_reconciliation(
			Some(&expected),
			None,
			|_| panic!("ordinary refresh Prepared has no store effect to inspect"),
		);

		assert_eq!(disposition, PreparedRefreshReconciliation::NotApplied);
	}

	#[test]
	fn repeated_process_refresh_compares_last_projection_instead_of_launch_version() {
		let initial = binding("process-account", 1);
		let process =
			ProcessGenerationAccountBinding::new(1, initial.clone(), "a".repeat(64)).unwrap();
		let second = binding("process-account", 2);
		let third = binding("process-account", 3);

		assert!(
			account_service::callback_uses_current_successor(2, &process, &initial, &second)
				.unwrap()
		);
		assert!(
			!account_service::callback_uses_current_successor(2, &process, &second, &second)
				.unwrap(),
			"a new 401 after projection must reach the provider again"
		);
		assert!(
			account_service::callback_uses_current_successor(3, &process, &second, &third).unwrap(),
			"reuse another consumer's newer refresh"
		);
		assert!(
			!account_service::callback_uses_current_successor(3, &process, &third, &third).unwrap()
		);
		assert!(
			account_service::callback_uses_current_successor(3, &process, &third, &second).is_err()
		);
		assert!(
			account_service::callback_uses_current_successor(
				3,
				&process,
				&second,
				&binding("other-account", 3)
			)
			.is_err()
		);
	}

	#[test]
	fn conversation_callback_accepts_only_a_newer_same_provider_sqlite_successor() {
		let initial = binding("callback-provider", 3);
		let process = ProcessGenerationAccountBinding::new(7, initial.clone(), "a".repeat(64))
			.expect("process binding");

		assert!(
			!account_service::callback_uses_current_successor(7, &process, &initial, &initial)
				.unwrap()
		);

		let mut successor = binding("callback-provider", 4);

		successor.writer_operation_id =
			AccountOperationId::new("10000000-0000-4000-8000-000000000004").unwrap();

		assert!(
			account_service::callback_uses_current_successor(8, &process, &initial, &successor)
				.unwrap()
		);
		assert!(matches!(
			account_service::callback_uses_current_successor(6, &process, &initial, &successor),
			Err(AccountLifecycleError::StaleAccount)
		));

		let switched = binding("different-callback-provider", 4);

		assert!(matches!(
			account_service::callback_uses_current_successor(8, &process, &initial, &switched),
			Err(AccountLifecycleError::ProviderMismatch)
		));
	}

	#[test]
	fn codex_projection_digest_changes_with_only_credential_negative_binding_state() {
		let first = projection_account(Some(binding("projection-provider", 3)));
		let first_binding = first.credential.as_ref().unwrap();
		let first_digest = account_service::codex_auth_projection_digest(&first, first_binding);
		let mut revised = first.clone();

		revised.revision += 1;

		let revised_digest = account_service::codex_auth_projection_digest(
			&revised,
			revised.credential.as_ref().unwrap(),
		);
		let versioned = projection_account(Some(binding("projection-provider", 4)));
		let versioned_digest = account_service::codex_auth_projection_digest(
			&versioned,
			versioned.credential.as_ref().unwrap(),
		);

		assert_eq!(first_digest.len(), 64);
		assert_ne!(first_digest, revised_digest);
		assert_ne!(first_digest, versioned_digest);
	}

	fn identity_token(account_id: &str, email: &str, plan_type: &str) -> String {
		let claims = serde_json::json!({
			"email": email,
			"https://api.openai.com/auth": {
				"chatgpt_account_id": account_id,
				"chatgpt_plan_type": plan_type,
			},
		});
		let payload = URL_SAFE_NO_PAD.encode(serde_json::to_vec(&claims).unwrap());

		format!("header.{payload}.signature")
	}

	fn owner_private_login_auth(
		provider_account_id: &str,
		email: &str,
	) -> (tempfile::TempDir, String) {
		let directory = tempfile::tempdir().expect("temporary device-login home");
		let root = fs::canonicalize(directory.path()).expect("canonical device-login home");
		let path = root.join("auth.json");
		let access_payload = URL_SAFE_NO_PAD
			.encode(serde_json::to_vec(&serde_json::json!({"exp": 2_000_000_000_i64})).unwrap());
		let access_token = format!("header.{access_payload}.signature");
		let value = serde_json::json!({
			"auth_mode": "chatgpt",
			"OPENAI_API_KEY": null,
			"tokens": {
				"id_token": identity_token(provider_account_id, email, "pro"),
				"access_token": access_token,
				"refresh_token": "device-login-refresh",
				"account_id": provider_account_id,
				"login_owner_id": "device-login",
				"oauth_provenance": {
					"issuer": "https://auth.openai.com",
					"client_id": decodex_account_login::OAUTH_CLIENT_ID,
				},
			},
			"last_refresh": null,
		});

		fs::write(&path, serde_json::to_vec(&value).unwrap()).expect("write device-login auth");
		fs::set_permissions(&path, fs::Permissions::from_mode(0o600))
			.expect("protect device-login auth");

		(directory, path.to_string_lossy().into_owned())
	}

	fn current_bundle() -> CredentialSecretBundle {
		CredentialSecretBundle::chatgpt(
			"old-access".to_owned(),
			"old-refresh".to_owned(),
			Some(identity_token("old-provider-account", "old@example.test", "free")),
			Some("free".to_owned()),
			Some("old@example.test".to_owned()),
			"bearer".to_owned(),
			2_000_000,
		)
		.unwrap()
	}

	fn response(id_token: Option<String>) -> RefreshResponse {
		let access_payload = URL_SAFE_NO_PAD
			.encode(serde_json::to_vec(&serde_json::json!({"exp": 61_i64})).unwrap());

		RefreshResponse {
			id_token,
			access_token: Some(format!("header.{access_payload}.signature")),
			refresh_token: None,
			token_type: Some("bearer".to_owned()),
		}
	}

	#[cfg(all(feature = "process-acceptance-fixture", debug_assertions))]
	#[test]
	fn process_acceptance_refresh_endpoint_accepts_only_exact_loopback_http() {
		assert!(account_service::oauth::process_test_refresh_endpoint_is_safe(
			"http://127.0.0.1:49152/oauth/token"
		));

		for unsafe_endpoint in [
			"https://127.0.0.1:49152/oauth/token",
			"http://localhost:49152/oauth/token",
			"http://127.0.0.1/oauth/token",
			"http://127.0.0.1:49152/other",
			"http://127.0.0.1:49152/oauth/token?redirect=true",
			"http://user@127.0.0.1:49152/oauth/token",
			"https://auth.openai.com/oauth/token",
		] {
			assert!(!account_service::oauth::process_test_refresh_endpoint_is_safe(
				unsafe_endpoint
			));
		}
	}

	#[cfg(not(all(feature = "process-acceptance-fixture", debug_assertions)))]
	#[test]
	fn ordinary_build_refresh_endpoint_is_the_fixed_https_authority() {
		assert!(
			matches!(account_service::refresh_endpoint(), Ok(endpoint) if endpoint == REFRESH_ENDPOINT),
			"ordinary builds must retain the fixed refresh authority"
		);
	}

	fn binding(provider_account_id: &str, version: u64) -> CredentialBinding {
		CredentialBinding {
			schema_version: CredentialStoreSchemaVersion::V1,
			version: CredentialVersion::new(version).unwrap(),
			fingerprint: CredentialFingerprint::new("0".repeat(64)).unwrap(),
			provider: ProviderIdentity::new(AccountProvider::Chatgpt, provider_account_id).unwrap(),
			writer_operation_id: AccountOperationId::new("10000000-0000-4000-8000-000000000001")
				.unwrap(),
		}
	}

	fn shared_bundle(
		provider_account_id: &str,
		access_token: &str,
		expires_at_unix_micros: i64,
	) -> CredentialSecretBundle {
		shared_bundle_with_refresh(
			provider_account_id,
			access_token,
			"shared-refresh",
			expires_at_unix_micros,
		)
	}

	fn shared_bundle_with_refresh(
		provider_account_id: &str,
		access_token: &str,
		refresh_token: &str,
		expires_at_unix_micros: i64,
	) -> CredentialSecretBundle {
		CredentialSecretBundle::chatgpt(
			access_token.to_owned(),
			refresh_token.to_owned(),
			Some(identity_token(provider_account_id, "shared@example.test", "pro")),
			Some("pro".to_owned()),
			Some("shared@example.test".to_owned()),
			"bearer".to_owned(),
			expires_at_unix_micros,
		)
		.unwrap()
	}

	fn imported(
		provider_account_id: &str,
		access_token: &str,
		expires_at_unix_micros: i64,
	) -> ImportedCredential {
		ImportedCredential {
			provider: ProviderIdentity::new(AccountProvider::Chatgpt, provider_account_id).unwrap(),
			bundle: shared_bundle(provider_account_id, access_token, expires_at_unix_micros),
		}
	}

	fn projection_account(credential: Option<CredentialBinding>) -> AccountRecord {
		AccountRecord {
			account_id: AccountId::new("20000000-0000-4000-8000-000000000099").unwrap(),
			label: "Projection".to_owned(),
			enabled: true,
			revision: 9,
			observed_state: AccountState::Available,
			lifecycle_readiness: AccountLifecycleReadiness::Ready,
			credential,
			unsettled_operation: None,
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
		}
	}

	#[test]
	fn quota_failure_waits_for_new_valid_observations_before_dispatch_resumes() {
		let mut account = projection_account(None);

		account.five_hour_quota.observed_at_unix_micros = Some(950);
		account.five_hour_quota.disposition = AccountQuotaDisposition::NotApplicable;
		account.seven_day_quota.observed_at_unix_micros = Some(900);
		account.seven_day_quota.disposition = AccountQuotaDisposition::Current(
			AccountQuotaWindow::new(10_080, 100, i64::MAX).unwrap(),
		);

		assert!(!super::account_quota_observed_after(&account, 900, 1_000));

		account.seven_day_quota.observed_at_unix_micros = Some(951);

		assert!(super::account_quota_observed_after(&account, 900, 1_000));

		account.seven_day_quota.disposition = AccountQuotaDisposition::Error(
			decodex_core::AccountQuotaObservationError::ProviderUnavailable,
		);

		assert!(!super::account_quota_observed_after(&account, 900, 1_000));

		let observation = AccountUsageObservation {
			account_revision: account.revision,
			observed_at_unix_micros: 952,
			ordinary_usage_allowed: Some(false),
			conditions: Default::default(),
		};

		account.usage_observation = Some(observation);

		assert!(super::account_quota_observed_after(&account, 900, 1_000));
		assert!(!super::account_quota_observed_after(&account, 952, 1_000));

		account.usage_observation.as_mut().unwrap().account_revision += 1;

		assert!(!super::account_quota_observed_after(&account, 900, 1_000));

		account.usage_observation =
			Some(AccountUsageObservation { ordinary_usage_allowed: Some(true), ..observation });

		assert!(super::account_quota_observed_after(&account, 900, 1_000));
		assert!(!super::account_quota_exhausted(&account, 1_000));
	}

	#[test]
	fn ordinary_usage_permission_controls_routing_without_rewriting_utilization() {
		let mut account = projection_account(None);

		account.five_hour_quota.observed_at_unix_micros = Some(900);
		account.five_hour_quota.disposition = AccountQuotaDisposition::NotApplicable;
		account.seven_day_quota.disposition =
			AccountQuotaDisposition::Current(AccountQuotaWindow::new(10_080, 0, i64::MAX).unwrap());

		let observation = AccountUsageObservation {
			account_revision: account.revision,
			observed_at_unix_micros: 900,
			ordinary_usage_allowed: Some(false),
			conditions: Default::default(),
		};

		account.usage_observation = Some(observation);

		assert_eq!(
			super::quota_selection_score(&account, 1_000),
			Err(AccountSelectionRecovery::RefreshQuota)
		);

		account.seven_day_quota.disposition = AccountQuotaDisposition::Current(
			AccountQuotaWindow::new(10_080, 100, i64::MAX).unwrap(),
		);
		account.usage_observation =
			Some(AccountUsageObservation { ordinary_usage_allowed: Some(true), ..observation });

		assert_eq!(super::quota_selection_score(&account, 1_000), Ok((100, 0)));
		assert!(
			!super::account_quota_exhausted(&account, 1_000),
			"native permission must prevent repeated retirement of an account that remains usable"
		);

		account.usage_observation.as_mut().unwrap().ordinary_usage_allowed = None;

		assert_eq!(
			super::quota_selection_score(&account, 1_000),
			Err(AccountSelectionRecovery::RefreshQuota)
		);

		for (revision, observed) in
			[(account.revision + 1, 900), (account.revision, 1_001), (account.revision, 0)]
		{
			account.usage_observation = Some(AccountUsageObservation {
				account_revision: revision,
				observed_at_unix_micros: observed,
				ordinary_usage_allowed: Some(true),
				conditions: Default::default(),
			});

			assert_eq!(
				super::quota_selection_score(&account, 1_000),
				Err(AccountSelectionRecovery::RefreshQuota)
			);
		}

		account.usage_observation =
			Some(AccountUsageObservation { ordinary_usage_allowed: Some(true), ..observation });

		assert_eq!(
			super::quota_selection_score(&account, 300_000_901),
			Err(AccountSelectionRecovery::RefreshQuota)
		);
	}

	#[test]
	fn paid_capacity_routes_without_window_data_but_respects_account_limits() {
		let mut account = projection_account(None);
		let mut observation = AccountUsageObservation {
			account_revision: account.revision,
			observed_at_unix_micros: 900,
			ordinary_usage_allowed: Some(false),
			conditions: decodex_core::AccountUsageConditions {
				has_credits: Some(true),
				..Default::default()
			},
		};

		account.usage_observation = Some(observation);

		assert_eq!(super::quota_selection_score(&account, 1_000), Ok((100, 100)));
		assert!(!super::account_quota_exhausted(&account, 1_000));

		observation.conditions.spend_control_reached = Some(true);
		account.usage_observation = Some(observation);

		assert!(super::account_quota_exhausted(&account, 1_000));
		assert_eq!(
			super::quota_selection_score(&account, 1_000),
			Err(AccountSelectionRecovery::RefreshQuota)
		);

		observation.conditions.spend_control_reached = Some(false);
		observation.conditions.rate_limit_reached = Some(true);
		account.usage_observation = Some(observation);

		assert_eq!(
			super::quota_selection_score(&account, 1_000),
			Err(AccountSelectionRecovery::RefreshQuota)
		);
	}

	#[test]
	fn optional_five_hour_absence_keeps_weekly_and_known_exhaustion_gates() {
		let mut account = projection_account(None);

		account.five_hour_quota.observed_at_unix_micros = Some(900);
		account.five_hour_quota.disposition = AccountQuotaDisposition::NotApplicable;

		let weekly = AccountQuotaWindow::new(10_080, 8, 2_000_000).unwrap();

		account.seven_day_quota.disposition = AccountQuotaDisposition::Current(weekly);

		assert_eq!(super::quota_selection_score(&account, 1_000), Ok((8, 0)));

		account.seven_day_quota.disposition = AccountQuotaDisposition::Current(
			AccountQuotaWindow::new(10_080, 100, 2_000_000).unwrap(),
		);

		assert_eq!(
			super::quota_selection_score(&account, 1_000),
			Err(AccountSelectionRecovery::RefreshQuota)
		);

		account.seven_day_quota.disposition = AccountQuotaDisposition::Current(weekly);
		account.five_hour_quota.disposition =
			AccountQuotaDisposition::Current(AccountQuotaWindow::new(300, 100, 2_000_000).unwrap());

		assert_eq!(
			super::quota_selection_score(&account, 1_000),
			Err(AccountSelectionRecovery::RefreshQuota)
		);

		for disposition in [
			AccountQuotaDisposition::Unknown,
			AccountQuotaDisposition::Error(AccountQuotaObservationError::ProviderUnavailable),
		] {
			account.five_hour_quota.disposition = disposition;

			assert_eq!(
				super::quota_selection_score(&account, 1_000),
				Err(AccountSelectionRecovery::RefreshQuota)
			);
		}

		account.five_hour_quota.disposition = AccountQuotaDisposition::NotApplicable;
		account.five_hour_quota.observed_at_unix_micros = None;

		assert_eq!(
			super::quota_selection_score(&account, 1_000),
			Err(AccountSelectionRecovery::RefreshQuota)
		);

		account.five_hour_quota.observed_at_unix_micros = Some(900);
		account.seven_day_quota.disposition = AccountQuotaDisposition::Unknown;

		assert_eq!(
			super::quota_selection_score(&account, 1_000),
			Err(AccountSelectionRecovery::RefreshQuota)
		);
	}

	#[test]
	fn codex_projection_requires_exact_ready_revision_and_credential() {
		let exact = projection_account(Some(binding("projection-provider", 3)));

		assert_eq!(
			account_service::projection_binding(&exact, 9).unwrap().provider.account_id(),
			"projection-provider",
		);
		assert!(matches!(
			account_service::projection_binding(&exact, 8),
			Err(AccountLifecycleError::StaleAccount)
		));
		assert!(matches!(
			account_service::projection_binding(&projection_account(None), 9),
			Err(AccountLifecycleError::CredentialAbsent)
		));

		let mut disabled = exact.clone();

		disabled.enabled = false;

		assert!(account_service::projection_binding(&disabled, 9).is_ok());

		let mut tombstoned = exact;

		tombstoned.tombstoned = true;
		tombstoned.lifecycle_readiness = AccountLifecycleReadiness::Tombstoned;

		assert!(matches!(
			account_service::projection_binding(&tombstoned, 9),
			Err(AccountLifecycleError::NotReady(AccountLifecycleReadiness::Tombstoned))
		));
	}

	#[test]
	fn same_provider_shared_credential_is_selected_with_exact_successor_binding() {
		let current = binding("shared-provider-account", 7);
		let selected = account_service::matching_shared_refresh(
			&current,
			&shared_bundle("shared-provider-account", "old-access", 2_000_000),
			OBSERVED_AT_MICROS,
			Ok(imported("shared-provider-account", "shared-access", 3_000_000)),
		)
		.expect("same-provider shared credential must be selected");

		assert_eq!(selected.returned_provider, current.provider);
		assert_eq!(selected.bundle.access_token(), "shared-access");

		let account_id = AccountId::new("20000000-0000-4000-8000-000000000010").unwrap();
		let operation_id = AccountOperationId::new("30000000-0000-4000-8000-000000000010").unwrap();
		let target = account_service::refreshed_credential_target(
			&current,
			&account_id,
			&operation_id,
			&selected,
		)
		.unwrap();

		assert_eq!(target.provider, current.provider);
		assert_eq!(target.version.get(), 8);
		assert_eq!(target.writer_operation_id, operation_id);
	}

	#[test]
	fn uncertain_refresh_adopts_a_shared_successor_but_keeps_uncertainty_without_one() {
		let current = binding("expected-provider-account", 7);
		let bundle = shared_bundle("expected-provider-account", "current", 2_000_000);
		let recovered = account_service::recover_failed_refresh_from_shared(
			CredentialRefreshError::Ambiguous,
			&current,
			&bundle,
			OBSERVED_AT_MICROS,
			Ok(imported("expected-provider-account", "new", 3_000_000)),
		)
		.unwrap();

		assert_eq!(recovered.bundle.access_token(), "new");

		for shared in [
			Err(CredentialImportError::Unavailable),
			Ok(imported("other-account", "new", 3_000_000)),
			Ok(imported("expected-provider-account", "old", 1_500_000)),
		] {
			assert!(matches!(
				account_service::recover_failed_refresh_from_shared(
					CredentialRefreshError::Ambiguous,
					&current,
					&bundle,
					OBSERVED_AT_MICROS,
					shared,
				),
				Err(CredentialRefreshError::Ambiguous)
			));
		}
	}

	#[test]
	fn rejected_provider_refresh_recovers_only_from_a_non_older_matching_shared_bundle() {
		let provider_account_id = "expected-provider-account";
		let current = binding(provider_account_id, 7);
		let current_bundle = shared_bundle(provider_account_id, "current-access", 2_000_000);
		let recovered = account_service::recover_failed_refresh_from_shared(
			CredentialRefreshError::Rejected,
			&current,
			&current_bundle,
			OBSERVED_AT_MICROS,
			Ok(imported(provider_account_id, "newer-access", 3_000_000)),
		)
		.expect("non-older exact-identity shared auth must recover provider rejection");

		assert_eq!(recovered.returned_provider, current.provider);
		assert!(matches!(
			account_service::recover_failed_refresh_from_shared(
				CredentialRefreshError::Rejected,
				&current,
				&current_bundle,
				OBSERVED_AT_MICROS,
				Ok(imported("different-provider-account", "different-access", 3_000_000)),
			),
			Err(CredentialRefreshError::Rejected)
		));
		assert!(matches!(
			account_service::recover_failed_refresh_from_shared(
				CredentialRefreshError::Rejected,
				&current,
				&current_bundle,
				OBSERVED_AT_MICROS,
				Ok(imported(provider_account_id, "older-access", 1_500_000)),
			),
			Err(CredentialRefreshError::Rejected)
		));
	}

	#[test]
	fn mismatched_shared_provider_preserves_provider_refresh_fallback() {
		let current = binding("expected-provider-account", 7);

		assert!(
			account_service::matching_shared_refresh(
				&current,
				&current_bundle(),
				OBSERVED_AT_MICROS,
				Ok(imported("different-provider-account", "different-access", 3_000_000)),
			)
			.is_none()
		);
	}

	#[test]
	fn unavailable_shared_credential_preserves_provider_refresh_fallback() {
		let current = binding("expected-provider-account", 7);

		assert!(
			account_service::matching_shared_refresh(
				&current,
				&current_bundle(),
				OBSERVED_AT_MICROS,
				Err(CredentialImportError::Unavailable),
			)
			.is_none()
		);
	}

	#[test]
	fn unchanged_older_or_expired_shared_credential_preserves_provider_refresh_fallback() {
		let provider_account_id = "expected-provider-account";
		let current = binding(provider_account_id, 7);
		let current_bundle = shared_bundle(provider_account_id, "same-access", 3_000_000);

		assert!(
			account_service::matching_shared_refresh(
				&current,
				&current_bundle,
				OBSERVED_AT_MICROS,
				Ok(imported(provider_account_id, "same-access", 3_000_000)),
			)
			.is_none()
		);

		let same_expiry_rotation = account_service::matching_shared_refresh(
			&current,
			&current_bundle,
			OBSERVED_AT_MICROS,
			Ok(imported(provider_account_id, "rotated-access", 3_000_000)),
		)
		.expect("same-expiry token rotation must preserve the live shared writer");

		assert_eq!(same_expiry_rotation.bundle.access_token(), "rotated-access");
		assert!(
			account_service::matching_shared_refresh(
				&current,
				&current_bundle,
				OBSERVED_AT_MICROS,
				Ok(imported(provider_account_id, "different-access", 2_500_000)),
			)
			.is_none()
		);
		assert!(
			account_service::matching_shared_refresh(
				&current,
				&current_bundle,
				OBSERVED_AT_MICROS,
				Ok(imported(provider_account_id, "different-access", OBSERVED_AT_MICROS)),
			)
			.is_none()
		);
	}

	#[test]
	fn fresh_refresh_identity_and_target_come_only_from_returned_id_token() {
		let current = current_bundle();
		let fresh_id_token = identity_token("fresh-provider-account", "fresh@example.test", "pro");
		let refreshed = account_service::credential_refresh_result(
			&current,
			response(Some(fresh_id_token.clone())),
			OBSERVED_AT_MICROS,
		)
		.unwrap();

		assert_eq!(refreshed.returned_provider.account_id(), "fresh-provider-account");
		assert_eq!(refreshed.bundle.id_token(), Some(fresh_id_token.as_str()));
		assert_eq!(refreshed.bundle.provider_email(), Some("fresh@example.test"));
		assert_eq!(refreshed.bundle.plan_type(), Some("pro"));
		assert_eq!(refreshed.bundle.refresh_token(), Some("old-refresh"));
		assert_eq!(
			refreshed.bundle.access_token_expires_at_unix_micros(),
			Some(61_000_000),
			"stored expiry must use the access-token authority used by shared-auth readback",
		);

		let account_id = AccountId::new("20000000-0000-4000-8000-000000000001").unwrap();
		let operation_id = AccountOperationId::new("30000000-0000-4000-8000-000000000001").unwrap();
		let target = account_service::refreshed_credential_target(
			&binding("fresh-provider-account", 7),
			&account_id,
			&operation_id,
			&refreshed,
		)
		.unwrap();

		assert_eq!(target.version.get(), 8);
		assert_eq!(target.provider, refreshed.returned_provider);
		assert_eq!(target.writer_operation_id, operation_id);
	}

	#[test]
	fn refresh_accepts_omitted_identity_and_metadata_without_losing_the_account() {
		let current = current_bundle();
		let mut reply = response(None);

		reply.token_type = None;
		reply.refresh_token = Some("rotated-refresh".to_owned());

		let refreshed =
			account_service::credential_refresh_result(&current, reply, OBSERVED_AT_MICROS)
				.expect("upstream-compatible refresh response");

		assert_eq!(refreshed.returned_provider.account_id(), "old-provider-account");
		assert_eq!(refreshed.bundle.id_token(), current.id_token());
		assert_eq!(refreshed.bundle.refresh_token(), Some("rotated-refresh"));
		assert_eq!(refreshed.bundle.access_token_expires_at_unix_micros(), Some(61_000_000));
	}

	#[test]
	fn explicit_empty_or_malformed_fresh_id_token_is_ambiguous_without_fallback() {
		let malformed_claims = {
			let payload = URL_SAFE_NO_PAD.encode(
				serde_json::to_vec(&serde_json::json!({
					"email": "fresh@example.test",
					"https://api.openai.com/auth": {},
				}))
				.unwrap(),
			);

			format!("header.{payload}.signature")
		};

		for id_token in [Some(String::new()), Some("not-a-jwt".to_owned()), Some(malformed_claims)]
		{
			assert!(matches!(
				account_service::credential_refresh_result(
					&current_bundle(),
					response(id_token),
					OBSERVED_AT_MICROS,
				),
				Err(CredentialRefreshError::Ambiguous)
			));
		}
	}

	#[test]
	fn returned_provider_mismatch_precedes_target_construction_and_uses_fixed_recovery_code() {
		let refreshed = account_service::credential_refresh_result(
			&current_bundle(),
			response(Some(identity_token("fresh-provider-account", "fresh@example.test", "pro"))),
			OBSERVED_AT_MICROS,
		)
		.unwrap();
		let account_id = AccountId::new("20000000-0000-4000-8000-000000000002").unwrap();
		let operation_id = AccountOperationId::new("30000000-0000-4000-8000-000000000002").unwrap();

		assert!(matches!(
			account_service::refreshed_credential_target(
				&binding("old-provider-account", u64::MAX),
				&account_id,
				&operation_id,
				&refreshed,
			),
			Err(AccountLifecycleError::ProviderMismatch)
		));
		assert_eq!(PROVIDER_REFRESH_OUTCOME_UNKNOWN, "provider_refresh_outcome_unknown");
	}

	fn recovery_usage(title: &str) -> AccountApiUsage {
		decodex_codex::decode_account_api_usage(
			serde_json::json!({
				"account_id":"observed-account","user_id":"fixture-user","plan_type":"pro",
				"rate_limit":{},"rate_limit_upsell":{"banner_type":"limit","title":title,
				"description":"Check your usage.","ctas":[{"action":"view_usage","label":"View usage"}]}
			})
			.to_string()
			.as_bytes(),
		)
		.unwrap()
	}

	fn route_pat_bundle(index: i32) -> CredentialSecretBundle {
		CredentialSecretBundle::personal_access_token(
			format!("synthetic-pat-{index}"),
			format!("user-{index}"),
			Some("pro".into()),
			None,
		)
		.unwrap()
	}

	fn write_takeover_login_documents(login_root: &Path) -> (PathBuf, PathBuf) {
		let auth_path = login_root.join("auth.json");
		let access_payload = URL_SAFE_NO_PAD.encode(
			serde_json::to_vec(&serde_json::json!({"exp": 4_000_000_000_i64}))
				.expect("access claims"),
		);

		fs::write(
			&auth_path,
			serde_json::to_vec(&serde_json::json!({
				"auth_mode": "chatgpt",
				"OPENAI_API_KEY": null,
				"tokens": {
					"id_token": identity_token(
						"old-provider-account",
						"verified@example.test",
						"team"
					),
					"access_token": format!("header.{access_payload}.signature"),
					"refresh_token": "verified-refresh",
					"account_id": "old-provider-account",
					"login_owner_id": "verified-login",
					"oauth_provenance": {
						"issuer": "https://auth.openai.com",
						"client_id": decodex_account_login::OAUTH_CLIENT_ID,
					}
				},
				"last_refresh": null
			}))
			.expect("login document"),
		)
		.expect("write login document");
		fs::set_permissions(&auth_path, fs::Permissions::from_mode(0o600))
			.expect("private login document");

		let wrong_auth_path = login_root.join("wrong-auth.json");

		fs::write(
			&wrong_auth_path,
			serde_json::to_vec(&serde_json::json!({
				"auth_mode": "chatgpt",
				"OPENAI_API_KEY": null,
				"tokens": {
					"id_token": identity_token(
						"wrong-provider-account",
						"wrong@example.test",
						"team"
					),
					"access_token": format!("header.{access_payload}.signature"),
					"refresh_token": "wrong-refresh",
					"account_id": "wrong-provider-account"
				},
				"last_refresh": null
			}))
			.expect("wrong login document"),
		)
		.expect("write wrong login document");
		fs::set_permissions(&wrong_auth_path, fs::Permissions::from_mode(0o600))
			.expect("private wrong login document");

		(auth_path, wrong_auth_path)
	}

	#[tokio::test]
	async fn codex_switch_requires_quiescence_and_does_not_change_routing() {
		for liveness in [CodexLiveness::MayBeRunning, CodexLiveness::Quiescent] {
			let directory = tempfile::tempdir().unwrap();
			let root = DecodexRoot::new(directory.path().canonicalize().unwrap()).unwrap();
			let store = SqliteStore::open(&root.paths()).unwrap();
			let shared =
				Arc::new(RefreshRaceSharedAuthFile::new("pat-provider-1", route_pat_bundle(1)));
			let service = AccountService::new(
				store.clone(),
				Arc::new(SqliteCredentialStore::new(store.clone())),
				Arc::new(UnusedCredentialRefresher),
			)
			.with_shared_auth_coordinator(test_coordinator(shared.clone(), liveness));

			service
				.attest_callback_capability(super::CodexAccountCapabilityAttestation {
					build_identity: "codex-test-build".into(),
					executable_sha256: "1".repeat(64),
					schema_sha256: "2".repeat(64),
					callback_profile_sha256: "1".repeat(64),
					login_chatgpt_auth_tokens: true,
					refresh_callback: true,
				})
				.await
				.unwrap();

			let mut accounts = Vec::new();

			for index in [1, 2] {
				let account = install_route_pat_account(&store, &service, index).await;

				accounts.push(account);
			}

			let target = &accounts[1];
			let routing = store.read_account_routing_control().await.unwrap();
			let command = CommandIdentity::new("pat-route", b"second PAT account").unwrap();
			let AccountCommandReceiptClaim::Owned(lease) = store
				.reserve_account_command(
					&command,
					AccountCommandKind::SwitchCodexAccount,
					target.as_str(),
					None,
				)
				.await
				.unwrap()
			else {
				panic!("new route")
			};

			service
				.switch_codex_account_command(lease, target, None, move |result| {
					if liveness == CodexLiveness::Quiescent {
						assert!(result.is_ok());
					} else {
						assert!(matches!(
							result,
							Err(super::CodexAccountSwitchFailure::Lifecycle(
								AccountLifecycleError::CodexIsRunning
							))
						));
					}

					Ok(serde_json::json!({"outcome":"checked"}))
				})
				.await
				.unwrap();

			{
				let state = shared.state.lock().unwrap();

				assert_eq!(
					state.bundle.access_token(),
					if liveness == CodexLiveness::Quiescent {
						"synthetic-pat-2"
					} else {
						"synthetic-pat-1"
					}
				);
			}

			assert_eq!(store.read_account_routing_control().await.unwrap(), routing);

			if liveness == CodexLiveness::Quiescent {
				assert_pat_route_readback(&service, target).await;
			}
		}
	}

	#[tokio::test]
	async fn deferred_codex_switch_rechecks_liveness_and_source() {
		struct RelaunchLiveness(AtomicUsize);

		impl CodexLivenessPort for RelaunchLiveness {
			fn observe(&self) -> CodexLivenessObservation {
				let current = self.0.fetch_add(1, Ordering::Relaxed);

				CodexLivenessObservation::from_state(if current == 4 {
					CodexLiveness::MayBeRunning
				} else {
					CodexLiveness::Quiescent
				})
			}
		}

		for changed_identity in [false, true] {
			let directory = tempfile::tempdir().unwrap();
			let root = DecodexRoot::new(directory.path().canonicalize().unwrap()).unwrap();
			let store = SqliteStore::open(&root.paths()).unwrap();
			let shared =
				Arc::new(RefreshRaceSharedAuthFile::new("pat-provider-1", route_pat_bundle(1)));
			let liveness = Arc::new(RelaunchLiveness(AtomicUsize::new(0)));
			let service = AccountService::new(
				store.clone(),
				Arc::new(SqliteCredentialStore::new(store.clone())),
				Arc::new(UnusedCredentialRefresher),
			)
			.with_shared_auth_coordinator(test_coordinator_with_liveness(shared.clone(), liveness));

			install_route_pat_account(&store, &service, 1).await;

			let target = install_route_pat_account(&store, &service, 2).await;

			install_route_pat_account(&store, &service, 3).await;

			let fd = fs::File::open(directory.path()).unwrap();
			let owner = ServerId::new("queue-test-daemon").unwrap();
			let request = IdempotencyKey::new("deferred-1").unwrap();
			let pending =
				service.store_deferred_switch(&fd, &owner, &request, &target).await.unwrap();

			assert_eq!(pending.state, DeferredCodexAccountSwitchState::Waiting);
			// A native process relaunched between the daemon poll and the checked switch.
			assert!(service.poll_deferred_switch_at(&fd, &owner).await.unwrap().is_some());
			assert_eq!(shared.project_attempts.load(Ordering::Relaxed), 0);
			assert_eq!(
				deferred_switch::pending_switch_at(&fd, &owner).unwrap().state,
				DeferredCodexAccountSwitchState::Waiting
			);

			{
				let mut auth = shared.state.lock().unwrap();

				auth.sequence += 1;

				if changed_identity {
					auth.provider =
						ProviderIdentity::new(AccountProvider::Chatgpt, "pat-provider-3").unwrap();
					auth.bundle = route_pat_bundle(3);
				}
			}

			service.poll_deferred_switch_at(&fd, &owner).await.unwrap();

			if changed_identity {
				assert_eq!(shared.project_attempts.load(Ordering::Relaxed), 0);
				assert_eq!(
					deferred_switch::pending_switch_at(&fd, &owner).unwrap().state,
					DeferredCodexAccountSwitchState::Blocked {
						reason: AccountCommandRejectionDto::AuthSourceAccountUnknown
					}
				);
			} else {
				assert_eq!(shared.project_attempts.load(Ordering::Relaxed), 1);
				assert!(deferred_switch::pending_switch_at(&fd, &owner).is_none());
				assert_eq!(shared.state.lock().unwrap().bundle.access_token(), "synthetic-pat-2");
				assert!(matches!(
					service.codex_auth_projection().await,
					super::CodexAuthProjectionInspection::Current { account_id, .. }
						if account_id == target
				));

				// The target can already be current after a native app exits.
				let request = IdempotencyKey::new("deferred-2").unwrap();

				service.store_deferred_switch(&fd, &owner, &request, &target).await.unwrap();

				shared.state.lock().unwrap().sequence += 1;

				service.poll_deferred_switch_at(&fd, &owner).await.unwrap();

				assert_eq!(shared.project_attempts.load(Ordering::Relaxed), 1);
				assert!(deferred_switch::pending_switch_at(&fd, &owner).is_none());
				assert!(matches!(
					service.codex_auth_projection().await,
					super::CodexAuthProjectionInspection::Current { account_id, .. }
						if account_id == target
				));
			}
		}
	}

	async fn install_route_pat_account(
		store: &SqliteStore,
		service: &AccountService,
		index: i32,
	) -> AccountId {
		let account = AccountId::new(format!("21000000-0000-4000-8000-{index:012}")).unwrap();
		let operation =
			AccountOperationId::new(format!("22000000-0000-4000-8000-{index:012}")).unwrap();
		let command =
			CommandIdentity::new(format!("pat-import-{index}"), b"synthetic import").unwrap();
		let AccountCommandReceiptClaim::Owned(lease) = store
			.reserve_account_command(&command, AccountCommandKind::Import, account.as_str(), None)
			.await
			.unwrap()
		else {
			panic!("new receipt")
		};
		let provider =
			ProviderIdentity::new(AccountProvider::Chatgpt, format!("pat-provider-{index}"))
				.unwrap();
		let response = service
			.install_credentials_command(
				lease,
				operation,
				account.clone(),
				AccountOperationKind::Import,
				super::stable_account_alias(&provider),
				true,
				provider,
				route_pat_bundle(index),
				|result| {
					assert!(result.is_ok());

					Ok(serde_json::json!({"outcome":"imported"}))
				},
			)
			.await
			.unwrap();

		assert_eq!(response["outcome"], "imported");

		account
	}

	async fn assert_pat_route_readback(service: &AccountService, target: &AccountId) {
		let snapshot = service.shared_auth.read_current_exact().unwrap();
		let account = service.inspect(target).await.unwrap().account;

		assert!(
			service
				.confirm_shared_auth_target_locked(target, account.revision, &snapshot)
				.await
				.unwrap()
				.is_some()
		);

		let process = service.process_credential(target, account.revision).await.unwrap();

		assert_eq!(process.stored.bundle().access_token(), "synthetic-pat-2");
		assert_eq!(process.stored.bundle().refresh_token(), None);

		drop(process);

		let unknown = SharedCodexAuthSnapshot::PersonalAccessToken {
			version: snapshot.version().clone(),
			token: Zeroizing::new("unimported-external-pat".into()),
		};

		assert!(matches!(
			service.codex_switch_source(unknown).await,
			Err(AccountLifecycleError::AuthSourceAccountUnknown)
		));
	}

	#[tokio::test]
	async fn quiescent_route_distinguishes_unknown_source_and_conflicting_credential() {
		for conflict in [false, true] {
			let (_directory, store, service, account_id, shared) =
				independently_owned_observation_service(Err(CredentialRefreshError::Unavailable))
					.await;

			if conflict {
				let mut state = shared.state.lock().unwrap();

				state.provider =
					ProviderIdentity::new(AccountProvider::Chatgpt, "observed-account").unwrap();
				state.bundle = shared_bundle("observed-account", "different-expired-access", 1);
			}

			let service = service.with_shared_auth_coordinator(test_coordinator(
				shared.clone(),
				CodexLiveness::Quiescent,
			));

			service
				.attest_callback_capability(super::CodexAccountCapabilityAttestation {
					build_identity: "codex-test-build".into(),
					executable_sha256: "1".repeat(64),
					schema_sha256: "2".repeat(64),
					callback_profile_sha256: "1".repeat(64),
					login_chatgpt_auth_tokens: true,
					refresh_callback: true,
				})
				.await
				.unwrap();

			let before = store.read_account_routing_control().await.unwrap();
			let command = CommandIdentity::new("route-failure", b"route").unwrap();
			let AccountCommandReceiptClaim::Owned(lease) = store
				.reserve_account_command(
					&command,
					AccountCommandKind::SwitchCodexAccount,
					account_id.as_str(),
					None,
				)
				.await
				.unwrap()
			else {
				panic!("new receipt");
			};

			service
				.switch_codex_account_command(lease, &account_id, None, move |result| {
					if conflict {
						assert!(matches!(
							result,
							Err(super::CodexAccountSwitchFailure::Lifecycle(
								AccountLifecycleError::AuthCredentialConflict
							))
						));
					} else {
						assert!(matches!(
							result,
							Err(super::CodexAccountSwitchFailure::ReplaceSharedLogin { .. })
						));
					}

					Ok(serde_json::json!({"outcome":"rejected"}))
				})
				.await
				.unwrap();

			assert_eq!(shared.project_attempts.load(Ordering::Relaxed), 0);
			assert_eq!(store.read_account_routing_control().await.unwrap(), before);
		}
	}

	async fn independently_owned_observation_service(
		refresh: Result<CredentialRefreshResult, CredentialRefreshError>,
	) -> ObservationFixture {
		observation_service_with_expiry(refresh, 1).await
	}

	async fn observation_service_with_expiry(
		refresh: Result<CredentialRefreshResult, CredentialRefreshError>,
		expiry: i64,
	) -> ObservationFixture {
		observation_service_for_provider(refresh, expiry, "observed-account").await
	}

	async fn observation_service_for_provider(
		refresh: Result<CredentialRefreshResult, CredentialRefreshError>,
		expiry: i64,
		provider_id: &str,
	) -> ObservationFixture {
		observation_service_with_bundle(
			refresh,
			provider_id,
			shared_bundle(provider_id, "expired-access", expiry),
		)
		.await
	}

	async fn observation_service_with_bundle(
		refresh: Result<CredentialRefreshResult, CredentialRefreshError>,
		provider_id: &str,
		bundle: CredentialSecretBundle,
	) -> ObservationFixture {
		let directory = tempfile::tempdir().expect("temporary product root");
		let root = DecodexRoot::new(fs::canonicalize(directory.path()).expect("canonical root"))
			.expect("typed product root");
		let store = SqliteStore::open(&root.paths()).expect("open product store");
		let credentials: Arc<dyn HostCredentialStore> =
			Arc::new(SqliteCredentialStore::new(store.clone()));
		let account_id =
			AccountId::new("21000000-0000-4000-8000-000000000041").expect("account identity");
		let provider = ProviderIdentity::new(AccountProvider::Chatgpt, provider_id)
			.expect("provider identity");
		let enrollment_id = AccountOperationId::new("22000000-0000-4000-8000-000000000041")
			.expect("enrollment identity");
		let binding = bundle
			.binding_for(
				&account_id,
				&enrollment_id,
				CredentialVersion::new(1).expect("initial version"),
				&provider,
			)
			.expect("initial binding");

		account_service::accepted_phase(
			store
				.prepare_account_operation(&AccountOperationPreparation {
					operation_id: enrollment_id.clone(),
					account_id: account_id.clone(),
					kind: AccountOperationKind::Enroll,
					display_label: Some(account_service::stable_account_alias(&provider)),
					enabled: Some(true),
					expected_account_revision: None,
					expected: None,
					target: Some(binding.clone()),
					provider: provider.clone(),
				})
				.await
				.expect("prepare enrollment"),
		)
		.expect("accept enrollment");

		credentials.create(&account_id, &binding, bundle).expect("create credential");

		account_service::accepted_phase(
			store
				.advance_account_operation(
					&enrollment_id,
					AccountOperationPhase::Prepared,
					AccountOperationPhase::StoreApplied,
					None,
				)
				.await
				.expect("record credential"),
		)
		.expect("accept store effect");
		account_service::accepted_phase(
			store
				.advance_account_operation(
					&enrollment_id,
					AccountOperationPhase::StoreApplied,
					AccountOperationPhase::Committed,
					None,
				)
				.await
				.expect("commit enrollment"),
		)
		.expect("accept enrollment commit");

		let shared = Arc::new(RefreshRaceSharedAuthFile::new(
			"shared-other-account",
			shared_bundle("shared-other-account", "shared-access", i64::MAX),
		));
		let service = AccountService::new(
			store.clone(),
			credentials,
			Arc::new(OneRefresh(std::sync::Mutex::new(Some(refresh)))),
		)
		.with_shared_auth_coordinator(test_coordinator(
			Arc::clone(&shared) as Arc<dyn SharedAuthFilePort>,
			CodexLiveness::MayBeRunning,
		));

		(directory, store, service, account_id, shared)
	}

	#[tokio::test]
	async fn unavailable_agent_route_preserves_credential_recovery_reason() {
		let (_directory, store, service, account_id, _shared) =
			independently_owned_observation_service(Err(CredentialRefreshError::Unavailable)).await;

		service.set_callback_capability("fixture".into(), true);

		let revision = service.inspect(&account_id).await.unwrap().account.revision;
		let identity =
			CommandIdentity::new("disable-route-test", b"disable fixture account").unwrap();
		let AccountCommandReceiptClaim::Owned(lease) = store
			.reserve_account_command(
				&identity,
				AccountCommandKind::SetEnabled,
				account_id.as_str(),
				Some(revision),
			)
			.await
			.unwrap()
		else {
			panic!("disable owner")
		};
		let changes = service.quota_changes();

		service
			.set_account_enabled_command(lease, &account_id, revision, false, |_, _| {
				Ok(serde_json::json!({"disabled":true}))
			})
			.await
			.unwrap();

		assert!(changes.has_changed().unwrap());

		let failure =
			service.select_agent_route(Some(&account_id), OBSERVED_AT_MICROS).await.unwrap_err();

		assert_eq!(failure.recovery, decodex_core::AccountSelectionRecovery::EnableAccount);
		assert_eq!(failure.account_id.as_ref(), Some(&account_id));
	}

	#[tokio::test]
	async fn explicit_process_selection_checks_readiness_without_changing_shared_auth_or_routing() {
		let (_directory, store, service, account_id, shared) =
			independently_owned_observation_service(Err(CredentialRefreshError::Unavailable)).await;
		let routing = store.read_account_routing_control().await.unwrap();
		let selected = service.select_agent_route(Some(&account_id), OBSERVED_AT_MICROS).await;

		assert!(selected.is_err(), "missing callback authority must reject process selection");
		assert_eq!(shared.project_attempts.load(Ordering::Relaxed), 0);
		assert_eq!(store.read_account_routing_control().await.unwrap(), routing);
	}

	#[tokio::test]
	async fn initial_account_observation_waits_for_checks_and_finishes_on_provider_failure() {
		let (_directory, _store, service, _account, shared) =
			independently_owned_observation_service(Err(CredentialRefreshError::Unavailable)).await;
		let observations = AccountObservationService::new(Arc::new(service), None, None, None);
		let initial = observations.wait_for_initial_observation(None);

		tokio::pin!(initial);

		assert!(futures_util::poll!(initial.as_mut()).is_pending());

		let (stop, stopped) = watch::channel(false);
		let daemon = tokio::spawn(observations.clone().daemon_service(stopped));

		time::timeout(std::time::Duration::from_secs(1), initial)
			.await
			.expect("failed provider checks must finish startup, not leave a loading screen");

		assert_eq!(shared.project_attempts.load(Ordering::Relaxed), 0);

		observations.request_refresh();

		let refreshed = observations.wait_for_initial_observation(None);

		tokio::pin!(refreshed);

		assert!(futures_util::poll!(refreshed.as_mut()).is_ready());

		stop.send_replace(true);
		daemon.await.unwrap();
	}

	#[tokio::test]
	async fn initial_account_observation_finishes_without_accounts() {
		let directory = tempfile::tempdir().unwrap();
		let root = DecodexRoot::new(directory.path().canonicalize().unwrap()).unwrap();
		let store = SqliteStore::open(&root.paths()).unwrap();
		let service = AccountService::new(
			store.clone(),
			Arc::new(SqliteCredentialStore::new(store)),
			Arc::new(UnusedCredentialRefresher),
		);
		let observations = AccountObservationService::new(Arc::new(service), None, None, None);
		let (stop, stopped) = watch::channel(false);
		let daemon = tokio::spawn(observations.clone().daemon_service(stopped));

		time::timeout(
			std::time::Duration::from_secs(1),
			observations.wait_for_initial_observation(None),
		)
		.await
		.expect("an empty registry needs no provider wait");

		stop.send_replace(true);
		daemon.await.unwrap();
	}

	#[tokio::test]
	async fn recovery_preparation_rechecks_current_account_revision_and_observation() {
		let (_directory, store, service, account, shared) =
			independently_owned_observation_service(Err(CredentialRefreshError::Unavailable)).await;
		let service = Arc::new(service);
		let revision = service.inspect(&account).await.unwrap().account.revision;
		let observations = AccountObservationService::new(Arc::clone(&service), None, None, None);

		observations
			.cache_recovery_fixture(
				account.clone(),
				revision,
				recovery_usage("Limit reached"),
				"observed-account",
				"fixture-user",
			)
			.await;

		let entity = EntityId::new(account.as_str()).unwrap();
		let source = observations.recovery(&entity, EntityRevision(revision as u64)).await;

		assert!(matches!(
			observations.prepare_recovery(&source, AccountRecoveryAction::ViewUsage).await,
			AccountRecoveryPreparation::Ready {
				destination: AccountRecoveryDestination::OpenUrl(_),
				..
			}
		));
		assert!(
			matches!(
				observations.prepare_recovery(&source, AccountRecoveryAction::ResetUsage).await,
				AccountRecoveryPreparation::Unavailable
			),
			"unoffered action must not be substituted"
		);

		observations.invalidate_account(&account).await;

		assert!(matches!(
			observations.prepare_recovery(&source, AccountRecoveryAction::ViewUsage).await,
			AccountRecoveryPreparation::Unavailable
		));

		observations
			.cache_recovery_fixture(
				account.clone(),
				revision,
				recovery_usage("New limit"),
				"observed-account",
				"fixture-user",
			)
			.await;

		assert!(
			matches!(
				observations.prepare_recovery(&source, AccountRecoveryAction::ViewUsage).await,
				AccountRecoveryPreparation::Unavailable
			),
			"changed copy invalidates an old click even at the same account revision"
		);

		let current = observations.recovery(&entity, EntityRevision(revision as u64)).await;

		assert!(matches!(
			observations.prepare_recovery(&current, AccountRecoveryAction::ViewUsage).await,
			AccountRecoveryPreparation::Ready {
				destination: AccountRecoveryDestination::OpenUrl(_),
				..
			}
		));

		let identity =
			CommandIdentity::new("disable-before-recovery", b"disable fixture account").unwrap();
		let AccountCommandReceiptClaim::Owned(lease) = store
			.reserve_account_command(
				&identity,
				AccountCommandKind::SetEnabled,
				account.as_str(),
				Some(revision),
			)
			.await
			.unwrap()
		else {
			panic!("disable owner")
		};

		service
			.set_account_enabled_command(lease, &account, revision, false, |_, _| {
				Ok(serde_json::json!({"disabled":true}))
			})
			.await
			.unwrap();

		let disabled = service.inspect(&account).await.unwrap().account;

		assert!(!disabled.enabled);
		assert!(disabled.revision > revision);
		assert!(matches!(
			observations.prepare_recovery(&current, AccountRecoveryAction::ViewUsage).await,
			AccountRecoveryPreparation::Unavailable
		));
		assert!(matches!(
			service.process_credential(&account, revision).await,
			Err(AccountLifecycleError::StaleAccount)
		));

		let restarted = AccountObservationService::new(service, None, None, None);

		assert!(matches!(
			restarted.prepare_recovery(&current, AccountRecoveryAction::ViewUsage).await,
			AccountRecoveryPreparation::Unavailable
		));
		assert_eq!(shared.project_attempts.load(Ordering::Relaxed), 0);
	}

	async fn prepare_refresh_process(
		store: &SqliteStore,
		account: &AccountRecord,
	) -> (decodex_core::ProcessGenerationId, ProcessGenerationAccountBinding) {
		let profile = "a".repeat(64);

		store
			.attest_codex_account_capability(&super::CodexAccountCapabilityAttestation {
				build_identity: "refresh-fixture".into(),
				executable_sha256: profile.clone(),
				schema_sha256: profile.clone(),
				callback_profile_sha256: profile.clone(),
				login_chatgpt_auth_tokens: true,
				refresh_callback: true,
			})
			.await
			.unwrap();
		store
			.create_agent_work_item(AgentWorkItem {
				id: "refresh-root".into(),
				parent_goal_id: None,
				kind: AgentWorkKind::Goal,
				title: "Refresh fixture".into(),
				instructions: "No provider work".into(),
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

		let generation = ProcessGenerationId::new("81000000-0000-4000-8000-000000000001").unwrap();
		let initial = ProcessGenerationAccountBinding::new(
			account.revision,
			account.credential.clone().unwrap(),
			profile.clone(),
		)
		.unwrap();
		let intent = ProcessGenerationIntent {
			generation_id: generation.clone(),
			account_id: account.account_id.clone(),
			runner_identity: ProcessRunnerIdentity::new(format!("sha256:{profile}")).unwrap(),
			intended_boot_id: ProcessBootIdentity::new("fixture-boot").unwrap(),
			control_kind: ProcessControlKind::StdioOnlyBestEffortEof,
			isolation_kind: ProcessIsolationKind::Session,
			execution_authorization: ProcessExecutionAuthorization::new(
				ProcessExecutionEpochId::new("82000000-0000-4000-8000-000000000001").unwrap(),
				profile,
			)
			.unwrap(),
		};

		assert!(matches!(
			store
				.prepare_agent_bound_process_generation(
					&intent,
					&initial,
					"refresh-root",
					"refresh-process"
				)
				.await
				.unwrap(),
			decodex_database::PrepareProcessGenerationOutcome::Fresh(_)
		));

		(generation, initial)
	}

	async fn mark_refresh_process_ready(store: &SqliteStore, generation: &ProcessGenerationId) {
		let identity = decodex_core::ProcessIdentity::new(
			ProcessBootIdentity::new("fixture-boot").unwrap(),
			1_234,
			decodex_core::ProcessStartIdentity::new("fixture-start").unwrap(),
			1_234,
			1_234,
		)
		.unwrap();

		assert!(matches!(
			store.bind_process_generation_identity(generation, 1, &identity).await.unwrap(),
			decodex_database::ProcessGenerationMutationOutcome::Applied(_)
		));
		assert!(matches!(
			store.mark_process_generation_ready(generation, 2).await.unwrap(),
			decodex_database::ProcessGenerationMutationOutcome::Applied(_)
		));
	}

	#[tokio::test]
	async fn usage_activity_follows_ready_processes_and_the_shared_sign_in() {
		let (_directory, store, service, id, _) =
			independently_owned_observation_service(Err(CredentialRefreshError::Unavailable)).await;
		let accounts = service.list().await.unwrap();

		assert!(service.active_observation_accounts(&accounts).await.is_empty());

		let (generation, _) = prepare_refresh_process(&store, &accounts[0].account).await;

		assert!(service.active_observation_accounts(&accounts).await.is_empty());

		mark_refresh_process_ready(&store, &generation).await;

		assert!(service.active_observation_accounts(&accounts).await.contains(&id));

		store.mark_process_generation_stopping(&generation, 3).await.unwrap();

		assert!(service.active_observation_accounts(&accounts).await.is_empty());

		let shared = Arc::new(RefreshRaceSharedAuthFile::new(
			"observed-account",
			shared_bundle("observed-account", "shared-access", i64::MAX),
		));
		let service = service
			.with_shared_auth_coordinator(test_coordinator(shared, CodexLiveness::MayBeRunning));

		// The shared sign-in must first pass the native file stability check.
		assert!(service.active_observation_accounts(&accounts).await.is_empty());
		assert!(service.active_observation_accounts(&accounts).await.contains(&id));
	}

	#[tokio::test]
	async fn live_process_rotates_twice_and_other_consumers_reuse_the_committed_successor() {
		struct Rotating(std::sync::atomic::AtomicUsize);

		impl CredentialRefreshPort for Rotating {
			fn refresh(
				&self,
				_: &CredentialSecretBundle,
			) -> Result<CredentialRefreshResult, CredentialRefreshError> {
				let n = self.0.fetch_add(1, Ordering::SeqCst) + 1;

				Ok(CredentialRefreshResult {
					returned_provider: ProviderIdentity::new(
						AccountProvider::Chatgpt,
						"observed-account",
					)
					.unwrap(),
					bundle: shared_bundle("observed-account", &format!("rotated-{n}"), i64::MAX),
				})
			}
		}

		let (_directory, store, mut service, account_id, _) =
			independently_owned_observation_service(Err(CredentialRefreshError::Unavailable)).await;
		let rotating = Arc::new(Rotating(std::sync::atomic::AtomicUsize::new(0)));

		service.refresher = rotating.clone();
		service = service.with_shared_auth_coordinator(test_coordinator(
			Arc::new(UnmanagedSharedAuthFile),
			CodexLiveness::Quiescent,
		));

		let account = service.inspect(&account_id).await.unwrap().account;
		let (generation, initial) = prepare_refresh_process(&store, &account).await;
		let first = service
			.refresh_for_process(
				AccountOperationId::generate().unwrap(),
				&account_id,
				(&generation, &initial),
				Some("observed-account"),
				&initial.credential,
			)
			.await
			.unwrap();
		let second = service
			.refresh_for_process(
				AccountOperationId::generate().unwrap(),
				&account_id,
				(&generation, &initial),
				Some("observed-account"),
				first.binding(),
			)
			.await
			.unwrap();

		assert_eq!(second.binding().version.get(), 3);
		assert_eq!(second.access_token(), "rotated-2");
		assert_eq!(rotating.0.load(Ordering::SeqCst), 2);

		let (a, b) = tokio::join!(
			service.refresh_for_process(
				AccountOperationId::generate().unwrap(),
				&account_id,
				(&generation, &initial),
				None,
				&initial.credential
			),
			service.refresh_for_process(
				AccountOperationId::generate().unwrap(),
				&account_id,
				(&generation, &initial),
				None,
				first.binding()
			),
		);

		assert_eq!(a.unwrap().binding(), second.binding());
		assert_eq!(b.unwrap().binding(), second.binding());
		assert_eq!(rotating.0.load(Ordering::SeqCst), 2);
		assert!(matches!(
			service
				.refresh_for_process(
					AccountOperationId::generate().unwrap(),
					&account_id,
					(&generation, &initial),
					Some("other-account"),
					second.binding()
				)
				.await,
			Err(AccountLifecycleError::ProviderMismatch)
		));

		let persisted =
			store.read_bound_process_generations(Some(&account_id), false, 1).await.unwrap();

		assert_eq!(
			persisted[0].account_binding.as_ref(),
			Some(&initial),
			"refresh must not rewrite launch evidence"
		);
	}

	#[tokio::test]
	async fn independent_observation_refresh_rotates_only_the_target_account() {
		let refreshed = CredentialRefreshResult {
			returned_provider: ProviderIdentity::new(AccountProvider::Chatgpt, "observed-account")
				.expect("provider identity"),
			bundle: shared_bundle("observed-account", "fresh-access", i64::MAX),
		};
		let (_directory, _store, service, account_id, shared) =
			independently_owned_observation_service(Ok(refreshed)).await;
		let routing_before = service.routing_control().await.expect("routing before refresh");

		service
			.refresh_for_observation(
				AccountOperationId::new("22000000-0000-4000-8000-000000000042")
					.expect("refresh identity"),
				&account_id,
				1,
			)
			.await
			.expect("independently owned observation refresh");

		let account = service.inspect(&account_id).await.expect("refreshed account").account;

		assert_eq!(account.revision, 2);
		assert_eq!(account.credential.expect("refreshed binding").version.get(), 2);
		assert!(account.unsettled_operation.is_none());
		assert_eq!(shared.current_tokens().0, "shared-access");
		assert_eq!(shared.project_attempts.load(Ordering::Relaxed), 0);
		assert_eq!(service.routing_control().await.expect("routing after refresh"), routing_before);
	}

	#[tokio::test]
	async fn quiescent_unmanaged_shared_auth_allows_unowned_observation_refresh() {
		let refreshed = CredentialRefreshResult {
			returned_provider: ProviderIdentity::new(AccountProvider::Chatgpt, "observed-account")
				.expect("provider identity"),
			bundle: shared_bundle("observed-account", "fresh-access", i64::MAX),
		};
		let (_directory, _store, service, account_id, _shared) =
			independently_owned_observation_service(Ok(refreshed)).await;
		let service = service.with_shared_auth_coordinator(test_coordinator(
			Arc::new(UnmanagedSharedAuthFile),
			CodexLiveness::Quiescent,
		));

		service
			.refresh_for_observation(
				AccountOperationId::new("22000000-0000-4000-8000-000000000049")
					.expect("refresh identity"),
				&account_id,
				1,
			)
			.await
			.expect("quiescent unmanaged observation refresh");

		assert_eq!(
			service.inspect(&account_id).await.expect("refreshed account").account.revision,
			2
		);
	}

	#[tokio::test]
	async fn rejected_observation_refresh_with_expired_access_requires_recovery_without_retrying() {
		let rejection = account_service::classify_refresh_http_failure(
			reqwest::StatusCode::BAD_REQUEST,
			br#"{"error":{"code":"INVALID_GRANT"}}"#,
		);
		let (_directory, store, service, account_id, _shared) =
			independently_owned_observation_service(Err(rejection)).await;
		let operation_id = AccountOperationId::new("22000000-0000-4000-8000-000000000043")
			.expect("refresh identity");

		assert!(matches!(
			service.refresh_for_observation(operation_id.clone(), &account_id, 1).await,
			Err(AccountLifecycleError::Refresh(CredentialRefreshError::Rejected))
		));

		let operation = store
			.read_account_operation(&operation_id)
			.await
			.expect("read refresh")
			.expect("refresh journal");

		assert_eq!(operation.phase, AccountOperationPhase::RecoveryRequired);
		assert_eq!(operation.recovery_code.as_deref(), Some("provider_refresh_rejected"));

		let account = service.inspect(&account_id).await.expect("account recovery").account;

		assert_eq!(account.lifecycle_readiness, AccountLifecycleReadiness::OperationUnsettled);
		assert_eq!(
			account.unsettled_operation.expect("exact recovery operation").operation_id,
			operation_id
		);
		assert!(matches!(
			service.api_credential_for_observation(&account_id, Duration::ZERO).await,
			Err(AccountLifecycleError::NotReady(AccountLifecycleReadiness::OperationUnsettled))
		));
	}

	#[tokio::test]
	async fn accepted_access_recovers_a_rejected_refresh_without_changing_credentials() {
		let (_directory, store, service, account_id, shared) =
			observation_service_with_expiry(Err(CredentialRefreshError::Rejected), i64::MAX).await;
		let before = service.inspect(&account_id).await.unwrap().account;
		let operation_id = AccountOperationId::generate().unwrap();

		assert!(matches!(
			service
				.refresh_for_observation(operation_id.clone(), &account_id, before.revision)
				.await,
			Err(AccountLifecycleError::Refresh(CredentialRefreshError::Rejected))
		));

		let credential =
			service.api_credential_for_observation(&account_id, Duration::ZERO).await.unwrap();

		assert!(credential.is_recovery_probe());
		assert_eq!(Some(&credential.binding), before.credential.as_ref());
		assert_eq!(
			store.read_account_operation(&operation_id).await.unwrap().unwrap().phase,
			AccountOperationPhase::RecoveryRequired
		);

		service.accept_observation_recovery(&credential).await.unwrap();

		drop(credential);

		let after = service.inspect(&account_id).await.unwrap().account;

		assert_eq!(after.revision, before.revision);
		assert_eq!(after.credential, before.credential);
		assert!(after.unsettled_operation.is_none());
		assert_ne!(after.lifecycle_readiness, AccountLifecycleReadiness::OperationUnsettled);
		assert_eq!(
			store.read_account_operation(&operation_id).await.unwrap().unwrap().phase,
			AccountOperationPhase::Cancelled
		);
		assert_eq!(shared.project_attempts.load(Ordering::Relaxed), 0);

		let restarted = AccountService::new(
			store.clone(),
			Arc::new(SqliteCredentialStore::new(store)),
			Arc::new(UnusedCredentialRefresher),
		);

		assert!(restarted.reconcile_startup().await.unwrap().manual_recovery.is_empty());
		assert!(
			restarted.inspect(&account_id).await.unwrap().account.unsettled_operation.is_none()
		);
	}

	#[tokio::test]
	async fn unfinished_access_probe_keeps_recovery_and_does_not_refresh() {
		let (_directory, store, service, account_id, shared) =
			observation_service_with_expiry(Err(CredentialRefreshError::Rejected), i64::MAX).await;
		let operation_id = AccountOperationId::generate().unwrap();

		assert!(
			service.refresh_for_observation(operation_id.clone(), &account_id, 1).await.is_err()
		);

		for _ in 0..2 {
			let credential =
				service.api_credential_for_observation(&account_id, Duration::ZERO).await.unwrap();

			assert!(credential.is_recovery_probe());

			drop(credential);

			assert_eq!(
				store.read_account_operation(&operation_id).await.unwrap().unwrap().phase,
				AccountOperationPhase::RecoveryRequired
			);
		}

		assert_eq!(shared.project_attempts.load(Ordering::Relaxed), 0);
	}

	#[tokio::test]
	async fn rejected_refresh_adopts_a_newer_same_account_auth_file_without_provider_refresh() {
		let (_directory, store, service, account_id, original_shared) =
			independently_owned_observation_service(Err(CredentialRefreshError::Rejected)).await;
		let operation_id = AccountOperationId::generate().unwrap();

		assert!(
			service.refresh_for_observation(operation_id.clone(), &account_id, 1).await.is_err()
		);

		let native = Arc::new(RefreshRaceSharedAuthFile::new(
			"observed-account",
			shared_bundle("observed-account", "native-successor", i64::MAX),
		));
		let service = service.with_shared_auth_coordinator(test_coordinator(
			native.clone(),
			CodexLiveness::MayBeRunning,
		));
		let credential =
			service.api_credential_for_observation(&account_id, Duration::ZERO).await.unwrap();

		assert!(!credential.is_recovery_probe());
		assert_eq!(credential.stored.bundle().access_token(), "native-successor");
		assert_eq!(credential.binding.version.get(), 2);

		drop(credential);

		assert!(service.inspect(&account_id).await.unwrap().account.unsettled_operation.is_none());
		assert_eq!(
			store.read_account_operation(&operation_id).await.unwrap().unwrap().phase,
			AccountOperationPhase::Cancelled
		);
		assert_eq!(native.project_attempts.load(Ordering::Relaxed), 0);
		assert_eq!(original_shared.project_attempts.load(Ordering::Relaxed), 0);
	}

	#[tokio::test]
	async fn rejected_refresh_does_not_adopt_another_account_or_an_older_auth_file() {
		for (provider, expiry) in
			[("another-account", i64::MAX), ("observed-account", i64::MAX - 1)]
		{
			let (_directory, store, service, account_id, _shared) =
				observation_service_with_expiry(Err(CredentialRefreshError::Rejected), i64::MAX)
					.await;
			let operation_id = AccountOperationId::generate().unwrap();

			assert!(
				service
					.refresh_for_observation(operation_id.clone(), &account_id, 1)
					.await
					.is_err()
			);

			let native = Arc::new(RefreshRaceSharedAuthFile::new(
				provider,
				shared_bundle(provider, "unrelated-access", expiry),
			));
			let service = service.with_shared_auth_coordinator(test_coordinator(
				native.clone(),
				CodexLiveness::MayBeRunning,
			));
			let credential =
				service.api_credential_for_observation(&account_id, Duration::ZERO).await.unwrap();

			assert!(credential.is_recovery_probe());
			assert_eq!(credential.stored.bundle().access_token(), "expired-access");
			assert_eq!(credential.binding.version.get(), 1);

			drop(credential);

			assert_eq!(
				store.read_account_operation(&operation_id).await.unwrap().unwrap().phase,
				AccountOperationPhase::RecoveryRequired
			);
			assert_eq!(native.project_attempts.load(Ordering::Relaxed), 0);
		}
	}

	#[tokio::test]
	async fn ambiguous_refresh_stays_fenced_with_valid_access_and_a_native_successor() {
		let (_directory, _store, service, account_id, _shared) =
			observation_service_with_expiry(Err(CredentialRefreshError::Ambiguous), i64::MAX).await;

		assert!(
			service
				.refresh_for_observation(AccountOperationId::generate().unwrap(), &account_id, 1)
				.await
				.is_err()
		);

		let native = Arc::new(RefreshRaceSharedAuthFile::new(
			"observed-account",
			shared_bundle("observed-account", "native-successor", i64::MAX),
		));
		let service = service.with_shared_auth_coordinator(test_coordinator(
			native.clone(),
			CodexLiveness::MayBeRunning,
		));

		assert!(matches!(
			service.api_credential_for_observation(&account_id, Duration::ZERO).await,
			Err(AccountLifecycleError::NotReady(AccountLifecycleReadiness::OperationUnsettled))
		));
		assert_eq!(native.project_attempts.load(Ordering::Relaxed), 0);
	}

	#[tokio::test]
	async fn rejected_refresh_allows_logout_and_durable_command_replay() {
		for use_command in [false, true] {
			let (_directory, store, service, account_id, shared) =
				independently_owned_observation_service(Err(CredentialRefreshError::Rejected))
					.await;
			let recovery_id = AccountOperationId::new("22000000-0000-4000-8000-000000000043")
				.expect("refresh identity");

			assert!(
				service.refresh_for_observation(recovery_id.clone(), &account_id, 1).await.is_err()
			);

			let logout_id = AccountOperationId::new("22000000-0000-4000-8000-000000000044")
				.expect("logout identity");

			if use_command {
				let command =
					CommandIdentity::new("logout-after-rejection", b"remove exact account")
						.expect("command identity");
				let AccountCommandReceiptClaim::Owned(lease) = store
					.reserve_account_command(
						&command,
						AccountCommandKind::Logout,
						account_id.as_str(),
						Some(1),
					)
					.await
					.expect("reserve logout")
				else {
					panic!("new logout receipt")
				};
				let response = service
					.logout_command(lease, logout_id.clone(), &account_id, 1, |result| {
						let account = result.expect("logout must succeed after rejected refresh");

						Ok(
							serde_json::json!({"revision":account.revision, "tombstoned":account.tombstoned}),
						)
					})
					.await
					.expect("complete logout command");

				assert_eq!(response, serde_json::json!({"revision":2,"tombstoned":true}));

				let AccountCommandReceiptClaim::Replayed(replayed) = store
					.reserve_account_command(
						&command,
						AccountCommandKind::Logout,
						account_id.as_str(),
						Some(1),
					)
					.await
					.expect("replay logout")
				else {
					panic!("terminal logout receipt")
				};

				assert_eq!(response, replayed);
			} else {
				let account = service
					.logout(logout_id.clone(), &account_id, 1)
					.await
					.expect("logout after rejected refresh");

				assert!(account.tombstoned);
			}

			assert!(service.list().await.expect("remaining accounts").is_empty());

			let recovery = store.read_account_operation(&recovery_id).await.unwrap().unwrap();

			assert_eq!(recovery.recovery_code.as_deref(), Some("provider_refresh_rejected"));
			assert_eq!(recovery.superseded_by_operation_id, Some(logout_id));
			assert_eq!(shared.current_tokens().0, "shared-access");
			assert_eq!(shared.project_attempts.load(Ordering::Relaxed), 0);

			let restarted = AccountService::new(
				store.clone(),
				Arc::new(SqliteCredentialStore::new(store)),
				Arc::new(UnusedCredentialRefresher),
			);

			assert!(restarted.reconcile_startup().await.unwrap().manual_recovery.is_empty());
			assert!(restarted.list().await.unwrap().is_empty());
		}
	}

	#[tokio::test]
	async fn ambiguous_refresh_still_blocks_logout_without_changing_credentials() {
		let (_directory, store, service, account_id, _shared) =
			independently_owned_observation_service(Err(CredentialRefreshError::Ambiguous)).await;
		let recovery_id = AccountOperationId::new("22000000-0000-4000-8000-000000000043")
			.expect("refresh identity");

		assert!(
			service.refresh_for_observation(recovery_id.clone(), &account_id, 1).await.is_err()
		);

		let before = service.load_account(&account_id).await.unwrap();
		let logout_id = AccountOperationId::new("22000000-0000-4000-8000-000000000044")
			.expect("logout identity");

		assert!(matches!(
			service.logout(logout_id.clone(), &account_id, 1).await,
			Err(AccountLifecycleError::OperationRejected(
				decodex_database::AccountLifecycleRejection::OperationUnsettled
			))
		));
		assert_eq!(service.load_account(&account_id).await.unwrap(), before);
		assert!(
			service
				.credentials
				.read_exact(&account_id, before.credential.as_ref().unwrap())
				.is_ok()
		);
		assert!(store.read_account_operation(&logout_id).await.unwrap().is_none());
		assert!(
			store
				.read_account_operation(&recovery_id)
				.await
				.unwrap()
				.unwrap()
				.superseded_by_operation_id
				.is_none()
		);
	}

	#[tokio::test]
	async fn transient_observation_refresh_failure_remains_retryable() {
		let (_directory, store, service, account_id, _shared) =
			independently_owned_observation_service(Err(CredentialRefreshError::Unavailable)).await;
		let operation_id = AccountOperationId::new("22000000-0000-4000-8000-000000000044")
			.expect("refresh identity");

		assert!(matches!(
			service.refresh_for_observation(operation_id.clone(), &account_id, 1).await,
			Err(AccountLifecycleError::Refresh(CredentialRefreshError::Unavailable))
		));

		let operation = store
			.read_account_operation(&operation_id)
			.await
			.expect("read refresh")
			.expect("refresh journal");

		assert_eq!(operation.phase, AccountOperationPhase::Cancelled);
		assert!(operation.recovery_code.is_none());

		let account = service.inspect(&account_id).await.expect("retryable account").account;

		assert!(account.unsettled_operation.is_none());
		assert_ne!(account.lifecycle_readiness, AccountLifecycleReadiness::OperationUnsettled);
	}

	#[tokio::test]
	async fn ambiguous_observation_refresh_requires_recovery_without_replay() {
		let (directory, store, service, account_id, shared) =
			independently_owned_observation_service(Err(CredentialRefreshError::Ambiguous)).await;
		let operation_id = AccountOperationId::new("22000000-0000-4000-8000-000000000045")
			.expect("refresh identity");

		assert!(matches!(
			service.refresh_for_observation(operation_id.clone(), &account_id, 1).await,
			Err(AccountLifecycleError::Refresh(CredentialRefreshError::Ambiguous))
		));

		let operation = store
			.read_account_operation(&operation_id)
			.await
			.expect("read refresh")
			.expect("refresh journal");

		assert_eq!(operation.phase, AccountOperationPhase::RecoveryRequired);
		assert_eq!(operation.recovery_code.as_deref(), Some("provider_refresh_ambiguous"));
		assert!(matches!(
			service.api_credential_for_observation(&account_id, Duration::ZERO).await,
			Err(AccountLifecycleError::NotReady(AccountLifecycleReadiness::OperationUnsettled))
		));

		drop(service);

		let root = DecodexRoot::new(fs::canonicalize(directory.path()).expect("canonical root"))
			.expect("typed product root");
		let reopened = SqliteStore::open(&root.paths()).expect("reopen product store");
		let reopened_credentials: Arc<dyn HostCredentialStore> =
			Arc::new(SqliteCredentialStore::new(reopened.clone()));
		let restarted = AccountService::new(
			reopened,
			reopened_credentials,
			Arc::new(UnusedCredentialRefresher),
		)
		.with_shared_auth_coordinator(test_coordinator(
			shared as Arc<dyn SharedAuthFilePort>,
			CodexLiveness::MayBeRunning,
		));
		let startup = restarted.reconcile_startup().await.expect("restart ambiguity");

		assert_eq!(startup.manual_recovery, vec![(account_id, operation_id)]);
	}

	#[tokio::test]
	async fn refreshed_access_rejection_stays_durable_until_a_provider_probe_succeeds() {
		let refreshed = CredentialRefreshResult {
			returned_provider: ProviderIdentity::new(AccountProvider::Chatgpt, "observed-account")
				.expect("provider identity"),
			bundle: shared_bundle("observed-account", "fresh-access", i64::MAX),
		};
		let (directory, store, service, account_id, shared) =
			independently_owned_observation_service(Ok(refreshed)).await;
		let routing_before = service.routing_control().await.expect("routing before refresh");

		service
			.refresh_for_observation(
				AccountOperationId::new("22000000-0000-4000-8000-000000000046")
					.expect("refresh identity"),
				&account_id,
				1,
			)
			.await
			.expect("one successful refresh");

		let recovery_id = AccountOperationId::new("22000000-0000-4000-8000-000000000047")
			.expect("access rejection identity");

		service
			.require_observation_reauthentication(recovery_id.clone(), &account_id, 2)
			.await
			.expect("persist access rejection");

		let duplicate_recovery_id = AccountOperationId::new("22000000-0000-4000-8000-000000000048")
			.expect("duplicate access rejection identity");

		assert!(matches!(
			service
				.require_observation_reauthentication(duplicate_recovery_id.clone(), &account_id, 2)
				.await,
			Err(AccountLifecycleError::NotReady(AccountLifecycleReadiness::OperationUnsettled))
		));
		assert!(
			store
				.read_account_operation(&duplicate_recovery_id)
				.await
				.expect("read duplicate access rejection")
				.is_none()
		);

		let recovery = store
			.read_account_operation(&recovery_id)
			.await
			.expect("read access rejection")
			.expect("access rejection journal");

		assert_eq!(recovery.phase, AccountOperationPhase::RecoveryRequired);
		assert_eq!(
			recovery.recovery_code.as_deref(),
			Some("provider_access_rejected_after_refresh")
		);
		assert_eq!(shared.current_tokens().0, "shared-access");
		assert_eq!(shared.project_attempts.load(Ordering::Relaxed), 0);
		assert_eq!(
			service.routing_control().await.expect("routing after rejection"),
			routing_before
		);

		drop(service);

		let root = DecodexRoot::new(fs::canonicalize(directory.path()).expect("canonical root"))
			.expect("typed product root");
		let reopened = SqliteStore::open(&root.paths()).expect("reopen product store");
		let reopened_credentials: Arc<dyn HostCredentialStore> =
			Arc::new(SqliteCredentialStore::new(reopened.clone()));
		let restarted = AccountService::new(
			reopened,
			reopened_credentials,
			Arc::new(UnusedCredentialRefresher),
		)
		.with_shared_auth_coordinator(test_coordinator(
			Arc::clone(&shared) as Arc<dyn SharedAuthFilePort>,
			CodexLiveness::MayBeRunning,
		));
		let startup = restarted.reconcile_startup().await.expect("restart reconciliation");

		assert_eq!(startup.manual_recovery, vec![(account_id.clone(), recovery_id.clone())]);

		let credential =
			restarted.api_credential_for_observation(&account_id, Duration::ZERO).await.unwrap();

		assert!(credential.is_recovery_probe());
		assert_eq!(
			restarted
				.inspect(&account_id)
				.await
				.unwrap()
				.account
				.unsettled_operation
				.unwrap()
				.operation_id,
			recovery_id
		);

		restarted.accept_observation_recovery(&credential).await.unwrap();

		drop(credential);

		assert!(
			restarted.inspect(&account_id).await.unwrap().account.unsettled_operation.is_none()
		);
	}

	#[tokio::test]
	async fn committed_refresh_replay_mirrors_its_successor_without_provider_work() {
		let directory = tempfile::tempdir().expect("temporary product root");
		let root = DecodexRoot::new(fs::canonicalize(directory.path()).expect("canonical root"))
			.expect("typed product root");
		let store = SqliteStore::open(&root.paths()).expect("open product store");
		let credentials: Arc<dyn HostCredentialStore> =
			Arc::new(SqliteCredentialStore::new(store.clone()));
		let provider = ProviderIdentity::new(AccountProvider::Chatgpt, "receipt-provider-account")
			.expect("provider identity");
		let account_id =
			AccountId::new("21000000-0000-4000-8000-000000000031").expect("account identity");
		let enrollment_operation = AccountOperationId::new("22000000-0000-4000-8000-000000000031")
			.expect("enrollment operation");
		let initial_bundle = shared_bundle(provider.account_id(), "initial-access", 2_000_000);
		let shared_auth_file =
			Arc::new(RefreshRaceSharedAuthFile::new(provider.account_id(), initial_bundle.clone()));
		let initial_binding = initial_bundle
			.binding_for(
				&account_id,
				&enrollment_operation,
				CredentialVersion::new(1).expect("initial version"),
				&provider,
			)
			.expect("initial binding");

		prepare_refresh_replay_enrollment(
			&store,
			credentials.as_ref(),
			&provider,
			&account_id,
			&enrollment_operation,
			&initial_binding,
			initial_bundle,
		)
		.await;

		let (refresh_operation, refreshed_binding) = prepare_refresh_replay_successor(
			&store,
			credentials.as_ref(),
			&provider,
			&account_id,
			&initial_binding,
		)
		.await;
		let command = CommandIdentity::new("refresh-reprojection-receipt", b"exact refresh replay")
			.expect("command identity");
		let lease = match store
			.reserve_account_command(
				&command,
				AccountCommandKind::Refresh,
				account_id.as_str(),
				Some(1),
			)
			.await
			.expect("reserve refresh command")
		{
			AccountCommandReceiptClaim::Owned(lease) => lease,
			AccountCommandReceiptClaim::Pending(_) | AccountCommandReceiptClaim::Replayed(_) => {
				panic!("new refresh command replayed")
			},
		};
		let service = AccountService::new(
			store.clone(),
			Arc::clone(&credentials),
			Arc::new(UnusedCredentialRefresher),
		)
		.with_shared_auth_coordinator(test_coordinator(
			Arc::clone(&shared_auth_file) as Arc<dyn SharedAuthFilePort>,
			CodexLiveness::MayBeRunning,
		));
		let response = service
			.refresh_command(lease, refresh_operation.clone(), &account_id, 1, |result| {
				Ok(match result {
					Ok(account) => serde_json::json!({
						"outcome": "succeeded",
						"account_revision": account.revision,
					}),
					Err(_) => serde_json::json!({"outcome": "unexpected"}),
				})
			})
			.await
			.expect("complete committed refresh command");

		assert_eq!(response, serde_json::json!({"outcome": "succeeded", "account_revision": 2}));

		let refreshed = service.inspect(&account_id).await.expect("read refreshed account").account;

		assert_eq!(refreshed.revision, 2);
		assert_eq!(refreshed.credential.as_ref(), Some(&refreshed_binding));
		assert_eq!(shared_auth_file.current_tokens().0, "refreshed-access");
		assert_eq!(shared_auth_file.project_attempts.load(Ordering::Relaxed), 1);

		let operation = store
			.read_account_operation(&refresh_operation)
			.await
			.expect("read refresh operation")
			.expect("refresh operation exists");

		assert_eq!(operation.phase, AccountOperationPhase::Committed);

		match store
			.reserve_account_command(
				&command,
				AccountCommandKind::Refresh,
				account_id.as_str(),
				Some(1),
			)
			.await
			.expect("replay refresh command")
		{
			AccountCommandReceiptClaim::Replayed(replayed) => assert_eq!(replayed, response),
			AccountCommandReceiptClaim::Owned(_) | AccountCommandReceiptClaim::Pending(_) => {
				panic!("committed refresh receipt was not terminal")
			},
		}
	}

	async fn prepare_refresh_replay_enrollment(
		store: &SqliteStore,
		credentials: &dyn HostCredentialStore,
		provider: &ProviderIdentity,
		account_id: &AccountId,
		enrollment_operation: &AccountOperationId,
		initial_binding: &CredentialBinding,
		initial_bundle: CredentialSecretBundle,
	) {
		account_service::accepted_phase(
			store
				.prepare_account_operation(&AccountOperationPreparation {
					operation_id: enrollment_operation.clone(),
					account_id: account_id.clone(),
					kind: AccountOperationKind::Enroll,
					display_label: Some(account_service::stable_account_alias(provider)),
					enabled: Some(true),
					expected_account_revision: None,
					expected: None,
					target: Some(initial_binding.clone()),
					provider: provider.clone(),
				})
				.await
				.expect("prepare enrollment"),
		)
		.expect("accept enrollment preparation");

		credentials
			.create(account_id, initial_binding, initial_bundle)
			.expect("create initial credential");

		account_service::accepted_phase(
			store
				.advance_account_operation(
					enrollment_operation,
					AccountOperationPhase::Prepared,
					AccountOperationPhase::StoreApplied,
					None,
				)
				.await
				.expect("record enrollment store effect"),
		)
		.expect("accept enrollment store effect");
		account_service::accepted_phase(
			store
				.advance_account_operation(
					enrollment_operation,
					AccountOperationPhase::StoreApplied,
					AccountOperationPhase::Committed,
					None,
				)
				.await
				.expect("commit enrollment"),
		)
		.expect("accept enrollment commit");
	}

	async fn prepare_refresh_replay_successor(
		store: &SqliteStore,
		credentials: &dyn HostCredentialStore,
		provider: &ProviderIdentity,
		account_id: &AccountId,
		initial_binding: &CredentialBinding,
	) -> (AccountOperationId, CredentialBinding) {
		let refresh_operation = AccountOperationId::new("22000000-0000-4000-8000-000000000032")
			.expect("refresh operation");
		let refreshed_bundle = shared_bundle(provider.account_id(), "refreshed-access", 3_000_000);
		let refreshed_binding = refreshed_bundle
			.binding_for(
				account_id,
				&refresh_operation,
				CredentialVersion::new(2).expect("refreshed version"),
				provider,
			)
			.expect("refreshed binding");

		account_service::accepted_phase(
			store
				.prepare_account_operation(&AccountOperationPreparation {
					operation_id: refresh_operation.clone(),
					account_id: account_id.clone(),
					kind: AccountOperationKind::Refresh,
					display_label: None,
					enabled: None,
					expected_account_revision: Some(1),
					expected: Some(initial_binding.clone()),
					target: None,
					provider: provider.clone(),
				})
				.await
				.expect("prepare refresh"),
		)
		.expect("accept refresh preparation");
		account_service::accepted_phase(
			store
				.advance_account_operation(
					&refresh_operation,
					AccountOperationPhase::Prepared,
					AccountOperationPhase::ProviderEffectPending,
					None,
				)
				.await
				.expect("record provider effect boundary"),
		)
		.expect("accept provider effect boundary");
		account_service::accepted_phase(
			store
				.set_account_operation_target(&refresh_operation, &refreshed_binding)
				.await
				.expect("record refresh target"),
		)
		.expect("accept refresh target");

		credentials
			.compare_and_swap_rotate(
				account_id,
				initial_binding,
				&refreshed_binding,
				refreshed_bundle,
			)
			.expect("persist refreshed credential");

		account_service::accepted_phase(
			store
				.advance_account_operation(
					&refresh_operation,
					AccountOperationPhase::ProviderEffectPending,
					AccountOperationPhase::StoreApplied,
					None,
				)
				.await
				.expect("record refresh store effect"),
		)
		.expect("accept refresh store effect");

		(refresh_operation, refreshed_binding)
	}

	#[tokio::test]
	async fn device_login_enrollment_commits_one_credential_bound_account_and_replays_its_receipt()
	{
		let directory = tempfile::tempdir().expect("temporary product root");
		let root = DecodexRoot::new(fs::canonicalize(directory.path()).expect("canonical root"))
			.expect("typed product root");
		let store = SqliteStore::open(&root.paths()).expect("open product store");
		let credentials: Arc<dyn HostCredentialStore> =
			Arc::new(SqliteCredentialStore::new(store.clone()));
		let service = AccountService::new(
			store.clone(),
			Arc::clone(&credentials),
			Arc::new(UnusedCredentialRefresher),
		);
		let account_id =
			AccountId::new("21000000-0000-4000-8000-000000000008").expect("new account");
		let operation_id = AccountOperationId::new("22000000-0000-4000-8000-000000000008")
			.expect("enrollment operation");
		let command = CommandIdentity::new("device-login-enroll", b"exact device enrollment")
			.expect("command identity");
		let lease = match store
			.reserve_account_command(
				&command,
				AccountCommandKind::Enroll,
				account_id.as_str(),
				None,
			)
			.await
			.expect("reserve enrollment command")
		{
			AccountCommandReceiptClaim::Owned(lease) => lease,
			AccountCommandReceiptClaim::Pending(_) | AccountCommandReceiptClaim::Replayed(_) => {
				panic!("new enrollment command replayed")
			},
		};
		let (_source_directory, source_descriptor) =
			owner_private_login_auth("device-login-provider", "device-login@example.test");
		let response = service
			.enroll_from_credential_file_command(
				lease,
				operation_id.clone(),
				account_id.clone(),
				true,
				&source_descriptor,
				|result| {
					Ok(match result {
						Ok(account) => serde_json::json!({
							"outcome": "succeeded",
							"account_revision": account.revision,
						}),
						Err(_) => serde_json::json!({"outcome": "unexpected"}),
					})
				},
			)
			.await
			.expect("complete device-login enrollment");

		assert_eq!(response, serde_json::json!({"outcome": "succeeded", "account_revision": 1}));

		let accounts = service.list().await.expect("list enrolled account");

		assert_eq!(accounts.len(), 1);
		assert_eq!(accounts[0].account.account_id, account_id);
		assert_eq!(accounts[0].readiness, AccountLifecycleReadiness::CallbackCapabilityUnready);

		let binding = accounts[0]
			.account
			.credential
			.as_ref()
			.expect("enrollment commits a credential binding");

		assert_eq!(binding.provider.account_id(), "device-login-provider");

		credentials
			.read_exact(&account_id, binding)
			.expect("daemon credential store owns the enrolled bundle");

		let operation = store
			.read_account_operation(&operation_id)
			.await
			.expect("read enrollment operation")
			.expect("enrollment operation remains recorded");

		assert_eq!(operation.kind, AccountOperationKind::Enroll);
		assert_eq!(operation.phase, AccountOperationPhase::Committed);

		match store
			.reserve_account_command(
				&command,
				AccountCommandKind::Enroll,
				account_id.as_str(),
				None,
			)
			.await
			.expect("replay enrollment command")
		{
			AccountCommandReceiptClaim::Replayed(replayed) => assert_eq!(replayed, response),
			AccountCommandReceiptClaim::Owned(_) | AccountCommandReceiptClaim::Pending(_) => {
				panic!("completed enrollment did not replay")
			},
		}
	}

	#[tokio::test]
	async fn duplicate_provider_enrollment_is_cancelled_and_replays_its_typed_receipt() {
		let directory = tempfile::tempdir().expect("temporary product root");

		fs::set_permissions(directory.path(), fs::Permissions::from_mode(0o700))
			.expect("private product root");

		let root = DecodexRoot::new(fs::canonicalize(directory.path()).expect("canonical root"))
			.expect("typed product root");
		let store = SqliteStore::open(&root.paths()).expect("open product store");
		let credentials: Arc<dyn HostCredentialStore> =
			Arc::new(SqliteCredentialStore::new(store.clone()));
		let service = AccountService::new(
			store.clone(),
			Arc::clone(&credentials),
			Arc::new(UnusedCredentialRefresher),
		);
		let provider =
			ProviderIdentity::new(AccountProvider::Chatgpt, "duplicate-provider-account")
				.expect("provider identity");
		let (existing_account, existing_binding) =
			prepare_duplicate_provider_account(&store, credentials.as_ref(), &provider).await;
		let account_id =
			AccountId::new("21000000-0000-4000-8000-000000000011").expect("new account");
		let operation_id =
			AccountOperationId::new("22000000-0000-4000-8000-000000000011").expect("new operation");
		let command = CommandIdentity::new("duplicate-provider-enroll", b"exact duplicate request")
			.expect("command identity");
		let lease = match store
			.reserve_account_command(
				&command,
				AccountCommandKind::Enroll,
				account_id.as_str(),
				None,
			)
			.await
			.expect("reserve enrollment command")
		{
			AccountCommandReceiptClaim::Owned(lease) => lease,
			AccountCommandReceiptClaim::Pending(_) | AccountCommandReceiptClaim::Replayed(_) => {
				panic!("new enrollment command replayed")
			},
		};
		let (_source_directory, source_descriptor) =
			owner_private_login_auth(provider.account_id(), "duplicate@example.test");
		let response = service
			.enroll_from_credential_file_command(
				lease,
				operation_id.clone(),
				account_id.clone(),
				true,
				&source_descriptor,
				|result| {
					Ok(match result {
						Err(AccountLifecycleError::CredentialStore(
							CredentialStoreError::DuplicateProvider,
						)) => serde_json::json!({
							"outcome": "rejected",
							"rejection": "provider_already_enrolled",
						}),
						_ => serde_json::json!({"outcome": "unexpected"}),
					})
				},
			)
			.await
			.expect("complete duplicate enrollment");

		assert_eq!(
			response,
			serde_json::json!({"outcome": "rejected", "rejection": "provider_already_enrolled"})
		);
		assert!(matches!(
			credentials.read_exact(&account_id, &existing_binding),
			Err(CredentialStoreError::NotFound)
		));

		let operation = store
			.read_account_operation(&operation_id)
			.await
			.expect("read duplicate operation")
			.expect("duplicate operation remains recorded");

		assert_eq!(operation.phase, AccountOperationPhase::Cancelled);

		match store
			.reserve_account_command(
				&command,
				AccountCommandKind::Enroll,
				account_id.as_str(),
				None,
			)
			.await
			.expect("replay enrollment command")
		{
			AccountCommandReceiptClaim::Replayed(replayed) => assert_eq!(replayed, response),
			AccountCommandReceiptClaim::Owned(_) | AccountCommandReceiptClaim::Pending(_) => {
				panic!("completed enrollment did not replay")
			},
		}

		credentials
			.read_exact(&existing_account, &existing_binding)
			.expect("existing credential remains authoritative");

		assert_eq!(service.list().await.expect("list accounts").len(), 1);
	}

	async fn prepare_duplicate_provider_account(
		store: &SqliteStore,
		credentials: &dyn HostCredentialStore,
		provider: &ProviderIdentity,
	) -> (AccountId, CredentialBinding) {
		let existing_account =
			AccountId::new("21000000-0000-4000-8000-000000000010").expect("existing account");
		let existing_operation = AccountOperationId::new("22000000-0000-4000-8000-000000000010")
			.expect("existing operation");
		let existing_bundle = shared_bundle(provider.account_id(), "existing-access", 3_000_000);
		let existing_binding = existing_bundle
			.binding_for(
				&existing_account,
				&existing_operation,
				CredentialVersion::new(1).expect("initial version"),
				provider,
			)
			.expect("existing binding");

		assert!(matches!(
			store
				.prepare_account_operation(&AccountOperationPreparation {
					operation_id: existing_operation.clone(),
					account_id: existing_account.clone(),
					kind: AccountOperationKind::Enroll,
					display_label: Some(account_service::stable_account_alias(provider)),
					enabled: Some(true),
					expected_account_revision: None,
					expected: None,
					target: Some(existing_binding.clone()),
					provider: provider.clone(),
				})
				.await
				.expect("prepare existing enrollment"),
			AccountLifecycleMutationOutcome::Applied(_)
		));

		credentials
			.create(&existing_account, &existing_binding, existing_bundle)
			.expect("write existing credential");
		store
			.advance_account_operation(
				&existing_operation,
				AccountOperationPhase::Prepared,
				AccountOperationPhase::StoreApplied,
				None,
			)
			.await
			.expect("record existing credential");
		store
			.advance_account_operation(
				&existing_operation,
				AccountOperationPhase::StoreApplied,
				AccountOperationPhase::Committed,
				None,
			)
			.await
			.expect("commit existing account");

		(existing_account, existing_binding)
	}

	#[tokio::test]
	async fn logged_out_provider_enrollment_restores_the_original_account_and_receipt() {
		let directory = tempfile::tempdir().expect("temporary product root");

		fs::set_permissions(directory.path(), fs::Permissions::from_mode(0o700))
			.expect("private product root");

		let root = DecodexRoot::new(fs::canonicalize(directory.path()).expect("canonical root"))
			.expect("typed product root");
		let store = SqliteStore::open(&root.paths()).expect("open product store");
		let credentials: Arc<dyn HostCredentialStore> =
			Arc::new(SqliteCredentialStore::new(store.clone()));
		let service = AccountService::new(
			store.clone(),
			Arc::clone(&credentials),
			Arc::new(UnusedCredentialRefresher),
		);
		let provider = ProviderIdentity::new(AccountProvider::Chatgpt, "restored-provider-account")
			.expect("provider identity");
		let original_account =
			AccountId::new("21000000-0000-4000-8000-000000000020").expect("original account");
		let _initial_source =
			prepare_logged_out_provider(&store, &service, &provider, &original_account).await;
		let requested_account =
			AccountId::new("21000000-0000-4000-8000-000000000023").expect("requested account");
		let restore_operation = AccountOperationId::new("22000000-0000-4000-8000-000000000023")
			.expect("restore operation");
		let restore_command =
			CommandIdentity::new("restore-provider-reenroll", b"restore enrollment")
				.expect("restore command");
		let restore_lease = match store
			.reserve_account_command(
				&restore_command,
				AccountCommandKind::Enroll,
				requested_account.as_str(),
				None,
			)
			.await
			.expect("reserve restore enrollment")
		{
			AccountCommandReceiptClaim::Owned(lease) => lease,
			AccountCommandReceiptClaim::Pending(_) | AccountCommandReceiptClaim::Replayed(_) => {
				panic!("restore enrollment replayed")
			},
		};
		let (_restore_source, restore_descriptor) =
			owner_private_login_auth(provider.account_id(), "restored@example.test");
		let restored = service
			.enroll_from_credential_file_command(
				restore_lease,
				restore_operation.clone(),
				requested_account.clone(),
				true,
				&restore_descriptor,
				|result| {
					Ok(match result {
						Ok(account) => serde_json::json!({
							"outcome": "succeeded",
							"account_id": account.account_id.as_str(),
							"account_revision": account.revision,
						}),
						Err(_) => serde_json::json!({"outcome": "unexpected"}),
					})
				},
			)
			.await;
		let restored = confirm_restored_receipt(
			restored,
			&store,
			credentials.as_ref(),
			&service,
			&restore_operation,
			&requested_account,
			&original_account,
		)
		.await;
		let accounts = service.list().await.expect("list restored account");

		assert_eq!(accounts.len(), 1);
		assert_eq!(accounts[0].account.account_id, original_account);

		let binding = accounts[0].account.credential.as_ref().expect("restored credential binding");

		assert_eq!(binding.version.get(), 2);
		assert_eq!(binding.writer_operation_id, restore_operation);

		credentials
			.read_exact(&accounts[0].account.account_id, binding)
			.expect("restored credential is authoritative");

		let restored_account_id = accounts[0].account.account_id.clone();
		let restored_binding = binding.clone();

		assert!(matches!(
			store
				.reserve_account_command(
					&restore_command,
					AccountCommandKind::Enroll,
					requested_account.as_str(),
					None,
				)
				.await
				.expect("replay restore enrollment"),
			AccountCommandReceiptClaim::Replayed(replayed) if replayed == restored
		));

		drop(accounts);
		drop(service);
		drop(credentials);
		drop(store);
		assert_restored_account_reopens(&root, restored_account_id, restored_binding).await;
	}

	async fn confirm_restored_receipt(
		restored: Result<Value, AccountLifecycleError>,
		store: &SqliteStore,
		credentials: &dyn HostCredentialStore,
		service: &AccountService,
		restore_operation: &AccountOperationId,
		requested_account: &AccountId,
		original_account: &AccountId,
	) -> Value {
		if restored.is_err() {
			let operation = store
				.read_account_operation(restore_operation)
				.await
				.expect("read failed restore operation")
				.expect("failed restore operation is journaled");

			assert_eq!(operation.phase, AccountOperationPhase::StoreApplied);

			let target = operation.target.expect("failed restore retains its target binding");

			credentials
				.read_exact(requested_account, &target)
				.expect("failed restore wrote the requested account credential");

			assert!(service.list().await.expect("list after failed restore").is_empty());
		}

		let restored = restored.expect("restore logged-out provider");

		assert_eq!(
			restored,
			serde_json::json!({
				"outcome": "succeeded",
				"account_id": original_account.as_str(),
				"account_revision": 3,
			})
		);

		restored
	}

	async fn prepare_logged_out_provider(
		store: &SqliteStore,
		service: &AccountService,
		provider: &ProviderIdentity,
		original_account: &AccountId,
	) -> TempDir {
		let enrollment_operation = AccountOperationId::new("22000000-0000-4000-8000-000000000020")
			.expect("enrollment operation");
		let enrollment_command =
			CommandIdentity::new("restore-provider-enroll", b"initial enrollment")
				.expect("enrollment command");
		let enrollment_lease = match store
			.reserve_account_command(
				&enrollment_command,
				AccountCommandKind::Enroll,
				original_account.as_str(),
				None,
			)
			.await
			.expect("reserve initial enrollment")
		{
			AccountCommandReceiptClaim::Owned(lease) => lease,
			AccountCommandReceiptClaim::Pending(_) | AccountCommandReceiptClaim::Replayed(_) => {
				panic!("initial enrollment replayed")
			},
		};
		let (_initial_source, initial_descriptor) =
			owner_private_login_auth(provider.account_id(), "initial@example.test");
		let initial = service
			.enroll_from_credential_file_command(
				enrollment_lease,
				enrollment_operation,
				original_account.clone(),
				true,
				&initial_descriptor,
				|result| {
					Ok(match result {
						Ok(account) => serde_json::json!({
							"outcome": "succeeded",
							"account_id": account.account_id.as_str(),
							"account_revision": account.revision,
						}),
						Err(_) => serde_json::json!({"outcome": "unexpected"}),
					})
				},
			)
			.await
			.expect("complete initial enrollment");

		assert_eq!(
			initial,
			serde_json::json!({
				"outcome": "succeeded",
				"account_id": original_account.as_str(),
				"account_revision": 1,
			})
		);

		let logout_operation = AccountOperationId::new("22000000-0000-4000-8000-000000000021")
			.expect("logout operation");
		let tombstone = service
			.logout(logout_operation, original_account, 1)
			.await
			.expect("logout original account");

		assert!(tombstone.tombstoned);
		assert_eq!(tombstone.revision, 2);
		assert!(service.list().await.expect("list after logout").is_empty());

		_initial_source
	}

	async fn assert_restored_account_reopens(
		root: &DecodexRoot,
		restored_account_id: AccountId,
		restored_binding: CredentialBinding,
	) {
		let reopened = SqliteStore::open(&root.paths()).expect("reopen product store");
		let reopened_credentials = SqliteCredentialStore::new(reopened.clone());

		reopened_credentials
			.read_exact(&restored_account_id, &restored_binding)
			.expect("restored credential survives reopen");

		let reopened_service = AccountService::new(
			reopened,
			Arc::new(reopened_credentials),
			Arc::new(UnusedCredentialRefresher),
		);
		let reopened_accounts = reopened_service.list().await.expect("list restored after reopen");

		assert_eq!(reopened_accounts.len(), 1);
		assert_eq!(reopened_accounts[0].account.account_id, restored_account_id);
		assert_eq!(reopened_accounts[0].account.credential.as_ref(), Some(&restored_binding));
	}

	#[tokio::test]
	async fn verified_device_login_takes_over_rejected_refresh_after_restart() {
		let directory = tempfile::tempdir().expect("temporary product root");

		fs::set_permissions(directory.path(), fs::Permissions::from_mode(0o700))
			.expect("private product root");

		let root = DecodexRoot::new(fs::canonicalize(directory.path()).expect("canonical root"))
			.expect("typed product root");
		let store = SqliteStore::open(&root.paths()).expect("open product store");
		let credentials: Arc<dyn HostCredentialStore> =
			Arc::new(SqliteCredentialStore::new(store.clone()));
		let service = AccountService::new(
			store.clone(),
			Arc::clone(&credentials),
			Arc::new(UnusedCredentialRefresher),
		);
		let account_id =
			AccountId::new("21000000-0000-4000-8000-000000000001").expect("account identity");
		let enrollment_id = AccountOperationId::new("22000000-0000-4000-8000-000000000001")
			.expect("enrollment identity");
		let ambiguity_id = AccountOperationId::new("22000000-0000-4000-8000-000000000002")
			.expect("ambiguity identity");
		let takeover_id = AccountOperationId::new("22000000-0000-4000-8000-000000000003")
			.expect("takeover identity");
		let provider = ProviderIdentity::new(AccountProvider::Chatgpt, "old-provider-account")
			.expect("provider identity");

		prepare_rejected_refresh(
			&store,
			credentials.as_ref(),
			&account_id,
			&enrollment_id,
			&ambiguity_id,
			&provider,
		)
		.await;
		drop(service);

		let reopened = SqliteStore::open(&root.paths()).expect("reopen product store");
		let reopened_credentials: Arc<dyn HostCredentialStore> =
			Arc::new(SqliteCredentialStore::new(reopened.clone()));
		let service = AccountService::new(
			reopened.clone(),
			Arc::clone(&reopened_credentials),
			Arc::new(UnusedCredentialRefresher),
		);
		let startup = service.reconcile_startup().await.expect("reconcile rejected refresh");

		assert_eq!(startup.manual_recovery, vec![(account_id.clone(), ambiguity_id.clone())]);

		let restarted = service.inspect(&account_id).await.expect("inspect restarted recovery");

		assert_eq!(
			restarted
				.account
				.unsettled_operation
				.expect("rejected recovery")
				.recovery_code
				.as_deref(),
			Some("provider_refresh_rejected")
		);

		let login_directory = tempfile::tempdir().expect("private login directory");
		let login_root = fs::canonicalize(login_directory.path()).expect("canonical login root");
		let (auth_path, wrong_auth_path) = write_takeover_login_documents(&login_root);

		assert_wrong_provider_takeover_rejected(
			&reopened,
			&service,
			&account_id,
			&ambiguity_id,
			&wrong_auth_path,
		)
		.await;
		assert_verified_takeover(
			&store,
			&service,
			reopened_credentials.as_ref(),
			&account_id,
			&ambiguity_id,
			takeover_id,
			&auth_path,
		)
		.await;
	}

	async fn assert_verified_takeover(
		store: &SqliteStore,
		service: &AccountService,
		reopened_credentials: &dyn HostCredentialStore,
		account_id: &AccountId,
		ambiguity_id: &AccountOperationId,
		takeover_id: AccountOperationId,
		auth_path: &Path,
	) {
		let command = CommandIdentity::new("verified-login-takeover", b"exact takeover request")
			.expect("command identity");
		let lease = match store
			.reserve_account_command(
				&command,
				AccountCommandKind::Refresh,
				account_id.as_str(),
				Some(1),
			)
			.await
			.expect("reserve takeover command")
		{
			AccountCommandReceiptClaim::Owned(lease) => lease,
			AccountCommandReceiptClaim::Pending(_) | AccountCommandReceiptClaim::Replayed(_) => {
				panic!("new takeover command replayed")
			},
		};
		let response = service
			.reauthenticate_from_credential_file_command(
				lease,
				takeover_id.clone(),
				account_id,
				1,
				Some(ambiguity_id),
				auth_path.to_string_lossy().as_ref(),
				|result| {
					Ok(match result {
						Ok(account) =>
							serde_json::json!({"outcome": "applied", "revision": account.revision}),
						Err(_) => serde_json::json!({"outcome": "rejected"}),
					})
				},
			)
			.await
			.expect("complete verified login takeover");

		assert_eq!(response, serde_json::json!({"outcome": "applied", "revision": 2}));

		let account = service.inspect(account_id).await.expect("inspect settled account");

		assert_eq!(account.account.revision, 2);
		assert!(account.account.unsettled_operation.is_none());

		let target = account.account.credential.expect("replacement binding");

		assert_eq!(target.version.get(), 2);
		assert_eq!(target.writer_operation_id, takeover_id.clone());

		reopened_credentials
			.read_exact(account_id, &target)
			.expect("read exact replacement credential");

		let ambiguity = store
			.read_account_operation(ambiguity_id)
			.await
			.expect("read ambiguity")
			.expect("ambiguity remains recorded");

		assert_eq!(ambiguity.phase, AccountOperationPhase::RecoveryRequired);
		assert_eq!(ambiguity.recovery_code.as_deref(), Some("provider_refresh_rejected"));
		assert_eq!(ambiguity.superseded_by_operation_id, Some(takeover_id));
	}

	async fn prepare_rejected_refresh(
		store: &SqliteStore,
		credentials: &dyn HostCredentialStore,
		account_id: &AccountId,
		enrollment_id: &AccountOperationId,
		ambiguity_id: &AccountOperationId,
		provider: &ProviderIdentity,
	) {
		let current_bundle = current_bundle();
		let current = current_bundle
			.binding_for(
				account_id,
				enrollment_id,
				CredentialVersion::new(1).expect("initial version"),
				provider,
			)
			.expect("initial credential binding");

		assert!(matches!(
			store
				.prepare_account_operation(&AccountOperationPreparation {
					operation_id: enrollment_id.clone(),
					account_id: account_id.clone(),
					kind: AccountOperationKind::Enroll,
					display_label: Some("Primary".to_owned()),
					enabled: Some(true),
					expected_account_revision: None,
					expected: None,
					target: Some(current.clone()),
					provider: provider.clone(),
				})
				.await
				.expect("prepare enrollment"),
			AccountLifecycleMutationOutcome::Applied(_)
		));

		credentials.create(account_id, &current, current_bundle).expect("write initial credential");
		store
			.advance_account_operation(
				enrollment_id,
				AccountOperationPhase::Prepared,
				AccountOperationPhase::StoreApplied,
				None,
			)
			.await
			.expect("record initial credential");
		store
			.advance_account_operation(
				enrollment_id,
				AccountOperationPhase::StoreApplied,
				AccountOperationPhase::Committed,
				None,
			)
			.await
			.expect("commit initial account");
		store
			.prepare_account_operation(&AccountOperationPreparation {
				operation_id: ambiguity_id.clone(),
				account_id: account_id.clone(),
				kind: AccountOperationKind::Refresh,
				display_label: None,
				enabled: None,
				expected_account_revision: Some(1),
				expected: Some(current.clone()),
				target: None,
				provider: provider.clone(),
			})
			.await
			.expect("prepare provider refresh");
		store
			.advance_account_operation(
				ambiguity_id,
				AccountOperationPhase::Prepared,
				AccountOperationPhase::ProviderEffectPending,
				None,
			)
			.await
			.expect("record possible provider effect");
		store
			.advance_account_operation(
				ambiguity_id,
				AccountOperationPhase::ProviderEffectPending,
				AccountOperationPhase::RecoveryRequired,
				Some("provider_refresh_rejected"),
			)
			.await
			.expect("preserve provider rejection");
	}

	async fn assert_wrong_provider_takeover_rejected(
		reopened: &SqliteStore,
		service: &AccountService,
		account_id: &AccountId,
		ambiguity_id: &AccountOperationId,
		wrong_auth_path: &Path,
	) {
		let wrong_command =
			CommandIdentity::new("wrong-login-takeover", b"wrong provider takeover")
				.expect("wrong command identity");
		let wrong_lease = match reopened
			.reserve_account_command(
				&wrong_command,
				AccountCommandKind::Refresh,
				account_id.as_str(),
				Some(1),
			)
			.await
			.expect("reserve wrong takeover")
		{
			AccountCommandReceiptClaim::Owned(lease) => lease,
			AccountCommandReceiptClaim::Pending(_) | AccountCommandReceiptClaim::Replayed(_) => {
				panic!("new wrong takeover replayed")
			},
		};
		let wrong_response = service
			.reauthenticate_from_credential_file_command(
				wrong_lease,
				AccountOperationId::new("22000000-0000-4000-8000-000000000004")
					.expect("wrong takeover identity"),
				account_id,
				1,
				Some(ambiguity_id),
				wrong_auth_path.to_string_lossy().as_ref(),
				|result| {
					Ok(
						serde_json::json!({"outcome": if result.is_ok() { "applied" } else { "rejected" }}),
					)
				},
			)
			.await
			.expect("complete wrong-provider denial");

		assert_eq!(wrong_response, serde_json::json!({"outcome": "rejected"}));
		assert_eq!(
			reopened
				.read_account_operation(ambiguity_id)
				.await
				.expect("read recovery after denial")
				.expect("recovery remains")
				.superseded_by_operation_id,
			None
		);
	}

	#[tokio::test]
	async fn manual_prepared_reauthentication_requires_exact_store_evidence() {
		for state in ["missing", "previous", "applied"] {
			let (_directory, store, service, account_id, _shared) =
				independently_owned_observation_service(Err(CredentialRefreshError::Unavailable))
					.await;
			let account = service.load_account(&account_id).await.unwrap();
			let expected = account.credential.unwrap();
			let operation_id =
				AccountOperationId::new("22000000-0000-4000-8000-000000000042").unwrap();
			let bundle = shared_bundle("observed-account", "replacement-access", i64::MAX);
			let target = bundle
				.binding_for(
					&account_id,
					&operation_id,
					expected.version.successor().unwrap(),
					&expected.provider,
				)
				.unwrap();

			account_service::accepted_phase(
				store
					.prepare_account_operation(&AccountOperationPreparation {
						operation_id: operation_id.clone(),
						account_id: account_id.clone(),
						kind: AccountOperationKind::Refresh,
						display_label: None,
						enabled: None,
						expected_account_revision: Some(account.revision),
						expected: Some(expected.clone()),
						target: Some(target.clone()),
						provider: expected.provider.clone(),
					})
					.await
					.unwrap(),
			)
			.unwrap();

			match state {
				"missing" => service.credentials.delete(&account_id, &expected).unwrap(),
				"applied" => service
					.credentials
					.compare_and_swap_rotate(&account_id, &expected, &target, bundle)
					.unwrap(),
				_ => {},
			}

			let (outcome, phase) = match state {
				"missing" => (
					super::AccountManualRecoveryOutcome::StillRequiresRecovery,
					AccountOperationPhase::RecoveryRequired,
				),
				"previous" => (
					super::AccountManualRecoveryOutcome::Cancelled,
					AccountOperationPhase::Cancelled,
				),
				_ => (
					super::AccountManualRecoveryOutcome::Committed,
					AccountOperationPhase::Committed,
				),
			};

			assert_manual_recovery(&service, &account_id, &operation_id, outcome, phase).await;
		}
	}

	#[tokio::test]
	async fn manual_prepared_import_requires_absence_before_cancellation() {
		for kind in [AccountOperationKind::Enroll, AccountOperationKind::Import] {
			for state in ["conflicting", "missing", "applied"] {
				let (_directory, store, service, account_id, _shared) =
					independently_owned_observation_service(Err(
						CredentialRefreshError::Unavailable,
					))
					.await;
				let previous = service.load_account(&account_id).await.unwrap().credential.unwrap();
				let tombstone = service
					.logout(
						AccountOperationId::new("22000000-0000-4000-8000-000000000042").unwrap(),
						&account_id,
						1,
					)
					.await
					.unwrap();
				let operation_id =
					AccountOperationId::new("22000000-0000-4000-8000-000000000043").unwrap();
				let provider =
					ProviderIdentity::new(AccountProvider::Chatgpt, "observed-account").unwrap();
				let bundle = shared_bundle("observed-account", "imported-access", i64::MAX);
				let target = bundle
					.binding_for(
						&account_id,
						&operation_id,
						previous.version.successor().unwrap(),
						&provider,
					)
					.unwrap();

				account_service::accepted_phase(
					store
						.prepare_account_operation(&AccountOperationPreparation {
							operation_id: operation_id.clone(),
							account_id: account_id.clone(),
							kind,
							display_label: Some(account_service::stable_account_alias(&provider)),
							enabled: Some(true),
							expected_account_revision: Some(tombstone.revision),
							expected: None,
							target: Some(target.clone()),
							provider,
						})
						.await
						.unwrap(),
				)
				.unwrap();

				match state {
					"applied" => service
						.credentials
						.restore_absent(&account_id, &previous, &target, bundle)
						.unwrap(),
					"conflicting" => {
						let other_bundle =
							shared_bundle("observed-account", "other-access", i64::MAX);
						let other = other_bundle
							.binding_for(
								&account_id,
								&operation_id,
								target.version,
								&target.provider,
							)
							.unwrap();

						service
							.credentials
							.restore_absent(&account_id, &previous, &other, other_bundle)
							.unwrap();
					},
					_ => {},
				}

				let (outcome, phase) = match state {
					"conflicting" => (
						super::AccountManualRecoveryOutcome::StillRequiresRecovery,
						AccountOperationPhase::RecoveryRequired,
					),
					"missing" => (
						super::AccountManualRecoveryOutcome::Cancelled,
						AccountOperationPhase::Cancelled,
					),
					_ => (
						super::AccountManualRecoveryOutcome::Committed,
						AccountOperationPhase::Committed,
					),
				};

				assert_manual_recovery(&service, &account_id, &operation_id, outcome, phase).await;
			}
		}
	}

	async fn assert_manual_recovery(
		service: &AccountService,
		account_id: &AccountId,
		operation_id: &AccountOperationId,
		outcome: super::AccountManualRecoveryOutcome,
		phase: AccountOperationPhase,
	) {
		let revision = service.load_account(account_id).await.unwrap().revision;
		let command = CommandIdentity::new("manual-recovery", b"reconcile exact store").unwrap();
		let AccountCommandReceiptClaim::Owned(lease) = service
			.store
			.reserve_account_command(
				&command,
				AccountCommandKind::Recover,
				operation_id.as_str(),
				Some(revision),
			)
			.await
			.unwrap()
		else {
			panic!("new recovery command")
		};
		let response = service
			.recover_operation_command(
				lease,
				operation_id,
				revision,
				super::AccountManualRecoveryAction::ReconcileExactStoreState,
				|result| Ok(serde_json::json!({"outcome": format!("{:?}", result.unwrap().0)})),
			)
			.await
			.unwrap();

		assert_eq!(response, serde_json::json!({"outcome": format!("{outcome:?}")}));
		assert_eq!(
			service.store.read_account_operation(operation_id).await.unwrap().unwrap().phase,
			phase
		);
		assert_eq!(
			service.load_account(account_id).await.unwrap().unsettled_operation.is_some(),
			phase == AccountOperationPhase::RecoveryRequired
		);

		let AccountCommandReceiptClaim::Replayed(replayed) = service
			.store
			.reserve_account_command(
				&command,
				AccountCommandKind::Recover,
				operation_id.as_str(),
				Some(revision),
			)
			.await
			.unwrap()
		else {
			panic!("completed recovery receipt")
		};

		assert_eq!(replayed, response);
	}

	#[tokio::test]
	async fn one_account_lock_serializes_projection_and_revision_writers() {
		let locks = std::sync::Mutex::new(HashMap::new());
		let account_id = AccountId::new("20000000-0000-4000-8000-000000000098").unwrap();
		let first = account_service::account_lock_for(&locks, &account_id).unwrap();
		let second = account_service::account_lock_for(&locks, &account_id).unwrap();

		assert!(Arc::ptr_eq(&first, &second));

		let held = first.lock().await;

		assert!(time::timeout(Duration::from_millis(10), second.lock()).await.is_err());

		drop(held);

		assert!(time::timeout(Duration::from_secs(1), second.lock()).await.is_ok());
	}

	#[tokio::test]
	async fn agent_routes_stick_until_exhausted_then_choose_available_capacity() {
		let (_directory, store, service, _, _shared) =
			independently_owned_observation_service(Err(CredentialRefreshError::Unavailable)).await;
		let mut accounts = Vec::new();

		for (number, usage) in [(1, 80), (2, 20), (3, 0)] {
			let (account_id, _) =
				plan_scope::legacy_account(&store, &service, number, Some("pro"), false).await;
			let mut account = service.inspect(&account_id).await.unwrap().account;

			account.five_hour_quota.disposition = AccountQuotaDisposition::NotApplicable;
			account.five_hour_quota.observed_at_unix_micros = Some(900);
			account.lifecycle_readiness = AccountLifecycleReadiness::Ready;
			account.usage_observation = None;
			account.seven_day_quota.disposition = AccountQuotaDisposition::Current(
				AccountQuotaWindow::new(10_080, usage, 2_000_000).unwrap(),
			);

			accounts.push(account);
		}

		let ids = accounts.iter().map(|a| a.account_id.clone()).collect::<Vec<_>>();

		assert_eq!(
			service
				.agent_route_candidate(&accounts, &ids, Some(&ids[0]), 1_000)
				.unwrap()
				.account_id,
			ids[0]
		);

		accounts[0].seven_day_quota.disposition = AccountQuotaDisposition::Unknown;

		assert!(
			service.agent_route_candidate(&accounts, &ids, Some(&ids[0]), 1_000).is_none(),
			"refresh the retained account before moving an existing thread to another account"
		);

		accounts[0].seven_day_quota.disposition = AccountQuotaDisposition::Current(
			AccountQuotaWindow::new(10_080, 100, 2_000_000).unwrap(),
		);

		assert_eq!(
			service
				.agent_route_candidate(&accounts, &ids, Some(&ids[0]), 1_000)
				.unwrap()
				.account_id,
			ids[2]
		);

		accounts[2].enabled = false;

		assert_eq!(
			service
				.agent_route_candidate(&accounts, &ids, Some(&ids[0]), 1_000)
				.unwrap()
				.account_id,
			ids[1]
		);

		accounts[1].lifecycle_readiness = AccountLifecycleReadiness::CredentialAbsent;

		assert!(service.agent_route_candidate(&accounts, &ids, Some(&ids[0]), 1_000).is_none());

		accounts[1].lifecycle_readiness = AccountLifecycleReadiness::Ready;
		accounts[1].seven_day_quota.disposition = AccountQuotaDisposition::Unknown;

		assert!(service.agent_route_candidate(&accounts, &ids, Some(&ids[0]), 1_000).is_none());

		let mut changes = service.quota_changes();

		service
			.observe_quota(&ids[0], AccountQuotaWindow::new(300, 100, 2_000_000).unwrap(), 1_000)
			.await
			.unwrap();

		assert!(
			changes.has_changed().unwrap(),
			"publish the committed quota without waiting for a tick"
		);

		changes.borrow_and_update();

		assert!(!changes.has_changed().unwrap());
	}
}
