//! Temporary coordination for a direct user turn. No adoption or grants survive it.
use std::collections::BTreeMap;

use rusqlite::{OptionalExtension as _, Transaction, params};
use serde::Serialize;
use serde_json::Value;

use crate::{SqliteStore, StoreError, agent_deliveries, bounded_conversation_title, error};

/// Bounded state of a chat visible to this direct Assistant turn.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AssistantChat {
	/// The exact Decodex binding from the current delivery snapshot.
	pub work_id: String,
	dispatch: String,
	work_status: String,
	input_queued: bool,
	request_pending: bool,
	held: bool,
	last_turn: Option<String>,
	#[serde(skip_serializing_if = "Option::is_none")]
	request_kind: Option<String>,
	#[serde(skip_serializing_if = "Option::is_none")]
	question: Option<String>,
	/// Only an eligible, freshly read conversation can receive a follow-up.
	#[serde(skip_serializing_if = "Option::is_none")]
	pub revision: Option<String>,
	#[serde(skip)]
	pub(crate) request_id: i64,
}

impl SqliteStore {
	/// Current Decodex chat bindings. The caller must intersect these with the
	/// native non-archived catalog before returning any records to the Assistant.
	pub async fn assistant_chats(
		&self,
		owner: String,
		turn: String,
		thread: Option<String>,
	) -> Result<BTreeMap<String, AssistantChat>, StoreError> {
		self.run(move |c| {
			let tx = c.transaction().map_err(error::sqlite_error)?;
			current(&tx, &owner, &turn, thread.as_deref())
		})
		.await
	}
}

fn direct_request(
	tx: &Transaction<'_>,
	owner: &str,
	turn: &str,
) -> Result<Option<i64>, StoreError> {
	// Scheduled wakes, instructions, relayed text and old turns have no authority.
	tx.query_row(
		"SELECT e.id FROM agents a JOIN agent_work_items w ON w.id=a.id
		JOIN agent_inbox_events e ON e.work_item_id=a.id
		WHERE a.id=?1 AND a.assistant=1 AND w.dispatch_state='running' AND w.active_turn_id=?2
		  AND e.delivery_work_item_id=a.id AND e.delivered_turn_id=?2
		  AND e.event_kind='user_message' AND json_extract(e.payload,'$.source')='user'
		ORDER BY e.id DESC LIMIT 1",
		params![owner, turn],
		|r| r.get(0),
	)
	.optional()
	.map_err(|e| error::sqlite_error(e).into())
}

pub(crate) fn current(
	tx: &Transaction<'_>,
	owner: &str,
	turn: &str,
	thread: Option<&str>,
) -> Result<BTreeMap<String, AssistantChat>, StoreError> {
	let Some(request) = direct_request(tx, owner, turn)? else { return Ok(BTreeMap::new()) };
	// Use the same pending questions, child progress, and delivery state as
	// the user-facing timeline. Its owner and visibility filters are ?1 and ?5.
	let sql = format!("{}
	SELECT w.id,w.codex_thread_id,
		CASE WHEN d.running THEN 'running' WHEN d.uncertain THEN 'unknown' ELSE w.dispatch_state END,
		w.status,w.updated_at_micros,
		(SELECT max(e.id) FROM agent_inbox_events e WHERE e.work_item_id=w.id),
		(SELECT e.event_kind FROM agent_inbox_events e WHERE e.work_item_id=d.id AND e.disposition IS NULL
			AND e.event_kind IN ('permission_pending','user_input_pending','server_request_pending',
				'thread_in_use_needs_attention','reconnection_needs_attention','recovery_needs_attention')
			ORDER BY e.id LIMIT 1),
		d.queued OR EXISTS(SELECT 1 FROM agent_inbox_events e WHERE e.work_item_id=w.id AND e.disposition IS NULL
			AND e.delivered_turn_id IS NULL AND e.event_kind IN
				('assistant_instruction','async_question_answer','steer_pending','capacity_retry')),
		EXISTS(SELECT 1 FROM works WHERE owner_agent_id=w.id AND user_hold=1),
		d.decision,
		EXISTS(SELECT 1 FROM agent_inbox_events e WHERE e.work_item_id=w.id AND e.event_kind='work_instruction'
			AND json_extract(e.payload,'$.agentId')=?2 AND json_extract(e.payload,'$.turnId')=?3),
		json_extract(d.payload,'$.terminal.turn.status'), d.needs_input OR d.blocked
	FROM deliveries d JOIN agents a ON d.owner_id=a.id JOIN agent_work_items w ON w.id=a.id
	WHERE a.assistant=0 AND w.id<>?2 AND w.parent_goal_id IS NULL AND w.codex_thread_id IS NOT NULL
		AND (?4 IS NULL OR w.codex_thread_id=?4)
		AND NOT EXISTS(SELECT 1 FROM agent_inbox_events e WHERE e.work_item_id=w.id
			AND e.event_kind IN ('temporary_side_chat','thread_delete_requested'))
		AND EXISTS(SELECT 1 FROM agent_inbox_events e WHERE e.work_item_id=w.id
			AND e.event_kind='user_message' AND json_extract(e.payload,'$.source')='user')
	",agent_deliveries::deliveries());
	let mut statement = tx.prepare_cached(&sql).map_err(error::sqlite_error)?;
	let mut rows = statement
		.query(params![None::<String>, owner, turn, thread, None::<String>])
		.map_err(error::sqlite_error)?;
	let mut result = BTreeMap::new();
	while let Some(row) = rows.next().map_err(error::sqlite_error)? {
		let (key, state) = project(row, request).map_err(error::sqlite_error)?;
		if result.insert(key, state).is_some() {
			return Err(StoreError::InvalidInput("Ambiguous chat binding."));
		}
	}
	Ok(result)
}

fn project(row: &rusqlite::Row<'_>, request: i64) -> rusqlite::Result<(String, AssistantChat)> {
	let id: String = row.get(0)?;
	let thread: String = row.get(1)?;
	let dispatch: String = row.get(2)?;
	let state: String = row.get(3)?;
	let updated: i64 = row.get(4)?;
	let last: i64 = row.get(5)?;
	let pending: Option<String> = row.get(6)?;
	let queued: bool = row.get(7)?;
	let held: bool = row.get(8)?;
	let question: Option<String> = row.get(9)?;
	let already_sent: bool = row.get(10)?;
	let outcome: Option<String> = row.get(11)?;
	let blocked = row.get::<_, bool>(12)? || pending.is_some() || state == "user_decision";
	let question = question
		.and_then(|s| serde_json::from_str::<Value>(&s).ok())
		.and_then(|q| q["title"].as_str().map(bounded_conversation_title));
	let revision = (dispatch == "idle"
		&& matches!(state.as_str(), "open" | "follow_up")
		&& !blocked
		&& !queued
		&& !held
		&& !already_sent
		&& outcome.as_deref() != Some("interrupted"))
	.then(|| format!("{request}-{updated}-{last}"));
	Ok((
		thread,
		AssistantChat {
			work_id: id,
			dispatch,
			work_status: state,
			input_queued: queued,
			request_pending: blocked,
			held,
			last_turn: outcome,
			request_kind: pending,
			question,
			revision,
			request_id: request,
		},
	))
}
