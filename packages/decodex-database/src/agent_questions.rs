//! Durable async question projection and committed reply tombstones.
use std::collections::BTreeMap;

use rusqlite::{OptionalExtension as _, Row, Transaction, TransactionBehavior};
use serde_json::Value;

use crate::{SqliteStore, StoreError, error};

pub(crate) const CURRENT: &str = "
    FROM agent_async_questions q JOIN agent_work_items w
        ON w.id=q.work_id AND w.codex_thread_id=q.thread_id
    WHERE NOT EXISTS(SELECT 1 FROM agent_async_recovery r
        WHERE r.work_id=q.work_id AND r.thread_id=q.thread_id)";

// History, Agent messages and the sidebar must agree about expired, answered and
// skipped questions. This predicate runs against the current binding of q to w.
const UNANSWERED: &str = "
    NOT EXISTS(SELECT 1 FROM agent_async_answers a WHERE a.work_id=q.work_id
        AND a.thread_id=q.thread_id AND a.question_id IN (q.question_id,q.item_id))
    AND NOT EXISTS(SELECT 1 FROM agent_async_skips s WHERE s.work_id=q.work_id
        AND s.thread_id=q.thread_id AND s.question_id=q.question_id)";
// Successful turns can still need a reply. A new prompt retires unanswered
// questions separately, including on history reconstruction.
const EXPIRED: &str = "EXISTS(SELECT 1 FROM agent_inbox_events e WHERE e.work_item_id=q.work_id
        AND e.event_kind IN ('agent_turn_completed','worker_turn_completed','capacity_retry')
        AND json_extract(e.payload,'$.terminal.threadId')=q.thread_id
        AND json_extract(e.payload,'$.terminal.turn.id')=q.turn_id
        AND json_extract(e.payload,'$.terminal.turn.status') IN ('interrupted','failed'))";

#[derive(Clone, Debug)]
pub struct AgentAsyncQuestion {
	/// True only when first inserted from a live native item event.
	pub arrived_live: bool,
	pub thread_id: String,
	pub turn_id: String,
	pub item_id: String,
	pub question_id: String,
	pub question_json: String,
}

impl SqliteStore {
	/// A transport-uncertain answer is not permission to create another attempt after restart.
	pub async fn agent_async_answer_pending(
		&self,
		work: String,
		questions: Vec<String>,
	) -> Result<bool, StoreError> {
		self.run(move |connection| {
            // json_each handles both a single stored receipt and a batch.
            connection.query_row(
                "SELECT EXISTS(SELECT 1 FROM agent_inbox_events e
                    WHERE e.work_item_id=?1 AND e.disposition IS NULL
                    AND (e.event_kind='steer_pending' OR (e.event_kind='async_question_answer' AND e.delivered_turn_id IS NOT NULL))
                    AND EXISTS(SELECT 1 FROM json_each(e.payload,'$.asyncQuestionId') a
                        WHERE a.value IN (SELECT value FROM json_each(?2))))",
                rusqlite::params![work,serde_json::json!(questions).to_string()],|row|row.get(0)
            ).map_err(|error|error::sqlite_error(error).into())
        }).await
	}

	/// Reconcile changes made by other clients while this connection was absent.
	pub async fn queue_agent_async_reconnection(&self) -> Result<(), StoreError> {
		self.run(|connection| {
            connection.execute("INSERT OR IGNORE INTO agent_async_recovery(work_id,thread_id) SELECT id,codex_thread_id FROM agent_work_items WHERE codex_thread_id IS NOT NULL AND status<>'resolved'",[]).map_err(error::sqlite_error)?;

            Ok(())
        }).await
	}

	/// Require native history to contain the observed prompt before retiring older cards.
	pub async fn request_agent_async_recovery(
		&self,
		thread: String,
		item: String,
	) -> Result<(), StoreError> {
		if thread.is_empty() || thread.len() > 512 || item.is_empty() || item.len() > 512 {
			return Err(StoreError::InvalidInput("invalid native prompt identity"));
		}

		self.run(move |connection| {
            connection.execute("INSERT INTO agent_async_recovery(work_id,thread_id,required_item_id) SELECT id,codex_thread_id,?2 FROM agent_work_items WHERE codex_thread_id=?1 ON CONFLICT(work_id,thread_id) DO UPDATE SET required_item_id=excluded.required_item_id",rusqlite::params![thread,item]).map_err(error::sqlite_error)?;

            Ok(())
        }).await
	}

	pub async fn agent_async_questions_recovering(&self, work: String) -> Result<bool, StoreError> {
		self.run(move |connection| {
            connection.query_row("SELECT EXISTS(SELECT 1 FROM agent_async_recovery r JOIN agent_work_items w ON w.id=r.work_id AND w.codex_thread_id=r.thread_id WHERE r.work_id=?1)",[work],|row|row.get(0)).map_err(|error|error::sqlite_error(error).into())
        }).await
	}

	pub async fn pending_agent_async_recovery(
		&self,
	) -> Result<Vec<(String, String, Option<String>)>, StoreError> {
		self.run(|connection| {
            let mut statement=connection.prepare("SELECT r.work_id,r.thread_id,r.required_item_id FROM agent_async_recovery r JOIN agent_work_items w ON w.id=r.work_id AND w.codex_thread_id=r.thread_id ORDER BY r.work_id").map_err(error::sqlite_error)?;
            let rows=statement.query_map([],|row|Ok((row.get(0)?,row.get(1)?,row.get(2)?))).map_err(error::sqlite_error)?.collect::<Result<Vec<_>,_>>().map_err(error::sqlite_error)?;

            Ok(rows)
        }).await
	}

	pub async fn finish_agent_async_recovery(
		&self,
		work: String,
		thread: String,
	) -> Result<(), StoreError> {
		self.run(move |connection| {
			connection
				.execute(
					"DELETE FROM agent_async_recovery WHERE work_id=?1 AND thread_id=?2",
					rusqlite::params![work, thread],
				)
				.map_err(error::sqlite_error)?;

			Ok(())
		})
		.await
	}

	/// Preserve exact source identity; replay cannot overwrite a question or reopen an answer.
	pub async fn record_agent_async_questions(
		&self,
		thread: String,
		turn: String,
		item: String,
		questions: Vec<(String, String)>,
	) -> Result<(), StoreError> {
		self.record_agent_questions(thread, turn, item, questions, false).await
	}

	/// Mark only newly inserted live questions; duplicate events cannot upgrade history.
	pub async fn record_live_agent_async_questions(
		&self,
		thread: String,
		turn: String,
		item: String,
		questions: Vec<(String, String)>,
	) -> Result<(), StoreError> {
		self.record_agent_questions(thread, turn, item, questions, true).await
	}

	async fn record_agent_questions(
		&self,
		thread: String,
		turn: String,
		item: String,
		questions: Vec<(String, String)>,
		arrived_live: bool,
	) -> Result<(), StoreError> {
		if thread.is_empty()
			|| thread.len() > 512
			|| turn.is_empty()
			|| turn.len() > 512
			|| item.is_empty()
			|| item.len() > 512
			|| questions.len() > 32
			|| questions.iter().map(|(id, json)| id.len() + json.len()).sum::<usize>() > 32_768
		{
			return Err(StoreError::InvalidInput("invalid async question collection"));
		}

		for (id, json) in &questions {
			if id.is_empty()
				|| id.len() > 4_096
				|| !serde_json::from_str::<Value>(json).is_ok_and(|value| value.is_object())
			{
				return Err(StoreError::InvalidInput("invalid async question"));
			}
		}

		self.run(move |connection| {
            let tx=connection.transaction_with_behavior(TransactionBehavior::Immediate).map_err(error::sqlite_error)?;
            let work:Option<String>=tx.query_row("SELECT id FROM agent_work_items WHERE codex_thread_id=?1",[&thread],|row|row.get(0)).optional().map_err(error::sqlite_error)?;
            let Some(work)=work else{return Ok(());};
            let now=crate::unix_micros()?;

            for (id,json) in questions {
                let prior:Option<(String,String,String)>=tx.query_row("SELECT turn_id,item_id,question_json FROM agent_async_questions WHERE work_id=?1 AND thread_id=?2 AND question_id=?3",rusqlite::params![work,thread,id],|row|Ok((row.get(0)?,row.get(1)?,row.get(2)?))).optional().map_err(error::sqlite_error)?;

                if let Some(prior)=prior {
                    if prior!=(turn.clone(),item.clone(),json.clone()) {return Err(StoreError::IdempotencyConflict);}
                } else {
                    tx.execute("INSERT INTO agent_async_questions VALUES(?1,?2,?3,?4,?5,?6,?7,?8)",rusqlite::params![work,thread,turn,item,id,json,now,arrived_live]).map_err(error::sqlite_error)?;
                }
            }

            tx.commit().map_err(error::sqlite_error)?; Ok(())
        }).await
	}

	/// A committed native reply can precede question history. Store its identity independently.
	pub async fn resolve_agent_async_questions(
		&self,
		thread: String,
		ids: Vec<String>,
	) -> Result<(), StoreError> {
		self.settle_agent_async_questions(thread, ids, Vec::new()).await
	}

	/// Store local skips separately from native receipts, only after acceptance.
	pub async fn settle_agent_async_questions(
		&self,
		thread: String,
		ids: Vec<String>,
		skipped: Vec<String>,
	) -> Result<(), StoreError> {
		if thread.len() > 512
			|| ids.len() + skipped.len() > 32
			|| ids.iter().chain(&skipped).any(|id| id.is_empty() || id.len() > 4_096)
		{
			return Err(StoreError::InvalidInput("invalid async reply identities"));
		}

		self.run(move |connection| {
			let tx = connection
				.transaction_with_behavior(TransactionBehavior::Immediate)
				.map_err(error::sqlite_error)?;
			let work: Option<String> = tx
				.query_row(
					"SELECT id FROM agent_work_items WHERE codex_thread_id=?1",
					[&thread],
					|row| row.get(0),
				)
				.optional()
				.map_err(error::sqlite_error)?;
			let Some(work) = work else {
				return Ok(());
			};
			let now = crate::unix_micros()?;

			for id in skipped {
				tx.execute(
					"INSERT OR IGNORE INTO agent_async_skips VALUES(?1,?2,?3,?4)",
					rusqlite::params![work, thread, id, now],
				)
				.map_err(error::sqlite_error)?;
			}
			for id in ids {
				tx.execute(
					"INSERT OR IGNORE INTO agent_async_answers VALUES(?1,?2,?3,?4)",
					rusqlite::params![work, thread, id, now],
				)
				.map_err(error::sqlite_error)?;
			}

			tx.commit().map_err(error::sqlite_error)?;

			Ok(())
		})
		.await
	}

	/// Dismiss the displayed pages together without submitting a native answer.
	pub async fn skip_agent_async_questions(
		&self,
		work: String,
		thread: String,
		questions: Vec<String>,
	) -> Result<bool, StoreError> {
		if questions.is_empty() || questions.len() > 32 {
			return Ok(false);
		}

		self.run(move |connection| {
            let tx=connection.transaction_with_behavior(TransactionBehavior::Immediate).map_err(error::sqlite_error)?;
            let sql=format!("SELECT count(*)=json_array_length(?3) AND count(DISTINCT q.item_id)=1
                {CURRENT} AND q.work_id=?1 AND q.thread_id=?2 AND w.status<>'resolved' AND NOT {EXPIRED}
                AND q.question_id IN (SELECT value FROM json_each(?3))
                AND NOT EXISTS(SELECT 1 FROM agent_async_answers a WHERE a.work_id=q.work_id
                    AND a.thread_id=q.thread_id AND a.question_id IN(q.question_id,q.item_id))
                AND NOT EXISTS(SELECT 1 FROM agent_inbox_events e WHERE e.work_item_id=q.work_id AND e.disposition IS NULL
                    AND e.event_kind IN('steer_pending','async_question_answer')
                    AND q.question_id IN (SELECT value FROM json_each(e.payload,'$.asyncQuestionId')))");
            let eligible:bool=tx.query_row(&sql,rusqlite::params![work,thread,serde_json::json!(questions).to_string()],|row|row.get(0))
                .map_err(error::sqlite_error)?;

            if !eligible {return Ok(false);}

            let now=crate::unix_micros()?;

            for question in questions {
                tx.execute("INSERT OR IGNORE INTO agent_async_skips VALUES(?1,?2,?3,?4)",
                    rusqlite::params![work,thread,question,now]).map_err(error::sqlite_error)?;
            }

            tx.commit().map_err(error::sqlite_error)?;

            Ok(true)
        }).await
	}

	/// Read unresolved questions in the current native thread.
	pub async fn read_agent_async_questions(
		&self,
		work: String,
	) -> Result<Vec<AgentAsyncQuestion>, StoreError> {
		self.run(move |connection| {
			let pending = pending();
			let sql = format!("SELECT q.thread_id,q.turn_id,q.item_id,q.question_id,q.question_json,q.arrived_live
				{CURRENT} AND q.work_id=?1 AND {pending} ORDER BY q.created_at_micros,q.rowid LIMIT 33");

			connection.prepare_cached(&sql).map_err(error::sqlite_error)?
				.query_map([work], |row| async_question(row, 0))
				.map_err(error::sqlite_error)?
				.collect::<Result<Vec<_>,_>>()
				.map_err(|err| error::sqlite_error(err).into())
		}).await
	}

	/// Expired live cards are separate from pending questions so clients can recover unsent text.
	pub async fn expired_agent_async_question_ids(
		&self,
		work: String,
	) -> Result<Vec<String>, StoreError> {
		self.run(move |connection| {
			let sql = format!(
				"SELECT q.question_id {CURRENT} AND q.work_id=?1 AND q.arrived_live=1
                AND {EXPIRED} AND {UNANSWERED} ORDER BY q.created_at_micros,q.rowid LIMIT 1025"
			);
			let mut statement = connection.prepare(&sql).map_err(error::sqlite_error)?;
			let ids = statement
				.query_map([work], |row| row.get(0))
				.map_err(error::sqlite_error)?
				.collect::<Result<Vec<_>, _>>()
				.map_err(error::sqlite_error)?;

			Ok(ids)
		})
		.await
	}
}

pub(crate) fn async_question(row: &Row<'_>, start: usize) -> rusqlite::Result<AgentAsyncQuestion> {
	Ok(AgentAsyncQuestion {
		thread_id: row.get(start)?,
		turn_id: row.get(start + 1)?,
		item_id: row.get(start + 2)?,
		question_id: row.get(start + 3)?,
		question_json: row.get(start + 4)?,
		arrived_live: row.get(start + 5)?,
	})
}

pub(crate) fn pending() -> String {
	format!("w.status<>'resolved' AND {UNANSWERED} AND NOT {EXPIRED}")
}

/// The first question the conversation can present. Never copy a prompt or its options.
pub(crate) fn targets(
	tx: &Transaction<'_>,
) -> Result<BTreeMap<String, (String, bool)>, StoreError> {
	let pending = pending();
	let sql = format!("SELECT work_id,question_id,arrived_live FROM (
        SELECT q.work_id,q.question_id,q.arrived_live,
            row_number() OVER (PARTITION BY q.work_id ORDER BY q.created_at_micros,q.rowid) AS position
        {CURRENT} AND {pending}
    ) WHERE position=1");

	tx.prepare_cached(&sql)
		.map_err(error::sqlite_error)?
		.query_map([], |row| Ok((row.get(0)?, (row.get(1)?, row.get(2)?))))
		.map_err(error::sqlite_error)?
		.collect::<Result<_, _>>()
		.map_err(|e| error::sqlite_error(e).into())
}

/// Retain tombstones so replay cannot revive questions retired by a new prompt.
pub(crate) fn retire_for_prompt(
	tx: &Transaction<'_>,
	work: &str,
	payload: &str,
) -> Result<(), StoreError> {
	if serde_json::from_str::<Value>(payload).is_ok_and(|value| value["asyncQuestionReply"] == true)
	{
		return Ok(());
	}

	tx.execute("INSERT OR IGNORE INTO agent_async_answers(work_id,thread_id,question_id,created_at_micros) SELECT q.work_id,q.thread_id,q.question_id,?2 FROM agent_async_questions q JOIN agent_work_items w ON w.id=q.work_id AND w.codex_thread_id=q.thread_id WHERE q.work_id=?1", rusqlite::params![work,crate::unix_micros()?]).map_err(error::sqlite_error)?;

	Ok(())
}
