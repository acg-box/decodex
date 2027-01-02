//! Bind an approved Grok request to one Assistant message before the first ACP prompt.
//! The provider session belongs to the receipt. It is never a caller-selected input.
use std::collections::BTreeSet;

use rusqlite::{Connection, OptionalExtension as _, Transaction, TransactionBehavior};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest as _, Sha256};

use crate::{EnqueueAgentEvent, SqliteStore, StoreError, agent, assistant, error};
use decodex_core::assistant::GrokSelection;

// Use the same key for cancellation and delivery. Whichever commits first wins.
const PENDING: &str = "e.event_kind='assistant_internal_grok_search'
    AND NOT EXISTS (SELECT 1 FROM agent_inbox_events r
                    WHERE r.source_event_id=json_array('grok_result',e.id))";

/// External capabilities the user can approve for one contribution.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum GrokKind {
	Analysis,
	Research,
	XSearch,
}

/// The text and scope approved by the user, before ACP has a session.
#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct GrokQuery {
	pub kind: GrokKind,
	pub query: String,
	pub continue_from: Option<i64>,
}

/// Private, durable receipt. Only the originating conversation can continue this session.
/// The Assistant receives the result and request ID, never the provider session or account.
#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GrokBinding {
	pub query: String,
	pub kind: GrokKind,
	pub session_id: String,
	/// Opaque directory name. Grok Build requires the original path for another prompt.
	pub scratch_id: String,
	pub account: String,
	pub selection: GrokSelection,
	pub previous: Option<i64>,
	/// Rolling digest of the exact approved prompts in this session, in order.
	pub prompts_digest: String,
}

impl SqliteStore {
	pub async fn grok_previous(
		&self,
		owner: String,
		thread: String,
		id: i64,
	) -> Result<GrokBinding, StoreError> {
		self.run(move |c| previous(c, &owner, &thread, id)).await
	}

	/// Commit consent before any provider I/O. An unrelated message can end
	/// the native turn while Grok checks the account and starts a session.
	pub async fn queue_grok_search(
		&self,
		owner: String,
		thread: String,
		turn: String,
		message: i64,
		request: GrokQuery,
	) -> Result<i64, StoreError> {
		self.run(move |c| {
			let tx = c
				.transaction_with_behavior(TransactionBehavior::Immediate)
				.map_err(error::sqlite_error)?;
			let work = agent::read_work(&tx, &owner)?;
			let sql = "SELECT EXISTS(SELECT 1 FROM agent_inbox_events
                WHERE id=?1 AND work_item_id=?2 AND delivery_work_item_id=?2
                AND event_kind='user_message' AND delivered_turn_id=?3 AND disposition IS NULL
                AND json_extract(payload,'$.source')='user')";

			if work.codex_thread_id.as_ref() != Some(&thread)
				|| work.active_turn_id.as_ref() != Some(&turn)
				|| assistant::identity(&tx, &owner)?.is_none()
				|| request.query.trim().is_empty()
				|| decodex_core::contains_credential_material(&request.query)
				|| !tx
					.query_row(sql, rusqlite::params![message, owner, turn], |r| {
						r.get::<_, bool>(0)
					})
					.map_err(error::sqlite_error)?
			{
				return Err(assistant::invalid());
			}

			if let Some(id) = request.continue_from {
				previous(&tx, &owner, &thread, id)?;
			}

			// Event keys have a byte limit. The approved task can contain up to
			// 4096 characters, including non-ASCII text.
			let digest: String = Sha256::digest(request.query.as_bytes())
				.iter()
				.map(|byte| format!("{byte:02x}"))
				.collect();
			let key = serde_json::json!([
				"grok_search",
				message,
				request.kind,
				request.continue_from,
				digest
			])
			.to_string();
			let exists = "SELECT EXISTS(SELECT 1 FROM agent_inbox_events WHERE source_event_id=?1)";

			if tx
				.query_row(exists, [&key], |row| row.get::<_, bool>(0))
				.map_err(error::sqlite_error)?
			{
				return Err(StoreError::IdempotencyConflict);
			}

			let payload = serde_json::json!({
				"threadId":thread,"turnId":turn,"messageId":message,
				"kind":request.kind,"query":request.query,"previous":request.continue_from
			});
			let receipt = agent::insert_event(
				&tx,
				EnqueueAgentEvent {
					source_event_id: key,
					work_item_id: owner,
					event_kind: "assistant_internal_grok_search".into(),
					payload: payload.to_string(),
				},
				true,
			)?;

			tx.commit().map_err(error::sqlite_error)?;

			Ok(receipt.id)
		})
		.await
	}

	/// Record the exact native session once, before the only prompt. The
	/// original chat must still own the receipt, but its turn can be over.
	pub async fn bind_grok_session(
		&self,
		request: i64,
		binding: GrokBinding,
	) -> Result<(), StoreError> {
		self.run(move |c| {
			let tx = c
				.transaction_with_behavior(TransactionBehavior::Immediate)
				.map_err(error::sqlite_error)?;
			let sql = format!(
				"SELECT e.work_item_id,e.payload FROM agent_inbox_events e
                JOIN agent_work_items w ON w.id=e.work_item_id WHERE e.id=?1 AND {PENDING}
                AND w.codex_thread_id=json_extract(e.payload,'$.threadId')
                AND NOT EXISTS (SELECT 1 FROM agent_inbox_events s
                    WHERE s.source_event_id=json_array('grok_session', e.id))"
			);
			let (owner, raw): (String, String) = tx
				.query_row(&sql, [request], |r| Ok((r.get(0)?, r.get(1)?)))
				.optional()
				.map_err(error::sqlite_error)?
				.ok_or_else(assistant::invalid)?;
			let approved: Value = assistant::decode(raw)?;

			if assistant::identity(&tx, &owner)?.is_none()
				|| binding.session_id.is_empty()
				|| binding.session_id.len() > 512
				|| binding.scratch_id.is_empty()
				|| binding.account.is_empty()
				|| binding.prompts_digest.is_empty()
				|| approved["query"] != binding.query
				|| approved["kind"] != serde_json::json!(binding.kind)
				|| approved["previous"] != serde_json::json!(binding.previous)
			{
				return Err(assistant::invalid());
			}

			if let Some(prior_id) = binding.previous {
				let prior = session(&tx, prior_id)?.ok_or_else(assistant::invalid)?;

				if prior.session_id != binding.session_id
					|| prior.scratch_id != binding.scratch_id
					|| prior.account != binding.account
					|| prior.selection != binding.selection
				{
					return Err(assistant::invalid());
				}
			}

			assistant::record(
				&tx,
				&owner,
				&serde_json::json!(["grok_session", request]).to_string(),
				"assistant_internal_grok_session",
				serde_json::json!(binding),
			)?;

			tx.commit().map_err(error::sqlite_error)?;

			Ok(())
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
			Ok(pending_threads(c, &serde_json::json!([owner]).to_string())?.contains(&thread))
		})
		.await
	}

	/// A new connection can recover evidence. The original prompt must never be replayed.
	pub async fn pending_grok_searches(
		&self,
	) -> Result<Vec<(i64, Option<GrokBinding>)>, StoreError> {
		self.run(|c| {
			// Start with work IDs to use agent_inbox_work_kind, even for very long histories.
			let sql = format!(
				"SELECT e.id, s.payload FROM agent_work_items w
                CROSS JOIN agent_inbox_events e ON w.id=e.work_item_id
                LEFT JOIN agent_inbox_events s ON s.source_event_id=json_array('grok_session',e.id)
                WHERE {PENDING} AND w.codex_thread_id=json_extract(e.payload,'$.threadId')"
			);

			c.prepare(&sql)
				.map_err(error::sqlite_error)?
				.query_map([], |r| Ok((r.get(0)?, r.get::<_, Option<String>>(1)?)))
				.map_err(error::sqlite_error)?
				.map(|row| {
					let (id, payload) = row.map_err(error::sqlite_error)?;

					Ok((id, payload.map(assistant::decode).transpose()?))
				})
				.collect()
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
				let session = session(&tx, request)?;

				if session.is_none() && result.get("error").is_none() {
					return Err(assistant::invalid());
				}

				let payload = serde_json::json!({
					"requestId": request, "threadId": record["threadId"], "turnId": record["turnId"],
					"query": record["query"], "kind": record["kind"],
					"model": session.map(|b| b.selection.model), "result": result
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

/// Keep a chat active from the signed-off request until the result enters a Codex turn.
/// The snapshot and context renewal must agree even while the Inbox queues the result.
pub(super) fn pending_threads(
	c: &Connection,
	owners: &str,
) -> Result<BTreeSet<String>, StoreError> {
	let sql = format!("SELECT w.codex_thread_id FROM agent_work_items w
		WHERE w.id IN (SELECT value FROM json_each(?1)) AND w.codex_thread_id IS NOT NULL
		AND EXISTS (SELECT 1 FROM agent_inbox_events e
			WHERE e.work_item_id=w.id AND e.event_kind IN ('assistant_internal_grok_search','grok_result')
			AND (({PENDING}) OR (e.event_kind='grok_result' AND e.disposition IS NULL AND e.delivered_turn_id IS NULL))
			AND json_extract(e.payload,'$.threadId')=w.codex_thread_id)");

	c.prepare_cached(&sql)
		.map_err(error::sqlite_error)?
		.query_map([owners], |row| row.get(0))
		.map_err(error::sqlite_error)?
		.collect::<Result<_, _>>()
		.map_err(|e| error::sqlite_error(e).into())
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

fn session(c: &Connection, id: i64) -> Result<Option<GrokBinding>, StoreError> {
	let sql = "SELECT payload FROM agent_inbox_events WHERE source_event_id=json_array('grok_session',?1)";
	let row: Option<String> =
		c.query_row(sql, [id], |r| r.get(0)).optional().map_err(error::sqlite_error)?;

	row.map(assistant::decode).transpose()
}

// A continuation must use the most recent delivered result in the same chat.
// Recheck in the write transaction after consent to prevent a stale branch.
fn previous(c: &Connection, owner: &str, thread: &str, id: i64) -> Result<GrokBinding, StoreError> {
	let sql = "SELECT s.payload FROM agent_inbox_events e
		   JOIN agent_inbox_events s ON s.source_event_id=json_array('grok_session',e.id)
		   JOIN agent_inbox_events r ON r.source_event_id=json_array('grok_result',e.id)
		   WHERE e.id=?1 AND e.work_item_id=?2 AND e.event_kind='assistant_internal_grok_search'
		   AND json_extract(e.payload,'$.threadId')=?3
		   AND r.event_kind='grok_result' AND r.delivered_turn_id IS NOT NULL
		   AND json_extract(r.payload,'$.result.error') IS NULL
		   AND NOT EXISTS (SELECT 1 FROM agent_inbox_events newer
			WHERE newer.work_item_id=e.work_item_id AND newer.id>e.id
			AND newer.event_kind=e.event_kind
			AND json_extract(newer.payload,'$.previous')=e.id
			AND (EXISTS(SELECT 1 FROM agent_inbox_events b
				WHERE b.source_event_id=json_array('grok_session',newer.id))
			OR NOT EXISTS(SELECT 1 FROM agent_inbox_events t
				WHERE t.source_event_id=json_array('grok_result',newer.id))))";
	let payload = c
		.query_row(sql, rusqlite::params![id, owner, thread], |r| r.get::<_, String>(0))
		.optional()
		.map_err(error::sqlite_error)?
		.ok_or_else(assistant::invalid)?;

	assistant::decode(payload)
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
