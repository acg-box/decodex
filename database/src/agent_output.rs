//! Bounded partial provider output. These records never authorize execution.
use std::{collections::BTreeSet, time::Duration};

use rusqlite::{
	Connection, Error, OptionalExtension as _, Row, Transaction, TransactionBehavior,
	types::ValueRef,
};
use serde_json::Value;
use tokio::time;

use crate::{SqliteStore, StoreError, agent::AgentInboxEvent, agent_process, error};

const TURN_FOLLOWUP_DELIVERIES: &str = "
	WITH deliveries AS (
		SELECT e.* FROM agent_inbox_events e
		JOIN json_each(?3) requested ON requested.value=e.delivered_turn_id
		WHERE e.delivery_work_item_id=?1 AND e.event_kind='followup_due'
			AND (
				EXISTS(SELECT 1 FROM agent_work_items w WHERE w.id=?1 AND w.codex_thread_id=?2
					AND (?4 OR w.active_turn_id=e.delivered_turn_id))
				OR EXISTS(SELECT 1 FROM agent_inbox_events terminal WHERE terminal.work_item_id=?1
					AND terminal.event_kind IN ('agent_turn_completed','worker_turn_completed')
					AND terminal.source_event_id=json_array('turn/completed',?2,e.delivered_turn_id))
				OR EXISTS(SELECT 1 FROM agent_inbox_events execution WHERE execution.work_item_id=?1
					AND execution.event_kind='turn_execution'
					AND execution.source_event_id=json_array('turn_execution',?1,?2,e.delivered_turn_id))
			)
	)";
const HISTORY_FOLLOWUP_DELIVERIES: &str = "
	WITH deliveries AS (
		SELECT e.* FROM agent_inbox_events e
		WHERE e.event_kind='followup_due'
			AND (?1 IS NULL OR e.id<?1)
			AND length(e.delivered_turn_id)>0
			AND EXISTS(SELECT 1 FROM agent_work_items recipient WHERE recipient.id=e.delivery_work_item_id)
	)";
// The inbox kind also serves untimed work assignments. Match source keys and
// payload facts before projecting a schedule, including old non-JSON receipts.
const SCHEDULED_FOLLOWUP_OCCURRENCES: &str = "
	parsed AS (
		SELECT d.id,d.source_event_id,d.work_item_id,d.delivery_work_item_id,
			d.delivered_turn_id AS turn_id,
			CASE WHEN json_valid(d.source_event_id) THEN d.source_event_id ELSE '[]' END AS source,
			CASE WHEN json_valid(d.payload) THEN d.payload ELSE '{}' END AS payload
		FROM deliveries d
		WHERE EXISTS(SELECT 1 FROM agent_work_items origin WHERE origin.id=d.work_item_id)
			AND NOT EXISTS(SELECT 1 FROM agent_inbox_events input
				WHERE input.delivery_work_item_id=d.delivery_work_item_id
					AND input.delivered_turn_id=d.delivered_turn_id
					AND input.event_kind IN ('user_message','async_question_answer'))
			AND NOT EXISTS(SELECT 1 FROM agent_capacity_retries retry
				WHERE retry.work_item_id=d.delivery_work_item_id AND retry.retry_turn_id=d.delivered_turn_id)
	), due AS (
		SELECT d.id,d.source_event_id,d.work_item_id,d.delivery_work_item_id,d.turn_id,d.source,
			json_extract(d.source,'$[0]') AS kind,
			json_extract(d.payload,'$.wakeId') AS task_id,
			json_extract(d.payload,'$.dueAtMicros') AS due_at_micros,
			CASE WHEN json_type(d.payload,'$.instruction')='text'
				THEN json_extract(d.payload,'$.instruction') END AS instruction
		FROM parsed d
		WHERE json_extract(d.source,'$[1]')=d.work_item_id
	), occurrences AS (
		SELECT * FROM due
		WHERE typeof(due_at_micros)='integer' AND due_at_micros>0
			AND (
				(kind IN ('agent_wake_due','assistant_wake_due') AND json_array_length(source)=4
					AND typeof(task_id)='text' AND length(CAST(task_id AS BLOB)) BETWEEN 1 AND 128
					AND json_extract(source,'$[2]')=task_id AND json_extract(source,'$[3]')=due_at_micros)
				OR (kind='followup_due' AND json_array_length(source)=3 AND task_id IS NULL
					AND json_extract(source,'$[2]')=due_at_micros)
			)
	)";
const FOLLOWUP_RECEIPT_FIELDS: &str = "
	o.id,o.task_id,o.due_at_micros,o.instruction,
	CASE WHEN json_valid(advance.payload) THEN
		CASE WHEN json_extract(advance.payload,'$.id')=o.task_id
			AND json_extract(advance.payload,'$.value.id')=o.task_id
			THEN json_extract(advance.payload,'$.value.interval_seconds') END
	END,o.work_item_id,o.kind";
const FOLLOWUP_ADVANCE_JOIN: &str = "
	LEFT JOIN agent_inbox_events advance
		ON advance.source_event_id=o.source_event_id || ':advance'
		AND advance.work_item_id=o.work_item_id
		AND advance.event_kind=CASE o.kind WHEN 'agent_wake_due' THEN 'agent_internal_wake'
			WHEN 'assistant_wake_due' THEN 'assistant_internal_wake' END";
// A delivered inbox row names a receiving Work and a turn, but not a thread.
// Resolve it from matching native receipts or the exact active turn. A Work's
// current thread by itself says nothing about where a past delivery ran.
const AUTOMATION_RUN_SOURCES: &str = "
	run_sources AS (
		SELECT o.*, (
			SELECT json_array(min(evidence.thread),max(evidence.status))
			FROM (
				SELECT json_extract(t.payload,'$.terminal.threadId') AS thread,
					CASE json_extract(t.payload,'$.terminal.turn.status')
						WHEN 'completed' THEN 'completed'
						WHEN 'failed' THEN 'failed'
						WHEN 'interrupted' THEN 'interrupted'
					END AS status
				FROM agent_inbox_events t
				WHERE t.work_item_id=o.delivery_work_item_id
					AND t.event_kind IN ('agent_turn_completed','worker_turn_completed')
					AND CASE WHEN json_valid(t.payload) THEN
						json_extract(t.payload,'$.terminal.turn.id')=o.turn_id
						AND t.source_event_id=json_array('turn/completed',
							json_extract(t.payload,'$.terminal.threadId'),o.turn_id)
					END
				UNION ALL
				SELECT json_extract(e.payload,'$.threadId'),NULL FROM agent_inbox_events e
				WHERE e.work_item_id=o.delivery_work_item_id AND e.event_kind='turn_execution'
					AND CASE WHEN json_valid(e.payload) THEN
						json_extract(e.payload,'$.turnId')=o.turn_id
						AND e.source_event_id=json_array('turn_execution',o.delivery_work_item_id,
							json_extract(e.payload,'$.threadId'),o.turn_id)
					END
				UNION ALL
				SELECT w.codex_thread_id,NULL FROM agent_work_items w
				WHERE w.id=o.delivery_work_item_id AND w.active_turn_id=o.turn_id
			) evidence
			WHERE typeof(evidence.thread)='text' AND length(evidence.thread)>0
			HAVING count(DISTINCT evidence.thread)=1
		) AS native
		FROM occurrences o
		WHERE ?3 IS NULL OR (o.work_item_id=?3 AND o.kind=?4 AND o.task_id IS ?5)
	)";

pub struct AgentOutputUpdate {
	pub thread_id: String,
	pub turn_id: String,
	pub item_id: String,
	pub kind: String,
	pub text: String,
	pub completed: bool,
}

pub struct AgentLiveOutput {
	pub id: i64,
	pub turn_id: String,
	pub item_id: String,
	pub text: String,
	pub truncated: bool,
	pub kind: String,
}

pub struct AgentScheduledFollowupReceipt {
	pub occurrence_id: i64,
	pub owner_id: String,
	pub kind: AgentScheduledFollowupKind,
	pub task_id: Option<String>,
	pub due_at_micros: i64,
	pub interval_seconds: Option<u32>,
	pub instruction: Option<String>,
}

pub struct AgentAutomationRunReceipt {
	pub work_id: String,
	pub thread_id: String,
	pub turn_id: String,
	pub occurrence: AgentScheduledFollowupReceipt,
	pub status: AgentAutomationOutcome,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AgentScheduledFollowupKind {
	Agent,
	Assistant,
	WorkCheck,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AgentAutomationOutcome {
	Delivered,
	Completed,
	Failed,
	Interrupted,
}

impl SqliteStore {
	/// Retire display-only output after the native source invalidates its history.
	/// Submission receipts and durable conversation facts are not changed.
	pub async fn invalidate_agent_output(
		&self,
		thread: String,
		generation: Option<String>,
	) -> Result<(), StoreError> {
		if thread.is_empty() || thread.len() > 512 {
			return Err(StoreError::InvalidInput("invalid output source"));
		}

		let changed = self
			.run(move |connection| {
				let tx = connection
					.transaction_with_behavior(TransactionBehavior::Immediate)
					.map_err(error::sqlite_error)?;
				let work = tx
					.prepare("SELECT id FROM agent_work_items WHERE codex_thread_id=?1")
					.map_err(error::sqlite_error)?
					.query_map([thread], |row| row.get::<_, String>(0))
					.map_err(error::sqlite_error)?
					.collect::<Result<Vec<_>, _>>()
					.map_err(error::sqlite_error)?;
				let mut changed = false;

				for id in work {
					if agent_process::owns_work(&tx, &id, generation.as_deref())? {
						changed |= tx
							.execute("DELETE FROM agent_live_output WHERE work_id=?1", [&id])
							.map_err(error::sqlite_error)?
							> 0;
						changed |= tx
							.execute(
								"DELETE FROM agent_inbox_events WHERE work_item_id=?1 AND event_kind='partial_output'",
								[&id],
							)
							.map_err(error::sqlite_error)?
							> 0;
					}
				}

				tx.commit().map_err(error::sqlite_error)?;

				Ok(changed)
			})
			.await?;

		if changed {
			self.inner
				.agent_output_revision
				.send_modify(|revision| *revision = revision.wrapping_add(1));
		}

		Ok(())
	}

	/// Save a configuration warning only for the current ready process of this root.
	pub async fn record_agent_config_warning(
		&self,
		root: String,
		generation: String,
		digest: String,
		text: String,
	) -> Result<(), StoreError> {
		if root.is_empty()
			|| root.len() > 512
			|| generation.len() > 128
			|| digest.len() != 64
			|| text.len() > 32_768
		{
			return Err(StoreError::InvalidInput("invalid configuration warning"));
		}

		self.run(move |connection| {
			let tx = connection.transaction_with_behavior(TransactionBehavior::Immediate).map_err(error::sqlite_error)?;
			let owned: bool = tx.query_row("SELECT EXISTS(SELECT 1 FROM agent_process_bindings b JOIN process_generations g ON g.generation_id=b.generation_id WHERE b.root_id=?1 AND b.generation_id=?2 AND g.state='ready' AND b.rowid=(SELECT rowid FROM agent_process_bindings WHERE root_id=?1 ORDER BY created_at_micros DESC,rowid DESC LIMIT 1))",rusqlite::params![root,generation],|r|r.get(0)).map_err(error::sqlite_error)?;

			if !owned { return Ok(()); }

			insert_warning(&tx, &root, &generation, &digest, &text, "config_warning")?;

			tx.commit().map_err(error::sqlite_error)?;

			Ok(())
		}).await
	}

	/// Retain a public warning for an exact thread owned by the current process.
	/// A process-wide warning belongs to the host root, never an arbitrary thread.
	pub async fn record_agent_native_warning(
		&self,
		root: String,
		generation: String,
		thread: Option<String>,
		digest: String,
		text: String,
	) -> Result<(), StoreError> {
		if root.is_empty()
			|| root.len() > 512
			|| generation.is_empty()
			|| generation.len() > 128
			|| digest.len() != 64
			|| text.len() > 32_768
			|| thread.as_ref().is_some_and(|id| id.is_empty() || id.len() > 512)
		{
			return Err(StoreError::InvalidInput("invalid native warning"));
		}

		self.run(move |connection| {
			let tx = connection
				.transaction_with_behavior(TransactionBehavior::Immediate)
				.map_err(error::sqlite_error)?;

			if !agent_process::owns_work(&tx, &root, Some(&generation))? {
				return Ok(());
			}

			let work = match thread {
				Some(thread) => tx
					.query_row(
						"SELECT id FROM agent_work_items WHERE codex_thread_id=?1",
						[thread],
						|row| row.get::<_, String>(0),
					)
					.optional()
					.map_err(error::sqlite_error)?,
				None => Some(root),
			};
			let Some(work) = work else {
				return Ok(());
			};

			if !agent_process::owns_work(&tx, &work, Some(&generation))? {
				return Ok(());
			}

			insert_warning(&tx, &work, &generation, &digest, &text, "native_warning")?;

			tx.commit().map_err(error::sqlite_error)?;

			Ok(())
		})
		.await
	}

	pub async fn update_agent_output(
		&self,
		thread: String,
		turn: String,
		item: String,
		text: String,
		replace: bool,
	) -> Result<(), StoreError> {
		self.update_agent_output_record(AgentOutputUpdate {
			thread_id: thread,
			turn_id: turn,
			item_id: item,
			kind: "agentMessage".into(),
			text,
			completed: replace,
		})
		.await
	}

	pub async fn update_agent_output_record(
		&self,
		update: AgentOutputUpdate,
	) -> Result<(), StoreError> {
		let AgentOutputUpdate {
			thread_id: thread,
			turn_id: turn,
			item_id: item,
			kind,
			text,
			completed: replace,
		} = update;

		if !matches!(kind.as_str(), "agentMessage" | "plan") {
			return Err(StoreError::InvalidInput("invalid live output kind"));
		}
		if thread.len() > 512 || turn.len() > 512 || item.len() > 512 || item.is_empty() {
			return Err(StoreError::InvalidInput("invalid live output identity"));
		}

		let changed = self.run(move |connection| {
            let tx = connection.transaction_with_behavior(TransactionBehavior::Immediate).map_err(error::sqlite_error)?;
            let connection = &tx;
            let work: Option<String> = connection.query_row("SELECT id FROM agent_work_items WHERE codex_thread_id=?1 AND active_turn_id=?2 AND dispatch_state='running'", rusqlite::params![thread,turn], |row|row.get(0)).optional().map_err(error::sqlite_error)?;
            let Some(work) = work else { tx.commit().map_err(error::sqlite_error)?; return Ok(false); };
            let previous: Option<(String,bool,String,bool)> = connection.query_row("SELECT text,truncated,kind,completed FROM agent_live_output WHERE work_id=?1 AND turn_id=?2 AND item_id=?3", rusqlite::params![work,turn,item], |row|Ok((row.get(0)?,row.get(1)?,row.get(2)?,row.get(3)?))).optional().map_err(error::sqlite_error)?;

            if let Some((_,_,prior_kind,completed)) = &previous {
                if prior_kind != &kind { return Err(StoreError::InvalidInput("live output kind changed")); }

                if *completed && !replace { return Ok(false); }
            }

            if previous.is_none() {
                let count: i64 = connection.query_row("SELECT count(*) FROM agent_live_output WHERE work_id=?1 AND turn_id=?2",rusqlite::params![work,turn],|row|row.get(0)).map_err(error::sqlite_error)?;

                if count >= 32 { return Ok(false); }
            }

            let (mut content, was_truncated) = if replace { (text, false) } else { let (mut prior, truncated) = previous.map(|(text,truncated,_,_)|(text,truncated)).unwrap_or_default(); prior.push_str(&text); (prior, truncated) };
            let truncated = was_truncated || content.len() > 65_536;
            let mut end = content.len().min(65_536);

            while !content.is_char_boundary(end) { end -= 1; }

            content.truncate(end);
            connection.execute("DELETE FROM agent_live_output WHERE work_id=?1 AND turn_id<>?2",rusqlite::params![work,turn]).map_err(error::sqlite_error)?;
            connection.execute("INSERT INTO agent_live_output(work_id,turn_id,item_id,text,truncated,kind,completed) VALUES(?1,?2,?3,?4,?5,?6,?7) ON CONFLICT(work_id,turn_id,item_id) DO UPDATE SET text=excluded.text,truncated=excluded.truncated,completed=excluded.completed",rusqlite::params![work,turn,item,content,truncated,kind,replace]).map_err(error::sqlite_error)?;
            tx.commit().map_err(error::sqlite_error)?;

            Ok(true)
        }).await?;

		if changed {
			self.inner
				.agent_output_revision
				.send_modify(|revision| *revision = revision.wrapping_add(1));
		}

		Ok(())
	}

	/// Wait without polling; subscribe before inspecting the revision to avoid lost wakeups.
	pub async fn wait_agent_output(
		&self,
		work: String,
		after: Option<u64>,
	) -> Result<(u64, Vec<AgentLiveOutput>), StoreError> {
		let mut changes = self.inner.agent_output_revision.subscribe();

		if after == Some(*changes.borrow_and_update()) {
			let _ = time::timeout(Duration::from_secs(20), changes.changed()).await;
		}

		let revision = *changes.borrow_and_update();
		let output = self.read_agent_output(work).await?;

		Ok((revision, output))
	}

	pub async fn read_agent_output(
		&self,
		work: String,
	) -> Result<Vec<AgentLiveOutput>, StoreError> {
		self.run(move |connection| read_live(connection, &work)).await
	}
}

impl SqliteStore {
	/// Return prior native thread identities for this exact durable work item.
	pub async fn agent_previous_threads(&self, id: String) -> Result<Vec<String>, StoreError> {
		self.run(move |connection| {
			let mut statement = connection.prepare(
				"SELECT old_thread_id FROM agent_thread_revisions WHERE work_id=?1 ORDER BY created_at_micros DESC,rowid DESC"
			).map_err(error::sqlite_error)?;
			let rows = statement.query_map([id], |row| row.get(0)).map_err(error::sqlite_error)?;
			let threads: Vec<String> = rows.collect::<Result<_,_>>().map_err(error::sqlite_error)?;

			Ok(threads)
		}).await
	}

	pub async fn agent_tool_version(&self, id: String) -> Result<i64, StoreError> {
		self.run(move |connection| {
			Ok(connection
				.query_row(
					"SELECT version FROM agent_tool_versions WHERE work_id=?1",
					[id],
					|row| row.get(0),
				)
				.optional()
				.map_err(error::sqlite_error)?
				.unwrap_or(1))
		})
		.await
	}
}

impl SqliteStore {
	/// Save bounded usage only for a known provider thread and active turn.
	pub async fn update_agent_usage(
		&self,
		thread: String,
		turn: String,
		usage: String,
	) -> Result<(), StoreError> {
		if usage.len() > 1_024 || thread.len() > 512 || turn.len() > 512 {
			return Err(StoreError::InvalidInput("invalid usage record"));
		}

		self.run(move |connection| {
			connection.execute("INSERT INTO agent_usage(thread_id,work_id,turn_id,usage_json) SELECT ?1,id,?2,?3 FROM agent_work_items WHERE codex_thread_id=?1 AND active_turn_id=?2 ON CONFLICT(thread_id) DO UPDATE SET
turn_input_tokens=CASE WHEN agent_usage.turn_id=excluded.turn_id AND json_extract(excluded.usage_json,'$.input_tokens')>=json_extract(agent_usage.usage_json,'$.input_tokens') THEN json_extract(excluded.usage_json,'$.input_tokens')-baseline_input_tokens END,
turn_output_tokens=CASE WHEN agent_usage.turn_id=excluded.turn_id AND json_extract(excluded.usage_json,'$.output_tokens')>=json_extract(agent_usage.usage_json,'$.output_tokens') THEN json_extract(excluded.usage_json,'$.output_tokens')-baseline_output_tokens END,
baseline_input_tokens=CASE WHEN agent_usage.turn_id=excluded.turn_id AND json_extract(excluded.usage_json,'$.input_tokens')>=json_extract(agent_usage.usage_json,'$.input_tokens') THEN baseline_input_tokens END,
baseline_output_tokens=CASE WHEN agent_usage.turn_id=excluded.turn_id AND json_extract(excluded.usage_json,'$.output_tokens')>=json_extract(agent_usage.usage_json,'$.output_tokens') THEN baseline_output_tokens END,
turn_id=excluded.turn_id,usage_json=excluded.usage_json", rusqlite::params![thread,turn,usage]).map_err(error::sqlite_error)?;

			Ok(())
		}).await
	}

	/// Read only the selected work's current provider-thread usage.
	pub async fn read_agent_usage(&self, work: String) -> Result<Option<String>, StoreError> {
		self.run(move |connection| {
			connection.query_row("SELECT u.usage_json FROM agent_usage u JOIN agent_work_items w ON u.work_id=w.id AND u.thread_id=w.codex_thread_id WHERE w.id=?1", [work], |row| row.get(0)).optional().map_err(|error| error::sqlite_error(error).into())
		}).await
	}
}

impl SqliteStore {
	/// A newly created provider thread has no consumed tokens. Context remains unobserved.
	pub async fn initialize_agent_usage(&self, thread: String) -> Result<(), StoreError> {
		self.run(move |connection| {
			connection.execute("INSERT OR IGNORE INTO agent_usage(thread_id,work_id,turn_id,usage_json) SELECT ?1,id,'','{\"input_tokens\":0,\"output_tokens\":0}' FROM agent_work_items WHERE codex_thread_id=?1",[thread]).map_err(error::sqlite_error)?;

			Ok(())
		}).await
	}

	/// An external turn invalidates the old counter baseline and context snapshot.
	pub async fn validate_agent_usage_resume(
		&self,
		thread: String,
		last_turn: Option<String>,
	) -> Result<(), StoreError> {
		self.run(move |connection| {
			connection
				.execute(
					"DELETE FROM agent_usage WHERE thread_id=?1 AND (?2 IS NULL OR turn_id<>?2)",
					rusqlite::params![thread, last_turn],
				)
				.map_err(error::sqlite_error)?;

			Ok(())
		})
		.await
	}

	/// Return a complete turn delta only when its baseline and current counters are known.
	pub async fn read_agent_turn_usage(
		&self,
		thread: String,
		turn: String,
	) -> Result<Option<(u64, u64)>, StoreError> {
		self.run(move |connection| {
			connection.query_row("SELECT turn_input_tokens,turn_output_tokens FROM agent_usage WHERE thread_id=?1 AND turn_id=?2 AND turn_input_tokens IS NOT NULL AND turn_output_tokens IS NOT NULL",rusqlite::params![thread,turn],|row|Ok((row.get::<_,i64>(0)? as u64,row.get::<_,i64>(1)? as u64))).optional().map_err(|error|error::sqlite_error(error).into())
		}).await
	}
}

impl SqliteStore {
	/// Restore an explicitly expected native replay without replacing newer live usage.
	pub async fn restore_agent_usage(
		&self,
		thread: String,
		turn: String,
		usage: String,
	) -> Result<(), StoreError> {
		if usage.len() > 1_024 || thread.len() > 512 || turn.len() > 512 {
			return Err(StoreError::InvalidInput("invalid usage replay"));
		}

		self.run(move |connection| {
			connection.execute("INSERT INTO agent_usage(thread_id,work_id,turn_id,usage_json,baseline_input_tokens,baseline_output_tokens)
SELECT ?1,id,coalesce(active_turn_id,?2),?3,json_extract(?3,'$.input_tokens'),json_extract(?3,'$.output_tokens') FROM agent_work_items WHERE codex_thread_id=?1 AND (active_turn_id IS NULL OR active_turn_id<>?2)
ON CONFLICT(thread_id) DO UPDATE SET turn_id=excluded.turn_id,usage_json=excluded.usage_json,baseline_input_tokens=excluded.baseline_input_tokens,baseline_output_tokens=excluded.baseline_output_tokens,turn_input_tokens=NULL,turn_output_tokens=NULL
WHERE (agent_usage.turn_input_tokens IS NULL AND agent_usage.turn_output_tokens IS NULL) OR EXISTS(SELECT 1 FROM agent_work_items WHERE id=excluded.work_id AND active_turn_id IS NULL)",rusqlite::params![thread,turn,usage]).map_err(error::sqlite_error)?;

			Ok(())
		}).await
	}
}

impl SqliteStore {
	/// Record a historical review notice for the exact running turn, without waking work.
	/// Later reviews in the same turn do not repeat the notice or imply a decision.
	pub async fn record_agent_strict_review(
		&self,
		thread: String,
		turn: String,
		started_at_ms: i64,
		generation: Option<String>,
	) -> Result<(), StoreError> {
		if thread.is_empty()
			|| turn.is_empty()
			|| thread.len() > 512
			|| turn.len() > 512
			|| started_at_ms < 0
			|| generation.as_deref().is_some_and(|id| id.trim().is_empty() || id.len() > 512)
		{
			return Err(StoreError::InvalidInput("invalid strict review notice"));
		}

		self.run(move |connection| {
			let tx = connection.transaction_with_behavior(TransactionBehavior::Immediate).map_err(error::sqlite_error)?;
			let work: Option<String> = tx.query_row("SELECT id FROM agent_work_items WHERE codex_thread_id=?1 AND active_turn_id=?2 AND dispatch_state='running'",rusqlite::params![thread,turn],|row|row.get(0)).optional().map_err(error::sqlite_error)?;

			if let Some(work) = work {
				if !agent_process::owns_work(&tx, &work, generation.as_deref())? {
					return Ok(());
				}

				let source = serde_json::json!(["strict_review",work,thread,turn]).to_string();
				let payload = serde_json::json!({"threadId":thread,"turnId":turn,"startedAtMs":started_at_ms}).to_string();
				let now = crate::unix_micros()?;

				tx.execute("INSERT INTO agent_inbox_events(source_event_id,work_item_id,event_kind,payload,created_at_micros,disposition,disposition_note,disposed_at_micros,delivery_work_item_id,delivered_turn_id) VALUES(?1,?2,'strict_review_notice',?3,?4,'resolved','Observed native review; no user decision requested',?4,?2,?5) ON CONFLICT(source_event_id) DO NOTHING",rusqlite::params![source,work,payload,now,turn]).map_err(error::sqlite_error)?;
			}

			tx.commit().map_err(error::sqlite_error)?;

			Ok(())
		}).await
	}

	/// Read unfinished tool observations for exact native turns, without raw arguments or output.
	pub async fn read_agent_activity_observations(
		&self,
		work: String,
		thread: String,
		turns: Vec<String>,
	) -> Result<Vec<String>, StoreError> {
		if work.len() > 512
			|| thread.len() > 512
			|| turns.len() > 100
			|| turns.iter().any(|turn| turn.is_empty() || turn.len() > 512)
		{
			return Err(StoreError::InvalidInput("invalid activity turns"));
		}

		let turns = serde_json::to_string(&turns).expect("serializable identities");

		self.run(move |connection| {
			connection.prepare("SELECT e.payload FROM json_each(?3) requested JOIN agent_inbox_events e ON e.work_item_id=?1 AND e.delivered_turn_id=requested.value WHERE e.event_kind='activity_started' AND e.source_event_id=json_array('activity',?1,requested.value,json_extract(e.payload,'$.item_id'),'started') AND NOT EXISTS(SELECT 1 FROM agent_inbox_events done WHERE done.source_event_id=json_array('activity',?1,requested.value,json_extract(e.payload,'$.item_id'),'completed')) AND (EXISTS(SELECT 1 FROM agent_work_items w WHERE w.id=?1 AND w.codex_thread_id=?2) OR EXISTS(SELECT 1 FROM agent_inbox_events terminal WHERE terminal.work_item_id=?1 AND terminal.source_event_id=json_array('turn/completed',?2,requested.value))) ORDER BY e.id LIMIT 257")
				.map_err(error::sqlite_error)?.query_map(rusqlite::params![work,thread,turns], |row| row.get(0))
				.map_err(error::sqlite_error)?.collect::<Result<Vec<_>,_>>().map_err(|error| error::sqlite_error(error).into())
		}).await
	}

	/// Replay the instruction delivered to this turn, even after the requirements change.
	pub async fn assigned_work_goals(
		&self,
		work: String,
		thread: String,
		turns: BTreeSet<String>,
	) -> Result<Vec<(String, String)>, StoreError> {
		validate_followup_turns(&work, &thread, &turns)?;
		if turns.is_empty() {
			return Ok(Vec::new());
		}
		let turns = serde_json::to_string(&turns).expect("serializable identities");
		self.run(move |connection| {
			connection
				.prepare(&format!(
					"{TURN_FOLLOWUP_DELIVERIES}
				 SELECT d.delivered_turn_id,
				        CASE WHEN json_type(d.payload,'$.instruction')='text'
				             THEN json_extract(d.payload,'$.instruction') ELSE w.title END
				 FROM deliveries d JOIN works w
				   ON w.id=CASE WHEN json_valid(d.payload) THEN json_extract(d.payload,'$.workId') END
				 WHERE d.work_item_id=w.owner_agent_id AND d.work_item_id=?1
				   AND d.source_event_id IN (json_array('work_assigned',w.id),json_array('work_assigned',w.id,json_extract(d.payload,'$.requirementsId')))
				 ORDER BY d.id"
				))
				.map_err(error::sqlite_error)?
				.query_map(rusqlite::params![work, thread, turns, true], |r| {
					Ok((r.get(0)?, r.get(1)?))
				})
				.map_err(error::sqlite_error)?
				.collect::<Result<Vec<_>, _>>()
				.map_err(|e| error::sqlite_error(e).into())
		})
		.await
	}

	/// Short local labels for recorded native dispatches on the current owner's turns.
	/// They describe the assignment. They cannot prove child delivery or completion.
	pub async fn native_assignment_previews(
		&self,
		work: String,
		thread: String,
		turns: BTreeSet<String>,
	) -> Result<Vec<(String, String, String)>, StoreError> {
		validate_followup_turns(&work, &thread, &turns)?;
		let turns = serde_json::to_string(&turns).expect("serializable identities");
		self.run(move |c| {
			c.prepare(
				"SELECT d.turn_id,n.id,substr(n.instruction,1,160)
				FROM native_work_dispatches d JOIN native_work_contributions n ON n.id=d.contribution_id
				JOIN works w ON w.id=n.work_id
				WHERE w.owner_agent_id=?1 AND d.thread_id=?2 AND d.turn_id IN (SELECT value FROM json_each(?3))
				LIMIT 100",
			)
			.map_err(error::sqlite_error)?
			.query_map(rusqlite::params![work, thread, turns], |row| {
				let id: String = row.get(1)?;
				Ok((
					row.get(0)?,
					decodex_core::work::NativeContribution::task_name_for(&id),
					row.get(2)?,
				))
			})
			.map_err(error::sqlite_error)?
			.collect::<Result<Vec<_>, _>>()
			.map_err(|e| error::sqlite_error(e).into())
		})
		.await
	}

	/// Read scheduled follow-ups delivered to the verified native turns on this page.
	pub async fn read_agent_scheduled_followup_turns(
		&self,
		work: String,
		thread: String,
		turns: BTreeSet<String>,
	) -> Result<BTreeSet<String>, StoreError> {
		validate_followup_turns(&work, &thread, &turns)?;

		if turns.is_empty() {
			return Ok(turns);
		}

		let turns = serde_json::to_string(&turns).expect("serializable identities");

		self.run(move |connection| {
			connection
				.prepare(&format!(
					"{TURN_FOLLOWUP_DELIVERIES}, {SCHEDULED_FOLLOWUP_OCCURRENCES}
						 SELECT DISTINCT turn_id FROM occurrences"
				))
				.map_err(error::sqlite_error)?
				.query_map(rusqlite::params![work, thread, turns, true], |row| row.get(0))
				.map_err(error::sqlite_error)?
				.collect::<Result<BTreeSet<_>, _>>()
				.map_err(|error| error::sqlite_error(error).into())
		})
		.await
	}

	/// Read exact occurrence receipts in ascending order, independent of current schedules.
	pub async fn read_agent_scheduled_followup_occurrences(
		&self,
		work: String,
		thread: String,
		turn: String,
		after: Option<i64>,
		limit: usize,
	) -> Result<Vec<AgentScheduledFollowupReceipt>, StoreError> {
		let turns = [turn].into();

		validate_followup_turns(&work, &thread, &turns)?;

		if after.is_some_and(|id| id <= 0) || !(1..=100).contains(&limit) {
			return Err(StoreError::InvalidInput("invalid follow-up page"));
		}

		let turns = serde_json::to_string(&turns).expect("serializable identities");
		let after = after.unwrap_or(0);

		self.run(move |connection| {
			connection
				.prepare(&format!(
					"{TURN_FOLLOWUP_DELIVERIES}, {SCHEDULED_FOLLOWUP_OCCURRENCES}
					SELECT {FOLLOWUP_RECEIPT_FIELDS}
					FROM occurrences o {FOLLOWUP_ADVANCE_JOIN}
				WHERE o.id>?5 ORDER BY o.id LIMIT ?6",
				))
				.map_err(error::sqlite_error)?
				.query_map(
					rusqlite::params![work, thread, turns, false, after, limit as u16],
					followup_receipt,
				)
				.map_err(error::sqlite_error)?
				.collect::<Result<Vec<_>, _>>()
				.map_err(|error| error::sqlite_error(error).into())
		})
		.await
	}

	/// Read exact historical deliveries, regardless of the current schedule or native session.
	pub async fn read_agent_automation_history(
		&self,
		before: Option<i64>,
		limit: usize,
	) -> Result<Vec<AgentAutomationRunReceipt>, StoreError> {
		self.read_automation_history(before, limit, None).await
	}

	/// Read historical deliveries for one original schedule scope, regardless of the receiver.
	pub async fn read_agent_automation_schedule_history(
		&self,
		kind: AgentScheduledFollowupKind,
		owner: String,
		task_id: Option<String>,
		before: Option<i64>,
		limit: usize,
	) -> Result<Vec<AgentAutomationRunReceipt>, StoreError> {
		let valid_task = match (kind, &task_id) {
			(AgentScheduledFollowupKind::WorkCheck, None) => true,
			(
				AgentScheduledFollowupKind::Agent | AgentScheduledFollowupKind::Assistant,
				Some(id),
			) => (1..=128).contains(&id.len()),
			_ => false,
		};

		if owner.is_empty() || !valid_task {
			return Err(StoreError::InvalidInput("invalid automation schedule"));
		}

		let kind = match kind {
			AgentScheduledFollowupKind::Agent => "agent_wake_due",
			AgentScheduledFollowupKind::Assistant => "assistant_wake_due",
			AgentScheduledFollowupKind::WorkCheck => "followup_due",
		};

		self.read_automation_history(before, limit, Some((owner, kind, task_id))).await
	}

	async fn read_automation_history(
		&self,
		before: Option<i64>,
		limit: usize,
		schedule: Option<(String, &'static str, Option<String>)>,
	) -> Result<Vec<AgentAutomationRunReceipt>, StoreError> {
		if before.is_some_and(|id| id <= 0) || !(1..=100).contains(&limit) {
			return Err(StoreError::InvalidInput("invalid automation history page"));
		}

		self.run(move |connection| {
			let (owner, kind, task_id) = schedule.as_ref().map_or((None, None, None), |schedule| {
				(Some(schedule.0.as_str()), Some(schedule.1), schedule.2.as_deref())
			});

			connection
				.prepare(&format!(
					"{HISTORY_FOLLOWUP_DELIVERIES}, {SCHEDULED_FOLLOWUP_OCCURRENCES}, {AUTOMATION_RUN_SOURCES}
					SELECT {FOLLOWUP_RECEIPT_FIELDS},o.delivery_work_item_id,
						json_extract(o.native,'$[0]'),o.turn_id,json_extract(o.native,'$[1]')
					FROM run_sources o {FOLLOWUP_ADVANCE_JOIN}
					WHERE o.native IS NOT NULL AND NOT EXISTS(
						SELECT 1 FROM runtime_command_receipts deleted
						WHERE deleted.operation='native_thread_deleted'
							AND json_extract(deleted.response_json,'$.threadId')=json_extract(o.native,'$[0]'))
					ORDER BY o.id DESC LIMIT ?2"
				))
				.map_err(error::sqlite_error)?
				.query_map(rusqlite::params![before, limit as u16, owner, kind, task_id], |row| {
					let status = match row.get_ref(10)? {
						ValueRef::Text(b"completed") => AgentAutomationOutcome::Completed,
						ValueRef::Text(b"failed") => AgentAutomationOutcome::Failed,
						ValueRef::Text(b"interrupted") => AgentAutomationOutcome::Interrupted,
						_ => AgentAutomationOutcome::Delivered,
					};

					Ok(AgentAutomationRunReceipt {
						occurrence: followup_receipt(row)?,
						work_id: row.get(7)?,
						thread_id: row.get(8)?,
						turn_id: row.get(9)?,
						status,
					})
				})
				.map_err(error::sqlite_error)?
				.collect::<Result<Vec<_>, _>>()
				.map_err(|error| error::sqlite_error(error).into())
		})
		.await
	}

	/// Read saved activity durations for the exact bound native thread and item identities.
	pub async fn read_agent_activity_durations(
		&self,
		work: String,
		thread: String,
		items: Vec<(String, String)>,
	) -> Result<Vec<(String, String, u64)>, StoreError> {
		if items.len() > 100
			|| items.iter().any(|(turn, item)| turn.len() > 512 || item.len() > 512)
		{
			return Err(StoreError::InvalidInput("invalid activity identities"));
		}

		let items = serde_json::to_string(&items).expect("serializable identities");

		self.run(move |connection| {
			let mut statement = connection.prepare(
				"WITH requested(turn_id,item_id) AS (
					SELECT json_extract(value,'$[0]'),json_extract(value,'$[1]') FROM json_each(?3)
				)
				SELECT r.turn_id,r.item_id,e.payload,s.payload
				FROM requested r
				JOIN agent_inbox_events e ON e.source_event_id=json_array('activity',?1,r.turn_id,r.item_id,'completed')
				JOIN agent_work_items w ON w.id=e.work_item_id AND w.id=?1 AND w.codex_thread_id=?2
				LEFT JOIN agent_inbox_events s ON s.source_event_id=json_array('activity',?1,r.turn_id,r.item_id,'started')"
			).map_err(error::sqlite_error)?;
			let rows = statement.query_map(rusqlite::params![work,thread,items], |row| {
				Ok((row.get::<_, String>(0)?,row.get::<_, String>(1)?,row.get::<_, String>(2)?,row.get::<_,Option<String>>(3)?))
			}).map_err(error::sqlite_error)?;
			let mut result = Vec::new();

			for row in rows {
				let (turn,item,payload,start) = row.map_err(error::sqlite_error)?;

				if let Ok(value) = serde_json::from_str::<Value>(&payload)
					&& let Some(duration) = elapsed(&value, native_timestamp(start.as_deref())) {
					result.push((turn,item,duration));
				}
			}

			Ok(result)
		}).await
	}

	/// Append an immutable activity receipt without changing work status or waking an agent.
	pub async fn record_agent_activity(
		&self,
		thread: String,
		turn: String,
		item: String,
		completed: bool,
		payload: String,
	) -> Result<(), StoreError> {
		if thread.len() > 512
			|| turn.len() > 512
			|| item.is_empty()
			|| item.len() > 512
			|| payload.len() > 4_096
		{
			return Err(StoreError::InvalidInput("invalid activity receipt"));
		}

		// Native subagent, yielded MCP and command lifecycle events can outlive their turn.
		// Upstream a69d757c/ec4d27ae completes failed command launches after interruption.
		// Only an exact saved terminal receipt can authorize that historical association.
		let historical_activity = serde_json::from_str::<Value>(&payload).is_ok_and(|value| {
			matches!(
				value["kind"].as_str(),
				Some("subAgentActivity" | "mcpToolCall" | "commandExecution")
			) && value["turn_id"] == turn
				&& value["item_id"] == item
		});
		let terminal_source = serde_json::json!(["turn/completed", thread, turn]).to_string();

		self.run(move |connection| {
			let tx=connection.transaction_with_behavior(TransactionBehavior::Immediate).map_err(error::sqlite_error)?;
			let work:Option<String>=tx.query_row("SELECT w.id FROM agent_work_items w WHERE w.codex_thread_id=?1 AND ((w.active_turn_id=?2 AND w.dispatch_state='running') OR (?3 AND EXISTS(SELECT 1 FROM agent_inbox_events e WHERE e.work_item_id=w.id AND e.source_event_id=?4 AND e.event_kind IN ('agent_turn_completed','worker_turn_completed','capacity_retry'))))",rusqlite::params![thread,turn,historical_activity,terminal_source],|row|row.get(0)).optional().map_err(error::sqlite_error)?;
			let Some(work)=work else { return Ok(()); };
			let count:i64=tx.query_row("SELECT count(*) FROM agent_inbox_events WHERE work_item_id=?1 AND delivered_turn_id=?2 AND event_kind IN ('activity_started','activity_completed')",rusqlite::params![work,turn],|row|row.get(0)).map_err(error::sqlite_error)?;

			if count>=256 { return Ok(()); }

			let stage=if completed {"completed"} else {"started"};
			let source=serde_json::json!(["activity",work,turn,item,stage]).to_string();
			let payload = if completed { activity_duration(&tx, &work, &turn, &item, payload)? } else { payload };
			let now=crate::unix_micros()?;

			tx.execute("INSERT INTO agent_inbox_events(source_event_id,work_item_id,event_kind,payload,created_at_micros,disposition,disposition_note,disposed_at_micros,delivery_work_item_id,delivered_turn_id) VALUES(?1,?2,?3,?4,?5,'resolved','Observed execution activity',?5,?2,?6) ON CONFLICT(source_event_id) DO NOTHING",rusqlite::params![source,work,format!("activity_{stage}"),payload,now,turn]).map_err(error::sqlite_error)?;
			tx.commit().map_err(error::sqlite_error)?;

			Ok(())
		}).await
	}
}

impl SqliteStore {
	/// Save the latest observed checklist as an immutable, non-waking receipt.
	pub async fn record_agent_checklist(
		&self,
		thread: String,
		turn: String,
		text: String,
		progress: Option<Value>,
	) -> Result<(), StoreError> {
		if thread.is_empty()
			|| thread.len() > 512
			|| turn.is_empty()
			|| turn.len() > 512
			|| text.len() > 32_768
		{
			return Err(StoreError::InvalidInput("invalid checklist observation"));
		}

		self.run(move |connection| {
            let tx = connection.transaction_with_behavior(TransactionBehavior::Immediate).map_err(error::sqlite_error)?;
            let work: Option<String> = tx.query_row("SELECT id FROM agent_work_items WHERE codex_thread_id=?1 AND active_turn_id=?2 AND dispatch_state='running'",rusqlite::params![thread,turn],|row|row.get(0)).optional().map_err(error::sqlite_error)?;
            let Some(work) = work else { return Ok(()); };
            let previous: Option<(i64,String)> = tx.query_row("SELECT id,payload FROM agent_inbox_events WHERE work_item_id=?1 AND event_kind='plan_updated' AND delivered_turn_id=?2 AND json_extract(payload,'$.threadId')=?3 ORDER BY id DESC LIMIT 1",rusqlite::params![work,turn,thread],|row|Ok((row.get(0)?,row.get(1)?))).optional().map_err(error::sqlite_error)?;
            let original_payload = serde_json::json!({"threadId":thread,"turnId":turn,"text":text,"progress":progress}).to_string();

            if previous.as_ref().is_some_and(|(_,prior)|prior == &original_payload) { return Ok(()); }

            let count: i64 = tx.query_row("SELECT count(*) FROM agent_inbox_events WHERE work_item_id=?1 AND event_kind='plan_updated' AND delivered_turn_id=?2 AND json_extract(payload,'$.threadId')=?3",rusqlite::params![work,turn,thread],|row|row.get(0)).map_err(error::sqlite_error)?;

            if count > 128 { return Ok(()); }

            let text = if count == 128 { "Checklist update limit reached. Later step states are unavailable.".to_owned() } else { text };
            let payload = if count == 128 { serde_json::json!({"threadId":thread,"turnId":turn,"text":text}) } else { serde_json::json!({"threadId":thread,"turnId":turn,"text":text,"progress":progress}) }.to_string();
            let source = serde_json::json!(["plan_updated",thread,turn,previous.map(|(id,_)|id)]).to_string();
            let now = crate::unix_micros()?;

            tx.execute("INSERT INTO agent_inbox_events(source_event_id,work_item_id,event_kind,payload,created_at_micros,disposition,disposition_note,disposed_at_micros,delivery_work_item_id,delivered_turn_id) VALUES(?1,?2,'plan_updated',?3,?4,'resolved','Observed native checklist',?4,?2,?5)",rusqlite::params![source,work,payload,now,turn]).map_err(error::sqlite_error)?;
            tx.commit().map_err(error::sqlite_error)?;

            Ok(())
        }).await
	}
}

pub(crate) fn read_live(
	connection: &Connection,
	work: &str,
) -> Result<Vec<AgentLiveOutput>, StoreError> {
	connection.prepare("SELECT o.id,o.turn_id,o.item_id,o.text,o.truncated,o.kind FROM agent_live_output o JOIN agent_work_items w ON w.id=o.work_id AND w.active_turn_id=o.turn_id WHERE w.id=?1 AND w.dispatch_state IN ('running','unknown') ORDER BY o.id LIMIT 32").map_err(error::sqlite_error)?
        .query_map([work],|row|Ok(AgentLiveOutput {id:row.get(0)?,turn_id:row.get(1)?,item_id:row.get(2)?,text:row.get(3)?,truncated:row.get(4)?,kind:row.get(5)?})).map_err(error::sqlite_error)?
        .collect::<Result<Vec<_>,_>>().map_err(|error|error::sqlite_error(error).into())
}

/// Preserve unfinished display text in the same transaction as its terminal receipt.
/// These resolved records cannot wake a manager or serve as worker result evidence.
pub(crate) fn retain_partial_output(
	tx: &Transaction<'_>,
	work: &str,
	thread: &str,
	turn: &str,
) -> Result<(), StoreError> {
	let rows = tx.prepare("SELECT item_id,kind,text,truncated FROM agent_live_output WHERE work_id=?1 AND turn_id=?2 AND completed=0 AND kind IN ('agentMessage','plan') ORDER BY id LIMIT 32")
        .map_err(error::sqlite_error)?.query_map(rusqlite::params![work,turn], |row| Ok((row.get::<_,String>(0)?,row.get::<_,String>(1)?,row.get::<_,String>(2)?,row.get::<_,bool>(3)?)))
        .map_err(error::sqlite_error)?.collect::<Result<Vec<_>,_>>().map_err(error::sqlite_error)?;

	for (item, kind, text, truncated) in rows {
		if text.is_empty() {
			continue;
		}

		let source = serde_json::json!(["partial_output", thread, turn, item]).to_string();
		let mut value = serde_json::json!({"threadId":thread,"turnId":turn,"itemId":item,"kind":kind,"text":text,"truncated":truncated});

		// Include JSON escaping in the existing inbox payload bound.
		while value.to_string().len() > 65_536 {
			let text = value["text"].as_str().unwrap_or_default();
			let mut end = text.len().saturating_sub(1_024);

			while !text.is_char_boundary(end) {
				end -= 1;
			}

			value["text"] = text[..end].into();
			value["truncated"] = true.into();
		}

		let now = crate::unix_micros()?;

		tx.execute("INSERT INTO agent_inbox_events(source_event_id,work_item_id,event_kind,payload,created_at_micros,disposition,disposition_note,disposed_at_micros,delivery_work_item_id,delivered_turn_id) VALUES(?1,?2,'partial_output',?3,?4,'resolved','Display-only unfinished output',?4,?2,?5) ON CONFLICT(source_event_id) DO NOTHING",rusqlite::params![source,work,value.to_string(),now,turn]).map_err(error::sqlite_error)?;
	}

	Ok(())
}

pub(super) fn project_transcript_durations(
	tx: &Transaction<'_>,
	events: &mut [AgentInboxEvent],
) -> Result<(), StoreError> {
	for event in events.iter_mut().filter(|event| event.event_kind == "activity_completed") {
		let Ok(mut value) = serde_json::from_str::<Value>(&event.payload) else { continue };

		if elapsed(&value, None).is_some() {
			continue;
		}

		let Some((turn, item)) =
			event.delivered_turn_id.as_deref().zip(value["item_id"].as_str().map(str::to_owned))
		else {
			continue;
		};

		if repair_duration(tx, &event.work_item_id, turn, &item, &mut value)? {
			event.payload = value.to_string();
		}
	}

	Ok(())
}

fn followup_receipt(row: &Row<'_>) -> rusqlite::Result<AgentScheduledFollowupReceipt> {
	let interval_seconds = match row.get_ref(4)? {
		ValueRef::Integer(value) => u32::try_from(value).ok().filter(|seconds| *seconds >= 60),
		_ => None,
	};
	let kind = match row.get_ref(6)? {
		ValueRef::Text(b"agent_wake_due") => AgentScheduledFollowupKind::Agent,
		ValueRef::Text(b"assistant_wake_due") => AgentScheduledFollowupKind::Assistant,
		ValueRef::Text(b"followup_due") => AgentScheduledFollowupKind::WorkCheck,
		_ => return Err(Error::InvalidQuery),
	};

	Ok(AgentScheduledFollowupReceipt {
		occurrence_id: row.get(0)?,
		owner_id: row.get(5)?,
		kind,
		task_id: row.get(1)?,
		due_at_micros: row.get(2)?,
		instruction: row.get(3)?,
		interval_seconds,
	})
}

fn validate_followup_turns(
	work: &str,
	thread: &str,
	turns: &BTreeSet<String>,
) -> Result<(), StoreError> {
	if [work, thread].into_iter().any(|id| id.is_empty() || id.len() > 512)
		|| turns.len() > 100
		|| turns.iter().any(|turn| turn.is_empty() || turn.len() > 512)
	{
		return Err(StoreError::InvalidInput("invalid follow-up turns"));
	}

	Ok(())
}

fn native_timestamp(payload: Option<&str>) -> Option<u64> {
	serde_json::from_str::<Value>(payload?).ok()?["native_timestamp_ms"].as_u64()
}

fn elapsed(value: &Value, start: Option<u64>) -> Option<u64> {
	decodex_core::activity_elapsed_ms(
		value["kind"].as_str().unwrap_or_default(),
		value["status"].as_str().unwrap_or_default(),
		value["duration_ms"].as_u64(),
		start,
		value["native_timestamp_ms"].as_u64(),
	)
}

// Match native lifecycle receipts by their complete immutable source identity.
fn activity_duration(
	tx: &Transaction<'_>,
	work: &str,
	turn: &str,
	item: &str,
	payload: String,
) -> Result<String, StoreError> {
	let Ok(mut value) = serde_json::from_str::<Value>(&payload) else { return Ok(payload) };

	if repair_duration(tx, work, turn, item, &mut value)? {
		Ok(value.to_string())
	} else {
		Ok(payload)
	}
}

fn repair_duration(
	tx: &Transaction<'_>,
	work: &str,
	turn: &str,
	item: &str,
	value: &mut Value,
) -> Result<bool, StoreError> {
	let reported = value["duration_ms"].as_u64();

	if elapsed(value, None).is_some() {
		return Ok(false);
	}

	let start = if value["native_timestamp_ms"].as_u64().is_some() {
		let source = serde_json::json!(["activity", work, turn, item, "started"]).to_string();
		let payload: Option<String> = tx
			.query_row(
				"SELECT payload FROM agent_inbox_events WHERE source_event_id=?1",
				rusqlite::params![source],
				|row| row.get(0),
			)
			.optional()
			.map_err(error::sqlite_error)?;

		native_timestamp(payload.as_deref())
	} else {
		None
	};
	let resolved = elapsed(value, start);

	if resolved == reported {
		return Ok(false);
	}

	value["duration_ms"] = serde_json::json!(resolved);

	Ok(true)
}

fn insert_warning(
	tx: &Transaction<'_>,
	work: &str,
	generation: &str,
	digest: &str,
	text: &str,
	kind: &str,
) -> Result<(), StoreError> {
	let original = serde_json::json!([kind, work, generation, digest]).to_string();

	if tx
		.query_row(
			"SELECT EXISTS(SELECT 1 FROM agent_inbox_events WHERE source_event_id=?1 OR
                (work_item_id=?2 AND event_kind IN ('config_warning','native_warning')
                 AND json_extract(payload,'$.generation')=?3
                 AND json_extract(payload,'$.text')=?4))",
			rusqlite::params![original, work, generation, text],
			|r| r.get::<_, bool>(0),
		)
		.map_err(error::sqlite_error)?
	{
		return Ok(());
	}

	let count:i64 = tx.query_row("SELECT count(*) FROM agent_inbox_events WHERE work_item_id=?1 AND event_kind=?2 AND json_extract(payload,'$.generation')=?3",rusqlite::params![work,kind,generation],|r|r.get(0)).map_err(error::sqlite_error)?;
	let (digest, text) = if count >= 64 {
		(
			"overflow",
			if kind == "config_warning" {
				"Additional configuration warnings exceeded the display limit."
			} else {
				"Additional Codex warnings exceeded the display limit."
			},
		)
	} else {
		(digest, text)
	};
	let source = serde_json::json!([kind, work, generation, digest]).to_string();
	let payload = serde_json::json!({"generation":generation,"text":text}).to_string();
	let now = crate::unix_micros()?;

	tx.execute("INSERT INTO agent_inbox_events(source_event_id,work_item_id,event_kind,payload,created_at_micros,disposition,disposition_note,disposed_at_micros) VALUES(?1,?2,?3,?4,?5,'resolved','Observed native warning',?5) ON CONFLICT(source_event_id) DO NOTHING",rusqlite::params![source,work,kind,payload,now]).map_err(error::sqlite_error)?;

	Ok(())
}
