//! Bind an approved X query to one Assistant message before the first ACP prompt.
//! The provider session belongs to the receipt. It is never a caller-selected input.
use rusqlite::{OptionalExtension as _, Transaction, TransactionBehavior};
use serde_json::Value;

use crate::{EnqueueAgentEvent, SqliteStore, StoreError, agent, assistant, error};

// Use the same key for cancellation and delivery. Whichever commits first wins.
const PENDING: &str = "e.event_kind='assistant_internal_grok_search'
    AND NOT EXISTS (SELECT 1 FROM agent_inbox_events r
                    WHERE r.source_event_id=json_array('grok_result',e.id))";

impl SqliteStore {
	pub async fn start_grok_search(
		&self,
		owner: String,
		thread: String,
		turn: String,
		query: String,
		session: String,
	) -> Result<i64, StoreError> {
		self.run(move |c| {
			let tx = c
				.transaction_with_behavior(TransactionBehavior::Immediate)
				.map_err(error::sqlite_error)?;
			let work = agent::read_work(&tx, &owner)?;

			if work.codex_thread_id.as_ref() != Some(&thread)
				|| work.active_turn_id.as_ref() != Some(&turn)
				|| assistant::identity(&tx, &owner)?.is_none()
				|| session.is_empty()
				|| session.len() > 512
				|| query.trim().is_empty()
				|| decodex_core::contains_credential_material(&query)
			{
				return Err(assistant::invalid());
			}

			let sql = "SELECT id FROM agent_inbox_events
                WHERE work_item_id=?1 AND delivery_work_item_id=?1 AND event_kind='user_message'
                AND delivered_turn_id=?2 AND disposition IS NULL
                AND json_extract(payload,'$.source')='user' ORDER BY id DESC LIMIT 1";
			let message: i64 = tx
				.query_row(sql, rusqlite::params![owner, turn], |r| r.get(0))
				.optional()
				.map_err(error::sqlite_error)?
				.ok_or_else(assistant::invalid)?;
			let key = serde_json::json!(["grok_search", message, query]).to_string();
			let exists = "SELECT EXISTS(SELECT 1 FROM agent_inbox_events WHERE source_event_id=?1)";

			if tx
				.query_row(exists, [&key], |row| row.get::<_, bool>(0))
				.map_err(error::sqlite_error)?
			{
				return Err(StoreError::IdempotencyConflict);
			}

			let binding = serde_json::json!({
				"query": query, "sessionId": session, "threadId": thread,
				"turnId": turn, "messageId": message
			});
			let receipt = agent::insert_event(
				&tx,
				EnqueueAgentEvent {
					source_event_id: key,
					work_item_id: owner,
					event_kind: "assistant_internal_grok_search".into(),
					payload: binding.to_string(),
				},
				true,
			)?;

			tx.commit().map_err(error::sqlite_error)?;

			Ok(receipt.id)
		})
		.await
	}

	/// A search remains bound to its Codex thread until its result enters a turn.
	/// Check the search and the queued result in the same SQLite snapshot.
	pub async fn grok_delivery_pending(
		&self,
		owner: String,
		thread: String,
	) -> Result<bool, StoreError> {
		self.run(move |c| {
			let sql = format!(
				"SELECT EXISTS(SELECT 1 FROM agent_inbox_events e
				 WHERE e.work_item_id=?1 AND (({PENDING}) OR
				 (e.event_kind='grok_result' AND e.disposition IS NULL AND e.delivered_turn_id IS NULL))
				 AND json_extract(e.payload,'$.threadId')=?2)"
			);

			c.query_row(&sql, [owner, thread], |row| row.get(0))
				.map_err(|e| error::sqlite_error(e).into())
		})
		.await
	}

	/// A new connection can recover evidence. The original prompt must never be replayed.
	pub async fn pending_grok_searches(&self) -> Result<Vec<(i64, String, String)>, StoreError> {
		self.run(|c| {
			// Start with work IDs to use agent_inbox_work_kind, even for very long histories.
			let sql = format!(
				"SELECT e.id, json_extract(e.payload,'$.query'),
                json_extract(e.payload,'$.sessionId') FROM agent_work_items w
                CROSS JOIN agent_inbox_events e ON w.id=e.work_item_id
                WHERE {PENDING} AND w.codex_thread_id=json_extract(e.payload,'$.threadId')"
			);

			c.prepare(&sql)
				.map_err(error::sqlite_error)?
				.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
				.map_err(error::sqlite_error)?
				.collect::<Result<Vec<_>, _>>()
				.map_err(|e| error::sqlite_error(e).into())
		})
		.await
	}

	/// Return true only when this transaction creates a new result to report.
	pub async fn finish_grok_search(
		&self,
		request: i64,
		result: Option<Value>,
	) -> Result<bool, StoreError> {
		self.run(move |c| {
			let tx = c
				.transaction_with_behavior(TransactionBehavior::Immediate)
				.map_err(error::sqlite_error)?;
			let sql = format!(
				"SELECT e.work_item_id, e.payload FROM agent_inbox_events e
                JOIN agent_work_items w ON w.id=e.work_item_id WHERE e.id=?1 AND {PENDING}
                AND w.codex_thread_id=json_extract(e.payload,'$.threadId')"
			);
			let binding: Option<(String, String)> = tx
				.query_row(&sql, [request], |r| Ok((r.get(0)?, r.get(1)?)))
				.optional()
				.map_err(error::sqlite_error)?;
			let Some((owner, record)) = binding else { return Ok(false) };

			if assistant::identity(&tx, &owner)?.is_none() {
				return Err(assistant::invalid());
			}

			if let Some(result) = &result {
				let record: Value = assistant::decode(record)?;
				let payload = serde_json::json!({
					"requestId": request, "threadId": record["threadId"], "turnId": record["turnId"],
					"query": record["query"], "result": result
				});

				agent::insert_event(
					&tx,
					EnqueueAgentEvent {
						source_event_id: serde_json::json!(["grok_result", request]).to_string(),
						work_item_id: owner,
						event_kind: "grok_result".into(),
						payload: payload.to_string(),
					},
					false,
				)?;
			} else {
				cancel(&tx, &owner, request)?;
			}

			tx.commit().map_err(error::sqlite_error)?;

			Ok(result.is_some())
		})
		.await
	}
}

pub(super) fn cancel_on_archive(
	tx: &Transaction<'_>,
	owner: &str,
	thread: &str,
) -> Result<(), StoreError> {
	let sql = format!(
		"SELECT e.id FROM agent_inbox_events e WHERE e.work_item_id=?1
        AND {PENDING} AND json_extract(e.payload,'$.threadId')=?2"
	);
	let mut pending = tx.prepare(&sql).map_err(error::sqlite_error)?;
	let ids = pending
		.query_map([owner, thread], |row| row.get(0))
		.map_err(error::sqlite_error)?
		.collect::<Result<Vec<_>, _>>()
		.map_err(error::sqlite_error)?;

	for id in ids {
		cancel(tx, owner, id)?;
	}

	Ok(())
}

fn cancel(tx: &Transaction<'_>, owner: &str, request: i64) -> Result<(), StoreError> {
	assistant::record(
		tx,
		owner,
		&serde_json::json!(["grok_result", request]).to_string(),
		"assistant_internal_grok_cancelled",
		serde_json::json!({"requestId":request}),
	)
}
