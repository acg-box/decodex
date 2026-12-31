//! Durable authorization for native live voice. Signaling stays in runtime memory.
use rusqlite::{self, OptionalExtension as _, TransactionBehavior};

use crate::{DatabaseError, SqliteStore, StoreError, agent_process, agent_prompt_edit, error};

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AgentVoiceCall {
	pub session_id: String,
	pub work_id: String,
	pub thread_id: String,
	pub generation_id: String,
	pub baseline_turn_id: Option<String>,
}

impl SqliteStore {
	/// Save one received voice transcript as history, never as queued agent input.
	pub async fn record_agent_voice_transcript(
		&self,
		session: String,
		sequence: u64,
		role: String,
		text: String,
		complete: bool,
	) -> Result<(), StoreError> {
		if !["user", "assistant"].contains(&role.as_str()) || text.len() > 32_768 {
			return Err(StoreError::InvalidInput("invalid voice transcript"));
		}
		if text.trim().is_empty() {
			return Ok(());
		}

		self.run(move |connection| {
            let work:String=connection.query_row("SELECT work_id FROM agent_voice_calls WHERE session_id=?1",[&session],|r|r.get(0)).map_err(error::sqlite_error)?;
            let source=serde_json::json!(["voice_transcript",session,sequence]).to_string();
            let payload=serde_json::json!({"text":text,"source":"voice","complete":complete}).to_string();
            let now=crate::unix_micros()?;

            connection.execute("INSERT INTO agent_inbox_events(source_event_id,work_item_id,event_kind,payload,created_at_micros,disposition,disposition_note,disposed_at_micros)
                VALUES(?1,?2,?3,?4,?5,'resolved','Recorded live voice transcript.',?5)",rusqlite::params![source,work,format!("voice_{role}"),payload,now]).map_err(error::sqlite_error)?;

            Ok(())
        }).await
	}

	/// Record authorization before a native subscription call can accept speech.
	pub async fn begin_agent_voice_call(&self, call: AgentVoiceCall) -> Result<(), StoreError> {
		for value in [&call.session_id, &call.work_id, &call.thread_id, &call.generation_id] {
			if value.is_empty() || value.len() > 512 {
				return Err(StoreError::InvalidInput("invalid voice call identity"));
			}
		}

		if call.baseline_turn_id.as_ref().is_some_and(|v| v.is_empty() || v.len() > 512) {
			return Err(StoreError::InvalidInput("invalid voice baseline"));
		}

		self.run(move |connection| {
            let tx=connection.transaction_with_behavior(TransactionBehavior::Immediate).map_err(error::sqlite_error)?;
            let bound:bool=tx.query_row("SELECT EXISTS(SELECT 1 FROM agent_work_items
                WHERE id=?1 AND codex_thread_id=?2 AND dispatch_state IN ('idle','running'))",
                rusqlite::params![call.work_id,call.thread_id],|r|r.get(0)).map_err(error::sqlite_error)?;

            if !bound || !agent_process::hosts_thread(&tx,&call.work_id,&call.thread_id,&call.generation_id)?
                || agent_prompt_edit::pending(&tx,&call.work_id)? { return Err(DatabaseError::Conflict.into()); }

            tx.execute("INSERT INTO agent_voice_calls(session_id,work_id,thread_id,generation_id,baseline_turn_id,created_at_micros)
                VALUES(?1,?2,?3,?4,?5,?6)",rusqlite::params![call.session_id,call.work_id,call.thread_id,call.generation_id,call.baseline_turn_id,crate::unix_micros()?]).map_err(error::sqlite_error)?;
            tx.commit().map_err(error::sqlite_error)?;

            Ok(())
        }).await
	}

	/// End the media authorization after native stop or positive process death.
	/// Discard calls with no transcript. Already-started task ownership remains intact.
	pub async fn close_agent_voice_call(&self, session_id: String) -> Result<(), StoreError> {
		self.run(move |connection| {
			let tx = connection.transaction_with_behavior(TransactionBehavior::Immediate).map_err(error::sqlite_error)?;
			let changed = tx
				.execute(
					"UPDATE agent_voice_calls SET closed_at_micros=max(created_at_micros,?2)
                WHERE session_id=?1 AND closed_at_micros IS NULL",
					rusqlite::params![session_id, crate::unix_micros()?],
				)
				.map_err(error::sqlite_error)?;

			if changed > 1 {
				return Err(DatabaseError::Conflict.into());
			}

			tx.execute(
				"DELETE FROM agent_voice_calls WHERE session_id=?1 AND closed_at_micros IS NOT NULL
                AND NOT EXISTS(SELECT 1 FROM agent_inbox_events e
                    WHERE e.work_item_id=agent_voice_calls.work_id AND e.event_kind IN ('voice_user','voice_assistant')
                    AND CASE WHEN json_valid(e.source_event_id) THEN
                        CASE WHEN json_extract(e.source_event_id,'$[0]')='voice_transcript'
                        THEN json_extract(e.source_event_id,'$[1]') END END=?1)",
				[session_id],
			).map_err(error::sqlite_error)?;
			tx.commit().map_err(error::sqlite_error)?;

			Ok(())
		})
		.await
	}

	/// Read calls that still require stop or restart reconciliation.
	pub async fn open_agent_voice_calls(&self) -> Result<Vec<AgentVoiceCall>, StoreError> {
		self.run(|connection| {
			let mut query = connection
				.prepare(
					"SELECT session_id,work_id,thread_id,generation_id,baseline_turn_id
                FROM agent_voice_calls WHERE closed_at_micros IS NULL ORDER BY created_at_micros",
				)
				.map_err(error::sqlite_error)?;

			query
				.query_map([], |row| {
					Ok(AgentVoiceCall {
						session_id: row.get(0)?,
						work_id: row.get(1)?,
						thread_id: row.get(2)?,
						generation_id: row.get(3)?,
						baseline_turn_id: row.get(4)?,
					})
				})
				.map_err(error::sqlite_error)?
				.collect::<Result<Vec<_>, _>>()
				.map_err(error::sqlite_error)
				.map_err(Into::into)
		})
		.await
	}

	/// Observe a real native turn on a thread with a call authorization in this exact
	/// process generation. This does not start a turn or replay voice input.
	pub async fn observe_agent_voice_turn(
		&self,
		generation: String,
		thread: String,
		turn: String,
	) -> Result<bool, StoreError> {
		if turn.is_empty() || turn.len() > 512 {
			return Err(StoreError::InvalidInput("invalid native voice turn"));
		}

		self.run(move |connection| {
            let tx=connection.transaction_with_behavior(TransactionBehavior::Immediate).map_err(error::sqlite_error)?;
            let work:Option<String>=tx.query_row("SELECT work_id FROM agent_voice_calls
                WHERE thread_id=?1 AND generation_id=?2 ORDER BY created_at_micros DESC LIMIT 1",
                rusqlite::params![thread,generation],|row|row.get(0)).optional().map_err(error::sqlite_error)?;
            let Some(work)=work else {return Ok(false)};
            let old:bool=tx.query_row("SELECT EXISTS(SELECT 1 FROM agent_voice_observed_turns WHERE generation_id=?1 AND thread_id=?2 AND turn_id=?3)
                OR EXISTS(SELECT 1 FROM agent_voice_calls WHERE generation_id=?1 AND thread_id=?2 AND baseline_turn_id=?3)",rusqlite::params![generation,thread,turn],|r|r.get(0)).map_err(error::sqlite_error)?;

            if old {return Ok(false)}

            tx.execute("INSERT INTO agent_voice_observed_turns VALUES(?1,?2,?3)",rusqlite::params![generation,thread,turn]).map_err(error::sqlite_error)?;

            let (state,active):(String,Option<String>)=tx.query_row("SELECT dispatch_state,active_turn_id FROM agent_work_items WHERE id=?1",[&work],|r|Ok((r.get(0)?,r.get(1)?))).map_err(error::sqlite_error)?;

            if state=="running" && active.as_deref()==Some(&turn) {tx.commit().map_err(error::sqlite_error)?;return Ok(true)}
            if state!="idle" {return Err(DatabaseError::Conflict.into())}

            tx.execute("UPDATE agent_work_items SET dispatch_state='running',active_turn_id=?2,status='open',next_check_at_micros=NULL,
                updated_at_micros=max(updated_at_micros,?3) WHERE id=?1",rusqlite::params![work,turn,crate::unix_micros()?]).map_err(error::sqlite_error)?;
            tx.commit().map_err(error::sqlite_error)?;

            Ok(true)
        }).await
	}
}
