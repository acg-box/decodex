//! Temporary access for one delivery. Only a direct Assistant request can queue work.
use std::collections::BTreeMap;

use rusqlite::{OptionalExtension as _, Transaction, params};
use serde::Serialize;
use serde_json::Value;

use crate::{SqliteStore, StoreError, agent_deliveries, bounded_conversation_title, error};

/// Bounded state of a conversation visible to this delivery.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AssistantChat {
	/// The exact Decodex binding from the current delivery snapshot.
	pub work_id: String,
	/// Confirm this binding against the current native thread before using it.
	#[serde(skip_serializing_if = "Option::is_none")]
	pub project_id: Option<String>,
	#[serde(skip_serializing_if = "Option::is_none")]
	project_name: Option<String>,
	/// The requesting project chat must still belong to this native project.
	#[serde(skip)]
	pub project_reader: Option<String>,
	/// A project peer or scheduled check has no permission to send.
	pub read_only: bool,
	/// Sibling conversations provide evidence only.
	pub personal_chat: bool,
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

	/// Read one terminal receipt for its requesting Assistant conversation. A result
	/// wake grants no access to other turns or subsequent project membership.
	pub async fn assistant_reply(
		&self,
		owner: String,
		event: i64,
	) -> Result<Option<(String, Option<String>, Value)>, StoreError> {
		self.run(move |c| {
			let tx = c.transaction().map_err(error::sqlite_error)?;
			if super::identity(&tx, &owner)?.is_none() {
				return Ok(None);
			}
			let row = tx
				.query_row(
					"SELECT w.codex_thread_id, p.native_project_id, t.payload
				 FROM agent_inbox_events r
				 JOIN agent_inbox_events i ON i.id=json_extract(r.payload,'$.instructionId')
				 JOIN agent_inbox_events t ON t.id=json_extract(r.payload,'$.resultId')
				 JOIN agent_work_items w ON w.id=i.work_item_id AND w.id=t.work_item_id
				 LEFT JOIN project_agents pa ON pa.agent_id=w.id
				 LEFT JOIN projects p ON p.id=pa.project_id
				 WHERE r.id=?1 AND r.work_item_id=?2 AND r.event_kind='assistant_result'
				   AND r.disposition IS NULL AND json_valid(r.payload)
				   AND r.source_event_id=json_array('assistant_result',i.id,t.id)
				   AND i.event_kind='work_instruction' AND json_valid(i.payload)
				   AND i.delivery_work_item_id=w.id AND json_extract(i.payload,'$.agentId')=?2
				   AND w.codex_thread_id=json_extract(i.payload,'$.threadId')
				   AND (pa.agent_id IS NULL OR p.native_project_id IS NOT NULL)
				   AND p.native_project_id IS json_extract(i.payload,'$.projectId')
				   AND t.event_kind='agent_turn_completed' AND json_valid(t.payload)
				   AND json_extract(t.payload,'$.terminal.threadId')=w.codex_thread_id
				   AND json_extract(t.payload,'$.terminal.turn.id')=json_extract(r.payload,'$.turnId')
				   AND NOT EXISTS(SELECT 1 FROM agent_inbox_events x WHERE x.work_item_id=w.id
				     AND x.event_kind IN ('temporary_side_chat','thread_delete_requested'))",
					params![event, owner],
					|r| Ok((r.get(0)?, r.get(1)?, r.get::<_, String>(2)?)),
				)
				.optional()
				.map_err(error::sqlite_error)?;
			let Some((thread, project, payload)) = row else { return Ok(None) };
			let reply = serde_json::from_str(&payload)
				.map_err(|_| StoreError::InvalidInput("Invalid turn receipt"))?;
			Ok(Some((thread, project, reply)))
		})
		.await
	}
}

/// Link the existing instruction and terminal evidence in the same transaction.
/// Capacity retries can finish in a different native turn from the instruction.
/// Store references only. The receiving Assistant checks the native scope at delivery.
pub(crate) fn return_result(
	tx: &Transaction<'_>,
	work: &str,
	turn: &str,
	result: i64,
) -> Result<(), StoreError> {
	tx.execute(
		"WITH RECURSIVE turns(id) AS (
		   SELECT ?2 UNION SELECT r.failed_turn_id FROM agent_capacity_retries r
		   JOIN turns ON turns.id=r.retry_turn_id WHERE r.work_item_id=?1 AND r.state='submitted'
		 )
		 INSERT INTO agent_inbox_events(source_event_id,work_item_id,event_kind,payload,created_at_micros)
		 SELECT json_array('assistant_result',i.id,?3),cmd.agent_id,'assistant_result',
		        json_object('instructionId',i.id,'resultId',?3,'turnId',?2),?4
		 FROM agent_inbox_events i JOIN work_commands cmd ON cmd.id=json_extract(i.payload,'$.commandId')
		 WHERE i.work_item_id=?1 AND i.event_kind='work_instruction' AND i.disposition='resolved'
		   AND json_valid(i.payload)
		   AND i.delivery_work_item_id=?1 AND i.delivered_turn_id IN (SELECT id FROM turns)
		   AND i.source_event_id=json_array('managed_thread_message',cmd.agent_id,cmd.id)
		   AND cmd.agent_id=json_extract(i.payload,'$.agentId')
		   AND json_extract(cmd.command_json,'$.operation')='message_thread'
		   AND json_extract(cmd.command_json,'$.thread_id')=json_extract(i.payload,'$.threadId')
		   AND json_type(cmd.command_json,'$.expected_revision')='text'
		   AND json_extract(i.payload,'$.assistantOrigin') IN ('user_reply','follow_up')
		   AND NOT EXISTS(SELECT 1 FROM agent_inbox_events d
		        WHERE d.work_item_id=cmd.agent_id AND d.event_kind='thread_delete_requested')
		 ON CONFLICT(source_event_id) DO NOTHING",
		params![work, turn, result, crate::unix_micros()?],
	)
	.map_err(error::sqlite_error)?;
	Ok(())
}

struct Access {
	event: i64,
	personal: bool,
	project: Option<String>,
	reader: Option<String>,
	watched: Option<String>,
}

fn access(tx: &Transaction<'_>, owner: &str, turn: &str) -> Result<Option<Access>, StoreError> {
	// Only the exact delivered user input, or a change check with its scheduler
	// receipt, may expand the ordinary reference scope.
	let personal = super::identity(tx, owner)?.is_some();
	tx.query_row(
		"SELECT e.id,?3,p.native_project_id,w.codex_thread_id,
		 CASE WHEN e.event_kind='followup_due' THEN json_extract(e.payload,'$.watchThreads') END
		FROM agents a JOIN agent_work_items w ON w.id=a.id
		JOIN agent_inbox_events e ON e.work_item_id=a.id
		LEFT JOIN project_agents pa ON pa.agent_id=a.id
		LEFT JOIN projects p ON p.id=pa.project_id
		WHERE a.id=?1 AND w.dispatch_state='running' AND w.active_turn_id=?2
		  AND e.delivery_work_item_id=a.id AND e.delivered_turn_id=?2
		  AND ((e.event_kind='user_message' AND json_extract(e.payload,'$.source')='user'
		    AND (?3 OR (p.native_project_id IS NOT NULL AND w.codex_thread_id IS NOT NULL
		     AND w.parent_goal_id IS NULL AND NOT EXISTS (SELECT 1 FROM agent_inbox_events x
		      WHERE x.work_item_id=a.id AND x.event_kind='temporary_side_chat'))))
		  OR (?3 AND e.event_kind='followup_due'
		    AND json_type(e.payload,'$.watchThreads')='array'
		    AND e.source_event_id=json_array('assistant_wake_due',a.id,json_extract(e.payload,'$.wakeId'),json_extract(e.payload,'$.dueAtMicros'))
		    AND EXISTS(SELECT 1 FROM agent_inbox_events h WHERE h.work_item_id=a.id
		       AND h.event_kind='assistant_internal_wake' AND h.source_event_id=e.source_event_id||':advance'
		       AND json_extract(h.payload,'$.watchThreads')=json_extract(e.payload,'$.watchThreads'))))
		ORDER BY e.event_kind='user_message' DESC,e.id DESC LIMIT 1",
		params![owner,turn,personal],
		|r| Ok(Access {event:r.get(0)?,personal:r.get(1)?,project:r.get(2)?,reader:r.get(3)?,watched:r.get(4)?}),
	).optional().map_err(|e| error::sqlite_error(e).into())
}

pub(crate) fn watch_bindings(
	tx: &Transaction<'_>,
	owner: &str,
	wake: &decodex_core::agent_schedule::AgentWake,
) -> Result<Value, StoreError> {
	let invalid = || {
		StoreError::InvalidInput(
			"A change check requires the current user request and active chats.",
		)
	};
	let turn: String = tx
		.query_row(
			"SELECT delivered_turn_id FROM agent_inbox_events WHERE id=?1 AND work_item_id=?2
		AND event_kind='user_message' AND delivered_turn_id IS NOT NULL",
			params![wake.authority_event_id, owner],
			|r| r.get(0),
		)
		.optional()
		.map_err(error::sqlite_error)?
		.ok_or_else(invalid)?;
	let mut chats = current(tx, owner, &turn, None)?;
	let mut selected = Vec::new();
	for id in &wake.watch_thread_ids {
		let chat = chats
			.remove(id)
			.filter(|c| !c.read_only && c.request_id == wake.authority_event_id)
			.ok_or_else(invalid)?;
		selected.push(serde_json::json!([id, chat.project_id]));
	}
	Ok(Value::Array(selected))
}

pub(crate) fn current(
	tx: &Transaction<'_>,
	owner: &str,
	turn: &str,
	thread: Option<&str>,
) -> Result<BTreeMap<String, AssistantChat>, StoreError> {
	let Some(request) = access(tx, owner, turn)? else { return Ok(BTreeMap::new()) };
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
		json_extract(d.payload,'$.terminal.turn.status'), d.needs_input OR d.blocked,
		p.native_project_id,p.name, w.id IN (SELECT value FROM json_each(?9))
	FROM deliveries d JOIN agents a ON d.owner_id=a.id JOIN agent_work_items w ON w.id=a.id
	LEFT JOIN project_agents pa ON pa.agent_id=w.id LEFT JOIN projects p ON p.id=pa.project_id
	WHERE (pa.agent_id IS NULL OR p.native_project_id IS NOT NULL)
		AND (?6 OR p.native_project_id=?7)
		AND (?8 IS NULL OR EXISTS (SELECT 1 FROM json_each(?8) b
		     WHERE json_extract(b.value,'$[0]')=w.codex_thread_id AND json_extract(b.value,'$[1]') IS p.native_project_id))
		AND (?6 OR w.id NOT IN (SELECT value FROM json_each(?9))) AND w.id<>?2 AND w.parent_goal_id IS NULL AND w.codex_thread_id IS NOT NULL
		AND (?4 IS NULL OR w.codex_thread_id=?4)
		AND NOT EXISTS(SELECT 1 FROM agent_inbox_events e WHERE e.work_item_id=w.id
			AND e.event_kind IN ('temporary_side_chat','thread_delete_requested'))
		AND EXISTS(SELECT 1 FROM agent_inbox_events e WHERE e.work_item_id=w.id
			AND e.event_kind='user_message' AND json_extract(e.payload,'$.source')='user')
	",agent_deliveries::deliveries());
	let ids = match super::identity(tx, owner)? {
		Some(id) => super::conversations(tx, &id)?,
		None => Vec::new(),
	};
	let mut statement = tx.prepare_cached(&sql).map_err(error::sqlite_error)?;
	let mut rows = statement
		.query(params![
			None::<String>,
			owner,
			turn,
			thread,
			None::<String>,
			request.personal,
			request.project,
			request.watched,
			serde_json::json!(ids).to_string()
		])
		.map_err(error::sqlite_error)?;
	let mut result = BTreeMap::new();
	while let Some(row) = rows.next().map_err(error::sqlite_error)? {
		let (key, state) = project(row, &request).map_err(error::sqlite_error)?;
		if result.insert(key, state).is_some() {
			return Err(StoreError::InvalidInput("Ambiguous chat binding."));
		}
	}
	Ok(result)
}

fn project(row: &rusqlite::Row<'_>, request: &Access) -> rusqlite::Result<(String, AssistantChat)> {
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
	let project_id: Option<String> = row.get(13)?;
	let personal_chat = row.get::<_, bool>(15)?;
	let read_only = personal_chat || !request.personal || request.watched.is_some();
	let revision = (!read_only
		&& dispatch == "idle"
		&& matches!(state.as_str(), "open" | "follow_up")
		&& !blocked
		&& !queued
		&& !held
		&& !already_sent
		&& outcome.as_deref() != Some("interrupted"))
	.then(|| {
		format!("{}-{updated}-{last}-{}", request.event, project_id.as_deref().unwrap_or_default())
	});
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
			request_id: request.event,
			project_id,
			project_name: row.get(14)?,
			project_reader: if request.personal { None } else { request.reader.clone() },
			personal_chat,
			read_only,
		},
	))
}
