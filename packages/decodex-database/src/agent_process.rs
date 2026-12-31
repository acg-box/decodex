//! Agent process admission and safe account rotation without replacing conversations.

mod attachments;

use rusqlite::{Connection, OptionalExtension as _, Transaction, TransactionBehavior};
use serde_json::Value;
use sha2::{Digest as _, Sha256};

use crate::{
	DatabaseError, PrepareProcessGenerationOutcome, ProcessGenerationMutation,
	ProcessGenerationRejection, SqliteStore, StoreError, account_lifecycle, agent_prompt_edit,
	process_generations,
};
use decodex_core::{
	AccountId, ProcessGenerationAccountBinding, ProcessGenerationId, ProcessGenerationIntent,
};

/// Latest durable process admission for one Agent root.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AgentProcessBinding {
	pub root_id: String,
	pub account_id: AccountId,
	pub operation_key: String,
	pub generation_id: ProcessGenerationId,
}

impl SqliteStore {
	/// Check a user-selected restore within the current host, across conversation roles.
	/// Agent tool permissions still use `agent_thread_is_owned` and its manager boundary.
	pub async fn agent_thread_is_restorable(
		&self,
		work: String,
		thread: String,
		generation: Option<String>,
	) -> Result<bool, StoreError> {
		let Some(generation) = generation else {
			return self.agent_thread_is_owned(work, thread, None).await;
		};

		self.run(move |connection| hosts_thread(connection, &work, &thread, &generation)).await
	}

	/// Check an exact conversation for a user action on the same account. A dormant
	/// conversation keeps its account after its last host exits.
	pub async fn can_access_account_thread(
		&self,
		work: String,
		thread: String,
		generation: Option<String>,
	) -> Result<bool, StoreError> {
		self.run(move |c| account_thread(c, &work, &thread, generation.as_deref())).await
	}

	/// Check the current exact native thread binding and process subtree ownership.
	pub async fn agent_thread_is_owned(
		&self,
		work: String,
		thread: String,
		generation: Option<String>,
	) -> Result<bool, StoreError> {
		self.run(move |connection| {
			let transaction = connection.transaction().map_err(account_lifecycle::sql_error)?;
			let bound: bool = transaction
				.query_row(
					"SELECT EXISTS(SELECT 1 FROM agent_work_items WHERE id=?1 AND codex_thread_id=?2)",
					rusqlite::params![work, thread],
					|row| row.get(0),
				)
				.map_err(account_lifecycle::sql_error)?;
			let owned = bound && owns_work(&transaction, &work, generation.as_deref())?;

			transaction.commit().map_err(account_lifecycle::sql_error)?;

			Ok(owned)
		})
		.await
	}

	/// Retain one caller-validated non-secret root configuration before process admission.
	pub async fn bind_agent_root_settings(
		&self,
		root_id: &str,
		config_json: &str,
	) -> Result<(), StoreError> {
		let (root_id, config_json) = (root_id.to_owned(), config_json.to_owned());

		self.run(move |connection| {
			let transaction = connection
				.transaction_with_behavior(TransactionBehavior::Immediate)
				.map_err(account_lifecycle::sql_error)?;

			save_root_settings(&transaction, &root_id, &config_json)?;

			transaction.commit().map_err(account_lifecycle::sql_error)?;

			Ok(())
		})
		.await
	}

	pub async fn read_agent_root_settings(
		&self,
		root_id: &str,
	) -> Result<Option<String>, StoreError> {
		let root_id = root_id.to_owned();

		self.run(move |connection| {
			connection
				.query_row(
					"SELECT config_json FROM agent_root_settings WHERE root_id = ?1",
					[&root_id],
					|row| row.get(0),
				)
				.optional()
				.map_err(account_lifecycle::sql_error)
		})
		.await
	}

	pub async fn read_agent_process_binding(
		&self,
		root_id: &str,
	) -> Result<Option<AgentProcessBinding>, StoreError> {
		let root_id = root_id.to_owned();

		self.run(move |connection| {
			let row = connection.query_row("SELECT root_id, account_id, operation_key, generation_id FROM agent_process_bindings WHERE root_id = ?1 ORDER BY created_at_micros DESC, rowid DESC LIMIT 1", [&root_id], |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?, row.get::<_, String>(2)?, row.get::<_, String>(3)?))).optional().map_err(account_lifecycle::sql_error)?;

			row.map(|(root_id, account_id, operation_key, generation_id)| Ok(AgentProcessBinding {
				root_id, account_id: AccountId::new(account_id).map_err(|_| DatabaseError::Corrupt)?, operation_key,
				generation_id: ProcessGenerationId::new(generation_id).map_err(|_| DatabaseError::Corrupt)?,
			})).transpose()
		}).await
	}

	/// Persist root/account/operation ownership and the process fence in one transaction.
	/// Exact replays never return a fresh fence and cannot authorize a second spawn.
	pub async fn prepare_agent_bound_process_generation(
		&self,
		intent: &ProcessGenerationIntent,
		binding: &ProcessGenerationAccountBinding,
		root_id: &str,
		operation_key: &str,
	) -> Result<PrepareProcessGenerationOutcome, StoreError> {
		if root_id.trim().is_empty()
			|| root_id.len() > 512
			|| operation_key.trim().is_empty()
			|| operation_key.len() > 256
		{
			return Err(StoreError::InvalidInput("Agent process admission identity is invalid"));
		}

		let digest = admission_digest(intent, binding, root_id, operation_key)?;
		let (intent, binding, root_id, operation_key) =
			(intent.clone(), binding.clone(), root_id.to_owned(), operation_key.to_owned());

		self.run(move |connection| {
			let transaction = connection.transaction_with_behavior(TransactionBehavior::Immediate).map_err(account_lifecycle::sql_error)?;
			let root_exists: bool = transaction.query_row("SELECT EXISTS(SELECT 1 FROM agent_work_items WHERE id = ?1 AND kind = 'goal' AND parent_goal_id IS NULL)", [&root_id], |row| row.get(0)).map_err(account_lifecycle::sql_error)?;

			if !root_exists { return Err(StoreError::InvalidInput("Agent process requires a root goal")); }

			let previous: Option<(String, String)> = transaction.query_row("SELECT generation_id, request_sha256 FROM agent_process_bindings WHERE operation_key = ?1", [&operation_key], |row| Ok((row.get(0)?, row.get(1)?))).optional().map_err(account_lifecycle::sql_error)?;

			if let Some((generation_id, recorded_digest)) = previous {
				if recorded_digest != digest { return Ok(rejected(ProcessGenerationRejection::IdentityConflict)); }

				let generation = process_generations::read_generation(&transaction, &generation_id)?.ok_or(DatabaseError::Corrupt)?;

				return Ok(PrepareProcessGenerationOutcome::Replayed(ProcessGenerationMutation { revision: generation.revision, state: generation.state, recorded_at_micros: generation.updated_at_micros }));
			}

			let affinity_conflict: bool = transaction.query_row("SELECT EXISTS(SELECT 1 FROM agent_process_bindings b JOIN process_generations g ON g.generation_id=b.generation_id WHERE b.root_id = ?1 AND b.account_id <> ?2 AND g.state <> 'dead')", rusqlite::params![root_id, intent.account_id.as_str()], |row| row.get(0)).map_err(account_lifecycle::sql_error)?;
            let changing_account: bool = transaction.query_row("SELECT coalesce((SELECT account_id <> ?2 FROM agent_process_bindings WHERE root_id=?1 ORDER BY created_at_micros DESC,rowid DESC LIMIT 1),0)",rusqlite::params![root_id,intent.account_id.as_str()],|row|row.get(0)).map_err(account_lifecycle::sql_error)?;

            if changing_account {
                let busy: bool = transaction.query_row("WITH RECURSIVE family(id) AS (SELECT ?1 UNION SELECT w.id FROM agent_work_items w JOIN family f ON w.parent_goal_id=f.id) SELECT EXISTS(SELECT 1 FROM agent_work_items WHERE id IN (SELECT id FROM family) AND (dispatch_state <> 'idle' OR EXISTS(SELECT 1 FROM agent_inbox_events a WHERE a.work_item_id=agent_work_items.id AND a.event_kind='prompt_edit_attempt' AND NOT EXISTS(SELECT 1 FROM agent_inbox_events r WHERE r.source_event_id=a.source_event_id||':release' AND r.event_kind='prompt_edit_release'))))",[&root_id],|row|row.get(0)).map_err(account_lifecycle::sql_error)?;

                if busy { return Ok(rejected(ProcessGenerationRejection::IdentityConflict)); }
            }
			if affinity_conflict || process_generations::read_generation(&transaction, intent.generation_id.as_str())?.is_some() {
				return Ok(rejected(ProcessGenerationRejection::IdentityConflict));
			}

			let outcome = process_generations::prepare_bound_generation(&transaction, &intent, &binding, None, None)?;

			if !matches!(outcome, PrepareProcessGenerationOutcome::Fresh(_)) { return Ok(outcome); }

			transaction.execute("INSERT INTO agent_process_bindings (operation_key, root_id, account_id, generation_id, request_sha256, created_at_micros) VALUES (?1, ?2, ?3, ?4, ?5, ?6)", rusqlite::params![operation_key, root_id, intent.account_id.as_str(), intent.generation_id.as_str(), digest, crate::unix_micros()?]).map_err(account_lifecycle::sql_error)?;
			transaction.commit().map_err(account_lifecycle::sql_error)?;

			Ok(outcome)
		}).await
	}
}

pub(crate) fn save_root_settings(
	tx: &Transaction<'_>,
	root_id: &str,
	config_json: &str,
) -> Result<(), StoreError> {
	if config_json.len() > 16_384
		|| !serde_json::from_str::<Value>(config_json).is_ok_and(|value| value.is_object())
	{
		return Err(StoreError::InvalidInput("Agent root settings must be a bounded JSON object"));
	}

	let current: Option<String> = tx
		.query_row(
			"SELECT config_json FROM agent_root_settings WHERE root_id=?1",
			[root_id],
			|row| row.get(0),
		)
		.optional()
		.map_err(account_lifecycle::sql_error)?;

	if let Some(current) = current {
		return if current == config_json { Ok(()) } else { Err(StoreError::IdempotencyConflict) };
	}

	tx.execute(
		"INSERT INTO agent_root_settings(root_id,config_json,created_at_micros) VALUES(?1,?2,?3)",
		rusqlite::params![root_id, config_json, crate::unix_micros()?],
	)
	.map_err(account_lifecycle::sql_error)?;

	Ok(())
}

/// Match a selected native thread to its current host or its dormant account.
pub(crate) fn account_thread(
	connection: &Connection,
	work: &str,
	thread: &str,
	generation: Option<&str>,
) -> Result<bool, StoreError> {
	let Some(generation) = generation else {
		return agent_prompt_edit::owns_thread(connection, work, thread, None);
	};

	connection
		.query_row(
			"WITH RECURSIVE lineage(id, parent, depth) AS (
					SELECT id, parent_goal_id, 0 FROM agent_work_items
					WHERE id=?1 AND codex_thread_id=?2
					UNION ALL
					SELECT w.id, w.parent_goal_id, l.depth+1 FROM lineage l
					JOIN agent_work_items w ON w.id=l.parent
				), owner AS (
					SELECT b.generation_id, b.account_id, g.state FROM lineage l
					JOIN agent_process_bindings b ON b.root_id=l.id
					JOIN process_generations g ON g.generation_id=b.generation_id
					ORDER BY l.depth, b.created_at_micros DESC, b.rowid DESC LIMIT 1
				)
				SELECT EXISTS(SELECT 1 FROM process_generations host
					WHERE host.generation_id=?3 AND host.state='ready'
					AND EXISTS(SELECT 1 FROM agent_process_bindings WHERE generation_id=host.generation_id)
					AND EXISTS(SELECT 1 FROM lineage)
					AND (NOT EXISTS(SELECT 1 FROM owner) OR EXISTS(SELECT 1 FROM owner
						WHERE generation_id=host.generation_id
						OR (state='dead' AND account_id=host.account_id))))",
			rusqlite::params![work, thread, generation],
			|row| row.get(0),
		)
		.map_err(account_lifecycle::sql_error)
}

/// User actions may select any exact conversation hosted by the current process.
/// This does not grant an agent tool permission to act across manager boundaries.
pub(crate) fn hosts_thread(
	connection: &Connection,
	work: &str,
	thread: &str,
	generation: &str,
) -> Result<bool, StoreError> {
	connection.query_row("WITH RECURSIVE hosted(id) AS (
		SELECT b.root_id FROM agent_process_bindings b JOIN process_generations g ON g.generation_id=b.generation_id
		WHERE b.generation_id=?1 AND g.state='ready' AND b.rowid=(SELECT rowid FROM agent_process_bindings WHERE root_id=b.root_id ORDER BY created_at_micros DESC,rowid DESC LIMIT 1)
		UNION SELECT w.id FROM agent_work_items w JOIN hosted ON w.parent_goal_id=hosted.id)
		SELECT EXISTS(SELECT 1 FROM hosted JOIN agent_work_items w ON w.id=hosted.id WHERE w.id=?2 AND w.codex_thread_id=?3)",
		rusqlite::params![generation,work,thread], |row| row.get(0))
		.map_err(account_lifecycle::sql_error)
}

pub(crate) fn owns_work(
	connection: &Connection,
	work: &str,
	generation: Option<&str>,
) -> Result<bool, StoreError> {
	if let Some(generation) = generation {
		// An acknowledged user fork keeps its source process owner. Ordinary subordinate
		// managers remain outside this traversal; a mere role or pending fork is not authority.
		// Build the receipt set once instead of scanning the inbox for every visited manager.
		connection.query_row("WITH RECURSIVE acknowledged_forks(work_id,thread_id) AS MATERIALIZED (
			SELECT json_extract(a.payload,'$.target_work'),json_extract(o.payload,'$.thread')
			FROM agent_inbox_events a JOIN agent_inbox_events o ON o.source_event_id=a.source_event_id||':observation'
			WHERE a.event_kind IN ('thread_fork_attempt','temporary_side_chat') AND o.event_kind='thread_fork_observation' AND o.disposition_note='forked'
		), owned(id,root_id) AS (
			SELECT b.root_id,b.root_id FROM agent_process_bindings b JOIN process_generations g ON g.generation_id=b.generation_id
			WHERE b.generation_id=?1 AND g.state='ready' AND b.rowid=(SELECT rowid FROM agent_process_bindings WHERE root_id=b.root_id ORDER BY created_at_micros DESC,rowid DESC LIMIT 1)
			UNION SELECT w.id,owned.root_id FROM agent_work_items w JOIN owned ON w.parent_goal_id=owned.id
			WHERE NOT EXISTS(SELECT 1 FROM agent_managers WHERE work_id=w.id)
				OR EXISTS(SELECT 1 FROM acknowledged_forks f WHERE f.work_id=w.id AND f.thread_id=w.codex_thread_id))
			SELECT EXISTS(SELECT 1 FROM owned WHERE id=?2)", rusqlite::params![generation,work], |r|r.get(0)).map_err(account_lifecycle::sql_error)
	} else {
		// Direct coordinator transports have no durable process host. They cannot
		// bypass ownership once any native process admission exists in this store.
		connection
			.query_row("SELECT NOT EXISTS(SELECT 1 FROM agent_process_bindings)", [], |r| r.get(0))
			.map_err(account_lifecycle::sql_error)
	}
}

fn rejected(rejection: ProcessGenerationRejection) -> PrepareProcessGenerationOutcome {
	PrepareProcessGenerationOutcome::Rejected {
		rejection,
		actual: process_generations::empty_mutation(),
	}
}

fn admission_digest(
	intent: &ProcessGenerationIntent,
	binding: &ProcessGenerationAccountBinding,
	root_id: &str,
	operation_key: &str,
) -> Result<String, StoreError> {
	let request = serde_json::json!([
		root_id,
		operation_key,
		intent.generation_id.as_str(),
		intent.account_id.as_str(),
		intent.execution_authorization.epoch_id.as_str(),
		intent.execution_authorization.authorization_digest,
		intent.runner_identity.as_str(),
		intent.intended_boot_id.as_str(),
		intent.control_kind.as_sql(),
		intent.isolation_kind.as_sql(),
		binding.account_revision,
		binding.credential.schema_version.get(),
		binding.credential.version.get(),
		binding.credential.fingerprint.as_str(),
		binding.credential.writer_operation_id.as_str(),
		format!("{:?}", binding.credential.provider.provider()),
		binding.credential.provider.account_id(),
		binding.refresh_callback_profile_sha256,
	]);
	let encoded = serde_json::to_vec(&request)
		.map_err(|_| StoreError::InvalidInput("Agent process admission cannot be encoded"))?;

	Ok(Sha256::digest(encoded).iter().map(|byte| format!("{byte:02x}")).collect())
}

#[cfg(test)]
mod tests {
	mod app_settings;
	mod app_ui_calls;
	mod attachments;
	mod fork;
	mod guardian_notices;
	mod hooks;
	mod model_fallback;
	mod models;
	mod native_turns;
	mod native_warnings;
	mod permissions;
	mod prompt_edit;
	mod response_usage;
	mod restoration;

	use crate::{
		AgentDispatchState, AgentWorkItem, AgentWorkKind, AgentWorkStatus,
		CodexAccountCapabilityAttestation, PrepareProcessGenerationOutcome,
		ProcessGenerationRejection, SqliteStore, StoreError,
	};
	use decodex_core::{
		AccountId, AccountOperationId, AccountProvider, CredentialBinding, CredentialFingerprint,
		CredentialStoreSchemaVersion, CredentialVersion, ProcessBootIdentity, ProcessControlKind,
		ProcessDeathEvidence, ProcessDeathEvidenceId, ProcessDeathEvidenceKind,
		ProcessExecutionAuthorization, ProcessExecutionEpochId, ProcessGenerationAccountBinding,
		ProcessGenerationId, ProcessGenerationIntent, ProcessIsolationKind, ProcessRunnerIdentity,
		ProviderIdentity,
	};

	const DIGEST: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
	const OTHER_DIGEST: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";

	fn identity(number: u32) -> decodex_core::ProcessIdentity {
		decodex_core::ProcessIdentity::new(
			ProcessBootIdentity::new("fixture-boot").unwrap(),
			number,
			decodex_core::ProcessStartIdentity::new(format!("fixture-{number}")).unwrap(),
			number,
			number,
		)
		.unwrap()
	}

	fn account_id(number: u8) -> AccountId {
		AccountId::new(format!("10000000-0000-4000-8000-{number:012}")).unwrap()
	}

	fn operation_id(number: u8) -> AccountOperationId {
		AccountOperationId::new(format!("20000000-0000-4000-8000-{number:012}")).unwrap()
	}

	fn generation_id(number: u8) -> ProcessGenerationId {
		ProcessGenerationId::new(format!("30000000-0000-4000-8000-{number:012}")).unwrap()
	}

	fn binding(number: u8) -> ProcessGenerationAccountBinding {
		ProcessGenerationAccountBinding::new(
			1,
			CredentialBinding {
				schema_version: CredentialStoreSchemaVersion::V1,
				version: CredentialVersion::new(1).unwrap(),
				fingerprint: CredentialFingerprint::new(DIGEST).unwrap(),
				provider: ProviderIdentity::new(
					AccountProvider::Chatgpt,
					format!("provider-{number}"),
				)
				.unwrap(),
				writer_operation_id: operation_id(number),
			},
			DIGEST,
		)
		.unwrap()
	}

	fn intent(account: u8, generation: u8) -> ProcessGenerationIntent {
		ProcessGenerationIntent {
			generation_id: generation_id(generation),
			account_id: account_id(account),
			runner_identity: ProcessRunnerIdentity::new(format!("sha256:{DIGEST}")).unwrap(),
			intended_boot_id: ProcessBootIdentity::new("fixture-boot").unwrap(),
			control_kind: ProcessControlKind::StdioOnlyBestEffortEof,
			isolation_kind: ProcessIsolationKind::Session,
			execution_authorization: ProcessExecutionAuthorization::new(
				ProcessExecutionEpochId::new("40000000-0000-4000-8000-000000000001").unwrap(),
				DIGEST,
			)
			.unwrap(),
		}
	}

	fn guardian_observation(
		work: &str,
		generation: Option<String>,
	) -> crate::AgentGuardianObservation {
		crate::AgentGuardianObservation {
			thread_id:format!("thread-{work}"),turn_id:"turn".into(),review_id:"review".into(),connection_id:"connection".into(),generation_id:generation,
			event_json:serde_json::json!({"threadId":format!("thread-{work}"),"turnId":"turn","reviewId":"review","startedAtMs":1,"completedAtMs":2,"review":{"status":"denied"},"action":{"type":"command","source":"shell","command":"echo fixture","cwd":"/tmp"}}).to_string()
    }
	}

	async fn confirm_original_process_death(store: &SqliteStore) {
		let evidence = ProcessDeathEvidence::new(
			ProcessDeathEvidenceId::new("50000000-0000-4000-8000-000000000001").unwrap(),
			generation_id(1),
			ProcessDeathEvidenceKind::OwnedChildExit,
			ProcessBootIdentity::new("fixture-boot").unwrap(),
			Some(identity(123)),
			DIGEST,
		)
		.unwrap();

		assert!(matches!(
			store.record_process_generation_death(4, &evidence).await.unwrap(),
			crate::ProcessGenerationMutationOutcome::Applied(_)
		));
	}

	async fn seed(store: &SqliteStore) {
		store.with_connection(|connection| {
			for number in [1, 2] {
				connection.execute("INSERT INTO account_identities VALUES (?1, 1)", [account_id(number).as_str()]).map_err(crate::error::sqlite_error)?;
				connection.execute("INSERT INTO account_operations (operation_id, account_id, kind, phase, provider, provider_account_id, requested_display_label, requested_enabled, created_at_micros, updated_at_micros, completed_at_micros) VALUES (?1, ?2, 'enroll', 'committed', 'chatgpt', ?3, 'Fixture', 1, 1, 1, 1)", rusqlite::params![operation_id(number).as_str(), account_id(number).as_str(), format!("provider-{number}")]).map_err(crate::error::sqlite_error)?;
				connection.execute("INSERT INTO accounts VALUES (?1, 'Fixture', 1, 'available', 1, 'chatgpt', ?2, 'exact', 1, 1, NULL)", rusqlite::params![account_id(number).as_str(), format!("provider-{number}")]).map_err(crate::error::sqlite_error)?;
				connection.execute("INSERT INTO account_credentials VALUES (?1, 1, 1, ?2, ?3, 'chatgpt', ?4, X'01020304', 1)", rusqlite::params![account_id(number).as_str(), DIGEST, operation_id(number).as_str(), format!("provider-{number}")]).map_err(crate::error::sqlite_error)?;
			}

			Ok(())
		}).unwrap();
		store
			.attest_codex_account_capability(&CodexAccountCapabilityAttestation {
				build_identity: "fixture".into(),
				executable_sha256: DIGEST.into(),
				schema_sha256: DIGEST.into(),
				callback_profile_sha256: DIGEST.into(),
				login_chatgpt_auth_tokens: true,
				refresh_callback: true,
			})
			.await
			.unwrap();

		for id in ["root", "second-root"] {
			store
				.create_agent_work_item(AgentWorkItem {
					id: id.into(),
					parent_goal_id: None,
					kind: AgentWorkKind::Goal,
					title: id.into(),
					instructions: "Fixture root".into(),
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
		}
	}

	#[tokio::test]
	async fn prior_boot_death_releases_bound_agent_account_affinity() {
		let directory = tempfile::tempdir().unwrap();
		let store = SqliteStore::open_test(&directory.path().join("agent.sqlite3")).unwrap();

		seed(&store).await;

		store
			.prepare_agent_bound_process_generation(&intent(1, 1), &binding(1), "root", "first")
			.await
			.unwrap();

		let identity = decodex_core::ProcessIdentity::new(
			ProcessBootIdentity::new("fixture-boot").unwrap(),
			123,
			decodex_core::ProcessStartIdentity::new("fixture-start").unwrap(),
			123,
			123,
		)
		.unwrap();

		store.bind_process_generation_identity(&generation_id(1), 1, &identity).await.unwrap();

		let evidence = |boot: &str, kind| {
			ProcessDeathEvidence::new(
				ProcessDeathEvidenceId::new("50000000-0000-4000-8000-000000000001").unwrap(),
				generation_id(1),
				kind,
				ProcessBootIdentity::new(boot).unwrap(),
				None,
				DIGEST,
			)
			.unwrap()
		};

		for invalid in [
			evidence("fixture-boot", ProcessDeathEvidenceKind::PriorBootEnded),
			evidence("next-boot", ProcessDeathEvidenceKind::OwnedChildExit),
		] {
			assert!(matches!(
				store.record_process_generation_death(2, &invalid).await.unwrap(),
				crate::ProcessGenerationMutationOutcome::Rejected {
					rejection: ProcessGenerationRejection::EvidenceMismatch,
					..
				}
			));
		}

		let reboot = evidence("next-boot", ProcessDeathEvidenceKind::PriorBootEnded);

		assert!(matches!(
			store.record_process_generation_death(1, &reboot).await.unwrap(),
			crate::ProcessGenerationMutationOutcome::Rejected { .. }
		));
		assert!(matches!(
			store.record_process_generation_death(2, &reboot).await.unwrap(),
			crate::ProcessGenerationMutationOutcome::Applied(_)
		));
		assert!(matches!(
			store
				.prepare_agent_bound_process_generation(
					&intent(2, 2),
					&binding(2),
					"root",
					"after-reboot"
				)
				.await
				.unwrap(),
			PrepareProcessGenerationOutcome::Fresh(_)
		));
	}

	#[tokio::test]
	async fn agent_process_admission_checks_authority_and_preserves_affinity_without_phantom_conversations()
	 {
		let directory = tempfile::tempdir().unwrap();
		let path = directory.path().join("agent.sqlite3");
		let store = SqliteStore::open_test(&path).unwrap();

		seed(&store).await;

		let mut stale = binding(1);

		stale.account_revision = 2;

		assert!(matches!(
			store
				.prepare_agent_bound_process_generation(&intent(1, 1), &stale, "root", "stale")
				.await
				.unwrap(),
			PrepareProcessGenerationOutcome::Rejected {
				rejection: ProcessGenerationRejection::AccountLifecycleUnready,
				..
			}
		));

		let mut wrong_callback = binding(1);

		wrong_callback.refresh_callback_profile_sha256 = OTHER_DIGEST.into();

		assert!(matches!(
			store
				.prepare_agent_bound_process_generation(
					&intent(1, 1),
					&wrong_callback,
					"root",
					"callback"
				)
				.await
				.unwrap(),
			PrepareProcessGenerationOutcome::Rejected {
				rejection: ProcessGenerationRejection::CallbackCapabilityUnready,
				..
			}
		));

		store
			.bind_agent_root_settings("root", r#"{"model":"fixture-model","cwd":"/tmp"}"#)
			.await
			.unwrap();
		store
			.bind_agent_root_settings("root", r#"{"model":"fixture-model","cwd":"/tmp"}"#)
			.await
			.unwrap();

		assert!(store.bind_agent_root_settings("root", r#"{"model":"different"}"#).await.is_err());
		assert!(matches!(
			store
				.prepare_agent_bound_process_generation(&intent(1, 1), &binding(1), "root", "first")
				.await
				.unwrap(),
			PrepareProcessGenerationOutcome::Fresh(_)
		));
		assert!(matches!(
			store
				.prepare_agent_bound_process_generation(&intent(1, 1), &binding(1), "root", "first")
				.await
				.unwrap(),
			PrepareProcessGenerationOutcome::Replayed(_)
		));
		assert!(matches!(
			store
				.prepare_agent_bound_process_generation(
					&intent(1, 2),
					&binding(1),
					"second-root",
					"concurrent-root"
				)
				.await
				.unwrap(),
			PrepareProcessGenerationOutcome::Rejected {
				rejection: ProcessGenerationRejection::AccountQuarantined,
				..
			}
		));
		assert!(matches!(
			store
				.prepare_agent_bound_process_generation(
					&intent(2, 2),
					&binding(2),
					"root",
					"switch-account"
				)
				.await
				.unwrap(),
			PrepareProcessGenerationOutcome::Rejected {
				rejection: ProcessGenerationRejection::IdentityConflict,
				..
			}
		));

		let mut bad_epoch = intent(2, 2);

		bad_epoch.execution_authorization.authorization_digest = OTHER_DIGEST.into();

		assert!(matches!(
			store
				.prepare_agent_bound_process_generation(
					&bad_epoch,
					&binding(2),
					"second-root",
					"epoch-conflict"
				)
				.await
				.unwrap(),
			PrepareProcessGenerationOutcome::Rejected {
				rejection: ProcessGenerationRejection::RestoreAuthorityUnavailable,
				..
			}
		));

		drop(store);
		assert_restart_affinity(&path).await;
	}

	async fn assert_restart_affinity(path: &std::path::Path) {
		let store = SqliteStore::open_test(path).unwrap();
		let recorded = store.read_agent_process_binding("root").await.unwrap().unwrap();

		assert_eq!(recorded.account_id, account_id(1));
		assert_eq!(recorded.generation_id, generation_id(1));
		assert_eq!(
			store.read_agent_root_settings("root").await.unwrap().as_deref(),
			Some(r#"{"model":"fixture-model","cwd":"/tmp"}"#)
		);
		assert!(matches!(
			store
				.prepare_agent_bound_process_generation(&intent(1, 1), &binding(1), "root", "first")
				.await
				.unwrap(),
			PrepareProcessGenerationOutcome::Replayed(_)
		));
		assert!(matches!(
			store
				.prepare_agent_bound_process_generation(
					&intent(1, 2),
					&binding(1),
					"root",
					"restart"
				)
				.await
				.unwrap(),
			PrepareProcessGenerationOutcome::Rejected {
				rejection: ProcessGenerationRejection::AccountQuarantined,
				..
			}
		));

		store.with_connection(|connection| {
			let counts: (i64, i64, i64) = connection.query_row("SELECT (SELECT count(*) FROM conversations), (SELECT count(*) FROM runtime_sessions), (SELECT count(*) FROM process_generations WHERE runtime_session_id IS NULL AND quick_task_admission_key IS NULL)", [], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?))).map_err(crate::error::sqlite_error)?;

			assert_eq!(counts, (0, 0, 1));

			Ok(())
		}).unwrap();

		let evidence = ProcessDeathEvidence::new(
			ProcessDeathEvidenceId::new("50000000-0000-4000-8000-000000000001").unwrap(),
			generation_id(1),
			ProcessDeathEvidenceKind::SpawnNotCreated,
			ProcessBootIdentity::new("fixture-boot").unwrap(),
			None,
			DIGEST,
		)
		.unwrap();

		store.record_process_generation_death(1, &evidence).await.unwrap();

		assert!(matches!(
			store
				.prepare_agent_bound_process_generation(
					&intent(1, 2),
					&binding(1),
					"root",
					"after-positive-death"
				)
				.await
				.unwrap(),
			PrepareProcessGenerationOutcome::Fresh(_)
		));
		assert_eq!(
			store.read_agent_process_binding("root").await.unwrap().unwrap().generation_id,
			generation_id(2)
		);

		store.revalidate().await.unwrap();
	}

	#[tokio::test]
	async fn account_rotation_requires_dead_process_and_idle_work_and_preserves_thread() {
		let directory = tempfile::tempdir().unwrap();
		let path = directory.path().join("rotation.sqlite3");
		let store = SqliteStore::open_test(&path).unwrap();

		seed(&store).await;

		store.bind_agent_thread("root".into(), "original-thread".into()).await.unwrap();
		store
			.prepare_agent_bound_process_generation(&intent(1, 1), &binding(1), "root", "first")
			.await
			.unwrap();

		let evidence = ProcessDeathEvidence::new(
			ProcessDeathEvidenceId::new("50000000-0000-4000-8000-000000000001").unwrap(),
			generation_id(1),
			ProcessDeathEvidenceKind::SpawnNotCreated,
			ProcessBootIdentity::new("fixture-boot").unwrap(),
			None,
			DIGEST,
		)
		.unwrap();

		store.record_process_generation_death(1, &evidence).await.unwrap();
		store.begin_agent_dispatch("root".into()).await.unwrap();
		store.mark_agent_dispatch_unknown("root".into()).await.unwrap();

		assert!(matches!(
			store
				.prepare_agent_bound_process_generation(&intent(2, 2), &binding(2), "root", "busy")
				.await
				.unwrap(),
			PrepareProcessGenerationOutcome::Rejected {
				rejection: ProcessGenerationRejection::IdentityConflict,
				..
			}
		));

		store.reconcile_agent_dispatch("root".into(), "finished".into()).await.unwrap();
		store.complete_agent_turn("root".into(), "finished".into()).await.unwrap();

		assert!(matches!(
			store
				.prepare_agent_bound_process_generation(
					&intent(2, 2),
					&binding(2),
					"root",
					"rotate"
				)
				.await
				.unwrap(),
			PrepareProcessGenerationOutcome::Fresh(_)
		));

		drop(store);

		let reopened = SqliteStore::open_test(&path).unwrap();

		assert_eq!(
			reopened.read_agent_process_binding("root").await.unwrap().unwrap().account_id,
			account_id(2)
		);
		assert_eq!(
			reopened.get_agent_work_item("root".into()).await.unwrap().codex_thread_id.as_deref(),
			Some("original-thread")
		);

		reopened.revalidate().await.unwrap();
	}

	#[tokio::test]
	async fn admission_ignores_only_superseded_credential_recovery() {
		let directory = tempfile::tempdir().unwrap();
		let store = SqliteStore::open_test(&directory.path().join("superseded.sqlite3")).unwrap();

		seed(&store).await;

		store.with_connection(|connection| {
            connection.execute("INSERT INTO account_operations(operation_id,account_id,kind,phase,provider,provider_account_id,recovery_code,created_at_micros,updated_at_micros) VALUES(?1,?2,'refresh','recovery_required','chatgpt','provider-2','fixture',1,1)",rusqlite::params![operation_id(9).as_str(),account_id(2).as_str()]).map_err(crate::error::sqlite_error)?;

            Ok(())
        }).unwrap();

		assert!(matches!(
			store
				.prepare_agent_bound_process_generation(
					&intent(2, 1),
					&binding(2),
					"root",
					"pending"
				)
				.await
				.unwrap(),
			PrepareProcessGenerationOutcome::Rejected {
				rejection: ProcessGenerationRejection::AccountLifecycleUnready,
				..
			}
		));

		store
			.with_connection(|connection| {
				connection
					.execute(
						"UPDATE account_operations SET superseded_by_operation_id=?1 WHERE operation_id=?2",
						rusqlite::params![operation_id(2).as_str(), operation_id(9).as_str()],
					)
					.map_err(crate::error::sqlite_error)?;
				connection
					.execute(
						"UPDATE account_operations SET recovery_operation_id=?1 WHERE operation_id=?2",
						rusqlite::params![operation_id(9).as_str(), operation_id(2).as_str()],
					)
					.map_err(crate::error::sqlite_error)?;

				Ok(())
			})
			.unwrap();

		assert!(matches!(
			store
				.prepare_agent_bound_process_generation(
					&intent(2, 1),
					&binding(2),
					"root",
					"recovered"
				)
				.await
				.unwrap(),
			PrepareProcessGenerationOutcome::Fresh(_)
		));
	}

	#[tokio::test]
	async fn config_warning_receipts_are_process_owned_bounded_and_durable() {
		let directory = tempfile::tempdir().unwrap();
		let path = directory.path().join("warnings.sqlite3");
		let store = SqliteStore::open_test(&path).unwrap();

		seed(&store).await;

		store
			.prepare_agent_bound_process_generation(
				&intent(1, 1),
				&binding(1),
				"root",
				"warning-process",
			)
			.await
			.unwrap();

		let generation = generation_id(1).as_str().to_owned();

		store
			.record_agent_config_warning(
				"root".into(),
				generation.clone(),
				DIGEST.into(),
				"not-ready".into(),
			)
			.await
			.unwrap();

		let identity = decodex_core::ProcessIdentity::new(
			ProcessBootIdentity::new("fixture-boot").unwrap(),
			1_234,
			decodex_core::ProcessStartIdentity::new("fixture-start").unwrap(),
			1_234,
			1_234,
		)
		.unwrap();

		store.bind_process_generation_identity(&generation_id(1), 1, &identity).await.unwrap();
		store.mark_process_generation_ready(&generation_id(1), 2).await.unwrap();
		store
			.record_agent_config_warning(
				"second-root".into(),
				generation.clone(),
				DIGEST.into(),
				"wrong-root".into(),
			)
			.await
			.unwrap();
		store
			.record_agent_config_warning(
				"root".into(),
				generation_id(2).as_str().into(),
				DIGEST.into(),
				"wrong-process".into(),
			)
			.await
			.unwrap();

		for _ in 0..2 {
			store
				.record_agent_config_warning(
					"root".into(),
					generation.clone(),
					DIGEST.into(),
					"Original warning".into(),
				)
				.await
				.unwrap();
		}

		let (events, _) = store.read_agent_transcript("root".into(), None, 100).await.unwrap();

		assert_eq!(events.len(), 1);
		assert!(events[0].payload.contains("Original warning"));
		assert!(
			store
				.read_agent_transcript("second-root".into(), None, 100)
				.await
				.unwrap()
				.0
				.is_empty()
		);

		for i in 0..70 {
			store
				.record_agent_config_warning(
					"root".into(),
					generation.clone(),
					format!("{i:064x}"),
					format!("Warning {i}"),
				)
				.await
				.unwrap();
		}

		assert!(store.list_agent_wake_events("root".into(), 100).await.unwrap().is_empty());

		drop(store);

		let store = SqliteStore::open_test(&path).unwrap();
		let (events, _) = store.read_agent_transcript("root".into(), None, 100).await.unwrap();

		assert_eq!(events.len(), 65);
		assert_eq!(
			events.iter().filter(|e| e.payload.contains("exceeded the display limit")).count(),
			1
		);
	}

	async fn assert_guardian_observation_ownership(
		store: &SqliteStore,
	) -> decodex_core::ProcessIdentity {
		let mut manager = store.get_agent_work_item("root".into()).await.unwrap();

		manager.id = "manager".into();
		manager.parent_goal_id = Some("root".into());

		store.create_agent_manager(manager).await.unwrap();

		for work in ["root", "second-root", "manager"] {
			store.bind_agent_thread(work.into(), format!("thread-{work}")).await.unwrap();
			store.begin_agent_dispatch(work.into()).await.unwrap();
			store.acknowledge_agent_dispatch(work.into(), "turn".into()).await.unwrap();
		}

		store
			.prepare_agent_bound_process_generation(
				&intent(1, 1),
				&binding(1),
				"root",
				"guardian-process",
			)
			.await
			.unwrap();
		store
			.record_agent_guardian_review(guardian_observation(
				"root",
				Some(generation_id(1).as_str().into()),
			))
			.await
			.unwrap();

		assert!(
			store.read_agent_guardian_reviews("root".into(), None, 1).await.unwrap().is_empty()
		);

		let identity = decodex_core::ProcessIdentity::new(
			ProcessBootIdentity::new("fixture-boot").unwrap(),
			1_234,
			decodex_core::ProcessStartIdentity::new("fixture-start").unwrap(),
			1_234,
			1_234,
		)
		.unwrap();

		store.bind_process_generation_identity(&generation_id(1), 1, &identity).await.unwrap();
		store.mark_process_generation_ready(&generation_id(1), 2).await.unwrap();

		for (work, thread, expected) in [
			("root", "thread-root", true),
			("root", "foreign", false),
			("second-root", "thread-second-root", false),
			("manager", "thread-manager", false),
		] {
			assert_eq!(
				store
					.agent_thread_is_owned(
						work.into(),
						thread.into(),
						Some(generation_id(1).as_str().into())
					)
					.await
					.unwrap(),
				expected
			);
			assert!(!store.agent_thread_is_owned(work.into(), thread.into(), None).await.unwrap());
		}
		for work in ["root", "second-root", "manager"] {
			store.record_agent_guardian_review(guardian_observation(work, None)).await.unwrap();

			assert!(
				store.read_agent_guardian_reviews(work.into(), None, 1).await.unwrap().is_empty()
			);

			store
				.record_agent_guardian_review(guardian_observation(
					work,
					Some(generation_id(1).as_str().into()),
				))
				.await
				.unwrap();

			assert_eq!(
				store.read_agent_guardian_reviews(work.into(), None, 1).await.unwrap().len(),
				usize::from(work == "root")
			);
		}

		identity
	}

	async fn assert_guardian_submission_ownership(store: &SqliteStore) {
		let saved =
			store.read_agent_guardian_reviews("root".into(), None, 1).await.unwrap().remove(0);

		for generation in [None, Some(generation_id(2).as_str().into())] {
			assert!(
				store
					.begin_agent_guardian_approval(
						"root".into(),
						saved.id,
						saved.digest(),
						"connection".into(),
						generation,
						"wrong-process".into()
					)
					.await
					.is_err()
			);
		}

		assert!(
			store
				.begin_agent_guardian_approval(
					"second-root".into(),
					saved.id,
					saved.digest(),
					"connection".into(),
					Some(generation_id(1).as_str().into()),
					"wrong-root".into()
				)
				.await
				.is_err()
		);

		let claim = store
			.begin_agent_guardian_approval(
				"root".into(),
				saved.id,
				saved.digest(),
				"connection".into(),
				Some(generation_id(1).as_str().into()),
				"explicit".into(),
			)
			.await
			.unwrap();

		store.finish_agent_guardian_approval(claim, true).await.unwrap();

		assert_eq!(
			store
				.agent_guardian_review("root".into(), saved.id)
				.await
				.unwrap()
				.unwrap()
				.approval_state
				.as_deref(),
			Some("submitted")
		);
	}

	#[tokio::test]
	async fn large_guardian_action_survives_reopen_without_approval() {
		let directory = tempfile::tempdir().expect("Guardian fixture directory");
		let path = directory.path().join("large-guardian.sqlite3");
		let store = SqliteStore::open_test(&path).expect("Guardian fixture store");

		seed(&store).await;
		assert_guardian_observation_ownership(&store).await;

		let mut observation = guardian_observation("root", Some(generation_id(1).as_str().into()));

		observation.review_id = "large-action".into();

		let mut event: serde_json::Value =
			serde_json::from_str(&observation.event_json).expect("fixture event");

		event["reviewId"] = serde_json::json!(observation.review_id);
		event["action"]["command"] =
			serde_json::json!("界".repeat(100_000) + " exact-required-suffix");
		observation.event_json = event.to_string();

		assert!(observation.event_json.len() > 256 * 1_024);

		let expected = observation.event_json.clone();

		store
			.record_agent_guardian_review(observation)
			.await
			.expect("retain complete native action");

		drop(store);

		let reopened = SqliteStore::open_test(&path).expect("reopen Guardian store");
		let rows = reopened
			.read_agent_guardian_reviews("root".into(), None, 8)
			.await
			.expect("saved reviews");
		let saved =
			rows.iter().find(|row| row.review_id == "large-action").expect("large review retained");

		assert_eq!(saved.event_json, expected);
		assert!(saved.approval_state.is_none());

		let mut oversized = guardian_observation("root", Some(generation_id(1).as_str().into()));
		let mut oversized_event: serde_json::Value =
			serde_json::from_str(&oversized.event_json).expect("valid oversized fixture");

		oversized_event["action"]["command"] =
			serde_json::json!("x".repeat(decodex_core::MAX_NATIVE_MESSAGE_BYTES));
		oversized.event_json = oversized_event.to_string();

		assert!(matches!(
			reopened.record_agent_guardian_review(oversized).await,
			Err(StoreError::InvalidInput(_))
		));
	}

	#[tokio::test]
	async fn guardian_observation_and_submission_require_current_process_and_root_ownership() {
		let directory = tempfile::tempdir().unwrap();
		let store = SqliteStore::open_test(&directory.path().join("guardian.sqlite3")).unwrap();

		seed(&store).await;

		let identity = assert_guardian_observation_ownership(&store).await;

		assert_guardian_submission_ownership(&store).await;

		let mut retained = guardian_observation("root", Some(generation_id(1).as_str().into()));

		retained.review_id = "after-restart".into();

		let mut event: serde_json::Value = serde_json::from_str(&retained.event_json).unwrap();

		event["reviewId"] = serde_json::json!(retained.review_id);
		retained.event_json = event.to_string();

		store.record_agent_guardian_review(retained).await.unwrap();

		let retained =
			store.read_agent_guardian_reviews("root".into(), None, 1).await.unwrap().remove(0);
		let death = ProcessDeathEvidence::new(
			ProcessDeathEvidenceId::new("50000000-0000-4000-8000-000000000001").unwrap(),
			generation_id(1),
			ProcessDeathEvidenceKind::OwnedChildExit,
			ProcessBootIdentity::new("fixture-boot").unwrap(),
			Some(identity),
			DIGEST,
		)
		.unwrap();

		assert!(matches!(
			store.record_process_generation_death(3, &death).await.unwrap(),
			crate::ProcessGenerationMutationOutcome::Applied(_)
		));

		drop(store);

		let store = SqliteStore::open_test(&directory.path().join("guardian.sqlite3")).unwrap();

		assert!(matches!(
			store
				.prepare_agent_bound_process_generation(
					&intent(1, 2),
					&binding(1),
					"root",
					"guardian-reconnect"
				)
				.await
				.unwrap(),
			PrepareProcessGenerationOutcome::Fresh(_)
		));

		let identity = decodex_core::ProcessIdentity::new(
			ProcessBootIdentity::new("fixture-boot").unwrap(),
			5_678,
			decodex_core::ProcessStartIdentity::new("reconnected-start").unwrap(),
			5_678,
			5_678,
		)
		.unwrap();

		store.bind_process_generation_identity(&generation_id(2), 1, &identity).await.unwrap();
		store.mark_process_generation_ready(&generation_id(2), 2).await.unwrap();

		assert!(
			store
				.begin_agent_guardian_approval(
					"root".into(),
					retained.id,
					retained.digest(),
					"old-connection".into(),
					Some(generation_id(1).as_str().into()),
					"stale-process".into()
				)
				.await
				.is_err()
		);

		let claim = store
			.begin_agent_guardian_approval(
				"root".into(),
				retained.id,
				retained.digest(),
				"new-connection".into(),
				Some(generation_id(2).as_str().into()),
				"restored-user-decision".into(),
			)
			.await
			.unwrap();

		store.finish_agent_guardian_approval(claim, true).await.unwrap();

		let restored =
			store.agent_guardian_review("root".into(), retained.id).await.unwrap().unwrap();

		assert_eq!(restored.event_json, retained.event_json);
		assert_eq!(restored.approval_key.as_deref(), Some("restored-user-decision"));
	}

	#[tokio::test]
	async fn native_voice_turns_are_owned_deduplicated_and_never_requeued() {
		let directory = tempfile::tempdir().unwrap();
		let path = directory.path().join("voice.sqlite3");
		let store = SqliteStore::open_test(&path).unwrap();

		seed(&store).await;
		prepare_voice_process(&store).await;

		let call = crate::AgentVoiceCall {
			session_id: "voice-1".into(),
			work_id: "root".into(),
			thread_id: "voice-thread".into(),
			generation_id: generation_id(1).as_str().into(),
			baseline_turn_id: Some("baseline".into()),
		};

		store.begin_agent_voice_call(call.clone()).await.unwrap();

		let mut other = call.clone();

		other.session_id = "voice-2".into();

		assert!(store.begin_agent_voice_call(other.clone()).await.is_err());
		assert!(
			!store
				.observe_agent_voice_turn(
					generation_id(2).as_str().into(),
					"voice-thread".into(),
					"new-turn".into()
				)
				.await
				.unwrap()
		);
		assert!(
			!store
				.observe_agent_voice_turn(
					generation_id(1).as_str().into(),
					"voice-thread".into(),
					"baseline".into()
				)
				.await
				.unwrap()
		);
		assert!(
			store
				.observe_agent_voice_turn(
					generation_id(1).as_str().into(),
					"voice-thread".into(),
					"new-turn".into()
				)
				.await
				.unwrap()
		);

		store
			.record_agent_voice_transcript(
				"voice-1".into(),
				1,
				"user".into(),
				"A spoken request".into(),
				true,
			)
			.await
			.unwrap();
		store.close_agent_voice_call("voice-1".into()).await.unwrap();

		assert_eq!(
			store.get_agent_work_item("root".into()).await.unwrap().dispatch_state,
			AgentDispatchState::Running
		);

		store.complete_agent_turn("root".into(), "new-turn".into()).await.unwrap();

		assert!(
			!store
				.observe_agent_voice_turn(
					generation_id(1).as_str().into(),
					"voice-thread".into(),
					"new-turn".into()
				)
				.await
				.unwrap()
		);
		assert_eq!(
			store.get_agent_work_item("root".into()).await.unwrap().dispatch_state,
			AgentDispatchState::Idle
		);
		assert!(store.list_agent_wake_events("root".into(), 100).await.unwrap().is_empty());

		store.begin_agent_voice_call(other.clone()).await.unwrap();

		drop(store);

		let reopened = SqliteStore::open_test(&path).unwrap();

		assert_eq!(reopened.open_agent_voice_calls().await.unwrap(), vec![other.clone()]);

		verify_voice_history_projection(&reopened, other).await;
	}

	async fn verify_voice_history_projection(store: &SqliteStore, mut next: crate::AgentVoiceCall) {
		let history =
			store.read_agent_voice_history("root".into(), "voice-thread".into()).await.unwrap();

		assert_eq!(history.calls[0].entries[0].complete, Some(true));
		assert_eq!(history.revision.open_calls, 1);

		store
			.record_agent_voice_transcript(
				"voice-1".into(),
				2,
				"assistant".into(),
				"Partial closing caption".into(),
				false,
			)
			.await
			.unwrap();
		store.run(|connection| {
   connection.execute(r#"INSERT INTO agent_inbox_events(source_event_id,work_item_id,event_kind,payload,created_at_micros,disposition,disposition_note,disposed_at_micros) VALUES('["voice_transcript","voice-1",3]','root','voice_user','{"text":"Legacy spoken sentence","source":"voice"}',1,'resolved','Legacy fixture',1)"#,[]).map_err(crate::error::sqlite_error)?;

   Ok(())
  }).await.unwrap();

		let changed =
			store.read_agent_voice_history("root".into(), "voice-thread".into()).await.unwrap();

		assert!(changed.revision.last_event > history.revision.last_event);
		assert_eq!(changed.calls[0].entries[2].complete, None, "legacy completeness stays unknown");
		assert_eq!(changed.calls[0].entries[1].complete, Some(false));
		assert!(
			store
				.read_agent_voice_history("another-work".into(), "voice-thread".into())
				.await
				.unwrap()
				.calls
				.is_empty()
		);

		store.close_agent_voice_call(next.session_id.clone()).await.unwrap();

		for index in 3..=10 {
			next.session_id = format!("voice-{index}");

			store.begin_agent_voice_call(next.clone()).await.unwrap();
			store
				.record_agent_voice_transcript(
					next.session_id.clone(),
					1,
					"user".into(),
					format!("Spoken request {index}"),
					true,
				)
				.await
				.unwrap();
			store.close_agent_voice_call(next.session_id.clone()).await.unwrap();
		}

		let bounded =
			store.read_agent_voice_history("root".into(), "voice-thread".into()).await.unwrap();

		assert_eq!(bounded.calls.len(), 8);
		assert_eq!(bounded.calls[0].session_id, "voice-3");
		assert_eq!(bounded.calls[7].session_id, "voice-10");
		assert!(bounded.truncated);
		assert_eq!(bounded.revision.open_calls, 0);
	}

	#[tokio::test]
	async fn ended_empty_voice_calls_are_discarded_without_losing_active_authorization() {
		let directory = tempfile::tempdir().unwrap();
		let path = directory.path().join("empty-voice.sqlite3");
		let store = SqliteStore::open_test(&path).unwrap();

		seed(&store).await;
		prepare_voice_process(&store).await;

		for (index, text) in ["", " \n\t", "\u{3000}"].into_iter().enumerate() {
			let session = format!("empty-{index}");

			store
				.begin_agent_voice_call(crate::AgentVoiceCall {
					session_id: session.clone(),
					work_id: "root".into(),
					thread_id: "voice-thread".into(),
					generation_id: generation_id(1).as_str().into(),
					baseline_turn_id: None,
				})
				.await
				.unwrap();

			assert_eq!(store.open_agent_voice_calls().await.unwrap().len(), 1);

			store
				.record_agent_voice_transcript(session.clone(), 1, "user".into(), text.into(), true)
				.await
				.unwrap();
			store.close_agent_voice_call(session.clone()).await.unwrap();
			store.close_agent_voice_call(session).await.unwrap();
		}

		drop(store);

		let reopened = SqliteStore::open_test(&path).unwrap();
		let history =
			reopened.read_agent_voice_history("root".into(), "voice-thread".into()).await.unwrap();

		assert_eq!(history.revision.calls, 0);
		assert_eq!(history.revision.last_event, 0);
		assert!(history.calls.is_empty());
		assert!(reopened.open_agent_voice_calls().await.unwrap().is_empty());
	}

	async fn prepare_voice_process(store: &SqliteStore) {
		store.bind_agent_thread("root".into(), "voice-thread".into()).await.unwrap();
		store
			.prepare_agent_bound_process_generation(
				&intent(1, 1),
				&binding(1),
				"root",
				"voice-process",
			)
			.await
			.unwrap();

		let identity = decodex_core::ProcessIdentity::new(
			ProcessBootIdentity::new("fixture-boot").unwrap(),
			1_234,
			decodex_core::ProcessStartIdentity::new("fixture-start").unwrap(),
			1_234,
			1_234,
		)
		.unwrap();

		store.bind_process_generation_identity(&generation_id(1), 1, &identity).await.unwrap();
		store.mark_process_generation_ready(&generation_id(1), 2).await.unwrap();
	}
}
