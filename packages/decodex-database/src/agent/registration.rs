//! Adopt a native conversation and retain its original Agent for its lifetime.
use rusqlite::{Connection, OptionalExtension as _, Transaction, TransactionBehavior};
use serde_json::Value;

use crate::{
	DatabaseError, EnqueueAgentEvent, SqliteStore, StoreError,
	agent::{self, AgentWorkItem, deletion},
	agent_process,
	assistant::{chats, review, review::Review},
	error, works,
};
use decodex_core::work::{AgentThreadCommand, ReplyVerdict, ThreadRegistration};

const STALE_INSTRUCTION: &str =
	"Work assignment changed before delivery. A current instruction is required.";

impl SqliteStore {
	/// Commit a conversation command and its receipt under the caller's current Agent turn.
	pub async fn apply_agent_thread_command(
		&self,
		agent: String,
		turn: String,
		command_id: String,
		command: AgentThreadCommand,
	) -> Result<(), StoreError> {
		agent::bounded(&command_id, 512)?;

		// A different client command ID must not permit a second verdict or send.
		let command_id = match &command {
			AgentThreadCommand::ReviewReply { receipt_id, .. } =>
				serde_json::json!(["assistant_review", receipt_id]).to_string(),
			_ => command_id,
		};
		let json = serde_json::to_string(&command)
			.map_err(|_| StoreError::InvalidInput("invalid conversation command"))?;

		self.run(move |c| {
			let tx = c.transaction_with_behavior(TransactionBehavior::Immediate).map_err(crate::error::sqlite_error)?;

			if works::command_applied(&tx, &agent, &command_id, &json)? { return Ok(()); }

			let live: bool = tx.query_row("SELECT EXISTS(SELECT 1 FROM agents a JOIN agent_work_items w ON w.id=a.id WHERE a.id=?1 AND w.dispatch_state='running' AND w.active_turn_id=?2)",rusqlite::params![agent,turn],|r|r.get(0)).map_err(crate::error::sqlite_error)?;

			if !live { return Err(DatabaseError::Conflict.into()); }

			let message = match command {
				AgentThreadCommand::MessageThread { thread_id, text, work, expected_revision, criteria, decision_quote } => {
					agent::bounded(&text, 65_536)?;

					let mut payload = serde_json::json!({"threadId":thread_id,"work":work,"text":text});
					let target = if let Some(expected) = expected_revision {
						let chat = chats::current(&tx, &agent, &turn, Some(&thread_id))?
							.remove(&thread_id)
							.filter(|chat| work.is_none() && chat.revision.as_ref()==Some(&expected))
							.ok_or(StoreError::InvalidInput("Chat changed or cannot accept a follow-up. Check recent chats again."))?;
						// Only a complete verbatim reply can carry user_reply provenance.
						let verbatim = tx.query_row("SELECT json_extract(payload,'$.text') IS ?2 FROM agent_inbox_events WHERE id=?1",
							rusqlite::params![chat.request_id,text],|r|r.get::<_,bool>(0)).map_err(error::sqlite_error)?;

						payload["assistantOrigin"] = serde_json::json!(if verbatim { "user_reply" } else { "follow_up" });
						payload["projectId"] = serde_json::json!(chat.project_id);

						if let Some(quote) = &decision_quote {
							review::verify_quote(&tx, &agent, chat.request_id, quote)?;
						}
						if let Some(criteria) = criteria {
							let mut scope = Review::new(criteria, chat.request_id)?;

							scope.decision_quote = decision_quote;
							payload["review"] = serde_json::json!(scope);
						} else if let Some(quote) = decision_quote {
							payload["decisionQuote"] = serde_json::json!(quote);
						}

						chat.work_id
					} else {
						if criteria.is_some() || decision_quote.is_some() {
							return Err(StoreError::InvalidInput("Review requires a direct request and the current chat revision."));
						}

						if let Some(scope) = &work {
							let work = works::owner(&tx, &scope.work_id, &agent, &scope.requirements_id)?;

							works::active(&work)?;
						}

						tx.query_row("SELECT w.id FROM agent_managed_conversations m JOIN agent_work_items w ON w.id=m.conversation_id WHERE m.agent_id=?1 AND w.codex_thread_id=?2",rusqlite::params![agent,thread_id],|r|r.get(0)).optional().map_err(error::sqlite_error)?.ok_or(DatabaseError::Conflict)?
					};

					Some((target,payload))
				},
				AgentThreadCommand::AmendReview { thread_id, instruction_id, criteria, decision_quote, cancel } => {
					let chat = chats::current(&tx, &agent, &turn, Some(&thread_id))?
						.remove(&thread_id).ok_or(DatabaseError::Conflict)?;

					review::amend(&tx, &agent, chat, instruction_id, criteria, decision_quote, cancel)?;

					None
				},
				AgentThreadCommand::ReviewReply {receipt_id,verdict,reason} => {
					agent::bounded(&reason,4_096)?;

					let reply = review::reply(&tx,&agent,receipt_id,Some(&turn))?.ok_or(DatabaseError::Conflict)?;
					let review = reply.review.ok_or(StoreError::InvalidInput("The reply is no longer eligible for assessment."))?;

					if verdict == ReplyVerdict::Repair {
						if decodex_core::contains_credential_material(&reason) {
							return Err(StoreError::InvalidInput("Omit credentials from the correction."));
						}

						Some((reply.work,serde_json::json!({"threadId":reply.thread_id,"projectId":reply.project_id,"text":reason,
							"assistantOrigin":"repair","reviewOf":receipt_id,"review":review.repair(reply.result)?})))
					} else {
						None
					}
				},
			};

			if let Some((target,mut payload)) = message {
				payload["source"] = Value::String("agent".into());
				payload["agentId"] = serde_json::json!(agent);
				payload["turnId"] = serde_json::json!(turn);
				payload["commandId"] = serde_json::json!(command_id);

				super::insert_event(&tx, EnqueueAgentEvent{
					work_item_id:target, source_event_id:serde_json::json!(["managed_thread_message",agent,command_id]).to_string(), event_kind:"work_instruction".into(),
					payload:payload.to_string()
				},false)?;
			}

			tx.execute("INSERT INTO work_commands(id,agent_id,command_json) VALUES(?1,?2,?3)",rusqlite::params![command_id,agent,json]).map_err(crate::error::sqlite_error)?;
			tx.commit().map_err(crate::error::sqlite_error)?;

			Ok(())
		}).await
	}

	/// Match a recorded instruction and its acknowledged receiving turn.
	pub async fn managed_work_turn(
		&self,
		agent: String,
		thread: String,
		turn: String,
		work: String,
		revision: String,
	) -> Result<bool, StoreError> {
		self.run(move |c| {
			c.query_row("SELECT EXISTS(
				SELECT 1 FROM agent_inbox_events e JOIN work_commands cmd ON cmd.id=json_extract(e.payload,'$.commandId')
				WHERE e.event_kind='work_instruction' AND e.delivery_work_item_id=e.work_item_id
				AND e.delivered_turn_id=?3 AND e.disposition='resolved' AND cmd.agent_id=?1
				AND e.source_event_id=json_array('managed_thread_message',cmd.agent_id,cmd.id)
				AND json_extract(cmd.command_json,'$.operation')='message_thread'
				AND json_extract(cmd.command_json,'$.thread_id')=?2
				AND json_extract(cmd.command_json,'$.work.work_id')=?4
				AND json_extract(cmd.command_json,'$.work.requirements_id')=?5)",
				rusqlite::params![agent,thread,turn,work,revision], |row| row.get(0),
			).map_err(|error| error::sqlite_error(error).into())
		}).await
	}

	/// Register exactly the native thread admitted by the caller. Never starts a turn.
	pub async fn register_native_thread(
		&self,
		thread: String,
		title: String,
		relation: ThreadRegistration,
	) -> Result<AgentWorkItem, StoreError> {
		self.register_native_thread_with_settings(thread, title, relation, None).await
	}

	/// Commit the first connection settings in the same transaction as adoption.
	pub async fn register_native_thread_with_settings(
		&self,
		thread: String,
		title: String,
		relation: ThreadRegistration,
		root_settings: Option<String>,
	) -> Result<AgentWorkItem, StoreError> {
		self.run(move |connection| {
			let tx = connection
				.transaction_with_behavior(TransactionBehavior::Immediate)
				.map_err(crate::error::sqlite_error)?;
			let result = register(&tx, &thread, &title, relation)?;

			if let Some(settings) = root_settings {
				agent_process::save_root_settings(&tx, &result.id, &settings)?;
			}

			tx.commit().map_err(crate::error::sqlite_error)?;

			Ok(result)
		})
		.await
	}

	/// Additional conversations managed by the Agent, excluding its own primary conversation.
	pub async fn managed_conversation_ids(
		&self,
		agent_id: String,
	) -> Result<Vec<String>, StoreError> {
		self.run(move |connection| {
			connection.prepare("SELECT conversation_id FROM agent_managed_conversations WHERE agent_id=?1 ORDER BY conversation_id")
				.map_err(crate::error::sqlite_error)?.query_map([agent_id], |row| row.get(0)).map_err(crate::error::sqlite_error)?
				.collect::<Result<Vec<_>, _>>().map_err(|error| error::sqlite_error(error).into())
		}).await
	}

	/// Read the current assignments and their delivery state together. A manager
	/// can see that input is pending without receiving the request or its answer.
	pub async fn managed_conversation_activity(
		&self,
		agent: String,
	) -> Result<Vec<Value>, StoreError> {
		self.run(move |c| {
			let mut statement = c.prepare(
				"SELECT w.id, w.codex_thread_id, w.title, w.status, w.dispatch_state,
				    EXISTS(SELECT 1 FROM agent_inbox_events e WHERE e.work_item_id=w.id
				        AND e.disposition IS NULL AND e.delivered_turn_id IS NULL
				        AND e.event_kind IN ('work_instruction','user_message','async_question_answer')),
				    EXISTS(SELECT 1 FROM agent_inbox_events e WHERE e.work_item_id=w.id
				        AND e.disposition IS NULL
				        AND e.event_kind IN ('permission_pending','user_input_pending','server_request_pending'))
				FROM agent_managed_conversations m JOIN agent_work_items w ON w.id=m.conversation_id
				WHERE m.agent_id=?1 ORDER BY w.updated_at_micros DESC,w.id"
			).map_err(error::sqlite_error)?;

			statement.query_map([agent], |r| Ok(serde_json::json!({
				"id":r.get::<_,String>(0)?, "threadId":r.get::<_,Option<String>>(1)?,
				"title":r.get::<_,String>(2)?, "status":r.get::<_,String>(3)?,
				"dispatch":r.get::<_,String>(4)?, "inputQueued":r.get::<_,bool>(5)?,
				"requestPending":r.get::<_,bool>(6)?
			}))).map_err(error::sqlite_error)?.collect::<Result<Vec<_>,_>>().map_err(|e| error::sqlite_error(e).into())
		}).await
	}
}

/// Retire positively unsent instructions when the Work changes, or before the recipient claims
/// input.
pub(crate) fn retire_stale_instructions(
	db: &Connection,
	work: Option<&str>,
	conversation: Option<&str>,
) -> Result<(), StoreError> {
	db.execute(
		"UPDATE agent_inbox_events AS e SET disposition='resolved',disposition_note=?3,
		 disposed_at_micros=max(created_at_micros,?4)
		 WHERE e.disposition IS NULL AND e.delivered_turn_id IS NULL AND e.event_kind='work_instruction'
		 AND (?2 IS NULL OR e.work_item_id=?2)
		 AND json_valid(e.payload) AND json_type(e.payload,'$.work')='object'
		 AND (?1 IS NULL OR json_extract(e.payload,'$.work.work_id')=?1)
		 AND NOT EXISTS (
		   SELECT 1 FROM works w
		   JOIN agent_managed_conversations m ON m.agent_id=w.owner_agent_id AND m.conversation_id=e.work_item_id
		   WHERE w.id=json_extract(e.payload,'$.work.work_id') AND w.owner_agent_id=json_extract(e.payload,'$.agentId')
		   AND w.requirements_id=json_extract(e.payload,'$.work.requirements_id') AND w.state='open' AND w.user_hold=0
		 )",
		rusqlite::params![work,conversation,STALE_INSTRUCTION,crate::unix_micros()?],
	).map_err(crate::error::sqlite_error)?;

	Ok(())
}

pub(super) fn batch_contains_stale_instruction(
	tx: &Transaction<'_>,
	conversation: &str,
	events: &[i64],
) -> Result<bool, StoreError> {
	if events.is_empty() {
		return Ok(false);
	}

	let ids = serde_json::json!(events).to_string();
	// A user can change the recipient after the Assistant has queued an answer.
	// Fence the actual send under the same transaction as the delivery claim.
	let retired=tx.execute(
        "UPDATE agent_inbox_events AS e SET disposition='resolved',disposition_note=?3,
         disposed_at_micros=max(created_at_micros,?4)
         WHERE e.id IN (SELECT value FROM json_each(?1)) AND e.work_item_id=?2
           AND e.disposition IS NULL AND e.delivered_turn_id IS NULL AND e.event_kind='work_instruction'
           AND json_valid(e.payload) AND json_type(e.payload,'$.assistantOrigin')='text'
           AND (EXISTS(SELECT 1 FROM agent_inbox_events n WHERE n.work_item_id=?2
                AND ((n.id>e.id AND n.event_kind IN ('user_message','async_question_answer','work_instruction','agent_turn_completed'))
                 OR n.event_kind IN ('thread_delete_requested','temporary_side_chat')
                 OR (n.disposition IS NULL AND n.event_kind IN ('permission_pending','user_input_pending','server_request_pending'))))
            OR EXISTS(SELECT 1 FROM works WHERE owner_agent_id=?2 AND user_hold=1)
            OR NOT EXISTS(SELECT 1 FROM agent_work_items w
                LEFT JOIN project_agents pa ON pa.agent_id=w.id LEFT JOIN projects p ON p.id=pa.project_id
                WHERE w.id=?2 AND w.codex_thread_id=json_extract(e.payload,'$.threadId')
                  AND (pa.agent_id IS NULL OR p.native_project_id IS NOT NULL)
                  AND p.native_project_id IS json_extract(e.payload,'$.projectId')))",
         rusqlite::params![ids,conversation,STALE_INSTRUCTION,crate::unix_micros()?],
    ).map_err(error::sqlite_error)?;

	if retired > 0 {
		return Ok(true);
	}

	// Ordinary user input and other event types do not need the managed Work check.
	let scoped: bool=tx.query_row("SELECT EXISTS(SELECT 1 FROM agent_inbox_events WHERE id IN (SELECT value FROM json_each(?1)) AND work_item_id=?2 AND event_kind='work_instruction' AND json_valid(payload) AND json_type(payload,'$.work')='object')", rusqlite::params![ids,conversation], |r| r.get(0)).map_err(crate::error::sqlite_error)?;

	if !scoped {
		return Ok(false);
	}

	retire_stale_instructions(tx, None, Some(conversation))?;

	tx.query_row("SELECT EXISTS(SELECT 1 FROM agent_inbox_events WHERE id IN (SELECT value FROM json_each(?1)) AND work_item_id=?2 AND disposition_note=?3 AND delivered_turn_id IS NULL)", rusqlite::params![ids,conversation,STALE_INSTRUCTION], |r| r.get(0)).map_err(|e|error::sqlite_error(e).into())
}

fn register(
	tx: &Transaction<'_>,
	thread: &str,
	title: &str,
	relation: ThreadRegistration,
) -> Result<AgentWorkItem, StoreError> {
	agent::bounded(thread, 512)?;
	agent::bounded(title, 1_024)?;

	if deletion::pending(tx, thread)? || deletion::deleted(tx, thread)? {
		return Err(StoreError::InvalidInput(
			"This conversation is being deleted or has been deleted.",
		));
	}

	let existing: Option<String> = tx
		.query_row("SELECT id FROM agent_work_items WHERE codex_thread_id=?1", [&thread], |row| {
			row.get(0)
		})
		.optional()
		.map_err(crate::error::sqlite_error)?;

	if let Some(id) = existing {
		let same = match &relation {
			ThreadRegistration::Promote {} => agent::is_agent(tx, &id)?,
			ThreadRegistration::Assign { agent_id } => tx.query_row(
				"SELECT EXISTS(SELECT 1 FROM agent_managed_conversations WHERE conversation_id=?1 AND agent_id=?2)",
				rusqlite::params![id, agent_id], |row| row.get(0),
			).map_err(crate::error::sqlite_error)?,
		};

		return if same { agent::read_work(tx, &id) } else { Err(DatabaseError::Conflict.into()) };
	}

	let reserved: bool = tx
		.query_row(
			"SELECT EXISTS(SELECT 1 FROM agent_thread_revisions WHERE old_thread_id=?1
		 UNION ALL SELECT 1 FROM runtime_sessions WHERE codex_thread_id=?1
		 UNION ALL SELECT 1 FROM agent_slots WHERE thread_id=?1 AND agent_key<>work_id
		 UNION ALL SELECT 1 FROM agent_closed_native_threads WHERE thread_id=?1
		 UNION ALL SELECT 1 FROM native_work_contributions WHERE child_thread_id=?1)",
			[&thread],
			|row| row.get(0),
		)
		.map_err(crate::error::sqlite_error)?;

	if reserved || agent::work_exists(tx, thread)? {
		return Err(DatabaseError::Conflict.into());
	}

	tx.execute(
		"INSERT INTO agent_work_items(id,codex_thread_id,kind,title,instructions,status,created_at_micros,updated_at_micros)
		 VALUES(?1,?1,'goal',?2,'Continue this conversation.','open',?3,?3)",
		rusqlite::params![thread, title, crate::unix_micros()?],
	).map_err(crate::error::sqlite_error)?;

	match relation {
		ThreadRegistration::Assign { agent_id } => {
			let available: bool = tx.query_row(
				"SELECT EXISTS(SELECT 1 FROM agents a JOIN agent_work_items w ON w.id=a.id
				 WHERE a.id=?1 AND NOT EXISTS(SELECT 1 FROM agent_inbox_events e WHERE e.work_item_id=a.id AND e.event_kind='thread_delete_requested')
				 AND NOT EXISTS(SELECT 1 FROM runtime_command_receipts r WHERE r.operation='native_thread_deleted' AND json_extract(r.response_json,'$.threadId')=w.codex_thread_id))",
				[&agent_id], |row| row.get(0),
			).map_err(crate::error::sqlite_error)?;

			if !available {
				return Err(DatabaseError::NotFound.into());
			}

			tx.execute(
				"INSERT INTO agent_managed_conversations(conversation_id,agent_id) VALUES(?1,?2)",
				rusqlite::params![thread, agent_id],
			)
			.map_err(crate::error::sqlite_error)?;
		},
		ThreadRegistration::Promote {} => super::insert_agent(tx, thread, true, false)?,
	}

	agent::read_work(tx, thread)
}
