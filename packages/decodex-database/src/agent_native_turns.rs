//! Observe native-admitted turns without claiming local input delivery.
use rusqlite::{self, Connection, OptionalExtension as _, TransactionBehavior};
use serde_json::Value;
use sha2::{Digest as _, Sha256};

use crate::{
	SqliteStore, StoreError, account_usage,
	agent::{self, AgentWorkItem},
	agent_process, error,
};

impl SqliteStore {
	/// Check the exact terminal receipt before fetching an already recovered native turn.
	pub async fn agent_native_terminal_recorded(
		&self,
		work: String,
		thread: String,
		turn: String,
	) -> Result<bool, StoreError> {
		self.run(move |connection| {
			Ok(connection
				.query_row(
					"SELECT EXISTS(SELECT 1 FROM agent_inbox_events WHERE work_item_id=?1
				AND event_kind IN ('agent_turn_completed','worker_turn_completed','capacity_retry')
				AND json_valid(payload) AND json_extract(payload,'$.terminal.threadId')=?2
				AND json_extract(payload,'$.terminal.turn.id')=?3)",
					rusqlite::params![work, thread, turn],
					|row| row.get(0),
				)
				.map_err(error::sqlite_error)?)
		})
		.await
	}

	/// Adopt a new native turn only for its exact bound work and current process owner.
	/// The resolved receipt prevents replay after completion or process restart.
	pub async fn observe_agent_native_turn(
		&self,
		thread: String,
		turn: String,
		generation: Option<String>,
		connection_id: String,
	) -> Result<bool, StoreError> {
		if [&thread, &turn, &connection_id].iter().any(|id| id.is_empty() || id.len() > 512) {
			return Err(StoreError::InvalidInput("invalid native turn identity"));
		}

		self.run(move |connection| {
			let tx = connection.transaction_with_behavior(TransactionBehavior::Immediate).map_err(error::sqlite_error)?;
			let work: Option<(String,String,Option<String>)> = tx.query_row(
				"SELECT id,dispatch_state,active_turn_id FROM agent_work_items WHERE codex_thread_id=?1",
				[&thread],|row|Ok((row.get(0)?,row.get(1)?,row.get(2)?))
			).optional().map_err(error::sqlite_error)?;
			let Some((work,state,active)) = work else {return Ok(false)};

			if !agent_process::owns_work(&tx,&work,generation.as_deref())? {return Ok(false)}
			if state != "idle" && !(state == "running" && active.as_deref()==Some(&turn)) {return Ok(false)}

			let account: Option<String> = if let Some(generation)=&generation {
				tx.query_row("SELECT account_id FROM agent_process_bindings WHERE generation_id=?1",[generation],|row|row.get(0)).optional().map_err(error::sqlite_error)?
			} else {None};
			let identity=serde_json::json!([work,account,thread,turn]).to_string();
			let digest: String=Sha256::digest(identity.as_bytes()).iter().map(|byte|format!("{byte:02x}")).collect();
			let key=format!("native-turn:{digest}");
			let seen: bool = tx.query_row(
				"SELECT EXISTS(SELECT 1 FROM agent_inbox_events WHERE source_event_id=?1 OR
				(work_item_id=?2 AND event_kind IN ('agent_turn_completed','worker_turn_completed','capacity_retry')
				AND json_valid(payload) AND json_extract(payload,'$.terminal.threadId')=?3
				AND json_extract(payload,'$.terminal.turn.id')=?4))",
				rusqlite::params![key,work,thread,turn],|row|row.get(0)
			).map_err(error::sqlite_error)?;

			if seen {return Ok(false)}

			let now=crate::unix_micros()?;
			let payload=serde_json::json!({"threadId":thread,"turnId":turn,"accountId":account,"generationId":generation,"connectionId":connection_id}).to_string();

			tx.execute("INSERT INTO agent_inbox_events(source_event_id,work_item_id,event_kind,payload,created_at_micros,disposition,disposition_note,disposed_at_micros) VALUES(?1,?2,'native_turn_started',?3,?4,'resolved','Native turn observed; no local input delivery inferred.',?4)",rusqlite::params![key,work,payload,now]).map_err(error::sqlite_error)?;

			if state == "idle" {
				agent::cancel_pending_capacity(&tx,&work)?;

				tx.execute("UPDATE agent_work_items SET dispatch_state='running',active_turn_id=?2,updated_at_micros=max(updated_at_micros,?3) WHERE id=?1",rusqlite::params![work,turn,now]).map_err(error::sqlite_error)?;
				tx.execute("UPDATE agent_usage SET turn_id=?2,baseline_input_tokens=json_extract(usage_json,'$.input_tokens'),baseline_output_tokens=json_extract(usage_json,'$.output_tokens'),turn_input_tokens=NULL,turn_output_tokens=NULL WHERE work_id=?1 AND thread_id=?3",rusqlite::params![work,turn,thread]).map_err(error::sqlite_error)?;
			}

			tx.commit().map_err(error::sqlite_error)?;

			Ok(state == "idle")
		}).await
	}
}

pub(crate) fn invalidate_quota_after_failure(
	connection: &Connection,
	work: &AgentWorkItem,
	payload: &Value,
) -> Result<(), StoreError> {
	if payload["terminal"]["turn"]["status"] != "failed"
		|| payload["terminal"]["turn"]["error"]["codexErrorInfo"] != "usageLimitExceeded"
	{
		return Ok(());
	}

	// The original native start binds this failure to its execution account. A
	// recovered old turn must not invalidate the replacement account's quota.
	let source = connection.query_row("SELECT g.account_id,g.account_revision
	 FROM agent_inbox_events e JOIN process_generations g ON g.generation_id=json_extract(e.payload,'$.generationId')
	 JOIN accounts a ON a.account_id=g.account_id AND a.revision=g.account_revision
	 WHERE e.work_item_id=?1 AND e.event_kind='native_turn_started' AND json_valid(e.payload)
	 AND json_extract(e.payload,'$.threadId')=?2 AND json_extract(e.payload,'$.turnId')=?3
	 ORDER BY e.id LIMIT 1",
	 rusqlite::params![work.id,work.codex_thread_id,work.active_turn_id],
	 |row|Ok((row.get::<_,String>(0)?,row.get::<_,i64>(1)?)))
	 .optional().map_err(error::sqlite_error)?;

	if let Some((account, revision)) = source {
		account_usage::invalidate_usage(connection, &account, revision, crate::unix_micros()?)?;
	}

	Ok(())
}
