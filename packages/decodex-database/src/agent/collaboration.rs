//! Read existing inbox facts without creating a collaboration ledger or wake.
use std::collections::BTreeMap;

use rusqlite::{Connection, OptionalExtension as _};

use crate::{
	AgentAsyncQuestion,
	agent::{self, AgentInboxEvent, SqliteStore, StoreError, error},
	agent_questions::{self, CURRENT},
};

pub struct AgentCollaborationRecord {
	pub event: AgentInboxEvent,
	pub instruction_event_id: Option<i64>,
	pub recipient_work_id: Option<String>,
	pub peer: Option<PeerExchange>,
}

pub struct PeerExchange {
	pub work_id: String,
	pub request_id: String,
	pub instruction_id: String,
	pub requesting_agent: String,
	pub recipient_agent: String,
	pub current: bool,
	pub delivery_thread: Option<String>,
	pub state: String,
	pub outcome: Option<String>,
	pub note: Option<String>,
}

pub struct AgentCollaborationQuestion {
	pub work: String,
	pub question: AgentAsyncQuestion,
	pub pending: bool,
	pub answer: Option<AgentInboxEvent>,
	pub answer_outcome: Option<String>,
}

impl SqliteStore {
	pub async fn read_agent_collaboration_questions(
		&self,
		visible: Vec<String>,
	) -> Result<Vec<AgentCollaborationQuestion>, StoreError> {
		let visible = serde_json::to_string(&visible)
			.map_err(|_| StoreError::InvalidInput("invalid collaboration owners"))?;

		self.run(move |connection| {
			let tx = connection.transaction().map_err(error::sqlite_error)?;
			let pending = agent_questions::pending();
			let sql = format!("SELECT q.work_id,q.thread_id,q.turn_id,q.item_id,q.question_id,q.question_json,q.arrived_live,
				({pending}) AS pending {CURRENT} AND q.work_id IN (SELECT value FROM json_each(?1))
				ORDER BY pending DESC,q.created_at_micros DESC,q.rowid DESC LIMIT 101");
			let mut rows = tx.prepare_cached(&sql).map_err(error::sqlite_error)?
				.query_map([visible], |row| Ok(AgentCollaborationQuestion {
					work: row.get(0)?,
					question: agent_questions::async_question(row, 1)?,
					pending: row.get(7)?,
					answer: None,
					answer_outcome: None,
				})).map_err(error::sqlite_error)?
				.collect::<Result<Vec<_>,_>>().map_err(error::sqlite_error)?;

			for row in &mut rows {
				reply(&tx, row)?;
			}

			tx.commit().map_err(error::sqlite_error)?;

			Ok(rows)
		}).await
	}

	pub async fn read_agent_collaboration(
		&self,
		visible: Vec<String>,
		before: Option<i64>,
	) -> Result<Vec<AgentCollaborationRecord>, StoreError> {
		let visible = serde_json::to_string(&visible)
			.map_err(|_| StoreError::InvalidInput("invalid collaboration owners"))?;

		self.run(move |connection| {
			let tx = connection.transaction().map_err(error::sqlite_error)?;
			let ids = tx.prepare(
				"SELECT e.id, (SELECT i.id FROM agent_inbox_events i WHERE e.event_kind='worker_turn_completed' AND i.work_item_id=e.work_item_id AND i.event_kind='work_instruction' AND i.id<e.id AND i.delivered_turn_id<>'' AND i.delivered_turn_id=json_extract(e.payload,'$.terminal.turn.id') AND json_extract(i.payload,'$.threadId')=json_extract(e.payload,'$.terminal.threadId') ORDER BY i.id DESC LIMIT 1),e.delivery_work_item_id FROM agent_inbox_events e WHERE e.work_item_id IN (SELECT value FROM json_each(?1)) AND e.event_kind IN ('work_instruction','worker_turn_completed','collaboration_refused','collaboration_request','collaboration_result') AND (?2 IS NULL OR e.id<?2) ORDER BY e.id DESC LIMIT 101"
			).map_err(error::sqlite_error)?
			.query_map(rusqlite::params![visible, before], |row| Ok((row.get::<_, i64>(0)?,row.get::<_, Option<i64>>(1)?,row.get::<_,Option<String>>(2)?)))
			.map_err(error::sqlite_error)?.collect::<Result<Vec<_>, _>>().map_err(error::sqlite_error)?;
			let records = ids.into_iter().map(|(id,instruction_event_id,recipient_work_id)| {
				let event = agent::read_event(&tx,id)?;
				let context = peer(&tx,&event)?;

				Ok(AgentCollaborationRecord {event,instruction_event_id:context.as_ref().map(|(_,id)|*id).or(instruction_event_id),recipient_work_id,peer:context.map(|(peer,_)|peer)})
			}).collect::<Result<Vec<_>,StoreError>>()?;

			tx.commit().map_err(error::sqlite_error)?;

			Ok(records)
		}).await
	}
}

/// A later delivered user prompt supersedes the assignment. Never substitute a wake,
/// a pending request or a request from a previous binding of the same Agent.
pub(super) fn assignment_previews(
	c: &Connection,
	active_chat_requests: &mut BTreeMap<String, String>,
) -> Result<BTreeMap<String, String>, StoreError> {
	let mut statement = c.prepare(
		"SELECT w.codex_thread_id,
		 CASE e.event_kind
		   WHEN 'work_instruction' THEN json_extract(e.payload,'$.text')
		   WHEN 'collaboration_request' THEN i.text
		 END,
		 CASE WHEN e.event_kind='work_instruction' AND w.dispatch_state='running'
		   AND e.delivered_turn_id=w.active_turn_id AND json_type(e.payload,'$.assistantOrigin')='text'
		   THEN json_extract(e.payload,'$.turnId') END
		 FROM agent_work_items w
		 JOIN agent_inbox_events e ON e.id=(
		   SELECT id FROM agent_inbox_events
		   WHERE work_item_id=w.id AND delivery_work_item_id=w.id AND delivered_turn_id<>''
		     AND event_kind IN ('work_instruction','user_message','collaboration_request')
		     AND NOT (event_kind='user_message'
		              AND CASE WHEN json_valid(payload) THEN coalesce(json_extract(payload,'$.asyncQuestionReply'),0) ELSE 0 END=1)
		   ORDER BY id DESC LIMIT 1
		 )
		 LEFT JOIN collaboration_instructions i ON i.event_id=e.id
		 LEFT JOIN collaboration_requests q ON q.id=i.request_id AND q.instruction_id=i.id
		 LEFT JOIN agent_inbox_events d ON d.source_event_id=json_array('collaboration_delivery',e.id)
		 WHERE w.codex_thread_id IS NOT NULL
		   AND NOT EXISTS (SELECT 1 FROM agents WHERE id=w.id AND assistant=1)
		   AND NOT EXISTS (SELECT 1 FROM agent_inbox_events m WHERE m.source_event_id=json_array('assistant_chat',w.id)
				AND m.event_kind='assistant_internal_chat' AND m.disposition='resolved')
		   AND ((e.event_kind='work_instruction' AND json_valid(e.payload)
		         AND json_extract(e.payload,'$.source')='agent'
		         AND json_type(e.payload,'$.text')='text'
		         AND json_extract(e.payload,'$.threadId')=w.codex_thread_id)
		     OR (e.event_kind='collaboration_request' AND q.recipient_agent_id=w.id AND q.state<>'closed'
		         AND d.work_item_id=w.id AND d.event_kind='collaboration_delivery' AND json_valid(d.payload)
		         AND json_extract(d.payload,'$.turnId')=e.delivered_turn_id
		         AND json_extract(d.payload,'$.threadId')=w.codex_thread_id))"
	).map_err(error::sqlite_error)?;
	let rows = statement
		.query_map([], |row| {
			Ok((
				row.get::<_, String>(0)?,
				row.get::<_, String>(1)?,
				row.get::<_, Option<String>>(2)?,
			))
		})
		.map_err(error::sqlite_error)?;
	let mut previews = BTreeMap::new();

	for row in rows {
		let (thread, text, origin) = row.map_err(error::sqlite_error)?;

		if let Some(turn) = origin {
			active_chat_requests.insert(thread.clone(), turn);
		}
		if let Some(preview) = decodex_core::assignment_preview(&text) {
			previews.insert(thread, preview);
		}
	}

	Ok(previews)
}

/// Append exact transport evidence without changing the immutable request body or waking work.
pub(super) fn record_delivery(
	c: &Connection,
	agent: &str,
	thread: &str,
	turn: &str,
) -> Result<(), StoreError> {
	let now = crate::unix_micros()?;

	c.execute("INSERT OR IGNORE INTO agent_inbox_events(source_event_id,work_item_id,event_kind,payload,created_at_micros,disposition,disposition_note,disposed_at_micros) SELECT json_array('collaboration_delivery',id),?1,'collaboration_delivery',json_object('eventId',id,'threadId',?2,'turnId',?3),?4,'resolved','Native admission observed; contribution acceptance is separate.',?4 FROM agent_inbox_events WHERE event_kind='collaboration_request' AND delivery_work_item_id=?1 AND delivered_turn_id='' AND disposition IS NULL",rusqlite::params![agent,thread,turn,now]).map_err(error::sqlite_error)?;

	Ok(())
}

fn reply(c: &Connection, row: &mut AgentCollaborationQuestion) -> Result<(), StoreError> {
	let event: Option<i64> = c.query_row(
		"SELECT id FROM agent_inbox_events WHERE work_item_id=?1 AND event_kind IN ('async_question_answer','user_message') AND json_extract(payload,'$.threadId')=?2 AND ?3 IN (SELECT value FROM json_each(payload,'$.asyncQuestionId')) ORDER BY id DESC LIMIT 1",
		rusqlite::params![row.work,row.question.thread_id,row.question.question_id], |r|r.get(0)
	).optional().map_err(error::sqlite_error)?;

	if let Some(id) = event {
		let answer = agent::read_event(c, id)?;

		if let Some(turn) = answer.delivered_turn_id.as_ref().filter(|id| !id.is_empty()) {
			row.answer_outcome = c.query_row(
				"SELECT json_extract(payload,'$.terminal.turn.status') FROM agent_inbox_events WHERE work_item_id=?1 AND source_event_id=json_array('turn/completed',?2,?3) AND event_kind IN ('agent_turn_completed','worker_turn_completed') AND json_extract(payload,'$.terminal.threadId')=?2 AND json_extract(payload,'$.terminal.turn.id')=?3",
				rusqlite::params![row.work,row.question.thread_id,turn],|r|r.get(0)
			).optional().map_err(error::sqlite_error)?.flatten();
		}

		row.answer = Some(answer);
	}

	Ok(())
}

fn peer(
	c: &Connection,
	event: &AgentInboxEvent,
) -> Result<Option<(PeerExchange, i64)>, StoreError> {
	if !matches!(event.event_kind.as_str(), "collaboration_request" | "collaboration_result") {
		return Ok(None);
	}

	c.query_row(
		"SELECT q.work_id,q.id,i.id,w.owner_agent_id,q.recipient_agent_id,q.instruction_id=i.id,q.state,q.outcome,q.note,i.event_id,(SELECT json_extract(d.payload,'$.threadId') FROM agent_inbox_events d JOIN agent_inbox_events original ON original.id=i.event_id WHERE d.source_event_id=json_array('collaboration_delivery',i.event_id) AND d.work_item_id=q.recipient_agent_id AND d.event_kind='collaboration_delivery' AND json_extract(d.payload,'$.turnId')=original.delivered_turn_id) FROM collaboration_instructions i JOIN collaboration_requests q ON q.id=i.request_id JOIN works w ON w.id=q.work_id WHERE q.id=json_extract(?1,'$.requestId') AND i.id=coalesce(json_extract(?1,'$.instructionId'),CASE WHEN json_extract(?2,'$[0]')='collaboration_declined' THEN json_extract(?2,'$[2]') END)",
		rusqlite::params![event.payload,event.source_event_id],|r|Ok((PeerExchange {work_id:r.get(0)?,request_id:r.get(1)?,instruction_id:r.get(2)?,requesting_agent:r.get(3)?,recipient_agent:r.get(4)?,current:r.get(5)?,state:r.get(6)?,outcome:r.get(7)?,note:r.get(8)?,delivery_thread:r.get(10)?},r.get(9)?))
	).optional().map_err(|e|error::sqlite_error(e).into())
}
