//! One authenticated OpenAI/Codex backend API client for account observation.
#![cfg_attr(all(feature = "process-acceptance-fixture", debug_assertions), allow(dead_code))]

mod activation;
mod routing_cookies;

use std::{future::Future, sync::Arc, time::Duration};

use reqwest::{Method, StatusCode, redirect::Policy, retry};
use serde_json::Value;
use tokio::time;
use zeroize::Zeroizing;

use crate::{
	account_import,
	account_service::{
		AccountApiCredential, AccountLifecycleError, AccountService, CredentialRefreshError,
	},
	native_preparation::NativePreparation,
	startup_trace::Phase,
};
use decodex_codex::{
	self, AccountApiBannerState, AccountApiConsumeOutcome, AccountApiCreditBalance,
	AccountApiProfile, AccountApiProtocolError, AccountApiQuotaWindow, AccountApiRecoveryContext,
	AccountApiResetCredit, AccountApiResetCredits, AccountApiUsage, ExactResetCreditId,
	MAX_ACCOUNT_API_BODY_BYTES, ResetCardIdempotencyKey,
};
use decodex_core::{
	AccountId, AccountLifecycleReadiness, AccountOperationId, AccountProvider,
	AccountUsageConditions, ProviderIdentity, ResetCardConsumeOutcome,
};
use decodex_database::SqliteStore;
use routing_cookies::RoutingCookies;

const BACKEND_API_BASE: &str = "https://chatgpt.com/backend-api";
const USAGE_PATH: &str = "/wham/usage";
const PROFILE_PATH: &str = "/wham/profiles/me";
const RESET_CREDITS_PATH: &str = "/wham/rate-limit-reset-credits";
const HTTP_TIMEOUT: Duration = Duration::from_secs(10);
const CONNECT_TIMEOUT: Duration = Duration::from_secs(5);
const MINIMUM_ACCESS_TOKEN_VALIDITY: Duration = Duration::from_secs(20);
const RESET_CREDIT_DETAIL_RETRY_DELAY: Duration = Duration::from_millis(250);

/// Closed provider failure safe for UI and durable operation mapping.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum AccountApiRuntimeError {
	AccountUnavailable,
	CredentialUnavailable,
	CredentialBusy,
	RefreshRejected,
	RefreshAmbiguous,
	AccessRejectedAfterRefresh,
	Unauthorized,
	ProviderUnavailable,
	ProtocolUnavailable,
	AccountChanged,
}

enum PendingAccountApiObservation {
	Pending(Box<AccountApiObservation>),
	RecoveryProbe(Box<AccountApiObservation>),
	CredentialError { error: AccountApiRuntimeError },
}
impl PendingAccountApiObservation {
	fn credential_error(error: AccountApiRuntimeError) -> Self {
		Self::CredentialError { error }
	}

	fn failed(account_revision: i64, error: AccountApiRuntimeError) -> Self {
		Self::Pending(Box::new(AccountApiObservation {
			account_revision,
			provider: None,
			inventory: Err(error),
			profile: Err(error),
		}))
	}

	fn account_revision(&self) -> i64 {
		match self {
			Self::Pending(observation) | Self::RecoveryProbe(observation) =>
				observation.account_revision,
			Self::CredentialError { .. } => 0,
		}
	}

	fn requires_auth_retry(&self) -> bool {
		match self {
			Self::Pending(observation) =>
				matches!(observation.inventory, Err(AccountApiRuntimeError::Unauthorized))
					|| matches!(observation.profile, Err(AccountApiRuntimeError::Unauthorized)),
			Self::CredentialError { .. } | Self::RecoveryProbe(_) => false,
		}
	}

	fn into_observation(self) -> AccountApiObservation {
		match self {
			Self::Pending(observation) | Self::RecoveryProbe(observation) => *observation,
			Self::CredentialError { error } => AccountApiObservation {
				account_revision: 0,
				provider: None,
				inventory: Err(error),
				profile: Err(error),
			},
		}
	}

	fn with_auth_retry_error(mut self, error: AccountApiRuntimeError) -> Self {
		if let Self::Pending(observation) | Self::RecoveryProbe(observation) = &mut self {
			if matches!(observation.inventory, Err(AccountApiRuntimeError::Unauthorized)) {
				observation.inventory = Err(error);
			}
			if matches!(observation.profile, Err(AccountApiRuntimeError::Unauthorized)) {
				observation.profile = Err(error);
			}
		}

		self
	}
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum AccountApiRequestError {
	Unauthorized,
	ProviderUnavailable,
	ProtocolUnavailable,
}

/// One provider API inventory after optional reset-credit detail enrichment.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct AccountApiInventory {
	pub(crate) account_revision: i64,
	pub(crate) ordinary_usage_allowed: Option<bool>,
	pub(crate) conditions: AccountUsageConditions,
	pub(crate) credit_balance: Option<AccountApiCreditBalance>,
	pub(crate) banner: AccountApiBannerState,
	pub(crate) recovery_context: Option<AccountApiRecoveryContext>,
	pub(crate) quota_windows: [AccountApiQuotaWindow; 2],
	pub(crate) reported_available_count: Option<u64>,
	pub(crate) details_complete: bool,
	pub(crate) credits: Vec<AccountApiResetCredit>,
}

/// Result of one coalesced provider refresh round.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct AccountApiObservation {
	pub(crate) account_revision: i64,
	pub(crate) provider: Option<ProviderIdentity>,
	pub(crate) inventory: Result<AccountApiInventory, AccountApiRuntimeError>,
	pub(crate) profile: Result<Option<AccountApiProfile>, AccountApiRuntimeError>,
}

/// The singleton backend API adapter shared by background observation and reset-card effects.
#[derive(Clone)]
pub(crate) struct AccountApiRuntime {
	accounts: Arc<AccountService>,
	store: SqliteStore,
	client: reqwest::Client,
	activation_profile: Option<NativePreparation>,
}
impl AccountApiRuntime {
	/// Build the account client; only model activation needs the optional native policy profile.
	pub(crate) fn new(
		accounts: Arc<AccountService>,
		store: SqliteStore,
		activation_profile: Option<NativePreparation>,
	) -> Result<Self, AccountApiRuntimeError> {
		let client = account_http_client()?;

		Ok(Self { accounts, store, client, activation_profile })
	}

	pub(crate) async fn reset_session(
		&self,
		account_id: &AccountId,
		revision: i64,
	) -> Result<AccountApiCredential, AccountApiRuntimeError> {
		let credential = self
			.accounts
			.api_credential_for_reset(account_id, revision)
			.await
			.map_err(map_account_service_error)?;

		if credential.binding.provider.provider() != AccountProvider::Chatgpt {
			return Err(AccountApiRuntimeError::ProtocolUnavailable);
		}

		Ok(credential)
	}

	pub(crate) async fn reset_inventory(
		&self,
		credential: &AccountApiCredential,
	) -> Result<AccountApiInventory, AccountApiRuntimeError> {
		let body = self
			.request_json(Method::GET, USAGE_PATH, credential, None)
			.await
			.map_err(map_request_error)?;
		let usage = decodex_codex::decode_account_api_usage(&body).map_err(map_protocol_error)?;

		self.enrich_inventory(credential, usage, true).await
	}

	/// One attempt only. Any transport/protocol failure leaves the durable operation uncertain.
	pub(crate) async fn consume_exact_reset_credit(
		&self,
		credential: &AccountApiCredential,
		key: &ResetCardIdempotencyKey,
		credit: &ExactResetCreditId,
	) -> Result<ResetCardConsumeOutcome, AccountApiRuntimeError> {
		let body =
			serde_json::json!({"redeem_request_id": key.as_str(), "credit_id": credit.as_str()});
		let response = self
			.request_json(
				Method::POST,
				"/wham/rate-limit-reset-credits/consume",
				credential,
				Some(&body),
			)
			.await
			.map_err(map_request_error)?;

		Ok(
			match decodex_codex::decode_account_api_consume(&response)
				.map_err(map_protocol_error)?
			{
				AccountApiConsumeOutcome::Reset => ResetCardConsumeOutcome::Reset,
				AccountApiConsumeOutcome::NothingToReset => ResetCardConsumeOutcome::NothingToReset,
				AccountApiConsumeOutcome::NoCredit => ResetCardConsumeOutcome::NoCredit,
				AccountApiConsumeOutcome::AlreadyRedeemed =>
					ResetCardConsumeOutcome::AlreadyRedeemed,
			},
		)
	}

	/// Observe profile, usage, and reset-credit details through one shared auth/request boundary.
	async fn observe_account(
		&self,
		account_id: &AccountId,
		details: bool,
	) -> AccountApiObservation {
		let first = self.observe_with_current_credential(account_id, details).await;

		if !first.requires_auth_retry() {
			return first.into_observation();
		}

		let first_revision = first.account_revision();

		if let Err(error) = self.refresh_after_unauthorized(account_id, first_revision).await {
			return first.with_auth_retry_error(error).into_observation();
		}

		let second = self.observe_with_current_credential(account_id, true).await;

		if !second.requires_auth_retry() {
			return second.into_observation();
		}

		let second_revision = second.account_revision();
		let operation_id = match AccountOperationId::generate() {
			Ok(operation_id) => operation_id,
			Err(_) =>
				return second
					.with_auth_retry_error(AccountApiRuntimeError::AccountChanged)
					.into_observation(),
		};
		let error = match self
			.accounts
			.require_observation_reauthentication(operation_id, account_id, second_revision)
			.await
		{
			Ok(()) => AccountApiRuntimeError::AccessRejectedAfterRefresh,
			Err(error) => map_account_service_error(error),
		};

		second.with_auth_retry_error(error).into_observation()
	}

	async fn observe_with_current_credential(
		&self,
		account_id: &AccountId,
		details: bool,
	) -> PendingAccountApiObservation {
		let phase = Phase::new("account_observation_credential");
		let credential = match self
			.accounts
			.api_credential_for_observation(account_id, MINIMUM_ACCESS_TOKEN_VALIDITY)
			.await
		{
			Ok(credential) => credential,
			Err(error) => {
				let error = map_account_service_error(error);

				return PendingAccountApiObservation::credential_error(error);
			},
		};

		drop(phase);

		if credential.binding.provider.provider() != AccountProvider::Chatgpt {
			return PendingAccountApiObservation::failed(
				credential.account_revision,
				AccountApiRuntimeError::ProtocolUnavailable,
			);
		}

		// A recovery probe must still check both endpoints before clearing an auth error.
		let details = details || credential.is_recovery_probe();
		let usage = async {
			let body = self
				.request_json(Method::GET, USAGE_PATH, &credential, None)
				.await
				.map_err(map_request_error)?;

			decodex_codex::decode_account_api_usage(&body).map_err(map_protocol_error)
		};
		let profile = async {
			let body = self
				.request_json(Method::GET, PROFILE_PATH, &credential, None)
				.await
				.map_err(map_request_error)?;

			decodex_codex::decode_account_api_profile(&body).map_err(map_protocol_error)
		};
		// Start conditional detail reads as soon as usage is known. Keep every read
		// under this exact credential's existing account lock and auth-retry boundary.
		let (usage_accepted, inventory, profile) =
			observe_provider_reads(usage, profile, details, |usage| {
				self.enrich_inventory(&credential, usage, details)
			})
			.await;

		if usage_accepted
			&& matches!(profile, Ok(Some(_)))
			&& let Err(error) = self.accounts.accept_observation_recovery(&credential).await
		{
			return PendingAccountApiObservation::failed(
				credential.account_revision,
				map_account_service_error(error),
			);
		}

		let observation = Box::new(AccountApiObservation {
			account_revision: credential.account_revision,
			provider: Some(credential.binding.provider.clone()),
			inventory,
			profile,
		});

		if credential.is_recovery_probe() {
			PendingAccountApiObservation::RecoveryProbe(observation)
		} else {
			PendingAccountApiObservation::Pending(observation)
		}
	}

	async fn enrich_inventory(
		&self,
		credential: &AccountApiCredential,
		usage: AccountApiUsage,
		details: bool,
	) -> Result<AccountApiInventory, AccountApiRuntimeError> {
		let account_id = credential.binding.provider.account_id();
		let bundle = credential.stored.bundle();
		let user_id = bundle
			.personal_access_token_user_id()
			.map(|user_id| Zeroizing::new(user_id.to_owned()))
			.or_else(|| {
				bundle.id_token().and_then(|token| account_import::usage_user_id(token, account_id))
			});
		let (ordinary_usage_allowed, conditions, credit_balance, banner, recovery_context) =
			user_id
				.map(|user_id| {
					(
						usage.ordinary_usage_allowed_for(account_id, &user_id),
						usage.conditions_for(account_id, &user_id),
						usage.credit_balance_for(account_id, &user_id),
						usage.banner_for(account_id, &user_id),
						usage.recovery_context_for(account_id, &user_id),
					)
				})
				.unwrap_or_default();
		let Some(reported_available_count) =
			usage.reported_available_count.filter(|count| details || *count == 0)
		else {
			return Ok(AccountApiInventory {
				account_revision: credential.account_revision,
				ordinary_usage_allowed,
				conditions,
				credit_balance,
				banner: banner.clone(),
				recovery_context: recovery_context.clone(),
				quota_windows: usage.quota_windows,
				reported_available_count: usage.reported_available_count,
				details_complete: false,
				credits: Vec::new(),
			});
		};

		if reported_available_count == 0 {
			return Ok(AccountApiInventory {
				account_revision: credential.account_revision,
				ordinary_usage_allowed,
				conditions,
				credit_balance,
				banner: banner.clone(),
				recovery_context: recovery_context.clone(),
				quota_windows: usage.quota_windows,
				reported_available_count: Some(0),
				details_complete: true,
				credits: Vec::new(),
			});
		}

		let mut details = self.request_reset_credit_details(credential).await;

		if should_retry_reset_credit_details(reported_available_count, &details) {
			// The summary and detail endpoints are independent provider projections. One bounded
			// successor read absorbs their common short convergence window without delaying any
			// other account's observation owner.
			time::sleep(RESET_CREDIT_DETAIL_RETRY_DELAY).await;

			details = self.request_reset_credit_details(credential).await;
		}

		match details {
			Ok(details)
				if reset_credit_details_are_complete(reported_available_count, &details) =>
				Ok(AccountApiInventory {
					account_revision: credential.account_revision,
					ordinary_usage_allowed,
					conditions,
					credit_balance,
					banner: banner.clone(),
					recovery_context: recovery_context.clone(),
					quota_windows: usage.quota_windows,
					reported_available_count: Some(reported_available_count),
					details_complete: true,
					credits: details.credits,
				}),
			Err(AccountApiRuntimeError::Unauthorized) => Err(AccountApiRuntimeError::Unauthorized),
			Ok(_) | Err(_) => Ok(AccountApiInventory {
				// Preserve the fresh quota projection even when the optional details do not
				// converge. The observation cache retains a same-revision complete public
				// inventory, if one exists, and a later daemon round retries this bounded
				// provider read.
				account_revision: credential.account_revision,
				ordinary_usage_allowed,
				conditions,
				credit_balance,
				banner: banner.clone(),
				recovery_context: recovery_context.clone(),
				quota_windows: usage.quota_windows,
				reported_available_count: Some(reported_available_count),
				details_complete: false,
				credits: Vec::new(),
			}),
		}
	}

	async fn request_reset_credit_details(
		&self,
		credential: &AccountApiCredential,
	) -> Result<AccountApiResetCredits, AccountApiRuntimeError> {
		match self.request_json(Method::GET, RESET_CREDITS_PATH, credential, None).await {
			Ok(body) =>
				decodex_codex::decode_account_api_reset_credits(&body).map_err(map_protocol_error),
			Err(error) => Err(map_request_error(error)),
		}
	}

	async fn refresh_after_unauthorized(
		&self,
		account_id: &AccountId,
		account_revision: i64,
	) -> Result<(), AccountApiRuntimeError> {
		let operation_id =
			AccountOperationId::generate().map_err(|_| AccountApiRuntimeError::AccountChanged)?;

		self.accounts
			.refresh_for_observation(operation_id, account_id, account_revision)
			.await
			.map(|_| ())
			.map_err(map_account_service_error)
	}

	async fn request_json(
		&self,
		method: Method,
		path: &str,
		credential: &AccountApiCredential,
		json: Option<&Value>,
	) -> Result<Vec<u8>, AccountApiRequestError> {
		let _phase = Phase::new(match path {
			USAGE_PATH => "account_api_usage",
			PROFILE_PATH => "account_api_profile",
			RESET_CREDITS_PATH => "account_api_reset_details",
			_ => "account_api_request",
		});
		let mut request = self
			.client
			.request(method, format!("{BACKEND_API_BASE}{path}"))
			.bearer_auth(credential.stored.bundle().access_token())
			.header("ChatGPT-Account-Id", credential.binding.provider.account_id())
			.header("Accept", "application/json")
			.header("Cache-Control", "no-cache, no-store");

		if let Some(json) = json {
			request = request.json(json);
		}

		let mut response =
			request.send().await.map_err(|_| AccountApiRequestError::ProviderUnavailable)?;
		let status = response.status();

		if status == StatusCode::UNAUTHORIZED {
			return Err(AccountApiRequestError::Unauthorized);
		}
		if !status.is_success() {
			return Err(AccountApiRequestError::ProviderUnavailable);
		}
		if response
			.content_length()
			.is_some_and(|length| length > MAX_ACCOUNT_API_BODY_BYTES as u64)
		{
			return Err(AccountApiRequestError::ProtocolUnavailable);
		}

		let mut body = Vec::new();

		while let Some(chunk) =
			response.chunk().await.map_err(|_| AccountApiRequestError::ProviderUnavailable)?
		{
			if chunk.len() > MAX_ACCOUNT_API_BODY_BYTES.saturating_sub(body.len()) {
				return Err(AccountApiRequestError::ProtocolUnavailable);
			}

			body.extend_from_slice(&chunk);
		}

		Ok(body)
	}
}

fn account_http_client() -> Result<reqwest::Client, AccountApiRuntimeError> {
	reqwest::Client::builder()
		.connect_timeout(CONNECT_TIMEOUT)
		.timeout(HTTP_TIMEOUT)
		.redirect(Policy::none())
		.retry(retry::never())
		.user_agent("decodex")
		.cookie_provider(Arc::new(RoutingCookies::default()))
		.build()
		.map_err(|_| AccountApiRuntimeError::ProviderUnavailable)
}

fn map_request_error(error: AccountApiRequestError) -> AccountApiRuntimeError {
	match error {
		AccountApiRequestError::Unauthorized => AccountApiRuntimeError::Unauthorized,
		AccountApiRequestError::ProviderUnavailable => AccountApiRuntimeError::ProviderUnavailable,
		AccountApiRequestError::ProtocolUnavailable => AccountApiRuntimeError::ProtocolUnavailable,
	}
}

fn map_protocol_error(error: AccountApiProtocolError) -> AccountApiRuntimeError {
	match error {
		AccountApiProtocolError::BodyLimitExceeded
		| AccountApiProtocolError::MalformedResponse
		| AccountApiProtocolError::InvalidValue
		| AccountApiProtocolError::InvalidCreditId
		| AccountApiProtocolError::InvalidIdempotencyKey
		| AccountApiProtocolError::UnknownConsumeOutcome => AccountApiRuntimeError::ProtocolUnavailable,
	}
}

fn map_account_service_error(error: AccountLifecycleError) -> AccountApiRuntimeError {
	match error {
		AccountLifecycleError::AccountMissing => AccountApiRuntimeError::AccountUnavailable,
		AccountLifecycleError::CredentialAbsent
		| AccountLifecycleError::CredentialStore(_)
		| AccountLifecycleError::NotReady(
			AccountLifecycleReadiness::CredentialAbsent
			| AccountLifecycleReadiness::StoreUnavailable
			| AccountLifecycleReadiness::StoreMismatch,
		) => AccountApiRuntimeError::CredentialUnavailable,
		AccountLifecycleError::ProviderMismatch
		| AccountLifecycleError::NotReady(AccountLifecycleReadiness::ProviderMismatch)
		| AccountLifecycleError::StaleAccount => AccountApiRuntimeError::AccountChanged,
		AccountLifecycleError::Refresh(CredentialRefreshError::OwnerBusy) =>
			AccountApiRuntimeError::CredentialBusy,
		AccountLifecycleError::Refresh(CredentialRefreshError::Unavailable) =>
			AccountApiRuntimeError::ProviderUnavailable,
		AccountLifecycleError::Refresh(CredentialRefreshError::Rejected) =>
			AccountApiRuntimeError::RefreshRejected,
		AccountLifecycleError::Refresh(CredentialRefreshError::Ambiguous) =>
			AccountApiRuntimeError::RefreshAmbiguous,
		AccountLifecycleError::AccountDisabled
		| AccountLifecycleError::NotReady(_)
		| AccountLifecycleError::OperationRejected(_)
		| AccountLifecycleError::CredentialImport
		| AccountLifecycleError::InvalidOperation
		| AccountLifecycleError::Persistence(_)
		| AccountLifecycleError::CoordinatorUnavailable
		| AccountLifecycleError::CodexIsRunning
		| AccountLifecycleError::AuthSourceAccountUnknown
		| AccountLifecycleError::AuthCredentialConflict
		| AccountLifecycleError::AuthFileUnreadable
		| AccountLifecycleError::AuthFileChanged
		| AccountLifecycleError::AuthWriteFailed
		| AccountLifecycleError::AuthReadbackMismatch => AccountApiRuntimeError::AccountUnavailable,
	}
}

fn reset_credit_details_are_complete(
	reported_available_count: u64,
	details: &AccountApiResetCredits,
) -> bool {
	details.details_complete
		&& details.reported_available_count == reported_available_count
		&& u64::try_from(details.credits.len()).ok() == Some(reported_available_count)
}

fn should_retry_reset_credit_details(
	reported_available_count: u64,
	details: &Result<AccountApiResetCredits, AccountApiRuntimeError>,
) -> bool {
	match details {
		Ok(details) => !reset_credit_details_are_complete(reported_available_count, details),
		Err(AccountApiRuntimeError::Unauthorized) => false,
		Err(_) => true,
	}
}

async fn observe_provider_reads<F>(
	usage: impl Future<Output = Result<AccountApiUsage, AccountApiRuntimeError>>,
	profile: impl Future<Output = Result<AccountApiProfile, AccountApiRuntimeError>>,
	details: bool,
	enrich: impl FnOnce(AccountApiUsage) -> F,
) -> (
	bool,
	Result<AccountApiInventory, AccountApiRuntimeError>,
	Result<Option<AccountApiProfile>, AccountApiRuntimeError>,
)
where
	F: Future<Output = Result<AccountApiInventory, AccountApiRuntimeError>>,
{
	let inventory = async {
		match usage.await {
			Ok(usage) => (true, enrich(usage).await),
			Err(error) => (false, Err(error)),
		}
	};
	let profile = async { if details { profile.await.map(Some) } else { Ok(None) } };
	let ((usage_accepted, inventory), profile) = tokio::join!(inventory, profile);

	(usage_accepted, inventory, profile)
}

#[cfg(test)]
mod tests {
	use tokio::{sync::oneshot, time};

	use crate::{
		account_api::{self, AccountApiRuntimeError, PendingAccountApiObservation},
		account_service::{AccountLifecycleError, CredentialRefreshError},
	};
	use decodex_codex::{self, AccountApiResetCredits};

	#[test]
	fn incomplete_or_mismatched_reset_credit_details_get_one_bounded_retry() {
		let complete = decodex_codex::decode_account_api_reset_credits(
			br#"{"available_count":1,"credits":[{"id":"credit-1","reset_type":"codexRateLimits","status":"available","granted_at":1800000000,"expires_at":1800003600}]}"#,
		)
		.expect("complete fixture");

		assert!(account_api::reset_credit_details_are_complete(1, &complete));
		assert!(!account_api::should_retry_reset_credit_details(1, &Ok(complete.clone())));
		assert!(account_api::should_retry_reset_credit_details(2, &Ok(complete)));

		let incomplete = AccountApiResetCredits {
			reported_available_count: 1,
			credits: Vec::new(),
			details_complete: false,
		};

		assert!(account_api::should_retry_reset_credit_details(1, &Ok(incomplete)));
		assert!(account_api::should_retry_reset_credit_details(
			1,
			&Err(AccountApiRuntimeError::ProviderUnavailable),
		));
		assert!(!account_api::should_retry_reset_credit_details(
			1,
			&Err(AccountApiRuntimeError::Unauthorized),
		));
	}

	#[test]
	fn auth_retry_failure_replaces_only_unauthorized_provider_results() {
		for error in [
			AccountApiRuntimeError::CredentialBusy,
			AccountApiRuntimeError::RefreshRejected,
			AccountApiRuntimeError::RefreshAmbiguous,
			AccountApiRuntimeError::AccessRejectedAfterRefresh,
		] {
			let observation =
				PendingAccountApiObservation::failed(7, AccountApiRuntimeError::Unauthorized)
					.with_auth_retry_error(error)
					.into_observation();

			assert_eq!(observation.account_revision, 7);
			assert_eq!(observation.inventory, Err(error));
			assert_eq!(observation.profile, Err(error));
		}
	}

	#[test]
	fn failed_recovery_probe_never_replays_a_rejected_refresh() {
		let normal = PendingAccountApiObservation::failed(7, AccountApiRuntimeError::Unauthorized);

		assert!(normal.requires_auth_retry());

		let probe =
			PendingAccountApiObservation::RecoveryProbe(Box::new(normal.into_observation()));

		assert!(!probe.requires_auth_retry());
		assert_eq!(probe.into_observation().profile, Err(AccountApiRuntimeError::Unauthorized));
	}

	#[test]
	fn refresh_failures_retain_their_observation_classification() {
		for (refresh, expected) in [
			(CredentialRefreshError::OwnerBusy, AccountApiRuntimeError::CredentialBusy),
			(CredentialRefreshError::Unavailable, AccountApiRuntimeError::ProviderUnavailable),
			(CredentialRefreshError::Rejected, AccountApiRuntimeError::RefreshRejected),
			(CredentialRefreshError::Ambiguous, AccountApiRuntimeError::RefreshAmbiguous),
		] {
			assert_eq!(
				account_api::map_account_service_error(AccountLifecycleError::Refresh(refresh)),
				expected
			);
		}
	}

	#[tokio::test]
	async fn fast_usage_check_skips_the_profile_request() {
		let (_, _, profile) = account_api::observe_provider_reads(
			async { Err(AccountApiRuntimeError::ProviderUnavailable) },
			async { panic!("usage-only check polled the profile") },
			false,
			|_| async { panic!("no usable summary") },
		)
		.await;

		assert_eq!(profile, Ok(None));
	}

	#[tokio::test]
	async fn usage_details_start_before_a_delayed_profile_completes() {
		let usage = decodex_codex::decode_account_api_usage(
			br#"{"rate_limit":{"primary_window":{"used_percent":8,"limit_window_seconds":18000,"reset_at":1800000000}},"rate_limit_reset_credits":{"available_count":1}}"#,
		)
		.expect("usage fixture");
		let (details_started, wait_for_details) = oneshot::channel();
		let reads = account_api::observe_provider_reads(
			async { Ok(usage) },
			async {
				wait_for_details.await.expect("detail read must start while profile is pending");

				Err(AccountApiRuntimeError::Unauthorized)
			},
			true,
			|_| async {
				details_started.send(()).expect("profile must still be observed");

				Err(AccountApiRuntimeError::ProviderUnavailable)
			},
		);
		let (usage_accepted, inventory, profile) =
			time::timeout(std::time::Duration::from_secs(1), reads)
				.await
				.expect("profile must not prevent the dependent detail read");

		assert!(usage_accepted);
		assert_eq!(inventory, Err(AccountApiRuntimeError::ProviderUnavailable));
		assert_eq!(profile, Err(AccountApiRuntimeError::Unauthorized));
	}

	#[tokio::test]
	async fn failed_usage_retains_profile_evidence_without_requesting_details() {
		let (usage_accepted, inventory, profile) = account_api::observe_provider_reads(
			async { Err(AccountApiRuntimeError::Unauthorized) },
			async { Err(AccountApiRuntimeError::ProtocolUnavailable) },
			true,
			|_| async { panic!("failed usage must not request detail inventory") },
		)
		.await;

		assert!(!usage_accepted);
		assert_eq!(inventory, Err(AccountApiRuntimeError::Unauthorized));
		assert_eq!(profile, Err(AccountApiRuntimeError::ProtocolUnavailable));
	}
}
