//! One assessment per delivered answer. No permission to read the target's history.
use rusqlite::{OptionalExtension as _, Transaction};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::{
	EnqueueAgentEvent, SqliteStore, StoreError, agent,
	agent_schedule::ASSISTANT_KIND,
	assistant::{self, chats, chats::AssistantChat},
	error,
};
use decodex_core::agent_schedule::AgentWake;

const CHANGE: &str = "assistant_internal_review";

/// A public answer still needs native catalog and final-message verification.
pub struct AssistantReply {
	pub thread_id: String,
	pub project_id: Option<String>,
	pub terminal: Value,
	pub superseded: bool,
	pub review: Option<Review>,
	/// The chat bound to this receipt, for its display title.
	pub work: String,
	pub(crate) result: i64,
}

/// Only the service carries this scope from the initial request to a correction.
/// No returned text, title or tool argument can select another recipient.
#[derive(Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Review {
	pub criteria: String,
	pub remaining_repairs: u8,
	pub(crate) request_id: i64,
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub(crate) decision_quote: Option<String>,
	#[serde(default, skip_serializing_if = "Option::is_none")]
	previous: Option<i64>,
	#[serde(default, skip_serializing_if = "Option::is_none")]
	watch: Option<Watch>,
}
impl Review {
	fn from_watch(record: String) -> Result<Self, StoreError> {
		let entry: Value = assistant::decode(record)?;
		let wake: AgentWake =
			serde_json::from_value(entry["value"].clone()).map_err(|_| assistant::invalid())?;
		let mut review = Self::new(
			wake.review_criteria.ok_or_else(assistant::invalid)?,
			wake.authority_event_id,
		)?;

		review.watch = Some(Watch {
			id: wake.id,
			key: entry["watchKey"].as_str().ok_or_else(assistant::invalid)?.into(),
		});

		Ok(review)
	}

	pub(crate) fn new(criteria: String, request_id: i64) -> Result<Self, StoreError> {
		if criteria.trim().is_empty()
			|| criteria.len() > 4_096
			|| decodex_core::contains_credential_material(&criteria)
		{
			return Err(StoreError::InvalidInput(
				"Use concise acceptance criteria without credentials.",
			));
		}

		Ok(Self {
			criteria,
			request_id,
			remaining_repairs: 2,
			previous: None,
			watch: None,
			decision_quote: None,
		})
	}

	pub(crate) fn repair(mut self, result: i64) -> Result<Self, StoreError> {
		self.remaining_repairs = self
			.remaining_repairs
			.checked_sub(1)
			.ok_or(StoreError::InvalidInput("No further automatic correction is available."))?;
		self.previous = Some(result);

		Ok(self)
	}
}

// Read a pending check only for a direct request about this exact conversation.
// Project readers and recurring duties must never inherit the caller's checks.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct PendingReview {
	pub instruction_id: i64,
	criteria: String,
	#[serde(skip)]
	review: Review,
}

#[derive(Clone, Deserialize, Serialize)]
struct Watch {
	id: String,
	key: String,
}

impl SqliteStore {
	/// Two outcomes from one direct request often finish a second apart. Wait only
	/// while a sibling is actually running, and never block the user's next message.
	pub async fn has_running_review_peer(
		&self,
		owner: String,
		event: i64,
	) -> Result<bool, StoreError> {
		let sql = "SELECT EXISTS (
		   SELECT 1 FROM agent_inbox_events r
		   JOIN agent_inbox_events i ON i.id=json_extract(r.payload,'$.instructionId')
		   JOIN agent_work_items target ON target.dispatch_state='running' AND target.id<>i.work_item_id
		   JOIN agent_inbox_events other ON other.work_item_id=target.id
		     AND other.delivery_work_item_id=target.id AND other.delivered_turn_id=target.active_turn_id
		   WHERE r.work_item_id=?1 AND r.id=?2 AND r.event_kind='assistant_result'
		    AND r.delivered_turn_id IS NULL AND r.disposition IS NULL
		    AND other.event_kind='work_instruction' AND json_extract(other.payload,'$.agentId')=?1
		    AND json_extract(other.payload,'$.review.requestId')=json_extract(i.payload,'$.review.requestId')
		    AND json_extract(i.payload,'$.review.watch') IS NULL
		 )";

		self.run(move |c| {
			c.query_row(sql, rusqlite::params![owner, event], |r| r.get(0))
				.map_err(|e| error::sqlite_error(e).into())
		})
		.await
	}

	/// An automatic review can decide its own receipts only. A change report
	/// receives read access to its registered subjects and no editing authority.
	pub async fn chat_wake_kind(
		&self,
		owner: String,
		turn: String,
	) -> Result<Option<String>, StoreError> {
		self.run(move |c| {
			c.query_row(
				"SELECT event_kind FROM agent_inbox_events
				 WHERE work_item_id=?1 AND delivery_work_item_id=?1 AND delivered_turn_id=?2
				   AND (event_kind IN ('assistant_result','grok_result') OR (event_kind='followup_due'
				   AND json_type(payload,'$.watchThreads')='array'))
				 ORDER BY event_kind LIMIT 1",
				rusqlite::params![owner, turn],
				|r| r.get(0),
			)
			.optional()
			.map_err(|e| error::sqlite_error(e).into())
		})
		.await
	}

	/// Read past checks only beside the matching native turns of a fresh, personal
	/// history request. A verdict is evidence, never a standing instruction.
	pub async fn assistant_review_notes(
		&self,
		owner: String,
		turn: String,
		thread: String,
		project: Option<String>,
		turns: Vec<String>,
	) -> Result<Vec<Value>, StoreError> {
		if turns.is_empty() || turns.len() > 5 {
			return Ok(Vec::new());
		}

		self.run(move |c| {
			let tx = c.transaction().map_err(error::sqlite_error)?;
			let Some(identity) = assistant::identity(&tx, &owner)? else {
				return Ok(Vec::new());
			};
			let Some(chat) = chats::current(&tx, &owner, &turn, Some(&thread))?
				.remove(&thread)
				.filter(|chat| !chat.read_only && chat.project_id == project)
			else {
				return Ok(Vec::new());
			};
			let readers = assistant::conversations(&tx, &identity)?;
			let sql = "SELECT json_extract(t.payload,'$.terminal.turn.id'),json_extract(cmd.command_json,'$.verdict'),
			         json_extract(cmd.command_json,'$.reason')
			  FROM agent_inbox_events t
			  JOIN agent_inbox_events r ON r.event_kind='assistant_result' AND json_extract(r.payload,'$.resultId')=t.id
			  JOIN work_commands cmd ON cmd.id=json_array('assistant_review',r.id) AND cmd.agent_id=r.work_item_id
			  LEFT JOIN agent_inbox_events i ON i.id=json_extract(r.payload,'$.instructionId')
			  LEFT JOIN agent_inbox_events s ON s.source_event_id=json_extract(r.payload,'$.watchKey')
			  WHERE t.work_item_id=?1 AND t.event_kind='agent_turn_completed'
			    AND json_extract(t.payload,'$.terminal.threadId')=?2
			    AND json_extract(t.payload,'$.terminal.turn.id') IN (SELECT value FROM json_each(?3))
			    AND r.work_item_id IN (SELECT value FROM json_each(?4))
			    AND json_extract(cmd.command_json,'$.operation')='review_reply'
			    AND json_extract(cmd.command_json,'$.receipt_id')=r.id
			    AND ((i.work_item_id=?1 AND json_extract(i.payload,'$.projectId') IS ?5)
			      OR EXISTS (SELECT 1 FROM json_each(s.payload,'$.watchThreads') b
			            WHERE json_extract(b.value,'$[0]')=?2 AND json_extract(b.value,'$[1]') IS ?5))
			  ORDER BY t.id DESC LIMIT 5";
			let mut statement = tx.prepare_cached(sql).map_err(error::sqlite_error)?;
			let rows = statement.query_map(
				rusqlite::params![chat.work_id, thread, serde_json::json!(turns).to_string(), serde_json::json!(readers).to_string(), project],
				|r| Ok(serde_json::json!({
					"turnId": r.get::<_, String>(0)?,
					"verdict": r.get::<_, String>(1)?,
					"reason": r.get::<_, String>(2)?
				})),
			).map_err(error::sqlite_error)?;

			rows.collect::<Result<Vec<_>, _>>().map_err(|e| error::sqlite_error(e).into())
		}).await
	}

	/// Resolve a pending result before sending the wake to Codex.
	pub async fn assistant_reply(
		&self,
		owner: String,
		event: i64,
	) -> Result<Option<AssistantReply>, StoreError> {
		self.run(move |c| {
			let tx = c.transaction().map_err(error::sqlite_error)?;

			reply(&tx, &owner, event, None)
		})
		.await
	}

	/// Recheck the exact evidence at review time, after native acknowledgment.
	pub async fn delivered_assistant_reply(
		&self,
		owner: String,
		event: i64,
		turn: String,
	) -> Result<Option<AssistantReply>, StoreError> {
		self.run(move |c| {
			let tx = c.transaction().map_err(error::sqlite_error)?;

			reply(&tx, &owner, event, Some(&turn))
		})
		.await
	}
}

pub(crate) fn pending(
	tx: &Transaction<'_>,
	owner: &str,
	thread: &str,
	chat: &AssistantChat,
) -> Result<Option<PendingReview>, StoreError> {
	let sql = "SELECT i.id,json_extract(i.payload,'$.review') FROM agent_inbox_events i
	   WHERE i.work_item_id=?1 AND i.event_kind='work_instruction'
	    AND json_extract(i.payload,'$.agentId')=?2 AND json_extract(i.payload,'$.threadId')=?3
	    AND json_extract(i.payload,'$.projectId') IS ?4
	    AND json_type(i.payload,'$.review')='object' AND json_extract(i.payload,'$.review.watch') IS NULL
	    AND (i.disposition IS NULL OR i.delivered_turn_id IS NOT NULL)
	    AND NOT EXISTS (SELECT 1 FROM agent_inbox_events n WHERE n.work_item_id=?1
	      AND n.id>i.id AND n.event_kind IN ('work_instruction','user_message','async_question_answer'))
	    AND NOT EXISTS (SELECT 1 FROM agent_inbox_events r WHERE r.work_item_id=?2
	      AND r.event_kind='assistant_result' AND json_extract(r.payload,'$.instructionId')=i.id
	      AND r.disposition IS NOT NULL)
	   ORDER BY i.id DESC LIMIT 1";
	let row = tx
		.query_row(sql, rusqlite::params![chat.work_id, owner, thread, chat.project_id], |r| {
			Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?))
		})
		.optional()
		.map_err(error::sqlite_error)?;
	let Some((instruction_id, scope)) = row else { return Ok(None) };

	Ok(effective(tx, owner, instruction_id, assistant::decode(scope)?)?
		.map(|review| PendingReview { instruction_id, criteria: review.criteria.clone(), review }))
}

/// Authenticate the words, never a paraphrase or an approval. The caller has
/// already selected the direct user event for this exact chat and turn.
pub(crate) fn verify_quote(
	tx: &Transaction<'_>,
	owner: &str,
	event: i64,
	quote: &str,
) -> Result<(), StoreError> {
	let invalid = StoreError::InvalidInput(
		"Copy only the relevant decision exactly from the current user message, including spaces. Omit decision_quote if there is no quote.",
	);

	if quote.trim().is_empty()
		|| quote.len() > 1_024
		|| decodex_core::contains_credential_material(quote)
	{
		return Err(invalid);
	}

	let found: bool = tx
		.query_row(
			"SELECT EXISTS(SELECT 1 FROM agent_inbox_events WHERE id=?1 AND work_item_id=?2
		 AND event_kind='user_message' AND json_extract(payload,'$.source')='user'
		 AND instr(json_extract(payload,'$.text'),?3)>0)",
			rusqlite::params![event, owner, quote],
			|r| r.get(0),
		)
		.map_err(error::sqlite_error)?;

	found.then_some(()).ok_or(invalid)
}

pub(crate) fn amend(
	tx: &Transaction<'_>,
	owner: &str,
	chat: AssistantChat,
	instruction: i64,
	criteria: Option<String>,
	decision_quote: Option<String>,
	cancel: bool,
) -> Result<(), StoreError> {
	let mut review = chat
		.pending_review
		.filter(|p| p.instruction_id == instruction)
		.ok_or(StoreError::InvalidInput(
			"This review has ended or changed. Check the latest reply.",
		))?
		.review;

	if cancel == criteria.is_some()
		|| cancel && decision_quote.is_some()
		|| review.request_id >= chat.request_id
	{
		return Err(assistant::invalid());
	}

	assistant::authority(tx, owner, chat.request_id)?;

	if let Some(text) = criteria {
		if let Some(quote) = &decision_quote {
			verify_quote(tx, owner, chat.request_id, quote)?;
		}

		review.decision_quote = decision_quote;
		review.criteria = Review::new(text, chat.request_id)?.criteria;
		review.request_id = chat.request_id;
	} else {
		// Leave dispatched native turns intact. Withdraw only unsent messages and returns.
		tx.execute(
           "UPDATE agent_inbox_events SET disposition='resolved',disposition_note='Review cancelled.',
             disposed_at_micros=max(created_at_micros,?3)
             WHERE delivered_turn_id IS NULL AND disposition IS NULL AND
             (id=?1 OR (work_item_id=?2 AND event_kind='assistant_result' AND json_extract(payload,'$.instructionId')=?1))",
           rusqlite::params![instruction,owner,crate::unix_micros()?]).map_err(error::sqlite_error)?;
	}

	let key = serde_json::json!(["amend_review", owner, instruction, chat.request_id]).to_string();

	assistant::record(
		tx,
		owner,
		&key,
		CHANGE,
		serde_json::json!({"id":instruction.to_string(),"value":(!cancel).then_some(review)}),
	)
}

// A duty can only review an answer that belongs to one of its original
// thread/project pairs. Reference the initial registration, never a quiet cursor.
pub(crate) fn watch_result(
	tx: &Transaction<'_>,
	owner: &str,
	key: &str,
	thread: &str,
	result: i64,
) -> Result<(), StoreError> {
	agent::insert_event(
		tx,
		EnqueueAgentEvent {
			work_item_id: owner.into(),
			source_event_id: serde_json::json!(["assistant_watch_result", key, result]).to_string(),
			event_kind: "assistant_result".into(),
			payload: serde_json::json!({"resultId":result,"watchKey":key,"threadId":thread})
				.to_string(),
		},
		false,
	)?;

	Ok(())
}

pub(crate) fn cancel_watch(tx: &Transaction<'_>, owner: &str, key: &str) -> Result<(), StoreError> {
	tx.execute(
		"UPDATE agent_inbox_events SET disposition='resolved',
		 disposition_note='The continuing review was cancelled or replaced.',
		 disposed_at_micros=max(created_at_micros,?3)
		 WHERE delivered_turn_id IS NULL AND disposition IS NULL AND
		 ((work_item_id=?1 AND event_kind='assistant_result' AND coalesce(json_extract(payload,'$.watchKey'),json_extract(payload,'$.reviewWatchKey'))=?2)
		  OR (event_kind='work_instruction' AND json_extract(payload,'$.agentId')=?1
		  AND json_extract(payload,'$.review.watch.key')=?2))",
		rusqlite::params![owner, key, crate::unix_micros()?],
	)
	.map_err(error::sqlite_error)?;

	Ok(())
}

pub(crate) fn reply(
	tx: &Transaction<'_>,
	owner: &str,
	event: i64,
	turn: Option<&str>,
) -> Result<Option<AssistantReply>, StoreError> {
	if assistant::identity(tx, owner)?.is_none() {
		return Ok(None);
	}

	let row = tx.query_row(
		"SELECT w.codex_thread_id,p.native_project_id,t.payload,w.id,t.id,
		 json_extract(i.payload,'$.review'),registration.payload,i.id,
		 EXISTS(SELECT 1 FROM agent_inbox_events newer WHERE newer.work_item_id=w.id
		   AND ((newer.id>coalesce(i.id,t.id) AND newer.event_kind IN ('work_instruction','user_message','async_question_answer'))
		   OR (newer.id>t.id AND newer.event_kind IN ('agent_turn_completed','worker_turn_completed'))))
		 FROM agent_inbox_events r
		 JOIN agent_inbox_events t ON t.id=json_extract(r.payload,'$.resultId')
		 JOIN agent_work_items w ON w.id=t.work_item_id
		 LEFT JOIN project_agents pa ON pa.agent_id=w.id
		 LEFT JOIN projects p ON p.id=pa.project_id
		 LEFT JOIN agent_inbox_events i ON i.id=json_extract(r.payload,'$.instructionId')
		 LEFT JOIN agent_inbox_events registration ON registration.source_event_id=json_extract(r.payload,'$.watchKey')
		   AND registration.work_item_id=?2 AND registration.event_kind='assistant_internal_wake'
		 WHERE r.id=?1 AND r.work_item_id=?2 AND r.event_kind='assistant_result'
		   AND ((?3 IS NULL AND r.disposition IS NULL)
		     OR (?3 IS NOT NULL AND r.delivery_work_item_id=?2 AND r.delivered_turn_id=?3
		      AND r.disposition='resolved' AND EXISTS(SELECT 1 FROM agent_work_items a
		        WHERE a.id=?2 AND a.active_turn_id=?3 AND a.dispatch_state='running')))
		   AND (pa.agent_id IS NULL OR p.native_project_id IS NOT NULL)
		   AND t.event_kind='agent_turn_completed' AND json_valid(t.payload)
		   AND json_extract(t.payload,'$.terminal.threadId')=w.codex_thread_id
		   AND ((r.source_event_id=json_array('assistant_result',i.id,t.id)
		     AND i.event_kind='work_instruction' AND i.work_item_id=w.id
		     AND i.delivery_work_item_id=w.id AND json_extract(i.payload,'$.agentId')=?2
		     AND w.codex_thread_id=json_extract(i.payload,'$.threadId')
		     AND p.native_project_id IS json_extract(i.payload,'$.projectId')
		     AND json_extract(t.payload,'$.terminal.turn.id')=json_extract(r.payload,'$.turnId'))
		   OR (r.source_event_id=json_array('assistant_watch_result',registration.source_event_id,t.id)
		     AND registration.id<t.id AND w.codex_thread_id=json_extract(r.payload,'$.threadId')
		     AND registration.source_event_id=json_extract(registration.payload,'$.watchKey')
		     AND EXISTS(SELECT 1 FROM json_each(registration.payload,'$.watchThreads') b
		       WHERE json_extract(b.value,'$[0]')=w.codex_thread_id
		       AND json_extract(b.value,'$[1]') IS p.native_project_id)))
		   AND NOT EXISTS(SELECT 1 FROM agent_inbox_events x WHERE x.work_item_id=w.id
		     AND x.event_kind IN ('temporary_side_chat','thread_delete_requested'))",
		rusqlite::params![event,owner,turn],
		|r| Ok((r.get(0)?, r.get(1)?, r.get::<_, String>(2)?, r.get(3)?, r.get(4)?,
			r.get::<_,Option<String>>(5)?, r.get::<_,Option<String>>(6)?,r.get::<_,Option<i64>>(7)?,r.get(8)? )),
	).optional().map_err(error::sqlite_error)?;
	let Some((
		thread_id,
		project_id,
		terminal,
		work,
		result,
		scope,
		registered,
		instruction,
		superseded,
	)) = row
	else {
		return Ok(None);
	};
	let mut answer = AssistantReply {
		thread_id,
		project_id,
		work,
		result,
		superseded,
		terminal: serde_json::from_str(&terminal).map_err(|_| assistant::invalid())?,
		review: None,
	};
	let scope = match (registered, instruction, scope) {
		(Some(entry), _, _) => Some(Review::from_watch(entry)?),
		(_, Some(id), Some(value)) => {
			let Some(saved) = effective(tx, owner, id, assistant::decode(value)?)? else {
				return Ok(None);
			};

			Some(saved)
		},
		_ => None,
	};

	if let Some(mut scope) = scope {
		if let Some(watch) = &scope.watch
			&& !assistant::current(tx, owner, ASSISTANT_KIND, &watch.id)?
				.is_some_and(|row| row["watchKey"] == watch.key)
		{
			return Ok(None);
		}

		if answer.superseded || answer.terminal["terminal"]["turn"]["status"] != "completed" {
			return Ok(Some(answer));
		}

		assistant::authority(tx, owner, scope.request_id)?;

		if chats::can_review(
			tx,
			owner,
			&answer.thread_id,
			answer.project_id.as_deref(),
			turn.unwrap_or_default(),
			event,
		)? {
			if let Some(previous) = scope.previous
				&& reply_unchanged(tx, previous, &answer.work, &terminal)?
			{
				scope.remaining_repairs = 0;
			}

			answer.review = Some(scope);
		}
	}

	Ok(Some(answer))
}

fn reply_unchanged(
	tx: &Transaction<'_>,
	previous: i64,
	work: &str,
	terminal: &str,
) -> Result<bool, StoreError> {
	let unchanged = tx.query_row(
					"SELECT json_extract(payload,'$.threadReadback.assistantMessages[#-1].text')
					   IS json_extract(?3,'$.threadReadback.assistantMessages[#-1].text')
					 FROM agent_inbox_events WHERE id=?1 AND work_item_id=?2 AND event_kind='agent_turn_completed'",
					rusqlite::params![previous, work, terminal], |r| r.get::<_, bool>(0),
				).optional().map_err(error::sqlite_error)?.unwrap_or(true);

	Ok(unchanged)
}

fn effective(
	tx: &Transaction<'_>,
	owner: &str,
	id: i64,
	original: Review,
) -> Result<Option<Review>, StoreError> {
	let Some(event) = assistant::current(tx, owner, CHANGE, &id.to_string())? else {
		return Ok(Some(original));
	};

	serde_json::from_value(event["value"].clone()).map_err(|_| assistant::invalid())
}
