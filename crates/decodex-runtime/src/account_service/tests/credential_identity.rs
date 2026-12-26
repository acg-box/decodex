//! Distinct users can authenticate to the same ChatGPT workspace.

use std::{fs, sync::atomic::Ordering};

use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use serde_json::Value;

use crate::account_service::{
	CodexAccountSwitchFailure,
	tests::{
		self, AccountCommandKind, AccountCommandReceiptClaim, AccountId, AccountLifecycleError,
		AccountOperationId, AccountOperationPhase, AccountService, CodexLiveness, CommandIdentity,
		CredentialRefreshError, CredentialRefreshResult, CredentialSecretBundle,
		ImportedCredential, ObservationFixture, RefreshRaceSharedAuthFile, SharedCodexAuthSnapshot,
		account_service,
	},
};

const WORKSPACE: &str = "shared-workspace";
const FUTURE: i64 = 4_000_000_000;

fn token(user: Option<&str>, expires: i64) -> String {
	let claims = serde_json::json!({
		"exp": expires,
		"https://api.openai.com/auth":{"chatgpt_account_id":WORKSPACE,"chatgpt_user_id":user}
	});

	format!("header.{}.signature", URL_SAFE_NO_PAD.encode(claims.to_string()))
}

fn grant(user: Option<&str>, expires: i64) -> CredentialSecretBundle {
	grant_with_claims(user, user, expires)
}

fn grant_with_claims(
	id_user: Option<&str>,
	access_user: Option<&str>,
	expires: i64,
) -> CredentialSecretBundle {
	CredentialSecretBundle::chatgpt(
		token(access_user, expires),
		format!("fixture-refresh-{}-{expires}", id_user.unwrap_or("unknown")),
		Some(token(id_user, expires)),
		None,
		None,
		"bearer".to_owned(),
		expires * 1_000_000,
	)
	.unwrap()
}

#[test]
fn shared_recovery_never_adopts_a_different_or_missing_user() {
	let current = tests::binding(WORKSPACE, 1);

	for (id_user, access_user, after, allowed) in [
		(Some("one"), Some("one"), Some("two"), false),
		(Some("one"), Some("one"), None, false),
		(Some("one"), Some("one"), Some("one"), true),
		(None, Some("one"), Some("two"), false),
		(Some("one"), None, Some("two"), false),
		(Some("one"), Some("two"), Some("one"), false),
		(None, None, None, true),
		(None, None, Some("one"), true),
	] {
		let shared =
			ImportedCredential { provider: current.provider.clone(), bundle: grant(after, FUTURE) };
		let result = account_service::recover_failed_refresh_from_shared(
			CredentialRefreshError::Rejected,
			&current,
			&grant_with_claims(id_user, access_user, 1),
			2_000_000,
			Ok(shared),
		);

		assert_eq!(result.is_ok(), allowed);
	}
}

#[test]
fn historical_refresh_replay_never_mirrors_another_user_over_a_shared_grant() {
	let account = AccountId::new("20000000-0000-4000-8000-000000000094").unwrap();
	let existing = grant(Some("one"), 1);
	let previous = tests::binding(WORKSPACE, 1);
	let expected = existing
		.binding_for(&account, &previous.writer_operation_id, previous.version, &previous.provider)
		.unwrap();
	let snapshot = SharedCodexAuthSnapshot::Managed {
		version: RefreshRaceSharedAuthFile::version(1),
		credential: Box::new(ImportedCredential { provider: previous.provider, bundle: existing }),
	};
	let successor = grant(Some("two"), FUTURE);
	let target = successor
		.binding_for(
			&account,
			&AccountOperationId::generate().unwrap(),
			expected.version.successor().unwrap(),
			&expected.provider,
		)
		.unwrap();

	assert!(matches!(
		account_service::classify_shared_refresh_convergence(
			&account, &expected, &target, &successor, snapshot, 2_000_000,
		),
		account_service::SharedRefreshConvergence::Conflict
	));
}

async fn workspace_fixture(shared_user: Option<&str>) -> ObservationFixture {
	let provider = tests::binding(WORKSPACE, 1).provider;
	let refreshed = CredentialRefreshResult {
		returned_provider: provider.clone(),
		bundle: grant(Some("saved"), FUTURE),
	};
	let (dir, store, service, account_id, shared) =
		tests::observation_service_with_bundle(Ok(refreshed), WORKSPACE, grant(Some("saved"), 1))
			.await;

	service.set_callback_capability("fixture".into(), true);

	{
		let mut state = shared.state.lock().unwrap();

		state.provider = provider;
		state.bundle = grant(shared_user, FUTURE);
	}

	(dir, store, service, account_id, shared)
}

#[tokio::test]
async fn another_workspace_member_is_inactive_and_refreshes_independently() {
	let (_dir, _store, service, account_id, shared) = workspace_fixture(Some("external")).await;
	let before = shared.current_tokens();
	let accounts = service.list().await.unwrap();

	// Two samples make the shared file stable. It still belongs to a different user.
	for _ in 0..2 {
		assert!(service.active_observation_accounts(&accounts).await.is_empty());
	}

	let refreshed = service
		.refresh_for_observation(AccountOperationId::generate().unwrap(), &account_id, 1)
		.await
		.unwrap();

	assert_eq!(refreshed.access_token(), token(Some("saved"), FUTURE));
	assert_eq!(refreshed.binding().version.get(), 2);
	assert_eq!(shared.current_tokens(), before);
	assert_eq!(shared.project_attempts.load(Ordering::Relaxed), 0);
}

async fn switch(
	service: &AccountService,
	target: &AccountId,
	key: &str,
	confirmation: Option<&str>,
) -> Value {
	let command = CommandIdentity::new(key, b"switch").unwrap();
	let AccountCommandReceiptClaim::Owned(lease) = service
		.store
		.reserve_account_command(
			&command,
			AccountCommandKind::SwitchCodexAccount,
			target.as_str(),
			None,
		)
		.await
		.unwrap()
	else {
		panic!("new switch receipt")
	};

	service
		.switch_codex_account_command(lease, target, confirmation, |result| {
			Ok(match result {
				Ok(_) => serde_json::json!({"switched":true}),
				Err(CodexAccountSwitchFailure::ReplaceSharedLogin { confirmation, .. }) =>
					serde_json::json!({"confirm":confirmation}),
				Err(CodexAccountSwitchFailure::Lifecycle(error)) =>
					serde_json::json!({"error":error.to_string()}),
			})
		})
		.await
		.unwrap()
}

#[tokio::test]
async fn switching_from_another_workspace_member_requires_fresh_confirmation() {
	for switch_to_same_workspace in [true, false] {
		let (_dir, store, service, saved, shared) = workspace_fixture(Some("external")).await;
		let service = service.with_shared_auth_coordinator(tests::test_coordinator(
			shared.clone(),
			CodexLiveness::Quiescent,
		));
		let target = if switch_to_same_workspace {
			saved.clone()
		} else {
			tests::install_route_pat_account(&store, &service, 2).await
		};
		let original = service.inspect(&saved).await.unwrap().account;
		let first = switch(&service, &target, "request", None).await;

		shared.state.lock().unwrap().sequence += 1;

		let stale =
			switch(&service, &target, "stale", Some(first["confirm"].as_str().unwrap())).await;

		assert_eq!(stale["error"], AccountLifecycleError::AuthFileChanged.to_string());
		assert_eq!(shared.project_attempts.load(Ordering::Relaxed), 0);
		assert_eq!(service.inspect(&saved).await.unwrap().account, original);

		let current = switch(&service, &target, "retry", None).await;
		let result =
			switch(&service, &target, "confirm", Some(current["confirm"].as_str().unwrap())).await;

		assert_eq!(result["switched"], true, "{result:?}");
		assert_eq!(shared.project_attempts.load(Ordering::Relaxed), 1);

		if switch_to_same_workspace {
			assert_eq!(shared.current_tokens().0, token(Some("saved"), FUTURE));
		} else {
			assert_eq!(service.inspect(&saved).await.unwrap().account, original);
			assert_eq!(shared.state.lock().unwrap().bundle.access_token(), "synthetic-pat-2");
		}
	}
}

#[tokio::test]
async fn an_unknown_shared_user_cannot_bypass_a_credential_conflict() {
	let (_dir, _store, service, account_id, shared) = workspace_fixture(None).await;
	let service = service.with_shared_auth_coordinator(tests::test_coordinator(
		shared.clone(),
		CodexLiveness::Quiescent,
	));
	let result = switch(&service, &account_id, "unknown", None).await;

	assert_eq!(result["error"], AccountLifecycleError::AuthCredentialConflict.to_string());
	assert!(matches!(
		service
			.refresh_for_observation(AccountOperationId::generate().unwrap(), &account_id, 1)
			.await,
		Err(AccountLifecycleError::Refresh(CredentialRefreshError::OwnerBusy))
	));
	assert_eq!(shared.project_attempts.load(Ordering::Relaxed), 0);
}

#[tokio::test]
async fn reauthentication_uses_the_exact_stored_user_including_pat_accounts() {
	for current in [grant(Some("user-1"), 1), tests::route_pat_bundle(1)] {
		let (_dir, _store, service, account_id, _) = tests::observation_service_with_bundle(
			Err(CredentialRefreshError::Unavailable),
			WORKSPACE,
			current,
		)
		.await;
		let original = service.inspect(&account_id).await.unwrap().account;
		let operation = AccountOperationId::generate().unwrap();
		let (_home, path) = tests::owner_private_login_auth(WORKSPACE, "fixture@example.test");

		for user in [Some("user-2"), None, Some("user-1")] {
			let mut source: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();

			source["tokens"]["id_token"] = token(user, FUTURE).into();

			fs::write(&path, serde_json::to_vec(&source).unwrap()).unwrap();

			let result = service.reauthentication_material(
				&original,
				original.revision,
				&account_id,
				&operation,
				&path,
			);

			if user == Some("user-1") {
				assert!(result.is_ok());
			} else {
				assert!(matches!(result, Err(AccountLifecycleError::ProviderMismatch)));
			}
		}

		assert_eq!(service.inspect(&account_id).await.unwrap().account, original);
	}
}

#[tokio::test]
async fn provider_rotation_keeps_the_original_credential_when_the_user_changes_or_disappears() {
	for next_user in [Some("two"), None] {
		let refresh = CredentialRefreshResult {
			returned_provider: tests::binding(WORKSPACE, 1).provider,
			bundle: grant(next_user, FUTURE),
		};
		let (_dir, store, service, account_id, _) =
			tests::observation_service_with_bundle(Ok(refresh), WORKSPACE, grant(Some("one"), 1))
				.await;
		let original = service.inspect(&account_id).await.unwrap().account;
		let operation = AccountOperationId::generate().unwrap();
		let result = service
			.refresh_for_observation(operation.clone(), &account_id, original.revision)
			.await;

		assert!(matches!(
			result,
			Err(AccountLifecycleError::Refresh(CredentialRefreshError::Ambiguous))
		));

		let after = service.inspect(&account_id).await.unwrap().account;

		assert_eq!(after.credential, original.credential);
		assert!(
			service
				.credentials
				.read_exact(&account_id, original.credential.as_ref().unwrap())
				.is_ok()
		);

		let recovery = store.read_account_operation(&operation).await.unwrap().unwrap();

		assert_eq!(recovery.phase, AccountOperationPhase::RecoveryRequired);
		assert!(recovery.target.is_none());
	}
}
