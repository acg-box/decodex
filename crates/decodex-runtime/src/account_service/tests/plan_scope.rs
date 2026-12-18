use serde_json::Value;

use crate::{
	account_profile::{
		AccountProfileRuntime, AccountProfileRuntimeError, AccountProfileRuntimeResult,
	},
	account_service::tests::{
		self, AccountCommandKind, AccountCommandReceiptClaim, AccountId, AccountOperationId,
		AccountOperationKind, AccountOperationPhase, AccountOperationPreparation, AccountProvider,
		AccountService, AccountUsageObservation, Arc, CodexLiveness, CommandIdentity,
		CredentialBinding, CredentialSecretBundle, CredentialVersion, DecodexRoot,
		ProviderIdentity, SqliteCredentialStore, SqliteStore, TempDir, UnmanagedSharedAuthFile,
		UnusedCredentialRefresher,
		account_service::{
			self, CodexAccountCapabilityAttestation, CredentialRefreshResult, RefreshResolution,
		},
		fs,
	},
};
use decodex_codex::AccountApiProfile;
use decodex_core::{AccountLifecycleReadiness, AccountSelectionRecovery};

const PLANS: &[Option<&str>] = &[
	None,
	Some("free"),
	Some("go"),
	Some("plus"),
	Some("pro"),
	Some("team"),
	Some("business"),
	Some("enterprise"),
	Some("edu"),
	Some("sci_plus"),
	Some("future-plan"),
];

// A saved credential must work without re-enrollment when its plan was previously excluded.
pub(super) async fn legacy_account(
	store: &SqliteStore,
	service: &AccountService,
	index: usize,
	plan: Option<&str>,
	pat: bool,
) -> (AccountId, CredentialBinding) {
	let account = account_id(index);
	let operation = operation_id(index);
	let provider =
		ProviderIdentity::new(AccountProvider::Chatgpt, format!("legacy-provider-{index}"))
			.unwrap();
	let secret = bundle(provider.account_id(), plan, pat);
	let binding = secret
		.binding_for(&account, &operation, CredentialVersion::new(1).unwrap(), &provider)
		.unwrap();

	account_service::accepted_phase(
		store
			.prepare_account_operation(&AccountOperationPreparation {
				operation_id: operation.clone(),
				account_id: account.clone(),
				kind: AccountOperationKind::Enroll,
				display_label: Some(account_service::stable_account_alias(&provider)),
				enabled: Some(true),
				expected_account_revision: None,
				expected: None,
				target: Some(binding.clone()),
				provider,
			})
			.await
			.unwrap(),
	)
	.unwrap();

	service.credentials.create(&account, &binding, secret).unwrap();

	for (before, after) in [
		(AccountOperationPhase::Prepared, AccountOperationPhase::StoreApplied),
		(AccountOperationPhase::StoreApplied, AccountOperationPhase::Committed),
	] {
		account_service::accepted_phase(
			store.advance_account_operation(&operation, before, after, None).await.unwrap(),
		)
		.unwrap();
	}

	let current = service.inspect(&account).await.unwrap().account;
	let now = account_service::current_unix_micros().unwrap();

	service
		.observe_usage(
			&account,
			AccountUsageObservation {
				account_revision: current.revision,
				observed_at_unix_micros: now,
				ordinary_usage_allowed: Some(true),
				conditions: Default::default(),
			},
			[None, None],
		)
		.await
		.unwrap();

	(account, binding)
}

fn bundle(provider: &str, plan: Option<&str>, pat: bool) -> CredentialSecretBundle {
	if pat {
		CredentialSecretBundle::personal_access_token(
			"synthetic-pat".into(),
			"synthetic-user".into(),
			plan.map(str::to_owned),
			None,
		)
		.unwrap()
	} else {
		CredentialSecretBundle::chatgpt(
			"synthetic-access".into(),
			"synthetic-refresh".into(),
			plan.map(|plan| tests::identity_token(provider, "fixture@example.invalid", plan)),
			plan.map(str::to_owned),
			None,
			"bearer".into(),
			i64::MAX,
		)
		.unwrap()
	}
}

fn account_id(index: usize) -> AccountId {
	AccountId::new(format!("21000000-0000-4000-8000-{index:012}")).unwrap()
}

fn operation_id(index: usize) -> AccountOperationId {
	AccountOperationId::new(format!("22000000-0000-4000-8000-{index:012}")).unwrap()
}

fn observed_profile() -> AccountApiProfile {
	AccountApiProfile {
		display_name: None,
		username: None,
		lifetime_tokens: Some(100),
		peak_daily_tokens: None,
		longest_task_seconds: None,
		current_streak_days: None,
		longest_streak_days: None,
		daily_usage: Vec::new(),
	}
}

async fn fixture() -> (TempDir, SqliteStore, AccountService) {
	let directory = tempfile::tempdir().unwrap();
	let root = DecodexRoot::new(fs::canonicalize(directory.path()).unwrap()).unwrap();
	let store = SqliteStore::open(&root.paths()).unwrap();
	let service = AccountService::new(
		store.clone(),
		Arc::new(SqliteCredentialStore::new(store.clone())),
		Arc::new(UnusedCredentialRefresher),
	)
	.with_shared_auth_coordinator(super::test_coordinator(
		Arc::new(UnmanagedSharedAuthFile),
		CodexLiveness::Quiescent,
	));

	service
		.attest_callback_capability(CodexAccountCapabilityAttestation {
			build_identity: "plan-scope-fixture".into(),
			executable_sha256: "1".repeat(64),
			schema_sha256: "2".repeat(64),
			callback_profile_sha256: "3".repeat(64),
			login_chatgpt_auth_tokens: true,
			refresh_callback: true,
		})
		.await
		.unwrap();

	(directory, store, service)
}

#[tokio::test]
async fn oauth_and_pat_import_accept_all_plans_and_replay_the_receipt() {
	for pat in [false, true] {
		let (_directory, store, service) = fixture().await;

		for (index, plan) in PLANS.iter().copied().enumerate() {
			let account = account_id(index + 1);
			let operation = operation_id(index + 1);
			let provider =
				ProviderIdentity::new(AccountProvider::Chatgpt, format!("provider-{index}"))
					.unwrap();
			let command =
				CommandIdentity::new(format!("plan-import-{index}"), b"plan admission").unwrap();
			let AccountCommandReceiptClaim::Owned(lease) = store
				.reserve_account_command(
					&command,
					AccountCommandKind::Import,
					account.as_str(),
					None,
				)
				.await
				.unwrap()
			else {
				panic!("fresh command")
			};
			let response = service
				.install_credentials_command(
					lease,
					operation.clone(),
					account.clone(),
					AccountOperationKind::Import,
					account_service::stable_account_alias(&provider),
					true,
					provider.clone(),
					bundle(provider.account_id(), plan, pat),
					|result| Ok(serde_json::json!({"accepted":result.is_ok()})),
				)
				.await
				.unwrap();

			assert_eq!(response["accepted"], true, "plan {plan:?}, PAT {pat}");

			let recorded = store.read_account_operation(&operation).await.unwrap().unwrap();

			assert_eq!(recorded.phase, AccountOperationPhase::Committed);

			let binding = service.inspect(&account).await.unwrap().account.credential.unwrap();
			let stored = service.credentials.read_exact(&account, &binding).unwrap();

			assert_eq!(stored.bundle().plan_type(), plan);

			let replay = store
				.reserve_account_command(
					&command,
					AccountCommandKind::Import,
					account.as_str(),
					None,
				)
				.await
				.unwrap();

			assert!(
				matches!(replay, AccountCommandReceiptClaim::Replayed(value) if value == response)
			);
		}
	}
}

#[tokio::test]
async fn saved_credentials_use_provider_quota_instead_of_plan_for_routing() {
	for (plan, pat) in [
		(Some("free"), false),
		(Some("enterprise"), true),
		(Some("future-plan"), false),
		(None, false),
	] {
		let (_directory, store, service) = fixture().await;
		let (account, binding) = legacy_account(&store, &service, 1, plan, pat).await;
		let inspection = service.inspect(&account).await.unwrap();
		let revision = inspection.account.revision;
		let now = account_service::current_unix_micros().unwrap();

		assert_eq!(inspection.readiness, AccountLifecycleReadiness::Ready);
		assert_eq!(service.list().await.unwrap(), vec![inspection]);
		assert_eq!(service.select_initial(now).await.unwrap().account.account_id, account);
		assert_eq!(
			service.select_agent_route(Some(&account), now).await.unwrap().account.account_id,
			account
		);
		assert!(
			service
				.api_credential_for_observation(&account, std::time::Duration::ZERO)
				.await
				.is_ok()
		);
		assert!(service.process_credential(&account, revision).await.is_ok());

		let stored = service.credential_for_launch(&account, revision, &binding).await.unwrap();

		assert_eq!(stored.bundle().plan_type(), plan);

		service
			.observe_usage(
				&account,
				AccountUsageObservation {
					account_revision: revision,
					observed_at_unix_micros: now,
					ordinary_usage_allowed: Some(false),
					conditions: Default::default(),
				},
				[None, None],
			)
			.await
			.unwrap();

		assert_eq!(
			service.select_initial(now).await.unwrap_err().recovery,
			AccountSelectionRecovery::RefreshQuota
		);
	}
}

#[tokio::test]
async fn profile_observation_pending_keeps_cache_and_yields_to_observed_failure() {
	let (_directory, store, service) = fixture().await;
	let (account, binding) = legacy_account(&store, &service, 1, Some("pro"), false).await;
	let revision = service.inspect(&account).await.unwrap().account.revision;
	let profiles = AccountProfileRuntime::new(store, Arc::clone(&service.credentials));

	assert!(matches!(
		profiles.read_cached(&account, false, None, true).await,
		AccountProfileRuntimeResult::Unavailable {
			error: AccountProfileRuntimeError::ObservationPending,
			..
		}
	));

	profiles
		.observe_provider_profile(&account, revision, binding.provider, observed_profile())
		.await;

	assert!(matches!(
		profiles.read_cached(&account, false, None, true).await,
		AccountProfileRuntimeResult::Cached {
			refresh_error: AccountProfileRuntimeError::ObservationPending,
			..
		}
	));

	let failure = profiles
		.status_after_failure(&account, revision, AccountProfileRuntimeError::ProviderUnavailable)
		.await;

	assert!(matches!(
		profiles.read_cached(&account, false, Some(failure), true).await,
		AccountProfileRuntimeResult::Cached {
			refresh_error: AccountProfileRuntimeError::ProviderUnavailable,
			..
		}
	));
}

#[tokio::test]
async fn plan_changes_keep_refreshed_credentials_and_replay_success() {
	for (plan, pat) in
		[("free", false), ("enterprise", true), ("sci_plus", false), ("future-plan", true)]
	{
		let (_directory, store, service) = fixture().await;
		let (account, binding) = legacy_account(&store, &service, 1, Some("pro"), pat).await;
		let before = service.inspect(&account).await.unwrap().account;
		let profiles = AccountProfileRuntime::new(store.clone(), Arc::clone(&service.credentials));

		profiles
			.observe_provider_profile(
				&account,
				before.revision,
				binding.provider.clone(),
				observed_profile(),
			)
			.await;

		let operation = operation_id(2);
		let command = CommandIdentity::new("plan-refresh", b"refresh account").unwrap();
		let AccountCommandReceiptClaim::Owned(lease) = store
			.reserve_account_command(
				&command,
				AccountCommandKind::Refresh,
				account.as_str(),
				Some(before.revision),
			)
			.await
			.unwrap()
		else {
			panic!("fresh refresh command")
		};

		account_service::accepted_phase(
			store
				.prepare_account_operation(&AccountOperationPreparation {
					operation_id: operation.clone(),
					account_id: account.clone(),
					kind: AccountOperationKind::Refresh,
					display_label: None,
					enabled: None,
					expected_account_revision: Some(before.revision),
					expected: Some(binding.clone()),
					target: None,
					provider: binding.provider.clone(),
				})
				.await
				.unwrap(),
		)
		.unwrap();

		verify_credential_refresh(&store, &operation).await;

		let refreshed = CredentialRefreshResult {
			returned_provider: binding.provider.clone(),
			bundle: bundle(binding.provider.account_id(), Some(plan), pat),
		};
		let response = service
			.commit_refresh_command(
				lease,
				&operation,
				&account,
				&binding,
				RefreshResolution::Rotate { refreshed, projected_source: None },
				|result| Ok(serde_json::json!({"accepted": result.is_ok()})),
			)
			.await
			.unwrap();

		assert_eq!(response["accepted"], true);

		let after = service.inspect(&account).await.unwrap().account;

		assert_eq!(after.lifecycle_readiness, AccountLifecycleReadiness::Ready);

		let successor = after.credential.unwrap();

		assert_eq!(successor.version.get(), 2);
		assert_eq!(
			service.credentials.read_exact(&account, &successor).unwrap().bundle().plan_type(),
			Some(plan)
		);
		assert!(after.unsettled_operation.is_none());
		assert_eq!(
			store.read_account_operation(&operation).await.unwrap().unwrap().phase,
			AccountOperationPhase::Committed
		);
		assert!(
			matches!(store.reserve_account_command(&command, AccountCommandKind::Refresh, account.as_str(), Some(before.revision)).await.unwrap(), AccountCommandReceiptClaim::Replayed(saved) if saved == response)
		);
		assert!(
			service
				.api_credential_for_observation(&account, std::time::Duration::ZERO)
				.await
				.is_ok()
		);

		let status = profiles
			.observe_provider_profile(
				&account,
				after.revision,
				successor.provider,
				observed_profile(),
			)
			.await;

		assert!(matches!(
			profiles.read_cached(&account, false, Some(status), false).await,
			AccountProfileRuntimeResult::Current(profile)
				if profile.plan_type.as_deref() == Some(plan) && profile.email.is_none()
		));
	}
}

async fn verify_credential_refresh(store: &SqliteStore, operation: &AccountOperationId) {
	account_service::accepted_phase(
		store
			.advance_account_operation(
				operation,
				AccountOperationPhase::Prepared,
				AccountOperationPhase::ProviderEffectPending,
				None,
			)
			.await
			.unwrap(),
	)
	.unwrap();
}

#[tokio::test]
async fn device_login_and_reauthentication_follow_the_provider_across_plans() {
	let (_directory, store, service) = fixture().await;
	let account = account_id(1);
	let provider = "login-account";
	let email = "fixture@example.invalid";
	let (_source, path) = super::owner_private_shared_codex_auth(provider, email);
	let mut source: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
	let set_plan = |plan: &str, source: &mut Value| {
		source["tokens"]["id_token"] = tests::identity_token(provider, email, plan).into();

		fs::write(&path, serde_json::to_vec(source).unwrap()).unwrap();
	};

	set_plan("free", &mut source);

	let command = CommandIdentity::new("login", b"enroll account").unwrap();
	let AccountCommandReceiptClaim::Owned(lease) = store
		.reserve_account_command(&command, AccountCommandKind::Enroll, account.as_str(), None)
		.await
		.unwrap()
	else {
		panic!("fresh login command")
	};
	let response = service
		.enroll_from_credential_file_command(
			lease,
			operation_id(1),
			account.clone(),
			true,
			&path,
			|result| Ok(serde_json::json!({"accepted": result.is_ok()})),
		)
		.await
		.unwrap();

	assert_eq!(response["accepted"], true);

	let before = service.inspect(&account).await.unwrap().account;
	let binding = before.credential.as_ref().unwrap();

	assert_eq!(
		service.credentials.read_exact(&account, binding).unwrap().bundle().plan_type(),
		Some("free")
	);

	set_plan("enterprise", &mut source);

	let command = CommandIdentity::new("reauth", b"reauthenticate account").unwrap();
	let AccountCommandReceiptClaim::Owned(lease) = store
		.reserve_account_command(
			&command,
			AccountCommandKind::Refresh,
			account.as_str(),
			Some(before.revision),
		)
		.await
		.unwrap()
	else {
		panic!("fresh reauthentication command")
	};
	let response = service
		.reauthenticate_from_credential_file_command(
			lease,
			operation_id(2),
			&account,
			before.revision,
			None,
			&path,
			|result| Ok(serde_json::json!({"accepted": result.is_ok()})),
		)
		.await
		.unwrap();

	assert_eq!(response["accepted"], true);

	let after = service.inspect(&account).await.unwrap();

	assert_eq!(after.readiness, AccountLifecycleReadiness::Ready);
	assert!(after.account.revision > before.revision);

	let successor = after.account.credential.unwrap();

	assert_eq!(successor.provider, binding.provider);
	assert_eq!(
		service.credentials.read_exact(&account, &successor).unwrap().bundle().plan_type(),
		Some("enterprise")
	);
}
