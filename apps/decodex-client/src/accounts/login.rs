//! Client for the local service-owned browser and device login sessions.

use std::time::Duration;

use nsh_core::prelude::{self};

use crate::{
	accounts::service::{self, Controller},
	feedback::{Feedback, Tone},
};
use decodex_protocol::{
	AccountDto, AccountLifecycleReadinessDto, AccountLoginClient, AccountLoginInstallMode,
	AccountLoginMethod, AccountLoginStart, AccountLoginState, AccountLoginStatus,
	AccountObservedStateDto, AccountOperationKindDto, AccountOperationPhaseDto, ClientFailure,
	ClientProfile, EntityId, WireText,
};

/// Short-lived protocol controller shared by any future account-login presentation.
pub(crate) struct AccountLoginController {
	client: AccountLoginClient,
}
impl AccountLoginController {
	/// Bind login exchanges to one already verified local client profile.
	pub(crate) const fn new(profile: ClientProfile) -> Self {
		Self { client: AccountLoginClient::new(profile) }
	}

	/// Start or idempotently read one exact daemon-owned login session.
	pub(crate) async fn start(
		&self,
		start: AccountLoginStart,
	) -> Result<AccountLoginStatus, ClientFailure> {
		self.client.start(start).await
	}

	/// Read one in-memory session without retaining its transient status.
	pub(crate) async fn status(
		&self,
		session_id: EntityId,
	) -> Result<AccountLoginStatus, ClientFailure> {
		self.client.status(session_id).await
	}

	/// Cancel one session and return only after daemon-owned cleanup is terminal.
	pub(crate) async fn cancel(
		&self,
		session_id: EntityId,
	) -> Result<AccountLoginStatus, ClientFailure> {
		self.client.cancel(session_id).await
	}
}

impl Controller {
	pub(super) fn sign_in(self, method: AccountLoginMethod, existing: Option<&AccountDto>) {
		let start = match prepare(method, existing) {
			Ok(start) => start,
			Err(message) => {
				self.state.update(|s| {
					s.target = existing.map(|row| row.account_id.clone());
					s.message = Some(Feedback::new(Tone::Error, message));
				});

				return;
			},
		};

		if !self.begin("Starting sign-in…", existing.map(|row| &row.account_id)) {
			return;
		}

		let enrolling = existing.is_none();
		let profile = self.profile.get();

		self.run(async move {
			let client = AccountLoginController::new(profile.clone());
			let mut next = crate::background(async move { client.start(start).await }).await;
			let mut browser_opened = false;

			while let Ok(Ok(status)) = next {
				if matches!(
					status.state,
					AccountLoginState::Completed
						| AccountLoginState::Cancelled
						| AccountLoginState::Failed
				) {
					let tone = match status.state {
						AccountLoginState::Completed => Tone::Success,
						AccountLoginState::Cancelled => Tone::Info,
						_ if status.failure
							== Some(decodex_protocol::AccountLoginFailure::OutcomeUnknown) =>
							Tone::Warning,
						_ => Tone::Error,
					};

					self.finish(Some(Feedback::new(
						tone,
						account_login_status_label(&status, enrolling),
					)));

					return;
				}

				let session = status.session_id.clone();

				if let Some(url) = &status.authorization_url
					&& !browser_opened
					&& !self.state.with_untracked(|s| s.cancelling)
				{
					browser_opened = true;

					drop(prelude::open_url(url.as_str().to_owned()));
				}

				self.state.update(|s| {
					s.message = Some(Feedback::new(
						Tone::Info,
						if s.cancelling {
							"Cancelling sign-in…".into()
						} else {
							account_login_status_label(&status, enrolling)
						},
					));
					s.login = Some(status);
				});

				prelude::timer(Duration::from_millis(350)).await;

				let client = AccountLoginController::new(profile.clone());
				let cancel = self.state.with_untracked(|s| s.cancelling);

				next = crate::background(async move {
					if cancel { client.cancel(session).await } else { client.status(session).await }
				})
				.await;
			}

			self.finish(Some(Feedback::new(
				Tone::Warning,
				"Sign-in is unconfirmed. Check Accounts before trying again.",
			)));
		});
	}
}

pub(super) fn account_needs_login(account: &AccountDto) -> bool {
	account.observed_state == AccountObservedStateDto::AuthFailed
		|| account.lifecycle_readiness == AccountLifecycleReadinessDto::CredentialAbsent
		|| account.lifecycle_readiness == AccountLifecycleReadinessDto::Tombstoned
		|| account_login_recovery_operation_id(account).is_some()
}

pub(super) fn account_readiness_status(account: &AccountDto) -> &'static str {
	match account
		.unsettled_operation
		.as_ref()
		.and_then(|operation| operation.recovery_code.as_ref())
		.map(WireText::as_str)
	{
		Some("provider_refresh_rejected") => "Refresh rejected. Sign in again",
		Some("provider_refresh_ambiguous" | "provider_refresh_outcome_unknown") =>
			"Refresh unconfirmed. Sign in again",
		Some("provider_access_rejected_after_refresh") => "Sign in again",
		_ => account_readiness_label(account.lifecycle_readiness),
	}
}

pub(super) fn codex_switch_available(account: &AccountDto) -> bool {
	!account_needs_login(account)
		&& account.unsettled_operation.is_none()
		&& matches!(
			account.lifecycle_readiness,
			AccountLifecycleReadinessDto::Ready
				| AccountLifecycleReadinessDto::CallbackCapabilityUnready
		)
}

fn prepare(
	method: AccountLoginMethod,
	existing: Option<&AccountDto>,
) -> Result<AccountLoginStart, &'static str> {
	let session_id = service::identity()?;
	let operation_id = service::identity()?;
	let idempotency_key = service::command_key()?;
	let install_mode = if let Some(account) = existing {
		AccountLoginInstallMode::Reauthenticate {
			operation_id,
			account_id: account.account_id.clone(),
			expected_revision: account.account_revision,
			recovery_operation_id: account_login_recovery_operation_id(account),
			idempotency_key,
		}
	} else {
		AccountLoginInstallMode::Enroll {
			operation_id,
			account_id: service::identity()?,
			enabled: true,
			idempotency_key,
		}
	};
	let start = AccountLoginStart { session_id, method, install_mode };

	start.validate().map_err(|_| "Could not start sign-in. Try again.")?;

	Ok(start)
}

fn account_login_status_label(status: &AccountLoginStatus, enrolling: bool) -> String {
	match status.state {
		AccountLoginState::OpeningBrowser => "Opening browser…".into(),
		AccountLoginState::RequestingCode => "Requesting sign-in code…".into(),
		AccountLoginState::WaitingForBrowser => "Finish sign-in in your browser.".into(),
		AccountLoginState::Installing => "Saving sign-in…".into(),
		AccountLoginState::Completed => "Signed in.".into(),
		AccountLoginState::Failed => status.failure.map_or_else(
			|| "Could not sign in. Try again.".into(),
			|failure| account_login_failure_message(failure, enrolling).into(),
		),
		AccountLoginState::Cancelled => "Sign-in cancelled.".into(),
	}
}

fn account_login_failure_message(
	failure: decodex_protocol::AccountLoginFailure,
	enrolling: bool,
) -> &'static str {
	match failure {
		decodex_protocol::AccountLoginFailure::LoginFailed => "Sign-in failed. Try again.",
		decodex_protocol::AccountLoginFailure::DeviceAuthorizationRejected =>
			"Device sign-in rejected. Try another sign-in method.",
		decodex_protocol::AccountLoginFailure::LoginTimedOut
		| decodex_protocol::AccountLoginFailure::SessionNotFound => "Sign-in expired. Try again.",
		decodex_protocol::AccountLoginFailure::AccountMismatch =>
			"Sign-in belongs to a different account. Sign in with the original account.",
		decodex_protocol::AccountLoginFailure::AccountChanged =>
			"Account changed during sign-in. Start sign-in again.",
		decodex_protocol::AccountLoginFailure::RecoveryChanged =>
			"Account recovery changed. Check the account before signing in again.",
		decodex_protocol::AccountLoginFailure::AccountUnavailable =>
			"Account unavailable. Check its status before signing in again.",
		decodex_protocol::AccountLoginFailure::CredentialStoreUnavailable =>
			"Could not access saved sign-ins. Open Diagnostics.",
		decodex_protocol::AccountLoginFailure::ServiceUnavailable =>
			"Sign-in service unavailable. Restart Decodex to reconnect.",
		decodex_protocol::AccountLoginFailure::ProviderAlreadyEnrolled =>
			"Account already added. Choose another account on the sign-in page.",
		decodex_protocol::AccountLoginFailure::OutcomeUnknown =>
			"Sign-in unconfirmed. Check Accounts before retrying.",
		decodex_protocol::AccountLoginFailure::BrowserPortUnavailable if enrolling =>
			"Browser sign-in needs port 1455. Choose Device code or try again later.",
		decodex_protocol::AccountLoginFailure::BrowserPortUnavailable =>
			"Browser sign-in needs port 1455. Close the app using it and try again.",
		decodex_protocol::AccountLoginFailure::Busy => "Finish or cancel the current sign-in.",
	}
}

fn account_login_recovery_operation_id(account: &AccountDto) -> Option<EntityId> {
	account.unsettled_operation.as_ref().and_then(|operation| {
		(operation.kind == AccountOperationKindDto::Refresh
			&& operation.phase == AccountOperationPhaseDto::RecoveryRequired
			&& operation.recovery_code.as_ref().is_some_and(|code| {
				matches!(
					code.as_str(),
					"provider_refresh_rejected"
						| "provider_refresh_ambiguous"
						| "provider_refresh_outcome_unknown"
						| "provider_access_rejected_after_refresh"
				)
			}))
		.then(|| operation.operation_id.clone())
	})
}

fn account_readiness_label(readiness: AccountLifecycleReadinessDto) -> &'static str {
	match readiness {
		AccountLifecycleReadinessDto::Ready => "Ready",
		AccountLifecycleReadinessDto::CredentialAbsent => "Sign-in required",
		AccountLifecycleReadinessDto::StoreUnavailable => "Sign-in unavailable",
		AccountLifecycleReadinessDto::StoreMismatch => "Saved account mismatch",
		AccountLifecycleReadinessDto::ProviderMismatch => "Provider mismatch",
		AccountLifecycleReadinessDto::OperationUnsettled => "Update in progress",
		AccountLifecycleReadinessDto::CallbackCapabilityUnready =>
			"Conversation routing unavailable",
		AccountLifecycleReadinessDto::Tombstoned => "Removed from Decodex",
	}
}

#[cfg(test)]
mod tests {
	use crate::accounts::login::{
		self, AccountDto, AccountLifecycleReadinessDto, AccountLoginInstallMode,
		AccountLoginMethod, AccountObservedStateDto, EntityId,
	};
	use decodex_protocol::{AccountQuotaStateDto, AccountQuotaWindowDto};

	#[test]
	fn port_conflict_offers_device_code_only_when_adding_an_account() {
		let failure = decodex_protocol::AccountLoginFailure::BrowserPortUnavailable;

		assert!(login::account_login_failure_message(failure, true).contains("Device code"));
		assert!(!login::account_login_failure_message(failure, false).contains("Device code"));
		assert!(login::account_login_failure_message(failure, false).contains("1455"));
	}

	#[test]
	fn browser_and_device_enrollment_create_separate_service_owned_sessions() {
		let browser =
			login::prepare(AccountLoginMethod::BrowserRedirect, None).expect("browser login");
		let device = login::prepare(AccountLoginMethod::DeviceCode, None).expect("device login");

		assert_ne!(browser.session_id, device.session_id);

		for start in [browser, device] {
			assert!(start.validate().is_ok());
			assert!(matches!(
				start.install_mode,
				AccountLoginInstallMode::Enroll { enabled: true, .. }
			));
		}
	}

	#[test]
	fn rejected_refresh_exposes_only_its_exact_relogin_takeover() {
		let quota = |duration_minutes| AccountQuotaWindowDto {
			duration_minutes,
			observed_at_unix_micros: None,
			result: AccountQuotaStateDto::Unknown,
		};
		let recovery_operation_id =
			EntityId::new("10000000-0000-4000-8000-000000000002").expect("recovery identity");
		let mut rejected = AccountDto {
			account_id: EntityId::new("10000000-0000-4000-8000-000000000001")
				.expect("account identity"),
			alias: decodex_protocol::WireText::new("Morgan").expect("account alias"),
			enabled: true,
			account_revision: decodex_protocol::EntityRevision(4),
			observed_state: AccountObservedStateDto::AuthFailed,
			lifecycle_readiness: AccountLifecycleReadinessDto::OperationUnsettled,
			credential_binding: None,
			unsettled_operation: None,
			credits: None,
			five_hour_quota: quota(300),
			seven_day_quota: quota(10_080),
		};

		rejected.unsettled_operation = Some(decodex_protocol::AccountUnsettledOperationDto {
			operation_id: recovery_operation_id.clone(),
			kind: decodex_protocol::AccountOperationKindDto::Refresh,
			phase: decodex_protocol::AccountOperationPhaseDto::RecoveryRequired,
			recovery_code: Some(
				decodex_protocol::WireText::new("provider_refresh_rejected")
					.expect("recovery code"),
			),
		});

		assert_eq!(
			login::account_login_recovery_operation_id(&rejected),
			Some(recovery_operation_id)
		);
		assert_eq!(login::account_readiness_status(&rejected), "Refresh rejected. Sign in again");

		rejected.unsettled_operation.as_mut().expect("recovery operation").recovery_code = Some(
			decodex_protocol::WireText::new("provider_access_rejected_after_refresh")
				.expect("access rejection code"),
		);

		assert!(login::account_login_recovery_operation_id(&rejected).is_some());
		assert_eq!(login::account_readiness_status(&rejected), "Sign in again");

		rejected.unsettled_operation.as_mut().expect("recovery operation").recovery_code = Some(
			decodex_protocol::WireText::new("credential_rotate_failed")
				.expect("other recovery code"),
		);

		assert_eq!(login::account_login_recovery_operation_id(&rejected), None);
	}
}
