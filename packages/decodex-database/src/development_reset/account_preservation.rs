use sha2::{Digest as _, Sha256};
use zeroize::Zeroizing;

use crate::{
	AccountCommandKind, AccountCommandReceiptClaim, AccountLifecycleMutationOutcome,
	AccountOperationPreparation, CodexAccountCapabilityAttestation, CommandIdentity, CredentialKey,
	CredentialRecord, RoutingControlOutcome, SqliteStore, error, tests,
};
use decodex_core::{
	AccountId, AccountOperationId, AccountOperationKind, AccountOperationPhase, AccountProvider,
	AccountSelectionMode, CredentialBinding, CredentialFingerprint, CredentialStoreSchemaVersion,
	CredentialVersion, ProviderIdentity,
	work::{Work, WorkCommand, WorkRequirements, WorkState},
};

#[tokio::test]
async fn reset_preserves_pending_and_completed_account_commands_only() {
	let dir = tempfile::tempdir().unwrap();
	let path = dir.path().join("receipts.sqlite3");
	let store = SqliteStore::open_test(&path).unwrap();
	let switch = AccountCommandKind::ChangeDeferredCodexAccountSwitch;
	let pending = CommandIdentity::new("pending", b"defer switch").unwrap();
	let done = CommandIdentity::new("done", b"cancel switch").unwrap();
	let response = serde_json::json!({"status":"cancelled"});

	assert!(matches!(
		store.reserve_account_command(&pending, switch, "shared", None).await.unwrap(),
		AccountCommandReceiptClaim::Owned(_)
	));

	let AccountCommandReceiptClaim::Owned(lease) =
		store.reserve_account_command(&done, switch, "shared", None).await.unwrap()
	else {
		panic!("The first request must own its receipt.");
	};

	store.complete_account_command(lease, &response).await.unwrap();
	store
		.with_connection(|c| {
			c.execute_batch(
				"INSERT INTO command_receipts
				    (protocol, idempotency_key, request_sha256, operation, entity_id, state,
				     response_json, reserved_at_micros, completed_at_micros)
				 SELECT 'fixture/workspace', idempotency_key, request_sha256, 'save', 'draft',
				        state, '{}', reserved_at_micros, completed_at_micros
				 FROM command_receipts WHERE idempotency_key = 'done';",
			)
			.map_err(error::sqlite_error)
		})
		.unwrap();

	let removed = store.clear_development_data().await.unwrap();

	drop(store);

	let reopened = SqliteStore::open_test(&path).unwrap();

	assert!(matches!(
		reopened.reserve_account_command(&pending, switch, "shared", None).await.unwrap(),
		AccountCommandReceiptClaim::Pending(_)
	));
	assert!(matches!(
		reopened.reserve_account_command(&done, switch, "shared", None).await.unwrap(),
		AccountCommandReceiptClaim::Replayed(saved) if saved == response
	));
	assert_eq!(removed["command_receipts"], 1);
}

// Use the same lifecycle and exact credential rotation as the service. The database treats
// each synthetic payload as opaque bytes and does not parse the service's token format.
async fn write_credential(
	store: &SqliteStore,
	account: &AccountId,
	schema: CredentialStoreSchemaVersion,
) -> CredentialBinding {
	let existing = store.read_account_registry(Some(account), 1).await.unwrap().pop();
	let expected = existing.as_ref().map(|record| record.credential.clone().unwrap());
	let version = expected.as_ref().map_or(1, |binding| binding.version.get() + 1);
	let kind = if existing.is_some() {
		AccountOperationKind::Refresh
	} else if schema == CredentialStoreSchemaVersion::V2 {
		AccountOperationKind::Import
	} else {
		AccountOperationKind::Enroll
	};
	let provider =
		ProviderIdentity::new(AccountProvider::Chatgpt, format!("provider-{account}")).unwrap();
	let payload = Zeroizing::new(format!("synthetic-bundle-{account}-{version}").into_bytes());
	let fingerprint: String =
		Sha256::digest(payload.as_slice()).iter().map(|byte| format!("{byte:02x}")).collect();
	let operation_id = AccountOperationId::generate().unwrap();
	let binding = CredentialBinding {
		schema_version: schema,
		version: CredentialVersion::new(version).unwrap(),
		fingerprint: CredentialFingerprint::new(&fingerprint).unwrap(),
		writer_operation_id: operation_id.clone(),
		provider: provider.clone(),
	};
	let preparation = AccountOperationPreparation {
		operation_id: operation_id.clone(),
		account_id: account.clone(),
		kind,
		display_label: existing.is_none().then(|| "Fixture".into()),
		enabled: existing.is_none().then_some(true),
		expected_account_revision: existing.as_ref().map(|record| record.revision),
		expected,
		target: Some(binding.clone()),
		provider: provider.clone(),
	};

	assert!(matches!(
		store.prepare_account_operation(&preparation).await.unwrap(),
		AccountLifecycleMutationOutcome::Applied(_)
	));

	let record = CredentialRecord {
		key: CredentialKey {
			account_id: account.to_string(),
			schema_version: schema.get(),
			credential_version: version,
			fingerprint,
			writer_operation_id: operation_id.as_str().into(),
			provider: "chatgpt".into(),
			provider_account_id: provider.account_id().into(),
		},
		payload,
	};

	if existing.is_some() {
		let previous = store.read_credential(account.as_str()).unwrap();

		store.rotate_credential(&previous.key, record).unwrap();
	} else {
		store.create_credential(record).unwrap();
	}

	for (from, to) in [
		(AccountOperationPhase::Prepared, AccountOperationPhase::StoreApplied),
		(AccountOperationPhase::StoreApplied, AccountOperationPhase::Committed),
	] {
		assert!(matches!(
			store.advance_account_operation(&operation_id, from, to, None).await.unwrap(),
			AccountLifecycleMutationOutcome::Applied(_)
		));
	}

	binding
}

#[tokio::test]
async fn reset_preserves_both_accounts_and_allows_oauth_refresh_after_reopen() {
	let dir = tempfile::tempdir().unwrap();
	let path = dir.path().join("accounts.sqlite3");
	let store = tests::bound_agent_store(&path).await;
	let oauth = AccountId::new("10000000-0000-4000-8000-000000000001").unwrap();
	let pat = AccountId::new("10000000-0000-4000-8000-000000000002").unwrap();
	let initial = write_credential(&store, &oauth, CredentialStoreSchemaVersion::V1).await;
	let imported = write_credential(&store, &pat, CredentialStoreSchemaVersion::V2).await;
	let refreshed = write_credential(&store, &oauth, CredentialStoreSchemaVersion::V1).await;
	let revision = store.read_account_routing_control().await.unwrap().revision;
	let order = [pat.clone(), oauth.clone()];

	assert!(matches!(
		store.set_account_order(revision, &order).await.unwrap(),
		RoutingControlOutcome::Updated { .. }
	));

	store
		.attest_codex_account_capability(&CodexAccountCapabilityAttestation {
			build_identity: "fixture".into(),
			executable_sha256: "a".repeat(64),
			schema_sha256: "b".repeat(64),
			callback_profile_sha256: "c".repeat(64),
			login_chatgpt_auth_tokens: true,
			refresh_callback: true,
		})
		.await
		.unwrap();

	let before = store.read_account_registry_snapshot(2).await.unwrap();
	let records = order.each_ref().map(|id| store.read_credential(id.as_str()).unwrap());

	assert_eq!(before.1.order, order);
	assert_eq!(before.1.mode, AccountSelectionMode::Balanced);
	assert_eq!(before.0[0].credential.as_ref(), Some(&imported));
	assert_eq!(before.0[1].credential.as_ref(), Some(&refreshed));

	let work = Work {
		id: "venue".into(),
		project_id: None,
		owner_agent_id: "work".into(),
		title: "Choose a venue".into(),
		requirements: WorkRequirements {
			id: "r1".into(),
			goal: "Compare venues".into(),
			criteria: "Check accessibility".into(),
			source: "user".into(),
		},
		state: WorkState::Open,
		reason: None,
		resume_condition: None,
		user_hold: false,
		assessment: None,
	};

	store
		.apply_work_command("work".into(), "assign".into(), WorkCommand::Assign { work }, true)
		.await
		.unwrap();

	assert_eq!(store.development_native_threads().await.unwrap(), ["thread"]);

	let removed = store.clear_development_data().await.unwrap();

	drop(store);

	let reopened = SqliteStore::open_test(&path).unwrap();

	assert!(reopened.development_native_threads().await.unwrap().is_empty());
	assert!(reopened.work_portfolio(None).await.unwrap().works.is_empty());

	for table in ["agent_inbox_events", "works", "work_commands", "work_requirements"] {
		assert_eq!(removed[table], 1, "{table}");
	}

	assert_eq!(reopened.read_account_registry_snapshot(2).await.unwrap(), before);

	for (account, original) in before.0.iter().zip(records) {
		assert!(
			reopened
				.account_is_ready_at_revision(&account.account_id, account.revision)
				.await
				.unwrap()
		);

		let restored = reopened.read_credential(account.account_id.as_str()).unwrap();

		assert_eq!(restored.key, original.key);
		assert!(restored.payload == original.payload);
	}
	for (binding, expected) in [(&initial, None), (&imported, None), (&refreshed, Some(&initial))] {
		let operation =
			reopened.read_account_operation(&binding.writer_operation_id).await.unwrap().unwrap();

		assert_eq!(operation.phase, AccountOperationPhase::Committed);
		assert_eq!(operation.expected.as_ref(), expected);
		assert_eq!(operation.target.as_ref(), Some(binding));
	}

	let next = write_credential(&reopened, &oauth, CredentialStoreSchemaVersion::V1).await;

	assert_eq!(next.version.get(), 3);
}
