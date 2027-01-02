//! Assistant records reuse the indexed Inbox journal. Native actions have separate receipts.
pub(crate) mod chats;
pub(crate) mod grok;
pub(crate) mod review;

mod speed;

use std::collections::{BTreeMap, HashSet};

use rusqlite::{Connection, OptionalExtension as _, Transaction, TransactionBehavior};
use serde::de::DeserializeOwned;
use serde_json::Value;

use crate::{
	DatabaseError, EnqueueAgentEvent, SqliteStore, StoreError, agent,
	agent_schedule::{self, ASSISTANT_KIND},
	error,
};
use decodex_core::assistant::{
	AgentTeam, AssistantCommand, AssistantSettings, AssistantState, MemoryImportStatus,
	RagflowConnection,
};
use speed::{MANUAL_KIND, POLICY_ID, POLICY_KIND};

impl SqliteStore {
	pub async fn assistant_identity(&self, actor: String) -> Result<Option<String>, StoreError> {
		self.run(move |c| identity(c, &actor)).await
	}

	pub async fn assistant_state(&self) -> Result<AssistantState, StoreError> {
		self.run(|c| {
			let owner=c.query_row("SELECT id FROM agents WHERE assistant=1",[],|r|r.get::<_,String>(0)).optional().map_err(error::sqlite_error)?;
			let Some(owner)=owner else {return Ok(AssistantState::default());};
			let conversation_ids = conversations(c,&owner)?;
			let mut conversation_history = BTreeMap::<String,Vec<String>>::new();
			let mut revisions = c.prepare_cached("SELECT work_id,old_thread_id FROM agent_thread_revisions
				WHERE work_id IN (SELECT value FROM json_each(?1)) ORDER BY created_at_micros DESC,rowid DESC").map_err(error::sqlite_error)?;
			let ids = serde_json::json!(conversation_ids).to_string();
			let mut rows = revisions.query([&ids]).map_err(error::sqlite_error)?;

			while let Some(row) = rows.next().map_err(error::sqlite_error)? {
				conversation_history.entry(row.get(0).map_err(error::sqlite_error)?)
					.or_default().push(row.get(1).map_err(error::sqlite_error)?);
			}

			let pending=c.query_row("SELECT EXISTS(SELECT 1 FROM agent_work_items w WHERE w.id IN (SELECT value FROM json_each(?1))
				AND EXISTS(SELECT 1 FROM agent_inbox_events e WHERE e.source_event_id=json_array('assistant_internal_context',w.id,w.codex_thread_id)))",
				[&ids],|r|r.get(0)).map_err(error::sqlite_error)?;
			let mut wakes = Vec::new();

			for chat in agent_schedule::owners(c,ASSISTANT_KIND)? {
				if conversation_ids.contains(&chat) {
					wakes.append(&mut records(c,&chat,ASSISTANT_KIND)?);
				}
			}

			let memory_status=memory_import_status(c,&owner)?;

			Ok(AssistantState {
				settings: settings(c, &owner)?,
				teams: records(c, &owner, "assistant_internal_team")?,
				conversation_ids, conversation_history, wakes,
				pending_grok_threads: grok::pending_threads(c, &ids)?,
				context_pending: pending,
				memory_status,
				speed_policy: speed::policy(c, &owner)?,
				manual_speed_agents: speed::manual_agents(c, &owner)?,
				temporary_side_chat_ids: speed::temporary_side_chat_ids(c)?,
				agent_id: Some(owner),
			})
		}).await
	}

	pub async fn assistant_settings(
		&self,
		owner: String,
	) -> Result<Option<AssistantSettings>, StoreError> {
		self.run(move |c| identity(c, &owner)?.map(|id| settings(c, &id)).transpose()).await
	}

	/// Save application state only. Persistent creation is handled by the conversation owner.
	pub async fn apply_assistant_command(
		&self,
		owner: String,
		key: String,
		command: AssistantCommand,
		user: bool,
	) -> Result<(), StoreError> {
		bounded(&key, 512)?;

		self.run(move |c| {
			let tx = c
				.transaction_with_behavior(TransactionBehavior::Immediate)
				.map_err(error::sqlite_error)?;
			let actor = owner;
			let owner = identity(&tx, &actor)?.ok_or_else(invalid)?;

			if !user
				&& matches!(
					&command,
					AssistantCommand::ConfigureSpeedDelegation { .. }
						| AssistantCommand::UndoManagedSpeed { .. }
						| AssistantCommand::SetManualSpeed { .. }
				) {
				return Err(invalid());
			}

			let receipt = serde_json::json!(["assistant_internal_command", actor, key]).to_string();
			let encoded = serde_json::json!({"id":key,"command":command});
			let prior = tx
				.query_row(
					"SELECT payload FROM agent_inbox_events WHERE source_event_id=?1",
					[&receipt],
					|r| r.get::<_, String>(0),
				)
				.optional()
				.map_err(error::sqlite_error)?;

			if let Some(prior) = prior {
				return if decode::<Value>(prior)? == encoded {
					Ok(())
				} else {
					Err(StoreError::IdempotencyConflict)
				};
			}

			let (kind, id, value) =
				assistant_change(&tx, &owner, &actor, &receipt, &command, user)?;
			let refresh = match &command {
				AssistantCommand::Configure { settings: next } => {
					let current = settings(&tx, &owner)?;

					next.mandate != current.mandate || next.ragflow != current.ragflow
				},
				AssistantCommand::SetMandate { .. } =>
					value["mandate"] != settings(&tx, &owner)?.mandate,
				_ => false,
			};

			if refresh {
				for chat in conversations(&tx, &owner)? {
					if chat != owner && agent::read_work(&tx, &chat)?.codex_thread_id.is_none() {
						continue;
					}

					record(
						&tx,
						&chat,
						&format!("{receipt}:refresh:{chat}"),
						"assistant_internal_refresh",
						serde_json::json!({"id":"refresh","value":true}),
					)?;
				}
			}

			let key = format!("{receipt}:state");

			if kind == ASSISTANT_KIND {
				let mut target = actor.clone();

				for chat in conversations(&tx, &owner)? {
					if chat != actor
						&& current(&tx, &chat, kind, &id)?.is_some_and(|v| !v["value"].is_null())
					{
						if !value.is_null() {
							return Err(StoreError::InvalidInput("Wake belongs to another chat"));
						}

						target = chat;

						break;
					}
				}

				agent_schedule::save(&tx, &target, &key, kind, &id, value)?;
			} else {
				let target = if matches!(command, AssistantCommand::RefreshContext) {
					&actor
				} else {
					&owner
				};

				record(&tx, target, &key, kind, serde_json::json!({"id":id,"value":value}))?;
			}

			record(&tx, &actor, &receipt, "assistant_internal_command", encoded)?;

			tx.commit().map_err(error::sqlite_error)?;

			Ok(())
		})
		.await
	}

	/// Claim due occurrences and queue their stable Agent-owned evidence in one transaction.
	pub async fn enqueue_scheduled_agent_wakes(&self, now: i64) -> Result<(), StoreError> {
		self.run(move |c| {
			let tx = c
				.transaction_with_behavior(TransactionBehavior::Immediate)
				.map_err(error::sqlite_error)?;

			agent_schedule::enqueue_due(&tx, now)?;

			tx.commit().map_err(error::sqlite_error)?;

			Ok(())
		})
		.await
	}

	/// The durable creation receipt is retained before naming, settings or history reads.
	pub async fn assistant_context_receipt(
		&self,
		work: String,
		old: String,
	) -> Result<Option<Value>, StoreError> {
		self.run(move|c| c.query_row("SELECT json_set(e.payload,'$.newThreadId',json_extract(a.payload,'$.newThreadId')) FROM agent_inbox_events e LEFT JOIN agent_inbox_events a ON a.source_event_id=json_array('assistant_internal_context_ack',?1,?2) WHERE e.source_event_id=json_array('assistant_internal_context',?1,?2)",rusqlite::params![work,old],|r|r.get::<_,String>(0)).optional().map_err(error::sqlite_error)?.map(decode).transpose()).await
	}

	pub async fn reserve_assistant_context(
		&self,
		work: String,
		old: String,
		bootstrap: Value,
	) -> Result<bool, StoreError> {
		self.run(move|c| {
			let tx=c.transaction_with_behavior(TransactionBehavior::Immediate).map_err(error::sqlite_error)?;

			require_assistant(&tx,&work)?;

			let idle=tx.query_row("SELECT EXISTS(SELECT 1 FROM agent_work_items WHERE id=?1 AND codex_thread_id=?2 AND dispatch_state='idle' AND active_turn_id IS NULL) AND NOT EXISTS(SELECT 1 FROM agent_voice_calls WHERE work_id=?1 AND closed_at_micros IS NULL) AND NOT EXISTS(SELECT 1 FROM agent_capacity_retries WHERE work_item_id=?1 AND state IN('pending','claimed')) AND NOT EXISTS(SELECT 1 FROM agent_inbox_events WHERE work_item_id=?1 AND disposition IS NULL AND event_kind IN('permission_pending','user_input_pending','server_request_pending','async_question_answer','steer_pending')) AND NOT EXISTS(SELECT 1 FROM agent_inbox_events WHERE work_item_id=?1 AND disposition IS NULL AND delivered_turn_id='')",rusqlite::params![work,old],|r|r.get::<_,bool>(0)).map_err(error::sqlite_error)?;

			if !idle {return Ok(false);}

			let key=serde_json::json!(["assistant_internal_context",work,old]).to_string();

			if tx.query_row("SELECT EXISTS(SELECT 1 FROM agent_inbox_events WHERE source_event_id=?1)",[&key],|r|r.get::<_,bool>(0)).map_err(error::sqlite_error)? {return Err(DatabaseError::Conflict.into());}

			record(&tx,&work,&key,"assistant_internal_context",serde_json::json!({"oldThreadId":old,"newThreadId":null,"bootstrap":bootstrap}))?;

			tx.commit().map_err(error::sqlite_error)?;Ok(true)
		}).await
	}

	pub async fn acknowledge_assistant_context(
		&self,
		work: String,
		old: String,
		new: String,
	) -> Result<(), StoreError> {
		self.run(move|c| {
            let tx=c.transaction().map_err(error::sqlite_error)?;

            if !tx.query_row("SELECT EXISTS(SELECT 1 FROM agent_inbox_events WHERE source_event_id=json_array('assistant_internal_context',?1,?2))",rusqlite::params![work,old],|r|r.get::<_,bool>(0)).map_err(error::sqlite_error)? {return Err(invalid());}

            record(&tx,&work,&serde_json::json!(["assistant_internal_context_ack",work,old]).to_string(),"assistant_internal_context_ack",serde_json::json!({"newThreadId":new}))?;

            tx.commit().map_err(error::sqlite_error)?;Ok(())
        }).await
	}

	pub async fn activate_assistant_context(
		&self,
		work: String,
		old: String,
		new: String,
	) -> Result<(), StoreError> {
		self.run(move|c| {
			let tx=c.transaction_with_behavior(TransactionBehavior::Immediate).map_err(error::sqlite_error)?;
			let receipt=tx.query_row("SELECT EXISTS(SELECT 1 FROM agent_inbox_events WHERE source_event_id=json_array('assistant_internal_context_ack',?1,?2) AND json_extract(payload,'$.newThreadId')=?3)",rusqlite::params![work,old,new],|r|r.get::<_,bool>(0)).map_err(error::sqlite_error)?;

			if !receipt {return Err(invalid());}

			let now=crate::unix_micros()?;
			let n=tx.execute("UPDATE agent_work_items SET codex_thread_id=?3,updated_at_micros=?4 WHERE id=?1 AND codex_thread_id=?2 AND dispatch_state='idle' AND active_turn_id IS NULL",rusqlite::params![work,old,new,now]).map_err(error::sqlite_error)?;

			if n!=1 {return Err(DatabaseError::Conflict.into());}

			tx.execute("INSERT INTO agent_thread_revisions(work_id,old_thread_id,new_thread_id,created_at_micros) VALUES(?1,?2,?3,?4)",rusqlite::params![work,old,new,now]).map_err(error::sqlite_error)?;

			record(&tx,&work,&serde_json::json!(["assistant_refresh_done",work,new]).to_string(),"assistant_internal_refresh",serde_json::json!({"id":"refresh","value":false}))?;

			tx.commit().map_err(error::sqlite_error)?;Ok(())
		}).await
	}

	pub async fn assistant_refresh_due(
		&self,
		work: String,
		thread: String,
		turns: u32,
	) -> Result<bool, StoreError> {
		self.run(move|c| {
			let requested=current(c,&work,"assistant_internal_refresh","refresh")?.is_some_and(|v|v["value"]==true);
			let count=c.query_row("SELECT count(*) FROM agent_inbox_events WHERE work_item_id=?1 AND event_kind IN('agent_turn_completed','worker_turn_completed') AND json_extract(payload,'$.terminal.threadId')=?2",rusqlite::params![work,thread],|r|r.get::<_,u32>(0)).map_err(error::sqlite_error)?;
			let pressure=c.query_row("SELECT coalesce(json_extract(usage_json,'$.context_tokens')*5>=json_extract(usage_json,'$.context_window')*4,0) FROM agent_usage WHERE work_id=?1 AND thread_id=?2",rusqlite::params![work,thread],|r|r.get::<_,bool>(0)).optional().map_err(error::sqlite_error)?.unwrap_or(false);

			Ok(requested || (turns>0 && (count>=turns || pressure)))
		}).await
	}

	pub async fn save_assistant_bootstrap(
		&self,
		work: String,
		thread: String,
		bootstrap: Value,
	) -> Result<(), StoreError> {
		self.run(move |c| {
			let tx = c.transaction().map_err(error::sqlite_error)?;

			record(
				&tx,
				&work,
				&serde_json::json!(["assistant_internal_bootstrap", work, thread]).to_string(),
				"assistant_internal_bootstrap",
				bootstrap,
			)?;

			tx.commit().map_err(error::sqlite_error)?;

			Ok(())
		})
		.await
	}

	pub async fn assistant_external_memory_context(
		&self,
		work: String,
		thread: String,
	) -> Result<bool, StoreError> {
		self.run(move|c| c.query_row("SELECT coalesce(json_extract(payload,'$.externalMemory'),0) FROM agent_inbox_events WHERE source_event_id=json_array('assistant_internal_bootstrap',?1,?2)",rusqlite::params![work,thread],|r|r.get(0)).optional().map(|v|v.unwrap_or(false)).map_err(|e|error::sqlite_error(e).into())).await
	}

	pub async fn assistant_bootstrap(
		&self,
		work: String,
		thread: String,
	) -> Result<Option<Value>, StoreError> {
		self.run(move|c|c.query_row("SELECT payload FROM agent_inbox_events WHERE source_event_id=json_array('assistant_internal_bootstrap',?1,?2) AND NOT EXISTS(SELECT 1 FROM agent_inbox_events WHERE source_event_id=json_array('assistant_internal_bootstrap_sent',?1,?2))",rusqlite::params![work,thread],|r|r.get::<_,String>(0)).optional().map_err(error::sqlite_error)?.map(decode).transpose()).await
	}

	pub async fn mark_assistant_bootstrap_sent(
		&self,
		work: String,
		thread: String,
	) -> Result<(), StoreError> {
		self.run(move |c| {
			let tx = c.transaction().map_err(error::sqlite_error)?;

			record(
				&tx,
				&work,
				&serde_json::json!(["assistant_internal_bootstrap_sent", work, thread]).to_string(),
				"assistant_internal_bootstrap_sent",
				serde_json::json!({"threadId":thread}),
			)?;

			tx.commit().map_err(error::sqlite_error)?;

			Ok(())
		})
		.await
	}

	pub async fn reserve_assistant_memory(
		&self,
		owner: String,
		key: String,
		request: Value,
	) -> Result<bool, StoreError> {
		self.run(move |c| {
			let tx = c
				.transaction_with_behavior(TransactionBehavior::Immediate)
				.map_err(error::sqlite_error)?;

			require_assistant(&tx, &owner)?;

			let source = serde_json::json!(["assistant_internal_memory", owner, key]).to_string();

			if let Some(saved) = tx
				.query_row(
					"SELECT payload FROM agent_inbox_events WHERE source_event_id=?1",
					[&source],
					|r| r.get::<_, String>(0),
				)
				.optional()
				.map_err(error::sqlite_error)?
			{
				if decode::<Value>(saved)?["request"] != request {
					return Err(StoreError::IdempotencyConflict);
				}

				return Ok(false);
			}

			record(
				&tx,
				&owner,
				&source,
				"assistant_internal_memory",
				serde_json::json!({"request":request,"state":"unknown"}),
			)?;

			tx.commit().map_err(error::sqlite_error)?;

			Ok(true)
		})
		.await
	}

	pub async fn acknowledge_assistant_memory(
		&self,
		owner: String,
		key: String,
		state: String,
	) -> Result<(), StoreError> {
		self.run(move |c| {
			let tx = c.transaction().map_err(error::sqlite_error)?;

			record(
				&tx,
				&owner,
				&serde_json::json!(["assistant_internal_memory_result", owner, key]).to_string(),
				"assistant_internal_memory_result",
				serde_json::json!({"state":state}),
			)?;

			tx.commit().map_err(error::sqlite_error)?;

			Ok(())
		})
		.await
	}

	pub async fn assistant_memory_receipts(&self, owner: String) -> Result<Vec<Value>, StoreError> {
		self.run(move|c|c.prepare("SELECT json_set(e.payload,'$.state',coalesce(json_extract(r.payload,'$.state'),'unknown')) FROM agent_inbox_events e LEFT JOIN agent_inbox_events r ON r.source_event_id=json_array('assistant_internal_memory_result',e.work_item_id,json_extract(e.source_event_id,'$[2]')) WHERE e.work_item_id=?1 AND e.event_kind='assistant_internal_memory' ORDER BY e.id DESC LIMIT 20").map_err(error::sqlite_error)?.query_map([owner],|r|r.get::<_,String>(0)).map_err(error::sqlite_error)?.collect::<Result<Vec<_>,_>>().map_err(error::sqlite_error)?.into_iter().map(decode).collect()).await
	}

	pub async fn assistant_export_turn(
		&self,
		owner: String,
		memory: String,
	) -> Result<Option<(String, String)>, StoreError> {
		// Match receipt fields: the operation key is a serialized JSON string, not a nested array.
		self.run(move|c| {
			let ids=serde_json::json!(conversations(c,&owner)?).to_string();

			c.query_row(
				"SELECT json_extract(e.payload,'$.terminal.threadId'),json_extract(e.payload,'$.terminal.turn.id')
				FROM agent_inbox_events e
				JOIN agent_inbox_events b ON b.source_event_id=json_array('assistant_internal_bootstrap',e.work_item_id,json_extract(e.payload,'$.terminal.threadId'))
				WHERE e.work_item_id IN (SELECT value FROM json_each(?3))
				AND e.event_kind='agent_turn_completed' AND json_extract(e.payload,'$.terminal.turn.status')='completed'
				AND json_extract(b.payload,'$.externalMemory')=1
				AND e.id>(SELECT max(id) FROM agent_inbox_events WHERE work_item_id=?1 AND event_kind='assistant_internal_export_boundary')
				AND NOT EXISTS(SELECT 1 FROM agent_inbox_events m WHERE m.work_item_id=?1 AND m.event_kind='assistant_internal_memory'
					AND json_extract(m.payload,'$.request.operation')='export' AND json_extract(m.payload,'$.request.memoryId')=?2
					AND json_extract(m.payload,'$.request.threadId')=json_extract(e.payload,'$.terminal.threadId')
					AND json_extract(m.payload,'$.request.turnId')=json_extract(e.payload,'$.terminal.turn.id'))
				AND NOT EXISTS(SELECT 1 FROM agent_inbox_events m JOIN agent_inbox_events a ON a.id=json_extract(m.payload,'$.request.authorityEventId')
					WHERE m.work_item_id=e.work_item_id AND m.event_kind='assistant_internal_memory' AND json_extract(m.payload,'$.request.memoryId')=?2
					AND json_extract(m.payload,'$.request.operation') IN('remember','forget') AND a.delivered_turn_id=json_extract(e.payload,'$.terminal.turn.id'))
				ORDER BY e.id LIMIT 1",rusqlite::params![owner,memory,ids],|r|Ok((r.get(0)?,r.get(1)?)))
				.optional().map_err(|e|error::sqlite_error(e).into())
		}).await
	}

	pub async fn assistant_verify_authority(
		&self,
		owner: String,
		event: i64,
	) -> Result<(), StoreError> {
		self.run(move |c| authority(c, &owner, event)).await
	}

	pub async fn assistant_context_metadata(
		&self,
		work: String,
		thread: String,
	) -> Result<Option<Value>, StoreError> {
		self.run(move|c|c.query_row("SELECT payload FROM agent_inbox_events WHERE source_event_id=json_array('assistant_internal_bootstrap',?1,?2)",rusqlite::params![work,thread],|r|r.get::<_,String>(0)).optional().map_err(error::sqlite_error)?.map(decode).transpose()).await
	}

	pub async fn previous_agent_context(
		&self,
		work: String,
		thread: String,
	) -> Result<Option<String>, StoreError> {
		self.run(move |c| {
			c.query_row(
				"SELECT old_thread_id FROM agent_thread_revisions WHERE work_id=?1 AND new_thread_id=?2",
				rusqlite::params![work, thread],
				|r| r.get(0),
			)
			.optional()
			.map_err(|e| error::sqlite_error(e).into())
		})
		.await
	}

	pub async fn assistant_memory_health(
		&self,
		owner: String,
		source: RagflowConnection,
		status: MemoryImportStatus,
	) -> Result<(), StoreError> {
		self.run(move |c| {
			let tx = c.transaction().map_err(error::sqlite_error)?;

			if settings(&tx, &owner)?.ragflow.as_ref() != Some(&source) {
				return Ok(());
			}
			if memory_import_status(&tx, &owner)? == Some(status) {
				return Ok(());
			}

			let previous: i64 = tx.query_row(
				"SELECT coalesce(max(id),0) FROM agent_inbox_events WHERE work_item_id=?1 AND event_kind='assistant_internal_memory_health'",
				[&owner], |r| r.get(0),
			).map_err(error::sqlite_error)?;

			record(&tx, &owner, &serde_json::json!(["assistant_internal_memory_health",owner,previous]).to_string(), "assistant_internal_memory_health", serde_json::json!({"id":"health","value":status}))?;

			tx.commit().map_err(error::sqlite_error)?;

			Ok(())
		}).await
	}
}

// Only a private setup receipt binds a new chat to the personal identity.
// An assigned chat, a title or an ordinary user event never grants this role.
pub(crate) fn identity(c: &Connection, actor: &str) -> Result<Option<String>, StoreError> {
	c.query_row(
		"SELECT a.id FROM agents a WHERE a.assistant=1 AND (a.id=?1 OR EXISTS (
		SELECT 1 FROM agent_inbox_events m WHERE m.source_event_id=json_array('assistant_chat',?1)
		AND m.event_kind='assistant_internal_chat' AND m.disposition='resolved'
		AND m.work_item_id=?1 AND json_extract(m.payload,'$.identity')=a.id))",
		[actor],
		|r| r.get(0),
	)
	.optional()
	.map_err(|e| error::sqlite_error(e).into())
}

pub(crate) fn conversations(c: &Connection, owner: &str) -> Result<Vec<String>, StoreError> {
	c.prepare_cached("WITH personal(id) AS (
		SELECT a.id FROM agents a WHERE a.id=?1 OR EXISTS(
			SELECT 1 FROM agent_inbox_events m WHERE m.source_event_id=json_array('assistant_chat',a.id)
			AND m.work_item_id=a.id AND m.event_kind='assistant_internal_chat' AND m.disposition='resolved'
			AND json_extract(m.payload,'$.identity')=?1))
		SELECT w.id FROM personal p JOIN agent_work_items w ON w.id=p.id
		WHERE NOT EXISTS (SELECT 1 FROM agent_inbox_events e WHERE e.work_item_id=w.id AND e.event_kind='thread_delete_requested')
		ORDER BY (SELECT max(id) FROM agent_inbox_events e WHERE e.work_item_id=w.id
		AND e.event_kind IN ('user_message','assistant_internal_chat')) DESC,w.created_at_micros DESC,w.id")
		.map_err(error::sqlite_error)?.query_map([owner],|r|r.get(0)).map_err(error::sqlite_error)?
		.collect::<Result<_,_>>().map_err(|e|error::sqlite_error(e).into())
}

pub(crate) fn empty_conversation(
	c: &Connection,
	owner: &str,
) -> Result<Option<String>, StoreError> {
	for chat in conversations(c, owner)? {
		if c.query_row("SELECT EXISTS(SELECT 1 FROM agent_work_items w WHERE w.id=?1
			AND w.codex_thread_id IS NULL AND w.dispatch_state='idle' AND w.status='wait'
			AND NOT EXISTS(SELECT 1 FROM agent_inbox_events e WHERE e.work_item_id=w.id
			AND (e.disposition IS NULL OR e.event_kind='user_message'))
			AND NOT EXISTS(SELECT 1 FROM agent_voice_calls v WHERE v.work_id=w.id AND v.closed_at_micros IS NULL))",
			[&chat], |r|r.get::<_,bool>(0)).map_err(error::sqlite_error)? {return Ok(Some(chat));}
	}

	Ok(None)
}

pub(crate) fn records<T>(c: &Connection, owner: &str, kind: &str) -> Result<Vec<T>, StoreError>
where
	T: DeserializeOwned,
{
	entries(c, owner, kind)?
		.into_iter()
		.map(|mut row| serde_json::from_value(row["value"].take()).map_err(|_| invalid()))
		.collect()
}

pub(crate) fn entries(c: &Connection, owner: &str, kind: &str) -> Result<Vec<Value>, StoreError> {
	c.prepare("SELECT payload FROM (
		SELECT id,payload,row_number() OVER(PARTITION BY json_extract(payload,'$.id') ORDER BY id DESC) AS latest_rank
		FROM agent_inbox_events WHERE work_item_id=?1 AND event_kind=?2
	) WHERE latest_rank=1 AND json_type(payload,'$.value')<>'null' ORDER BY id")
		.map_err(error::sqlite_error)?
		.query_map(rusqlite::params![owner,kind], |r| r.get::<_,String>(0))
		.map_err(error::sqlite_error)?
		.map(|s| decode(s.map_err(error::sqlite_error)?)).collect()
}

pub(crate) fn record(
	tx: &Transaction<'_>,
	owner: &str,
	key: &str,
	kind: &str,
	payload: Value,
) -> Result<(), StoreError> {
	agent::insert_event(
		tx,
		EnqueueAgentEvent {
			source_event_id: key.into(),
			work_item_id: owner.into(),
			event_kind: kind.into(),
			payload: payload.to_string(),
		},
		true,
	)?;

	Ok(())
}

pub(crate) fn require_assistant(c: &Connection, owner: &str) -> Result<(), StoreError> {
	if !is_assistant(c, owner)? {
		return Err(invalid());
	}

	Ok(())
}

pub(crate) fn cancel_wakes_on_archive(
	tx: &Transaction<'_>,
	owner: &str,
	thread: &str,
) -> Result<(), StoreError> {
	grok::cancel_on_archive(tx, owner, thread)?;

	agent_schedule::cancel_matching(tx, owner, None, thread)
}

pub(crate) fn authority(c: &Connection, owner: &str, event: i64) -> Result<(), StoreError> {
	let valid=c.query_row("SELECT EXISTS(SELECT 1 FROM agent_inbox_events WHERE id=?2 AND work_item_id=?1 AND event_kind IN('user_message','async_question_answer') AND delivered_turn_id IS NOT NULL AND delivered_turn_id<>'' AND (json_extract(payload,'$.source')='user' OR event_kind='async_question_answer'))",rusqlite::params![owner,event],|r|r.get::<_,bool>(0)).map_err(error::sqlite_error)?;

	if !valid {
		return Err(invalid());
	}

	Ok(())
}

pub(crate) fn settings(c: &Connection, owner: &str) -> Result<AssistantSettings, StoreError> {
	current(c, owner, "assistant_internal_settings", "settings")?
		.map(|v| serde_json::from_value(v["value"].clone()).map_err(|_| invalid()))
		.transpose()
		.map(|s| s.unwrap_or_default())
}

pub(crate) fn restore_configuration_after_deletion(
	tx: &Transaction<'_>,
	owner: &str,
	thread: &str,
	saved: &AssistantSettings,
) -> Result<(), StoreError> {
	let key = serde_json::json!(["assistant_deleted_configuration", owner, thread]).to_string();

	configure(tx, owner, &key, saved, true)?;

	record(
		tx,
		owner,
		&key,
		"assistant_internal_settings",
		serde_json::json!({"id":"settings","value":saved}),
	)
}

pub(crate) fn current(
	c: &Connection,
	owner: &str,
	kind: &str,
	id: &str,
) -> Result<Option<Value>, StoreError> {
	c.query_row("SELECT payload FROM agent_inbox_events WHERE work_item_id=?1 AND event_kind=?2 AND json_extract(payload,'$.id')=?3 ORDER BY id DESC LIMIT 1",rusqlite::params![owner,kind,id],|r|r.get::<_,String>(0)).optional().map_err(error::sqlite_error)?.map(decode).transpose()
}

fn assistant_change(
	tx: &Transaction<'_>,
	owner: &str,
	actor: &str,
	receipt: &str,
	command: &AssistantCommand,
	user: bool,
) -> Result<(&'static str, String, Value), StoreError> {
	Ok(match command {
		AssistantCommand::Configure { settings: s } => {
			configure(tx, owner, receipt, s, user)?;

			("assistant_internal_settings", "settings".to_owned(), serde_json::json!(s))
		},
		AssistantCommand::ConfigureSpeedDelegation { grant } => (
			POLICY_KIND,
			POLICY_ID.to_owned(),
			serde_json::json!(speed::configure(tx, grant.as_ref())?),
		),
		AssistantCommand::SetManagedSpeed { grant_revision, tier } => (
			POLICY_KIND,
			POLICY_ID.to_owned(),
			serde_json::json!(speed::select(tx, owner, grant_revision, *tier)?),
		),
		AssistantCommand::UndoManagedSpeed { grant_revision } => (
			POLICY_KIND,
			POLICY_ID.to_owned(),
			serde_json::json!(speed::undo(tx, owner, grant_revision)?),
		),
		AssistantCommand::SetManualSpeed { agent_id, enabled } => {
			speed::require_speed_agent(tx, agent_id)?;

			(MANUAL_KIND, agent_id.clone(), serde_json::json!(enabled.then_some(agent_id)))
		},
		AssistantCommand::SetMandate { text, replaces, authority_event_id } => {
			let mut s = settings(tx, owner)?;

			if !user {
				authority(tx, actor, *authority_event_id)?;

				if decodex_core::contains_credential_material(text) {
					return Err(invalid());
				}
			}
			if user && replaces.is_none() {
				bounded(text, 16_384)?;

				s.mandate = text.clone();
			} else {
				s.mandate = edit_instruction(&s.mandate, replaces.as_deref(), text)?;
			}

			("assistant_internal_settings", "settings".into(), serde_json::json!(s))
		},
		AssistantCommand::PutTeam { team } => {
			validate_team(tx, team)?;

			("assistant_internal_team", team.id.clone(), serde_json::json!(team))
		},
		AssistantCommand::RemoveTeam { team_id } =>
			("assistant_internal_team", team_id.clone(), Value::Null),
		AssistantCommand::Schedule { wake } => {
			if !user {
				authority(tx, actor, wake.authority_event_id)?;
			}

			(ASSISTANT_KIND, wake.id.clone(), serde_json::json!(wake))
		},
		AssistantCommand::CancelWake { wake_id } => (ASSISTANT_KIND, wake_id.clone(), Value::Null),
		AssistantCommand::RefreshContext =>
			("assistant_internal_refresh", "refresh".into(), serde_json::json!(true)),
		AssistantCommand::CreateAgent { .. } => return Err(invalid()),
	})
}

fn validate_team(tx: &Connection, team: &AgentTeam) -> Result<(), StoreError> {
	bounded(&team.id, 128)?;
	bounded(&team.name, 256)?;

	if team.members.len() > 100 {
		return Err(invalid());
	}

	let mut seen = HashSet::new();

	for m in &team.members {
		bounded(&m.responsibility, 2_048)?;

		if !seen.insert(&m.agent_id)
			|| !tx
				.query_row("SELECT EXISTS(SELECT 1 FROM agents WHERE id=?1)", [&m.agent_id], |r| {
					r.get::<_, bool>(0)
				})
				.map_err(error::sqlite_error)?
		{
			return Err(invalid());
		}
	}

	if let Some(p) = &team.project_id
		&& !tx
			.query_row("SELECT EXISTS(SELECT 1 FROM projects WHERE id=?1)", [p], |r| {
				r.get::<_, bool>(0)
			})
			.map_err(error::sqlite_error)?
	{
		return Err(invalid());
	}

	Ok(())
}

// Change one continuing instruction in the same transaction that checks the
// delivered decision. An older turn cannot silently rewrite unrelated duties.
fn edit_instruction(
	current: &str,
	replaces: Option<&str>,
	text: &str,
) -> Result<String, StoreError> {
	let text = text.trim();

	if text.contains(['\r', '\n']) {
		return Err(StoreError::InvalidInput("Save one continuing instruction at a time."));
	}

	let mut lines = current.lines().collect::<Vec<_>>();

	if let Some(old) = replaces {
		let mut found = lines.iter().enumerate().filter(|(_, line)| **line == old);
		let (Some((index, _)), None, false) = (found.next(), found.next(), old.trim().is_empty())
		else {
			return Err(StoreError::InvalidInput(
				"Read the current mandate and select one exact instruction to change.",
			));
		};

		lines.remove(index);

		if !text.is_empty() && !lines.contains(&text) {
			lines.insert(index, text);
		}
	} else {
		bounded(text, 16_384)?;

		if !lines.contains(&text) {
			lines.push(text);
		}
	}

	let updated = lines.join("\n");

	if updated.len() > 16_384 {
		return Err(StoreError::InvalidInput(
			"The mandate is full. Revise an existing instruction.",
		));
	}

	Ok(updated)
}

fn invalid() -> StoreError {
	StoreError::InvalidInput("invalid Assistant command or authority")
}

fn bounded(s: &str, max: usize) -> Result<(), StoreError> {
	if s.trim().is_empty() || s.len() > max {
		return Err(invalid());
	}

	Ok(())
}

fn decode<T>(s: String) -> Result<T, StoreError>
where
	T: DeserializeOwned,
{
	serde_json::from_str(&s).map_err(|_| invalid())
}

fn is_assistant(c: &Connection, id: &str) -> Result<bool, StoreError> {
	Ok(identity(c, id)?.is_some())
}

fn configure(
	tx: &Transaction<'_>,
	owner: &str,
	receipt: &str,
	s: &AssistantSettings,
	user: bool,
) -> Result<(), StoreError> {
	if !user || s.mandate.len() > 16_384 || s.renew_after_turns > 200 {
		return Err(invalid());
	}

	if let Some(choice) = &s.grok {
		if !choice.model.starts_with("grok-") {
			return Err(invalid());
		}

		for id in [&choice.model].into_iter().chain(&choice.effort).chain(&choice.speed) {
			bounded(id, 128)?;

			if id.chars().any(char::is_control) {
				return Err(invalid());
			}
		}
	}
	if let Some(r) = &s.ragflow {
		bounded(&r.url, 2_048)?;
		bounded(&r.credential_id, 128)?;
		bounded(&r.user_id, 512)?;

		if r.dataset_ids.len() > 32
			|| r.dataset_ids.iter().any(|id| bounded(id, 128).is_err())
			|| r.memory_id.as_ref().is_some_and(|id| bounded(id, 128).is_err())
			|| (r.ingest_chats && r.memory_id.is_none())
		{
			return Err(invalid());
		}
	}

	let before = settings(tx, owner)?;

	if before.ragflow.as_ref().map(|r| (&r.url, &r.memory_id, &r.user_id))
		!= s.ragflow.as_ref().map(|r| (&r.url, &r.memory_id, &r.user_id))
	{
		record(
			tx,
			owner,
			&format!("{receipt}:memory-health:{owner}"),
			"assistant_internal_memory_health",
			serde_json::json!({"id":"health","value":null}),
		)?;
	}

	let export = s.ragflow.as_ref().filter(|r| r.ingest_chats);

	if export.is_some()
		&& before
			.ragflow
			.as_ref()
			.filter(|r| r.ingest_chats)
			.map(|r| (&r.url, &r.memory_id, &r.user_id))
			!= export.map(|r| (&r.url, &r.memory_id, &r.user_id))
	{
		record(
			tx,
			owner,
			&format!("{receipt}:export:{owner}"),
			"assistant_internal_export_boundary",
			serde_json::json!({"enabled":true}),
		)?;
	}

	Ok(())
}

fn memory_import_status(
	c: &Connection,
	owner: &str,
) -> Result<Option<MemoryImportStatus>, StoreError> {
	let record = current(c, owner, "assistant_internal_memory_health", "health")?;

	Ok(record.and_then(|v| serde_json::from_value(v["value"].clone()).ok()))
}

#[cfg(test)]
mod tests {
	mod reviews;

	use crate::{
		AgentDispatchState, AgentWorkItem, AgentWorkKind, AgentWorkStatus,
		assistant::{
			AssistantCommand, AssistantSettings, EnqueueAgentEvent, MemoryImportStatus,
			SqliteStore, StoreError, error,
		},
	};
	use decodex_core::{
		assistant::{
			AgentTeam, AssistantSpeedGrant, AssistantSpeedScope, AssistantSpeedTier, AssistantWake,
			GrokSelection, RagflowConnection, TeamMember,
		},
		work::{Work, WorkCommand, WorkRequirements, WorkState},
	};

	fn idle_agent(id: &str) -> AgentWorkItem {
		AgentWorkItem {
			id: id.into(),
			parent_goal_id: None,
			kind: AgentWorkKind::Goal,
			title: id.into(),
			instructions: "Help with authorized work".into(),
			codex_thread_id: None,
			status: AgentWorkStatus::Wait,
			dispatch_state: AgentDispatchState::Idle,
			active_turn_id: None,
			next_check_at_micros: None,
			created_at_micros: 1,
			updated_at_micros: 1,
		}
	}

	fn message(work: &str, key: &str) -> EnqueueAgentEvent {
		EnqueueAgentEvent {
			work_item_id: work.into(),
			source_event_id: format!("{work}-{key}"),
			event_kind: "user_message".into(),
			payload: serde_json::json!({"source":"user","text":"Check the invitation."})
				.to_string(),
		}
	}

	#[tokio::test]
	async fn assistant_setup_is_idle_atomic_and_safe_to_repeat() {
		let dir = tempfile::tempdir().unwrap();
		let path = dir.path().join("setup.sqlite3");
		let store = SqliteStore::open_test(&path).unwrap();
		let other = SqliteStore::open_test(&path).unwrap();
		let (first, repeated) = tokio::join!(
			store.create_assistant(idle_agent("first")),
			other.create_assistant(idle_agent("second")),
		);
		let (first, repeated) = (first.unwrap(), repeated.unwrap());

		assert_eq!(first, repeated);
		assert!(repeated.codex_thread_id.is_none());
		assert!(repeated.active_turn_id.is_none());
		assert_eq!(repeated.dispatch_state, AgentDispatchState::Idle);
		assert_eq!(store.list_agent_work_items().await.unwrap().len(), 1);

		let agents = store.agents().await.unwrap();

		assert_eq!(agents.iter().filter(|a| a.assistant).count(), 1);
		assert_eq!(
			store.assistant_state().await.unwrap().agent_id.as_deref(),
			Some(first.id.as_str())
		);

		let events = store
			.run(|c| {
				c.query_row("SELECT count(*) FROM agent_inbox_events", [], |r| r.get::<_, i64>(0))
					.map_err(|e| error::sqlite_error(e).into())
			})
			.await
			.unwrap();

		assert_eq!(events, 0, "setup must not manufacture a first user message");
	}

	async fn setup() -> (tempfile::TempDir, SqliteStore, i64) {
		let dir = tempfile::tempdir().unwrap();
		let store = SqliteStore::open_test(&dir.path().join("assistant.sqlite3")).unwrap();

		store.create_assistant(idle_agent("assistant")).await.unwrap();
		store.begin_agent_thread_creation("assistant".into()).await.unwrap();
		store.acknowledge_agent_thread_creation("assistant".into(), "old".into()).await.unwrap();

		let event = store
			.enqueue_agent_event(EnqueueAgentEvent {
				source_event_id: "user-authority".into(),
				work_item_id: "assistant".into(),
				event_kind: "user_message".into(),
				payload: serde_json::json!({"source":"user","text":"Manage the team and follow these duties"})
					.to_string(),
			})
			.await
			.unwrap();

		store.begin_agent_dispatch_with_events("assistant".into(), vec![event.id]).await.unwrap();
		store.acknowledge_agent_dispatch("assistant".into(), "decision-turn".into()).await.unwrap();
		store.complete_agent_turn("assistant".into(), "decision-turn".into()).await.unwrap();

		(dir, store, event.id)
	}

	#[tokio::test]
	async fn new_chats_share_preferences_but_never_borrow_authority_or_dispatch() {
		let (dir, store, prior) = setup().await;
		let other = SqliteStore::open_test(&dir.path().join("assistant.sqlite3")).unwrap();
		let (a, b) = tokio::join!(
			store.create_assistant_chat(idle_agent("bridge")),
			other.create_assistant_chat(idle_agent("pier"))
		);
		let id = a.unwrap().id;

		assert_eq!(b.unwrap().id, id);

		let state = store.assistant_state().await.unwrap();

		assert_eq!(state.agent_id.as_deref(), Some("assistant"));
		assert_eq!(state.conversation_ids, [id.as_str(), "assistant"]);
		assert!(store.get_agent_work_item(id.clone()).await.unwrap().codex_thread_id.is_none());

		let instruction = |authority_event_id| AssistantCommand::SetMandate {
			text: "Use a short exhibition title.".into(),
			replaces: None,
			authority_event_id,
		};

		assert!(
			store
				.apply_assistant_command(id.clone(), "other".into(), instruction(prior), false)
				.await
				.is_err()
		);

		store.begin_agent_thread_creation(id.clone()).await.unwrap();
		store.acknowledge_agent_thread_creation(id.clone(), "visit".into()).await.unwrap();

		let event = store.enqueue_agent_event(message(&id, "guide")).await.unwrap();

		store.begin_agent_dispatch_with_events(id.clone(), vec![event.id]).await.unwrap();
		store.acknowledge_agent_dispatch(id.clone(), "visit-turn".into()).await.unwrap();

		let peers = store.assistant_chats(id.clone(), "visit-turn".into(), None).await.unwrap();

		assert!(peers["old"].personal_chat && peers["old"].read_only);
		assert!(peers["old"].revision.is_none());
		assert!(!peers.contains_key("visit"));

		store
			.apply_assistant_command(id.clone(), "instruction".into(), instruction(event.id), false)
			.await
			.unwrap();

		assert_eq!(
			other.assistant_settings("assistant".into()).await.unwrap().unwrap().mandate,
			"Use a short exhibition title."
		);
		assert!(store.assistant_refresh_due(id.clone(), "visit".into(), 0).await.unwrap());
		assert!(store.assistant_refresh_due("assistant".into(), "old".into(), 0).await.unwrap());

		store.complete_agent_turn(id.clone(), "visit-turn".into()).await.unwrap();

		assert!(
			store.assistant_chats(id.clone(), "visit-turn".into(), None).await.unwrap().is_empty()
		);

		store.create_agent_manager(idle_agent("ordinary")).await.unwrap();

		assert!(store.assistant_settings("ordinary".into()).await.unwrap().is_none());
		assert_eq!(store.persistent_agents().await.unwrap().len(), 2);
	}

	#[tokio::test]
	async fn retiring_the_first_chat_preserves_the_other_chat_and_identity_grants() {
		let (_dir, store, _) = setup().await;

		store.create_assistant_chat(idle_agent("pier")).await.unwrap();
		store.begin_agent_thread_creation("pier".into()).await.unwrap();
		store.acknowledge_agent_thread_creation("pier".into(), "pier-thread".into()).await.unwrap();
		store
			.apply_assistant_command(
				"assistant".into(),
				"permit".into(),
				AssistantCommand::ConfigureSpeedDelegation {
					grant: Some(AssistantSpeedGrant {
						scope: AssistantSpeedScope::All,
						maximum: AssistantSpeedTier::Fast,
					}),
				},
				true,
			)
			.await
			.unwrap();

		let policy = store.assistant_state().await.unwrap().speed_policy.unwrap();
		let now = crate::unix_micros().unwrap();
		let wake = AssistantWake {
			review_criteria: None,
			watch_thread_ids: Vec::new(),
			watch_work_id: None,
			id: "reminder".into(),
			instruction: "Confirm the venue.".into(),
			authority_event_id: 0,
			due_at_micros: Some(now + 60_000_000),
			interval_seconds: None,
		};

		store
			.apply_assistant_command(
				"pier".into(),
				"plan".into(),
				AssistantCommand::Schedule { wake },
				true,
			)
			.await
			.unwrap();
		store.retire_archived_agent_threads(vec!["old".into()]).await.unwrap();
		store.request_agent_thread_deletion("assistant".into(), "old".into()).await.unwrap();
		store.confirm_agent_thread_deletion("old".into()).await.unwrap();

		let state = store.assistant_state().await.unwrap();

		assert_eq!(state.speed_policy, Some(policy));
		assert_eq!(state.wakes.len(), 1);
		assert_eq!(state.conversation_ids[0], "pier");
		assert_eq!(store.assistant_identity("pier".into()).await.unwrap(), state.agent_id);

		store.enqueue_scheduled_agent_wakes(now + 61_000_000).await.unwrap();

		let events = store.list_agent_wake_events("pier".into(), 100).await.unwrap();

		assert_eq!(events.iter().filter(|e| e.event_kind == "followup_due").count(), 1);
	}

	async fn assert_temporary_chat_excluded_from_speed_policy(store: &SqliteStore) {
		store.create_agent_manager(idle_agent("temporary")).await.unwrap();
		store
			.enqueue_agent_event(EnqueueAgentEvent {
				source_event_id: "temporary-side-chat".into(),
				work_item_id: "temporary".into(),
				event_kind: "temporary_side_chat".into(),
				payload: "{}".into(),
			})
			.await
			.unwrap();

		assert_eq!(store.assistant_speed_for_agent("temporary".into()).await.unwrap(), None);
		assert_eq!(store.assistant_state().await.unwrap().temporary_side_chat_ids, ["temporary"]);

		for command in [
			AssistantCommand::ConfigureSpeedDelegation {
				grant: Some(AssistantSpeedGrant {
					scope: AssistantSpeedScope::Agent { agent_id: "temporary".into() },
					maximum: AssistantSpeedTier::Fast,
				}),
			},
			AssistantCommand::SetManualSpeed { agent_id: "temporary".into(), enabled: true },
		] {
			assert!(
				store
					.apply_assistant_command("assistant".into(), "temporary".into(), command, true)
					.await
					.is_err()
			);
		}
	}

	#[tokio::test]
	async fn assistant_speed_requires_direct_grant_and_rejects_stale_changes() {
		let (_dir, store, _) = setup().await;
		let grant = AssistantCommand::ConfigureSpeedDelegation {
			grant: Some(AssistantSpeedGrant {
				scope: AssistantSpeedScope::All,
				maximum: AssistantSpeedTier::Fast,
			}),
		};

		assert!(
			store
				.apply_assistant_command("assistant".into(), "grant".into(), grant.clone(), false)
				.await
				.is_err()
		);

		store
			.apply_assistant_command("assistant".into(), "grant".into(), grant.clone(), true)
			.await
			.unwrap();

		assert!(
			store
				.apply_assistant_command("assistant".into(), "grant".into(), grant, false)
				.await
				.is_err()
		);

		verify_speed_grant_policy(&store).await;

		let revision = store.assistant_state().await.unwrap().speed_policy.unwrap().grant_revision;

		store
			.apply_assistant_command(
				"assistant".into(),
				"revoke".into(),
				AssistantCommand::ConfigureSpeedDelegation { grant: None },
				true,
			)
			.await
			.unwrap();

		assert!(
			store
				.apply_assistant_command(
					"assistant".into(),
					"revoked".into(),
					AssistantCommand::SetManagedSpeed {
						grant_revision: revision,
						tier: AssistantSpeedTier::Standard
					},
					false
				)
				.await
				.is_err()
		);
	}

	async fn verify_speed_grant_policy(store: &SqliteStore) {
		let policy = store.assistant_state().await.unwrap().speed_policy.unwrap();
		let select = |tier| AssistantCommand::SetManagedSpeed {
			grant_revision: policy.grant_revision.clone(),
			tier,
		};
		let fast = select(AssistantSpeedTier::Fast);
		let undo =
			AssistantCommand::UndoManagedSpeed { grant_revision: policy.grant_revision.clone() };

		assert_eq!(policy.tier, None);
		assert!(
			store
				.apply_assistant_command(
					"assistant".into(),
					"too-fast".into(),
					select(AssistantSpeedTier::Ultrafast),
					false
				)
				.await
				.is_err()
		);

		store
			.apply_assistant_command("assistant".into(), "fast".into(), fast.clone(), false)
			.await
			.unwrap();

		assert_eq!(
			store.assistant_speed_for_agent("assistant".into()).await.unwrap(),
			Some(AssistantSpeedTier::Fast)
		);

		assert_temporary_chat_excluded_from_speed_policy(store).await;

		assert!(
			store
				.apply_assistant_command("assistant".into(), "undo".into(), undo.clone(), false)
				.await
				.is_err()
		);

		store
			.apply_assistant_command("assistant".into(), "undo".into(), undo.clone(), true)
			.await
			.unwrap();

		assert!(
			store
				.apply_assistant_command("assistant".into(), "undo".into(), undo, false)
				.await
				.is_err()
		);
		assert_eq!(store.assistant_speed_for_agent("assistant".into()).await.unwrap(), None);
		assert!(
			store
				.apply_assistant_command("assistant".into(), "stale".into(), fast.clone(), false)
				.await
				.is_err()
		);

		store
			.apply_assistant_command("assistant".into(), "fast".into(), fast, false)
			.await
			.unwrap();

		assert_eq!(
			store.assistant_speed_for_agent("assistant".into()).await.unwrap(),
			None,
			"exact replay does not restore the old choice"
		);
	}

	async fn set_managed_speed(store: &SqliteStore, key: &str, tier: AssistantSpeedTier) {
		let grant_revision =
			store.assistant_state().await.unwrap().speed_policy.unwrap().grant_revision;

		store
			.apply_assistant_command(
				"assistant".into(),
				key.into(),
				AssistantCommand::SetManagedSpeed { grant_revision, tier },
				false,
			)
			.await
			.unwrap();
	}

	#[tokio::test]
	async fn assistant_speed_resolves_exact_persistent_targets_and_manual_locks() {
		let (_dir, store, _) = setup().await;

		store
			.register_project("project".into(), "Project".into(), "/isolated-project".into())
			.await
			.unwrap();
		store.create_agent_manager(idle_agent("outside")).await.unwrap();

		let project_agent = |name: &str| EnqueueAgentEvent {
			source_event_id: format!("{name}-initial"),
			work_item_id: name.into(),
			event_kind: "user_message".into(),
			payload: serde_json::json!({"source":"user","text":"Work on the project"}).to_string(),
		};

		store
			.create_agent_conversation(
				idle_agent("existing"),
				project_agent("existing"),
				Some("project".into()),
			)
			.await
			.unwrap();

		let project = AssistantCommand::ConfigureSpeedDelegation {
			grant: Some(AssistantSpeedGrant {
				scope: AssistantSpeedScope::Project { project_id: "project".into() },
				maximum: AssistantSpeedTier::Fast,
			}),
		};

		store
			.apply_assistant_command("assistant".into(), "project-grant".into(), project, true)
			.await
			.unwrap();

		set_managed_speed(&store, "set", AssistantSpeedTier::Fast).await;

		store
			.create_agent_conversation(
				idle_agent("future"),
				project_agent("future"),
				Some("project".into()),
			)
			.await
			.unwrap();
		store
			.create_agent_work_item(AgentWorkItem {
				parent_goal_id: Some("existing".into()),
				kind: AgentWorkKind::Task,
				status: AgentWorkStatus::Open,
				..idle_agent("work-only")
			})
			.await
			.unwrap();

		for (agent, expected) in [
			("outside", None),
			("existing", Some(AssistantSpeedTier::Fast)),
			("future", Some(AssistantSpeedTier::Fast)),
			("work-only", None),
		] {
			assert_eq!(store.assistant_speed_for_agent(agent.into()).await.unwrap(), expected);
		}

		let lock =
			|enabled| AssistantCommand::SetManualSpeed { agent_id: "existing".into(), enabled };

		store
			.apply_assistant_command("assistant".into(), "lock".into(), lock(true), true)
			.await
			.unwrap();

		assert!(
			store
				.apply_assistant_command("assistant".into(), "lock".into(), lock(true), false)
				.await
				.is_err()
		);
		assert_eq!(store.assistant_state().await.unwrap().manual_speed_agents, ["existing"]);
		assert_eq!(store.assistant_speed_for_agent("existing".into()).await.unwrap(), None);
		assert_eq!(
			store.assistant_speed_for_agent("future".into()).await.unwrap(),
			Some(AssistantSpeedTier::Fast)
		);

		store
			.apply_assistant_command("assistant".into(), "unlock".into(), lock(false), true)
			.await
			.unwrap();

		assert_eq!(
			store.assistant_speed_for_agent("existing".into()).await.unwrap(),
			Some(AssistantSpeedTier::Fast)
		);

		let one = AssistantCommand::ConfigureSpeedDelegation {
			grant: Some(AssistantSpeedGrant {
				scope: AssistantSpeedScope::Agent { agent_id: "outside".into() },
				maximum: AssistantSpeedTier::Standard,
			}),
		};

		store
			.apply_assistant_command("assistant".into(), "agent-grant".into(), one, true)
			.await
			.unwrap();

		assert_eq!(store.assistant_speed_for_agent("existing".into()).await.unwrap(), None);

		set_managed_speed(&store, "standard", AssistantSpeedTier::Standard).await;

		assert_eq!(
			store.assistant_speed_for_agent("outside".into()).await.unwrap(),
			Some(AssistantSpeedTier::Standard)
		);
		assert_eq!(store.assistant_speed_for_agent("future".into()).await.unwrap(), None);
	}

	#[tokio::test]
	async fn assistant_teams_share_members_and_removal_does_not_cancel_agents() {
		let (_dir, store, _) = setup().await;

		store.create_agent_manager(idle_agent("member")).await.unwrap();

		let team = |id: &str| AssistantCommand::PutTeam {
			team: AgentTeam {
				id: id.into(),
				name: id.into(),
				project_id: None,
				members: vec![TeamMember {
					agent_id: "member".into(),
					responsibility: "Research".into(),
				}],
			},
		};

		for id in ["one", "two"] {
			store
				.apply_assistant_command("assistant".into(), id.into(), team(id), false)
				.await
				.unwrap();
		}

		assert_eq!(store.assistant_state().await.unwrap().teams.len(), 2);

		store
			.apply_assistant_command(
				"assistant".into(),
				"remove".into(),
				AssistantCommand::RemoveTeam { team_id: "one".into() },
				false,
			)
			.await
			.unwrap();

		assert_eq!(store.assistant_state().await.unwrap().teams.len(), 1);
		assert!(store.get_agent_work_item("member".into()).await.is_ok());
		assert!(
			store
				.apply_assistant_command("member".into(), "other".into(), team("three"), false)
				.await
				.is_err()
		);
	}

	#[tokio::test]
	async fn assistant_checks_use_the_same_baseline_and_keep_their_own_authority() {
		let (_dir, store, event) = setup().await;
		let work = Work {
			id: "forecast".into(),
			project_id: None,
			owner_agent_id: "assistant".into(),
			title: "Forecast".into(),
			requirements: WorkRequirements {
				id: "v1".into(),
				goal: "Compare attendance".into(),
				criteria: "Cover the same period".into(),
				source: "User".into(),
			},
			state: WorkState::Open,
			reason: None,
			resume_condition: None,
			user_hold: false,
			assessment: None,
		};
		let owner = || "assistant".to_string();

		store
			.apply_work_command(
				owner(),
				"create-forecast".into(),
				WorkCommand::Create { work: work.clone() },
				true,
			)
			.await
			.unwrap();

		let due = crate::unix_micros().unwrap() + 60_000_000;
		let mut wake = AssistantWake {
			id: "check".into(),
			instruction: "Check attendance".into(),
			authority_event_id: 0,
			due_at_micros: Some(due),
			interval_seconds: Some(60),
			review_criteria: None,
			watch_thread_ids: Vec::new(),
			watch_work_id: Some(work.id.clone()),
		};

		assert!(
			store
				.apply_assistant_command(
					owner(),
					"no-decision".into(),
					AssistantCommand::Schedule { wake: wake.clone() },
					false
				)
				.await
				.is_err()
		);

		wake.authority_event_id = event;

		store
			.apply_assistant_command(
				owner(),
				"check".into(),
				AssistantCommand::Schedule { wake },
				false,
			)
			.await
			.unwrap();
		store.enqueue_scheduled_agent_wakes(due).await.unwrap();

		let pending = || store.list_agent_wake_events(owner(), 20);

		assert!(pending().await.unwrap().iter().all(|e| e.event_kind != "followup_due"));

		store
			.apply_work_command(
				owner(),
				"revise".into(),
				WorkCommand::Revise {
					work_id: work.id,
					expected_requirements: "v1".into(),
					requirements: WorkRequirements {
						id: "v2".into(),
						goal: "Compare weekly attendance".into(),
						..work.requirements
					},
				},
				true,
			)
			.await
			.unwrap();
		store.enqueue_scheduled_agent_wakes(due + 60_000_000).await.unwrap();

		let events = pending().await.unwrap();
		let input = events.iter().find(|e| e.event_kind == "followup_due").unwrap();
		let payload: serde_json::Value = serde_json::from_str(&input.payload).unwrap();

		assert_eq!(payload["authorityEventId"], event);
		assert_eq!(payload["watchWorkId"], "forecast");

		store
			.apply_assistant_command(
				owner(),
				"cancel-check".into(),
				AssistantCommand::CancelWake { wake_id: "check".into() },
				true,
			)
			.await
			.unwrap();

		assert!(pending().await.unwrap().iter().all(|e| e.event_kind != "followup_due"));
	}

	#[tokio::test]
	async fn project_chats_reuse_only_their_own_project_without_write_access() {
		let (_dir, store, _) = setup().await;

		seed_chats(&store).await;

		let chats = store.assistant_chats("press".into(), "draft".into(), None).await.unwrap();

		assert_eq!(chats.len(), 1);

		let north = &chats["north"];

		assert_eq!(north.project_id.as_deref(), Some("catalog-A"));
		assert_eq!(north.project_reader.as_deref(), Some("press"));
		assert!(north.read_only && north.revision.is_none());

		store.complete_agent_turn("press".into(), "draft".into()).await.unwrap();

		assert!(
			store.assistant_chats("press".into(), "draft".into(), None).await.unwrap().is_empty()
		);
	}

	async fn seed_chats(store: &SqliteStore) {
		for project in ["A", "B"] {
			store
				.register_project(project.into(), "Pier".into(), format!("/{project}"))
				.await
				.unwrap();
			store
				.bind_native_project(project.into(), format!("catalog-{project}"), "Pier".into())
				.await
				.unwrap();
		}
		for (id, project) in [("north", "A"), ("south", "B"), ("press", "A")] {
			let mut item = idle_agent(id);

			item.status = AgentWorkStatus::Open;

			store
				.create_agent_conversation(item, message(id, "draft"), Some(project.into()))
				.await
				.unwrap();
			store.bind_agent_thread(id.into(), id.into()).await.unwrap();

			let inputs = store.list_agent_wake_events(id.into(), 10).await.unwrap();

			store.begin_agent_dispatch_with_events(id.into(), vec![inputs[0].id]).await.unwrap();
			store.acknowledge_agent_dispatch(id.into(), "draft".into()).await.unwrap();
		}
	}

	#[tokio::test]
	async fn chat_checks_coalesce_changes_across_projects_and_limit_each_delivery() {
		let (dir, store, _) = setup().await;

		seed_chats(&store).await;

		let event = store.enqueue_agent_event(message("assistant", "check")).await.unwrap();

		store.begin_agent_dispatch_with_events("assistant".into(), vec![event.id]).await.unwrap();
		store.acknowledge_agent_dispatch("assistant".into(), "check".into()).await.unwrap();

		let now = crate::unix_micros().unwrap() + 1_000_000;
		let wake = AssistantWake {
			id: "pier".into(),
			instruction: "Check changes".into(),
			authority_event_id: event.id,
			review_criteria: None,
			watch_thread_ids: vec!["north".into(), "south".into()],
			watch_work_id: None,
			due_at_micros: Some(now),
			interval_seconds: Some(60),
		};
		let save = |key: &str, wake| {
			store.apply_assistant_command(
				"assistant".into(),
				key.into(),
				AssistantCommand::Schedule { wake },
				false,
			)
		};
		let mut bad = wake.clone();

		bad.watch_thread_ids.push("outside".into());

		assert!(save("bad", bad).await.is_err());

		save("save", wake.clone()).await.unwrap();

		store.complete_agent_turn("assistant".into(), "check".into()).await.unwrap();

		assert!(save("late", wake).await.is_err());

		drop(store);

		let store = SqliteStore::open_test(&dir.path().join("assistant.sqlite3")).unwrap();
		let upcoming = || store.list_agent_wake_events("assistant".into(), 100);

		store.enqueue_scheduled_agent_wakes(now).await.unwrap();

		assert!(!upcoming().await.unwrap().iter().any(|e| e.event_kind == "followup_due"));

		for (i, id) in ["north", "south"].into_iter().enumerate() {
			store.complete_agent_turn_with_event(id.into(),"draft".into(),EnqueueAgentEvent{
				work_item_id:id.into(),source_event_id:format!("done-{id}"),event_kind:"agent_turn_completed".into(),
				payload:serde_json::json!({"terminal":{"turn":{"id":"draft","status":"completed"}}}).to_string()
			}).await.unwrap();
			store.enqueue_scheduled_agent_wakes(now + 60_000_000 * (i as i64 + 1)).await.unwrap();
		}

		let due: Vec<_> = upcoming()
			.await
			.unwrap()
			.into_iter()
			.filter(|e| e.event_kind == "followup_due")
			.collect();

		assert_eq!(due.len(), 1);

		store.begin_agent_dispatch_with_events("assistant".into(), vec![due[0].id]).await.unwrap();
		store.acknowledge_agent_dispatch("assistant".into(), "watch".into()).await.unwrap();

		let chats = store.assistant_chats("assistant".into(), "watch".into(), None).await.unwrap();

		assert_eq!(chats.keys().map(String::as_str).collect::<Vec<_>>(), ["north", "south"]);
		assert!(chats.values().all(|chat| chat.read_only && chat.revision.is_none()));

		store.complete_agent_turn("assistant".into(), "watch".into()).await.unwrap();
		store.enqueue_scheduled_agent_wakes(now + 180_000_000).await.unwrap();

		// Read-only checks cannot acknowledge their own receipts. Native turn
		// acknowledgment retires that delivery. An unchanged poll stays quiet.
		assert!(!upcoming().await.unwrap().iter().any(|e| e.event_kind == "followup_due"));
		assert!(store.get_agent_inbox_event(due[0].id).await.unwrap().disposition.is_some());
	}

	#[tokio::test]
	async fn assistant_wakes_survive_restart_and_coalesce_without_overwriting_other_duties() {
		let (dir, store, event) = setup().await;
		let now = crate::unix_micros().unwrap();

		for id in ["one", "two"] {
			let command = AssistantCommand::Schedule {
				wake: AssistantWake {
					review_criteria: None,
					watch_thread_ids: Vec::new(),
					watch_work_id: None,
					id: id.into(),
					instruction: format!("Inspect {id}"),
					authority_event_id: event,
					due_at_micros: Some(now + 1_000_000),
					interval_seconds: Some(60),
				},
			};

			store
				.apply_assistant_command("assistant".into(), id.into(), command.clone(), false)
				.await
				.unwrap();
			store
				.apply_assistant_command("assistant".into(), id.into(), command, false)
				.await
				.unwrap();
		}

		drop(store);

		let store = SqliteStore::open_test(&dir.path().join("assistant.sqlite3")).unwrap();

		store.enqueue_scheduled_agent_wakes(now + 10_000_000).await.unwrap();
		store.enqueue_scheduled_agent_wakes(now + 10_000_000).await.unwrap();

		let wakes = store.list_agent_wake_events("assistant".into(), 100).await.unwrap();

		assert_eq!(wakes.iter().filter(|e| e.event_kind == "followup_due").count(), 2);
		assert_eq!(store.assistant_state().await.unwrap().wakes.len(), 2);

		store.retire_archived_agent_threads(vec!["old".into()]).await.unwrap();

		assert!(store.assistant_state().await.unwrap().wakes.is_empty());
	}

	#[tokio::test]
	async fn project_wakes_keep_their_owner_cadence_and_receipts_across_restart() {
		let (dir, store, _) = setup().await;

		store.create_agent_manager(idle_agent("maintenance")).await.unwrap();

		let day = 86_400_000_000;
		let due = crate::unix_micros().unwrap() + 1_000_000;
		let wake = AssistantWake {
			review_criteria: None,
			watch_thread_ids: Vec::new(),
			watch_work_id: None,
			id: "upstream".into(),
			instruction: "Review the fixed upstream target".into(),
			authority_event_id: 0,
			due_at_micros: Some(due),
			interval_seconds: Some(86_400),
		};

		store.schedule_agent_wake("maintenance".into(), "save".into(), wake.clone()).await.unwrap();

		let mut other = wake.clone();

		other.id = "other".into();

		store.schedule_agent_wake("maintenance".into(), "other".into(), other).await.unwrap();

		drop(store);

		let store = SqliteStore::open_test(&dir.path().join("assistant.sqlite3")).unwrap();
		let late = due + 3 * day + 17_000_000;

		store.enqueue_scheduled_agent_wakes(late).await.unwrap();
		store.enqueue_scheduled_agent_wakes(late).await.unwrap();

		let events = store.list_agent_wake_events("maintenance".into(), 100).await.unwrap();

		assert_eq!(events.iter().filter(|e| e.event_kind == "followup_due").count(), 2);
		assert!(
			store
				.list_agent_wake_events("assistant".into(), 100)
				.await
				.unwrap()
				.iter()
				.all(|e| e.event_kind != "followup_due")
		);

		let saved = store
			.agents()
			.await
			.unwrap()
			.into_iter()
			.find(|a| a.id == "maintenance")
			.unwrap()
			.scheduled_wakes;

		assert_eq!(saved.len(), 2);
		assert!(saved.iter().all(|wake| wake.due_at_micros == Some(due + 4 * day)));

		// A repeated acceptance must not restore an old occurrence after advancement.
		store.schedule_agent_wake("maintenance".into(), "save".into(), wake.clone()).await.unwrap();

		assert_eq!(
			store
				.agents()
				.await
				.unwrap()
				.into_iter()
				.find(|a| a.id == "maintenance")
				.unwrap()
				.scheduled_wakes,
			saved
		);

		let mut conflicting = wake;

		conflicting.instruction = "Different instruction".into();

		assert!(matches!(
			store.schedule_agent_wake("maintenance".into(), "save".into(), conflicting).await,
			Err(StoreError::IdempotencyConflict)
		));

		store
			.cancel_agent_wake("maintenance".into(), "cancel".into(), "upstream".into())
			.await
			.unwrap();

		assert_eq!(
			store
				.agents()
				.await
				.unwrap()
				.into_iter()
				.find(|a| a.id == "maintenance")
				.unwrap()
				.scheduled_wakes
				.len(),
			1
		);
		assert_eq!(store.assistant_state().await.unwrap().agent_id.as_deref(), Some("assistant"));
	}

	#[tokio::test]
	async fn archiving_project_agent_cancels_its_duties_and_keeps_assistant_duties() {
		let (_dir, store, event) = setup().await;

		store.create_agent_manager(idle_agent("maintenance")).await.unwrap();
		store.begin_agent_thread_creation("maintenance".into()).await.unwrap();
		store
			.acknowledge_agent_thread_creation("maintenance".into(), "maintenance-thread".into())
			.await
			.unwrap();

		let due = crate::unix_micros().unwrap() + 60_000_000;
		let wake = AssistantWake {
			review_criteria: None,
			watch_thread_ids: Vec::new(),
			watch_work_id: None,
			id: "daily".into(),
			instruction: "Continue this duty".into(),
			authority_event_id: event,
			due_at_micros: Some(due),
			interval_seconds: Some(86_400),
		};

		store
			.schedule_agent_wake("maintenance".into(), "maintenance".into(), wake.clone())
			.await
			.unwrap();
		store
			.apply_assistant_command(
				"assistant".into(),
				"personal".into(),
				AssistantCommand::Schedule { wake },
				false,
			)
			.await
			.unwrap();
		store.retire_archived_agent_threads(vec!["maintenance-thread".into()]).await.unwrap();

		assert!(
			store
				.agents()
				.await
				.unwrap()
				.into_iter()
				.find(|a| a.id == "maintenance")
				.unwrap()
				.scheduled_wakes
				.is_empty()
		);
		assert_eq!(store.assistant_state().await.unwrap().wakes.len(), 1);
	}

	#[tokio::test]
	async fn assistant_context_receipts_preserve_input_and_never_reserve_creation_twice() {
		let (_dir, store, _) = setup().await;
		let pending = store
			.enqueue_agent_event(EnqueueAgentEvent {
				source_event_id: "new-input".into(),
				work_item_id: "assistant".into(),
				event_kind: "user_message".into(),
				payload:
					serde_json::json!({"source":"user","text":"Use the corrected requirement"})
						.to_string(),
			})
			.await
			.unwrap();
		let bootstrap = serde_json::json!({"recentDialogue":"Original correction","externalMemory":true,"timelineOffset":11});

		store
			.reserve_assistant_context("assistant".into(), "old".into(), bootstrap.clone())
			.await
			.unwrap();

		assert!(
			store
				.reserve_assistant_context("assistant".into(), "old".into(), bootstrap.clone())
				.await
				.is_err()
		);
		assert!(
			store
				.activate_assistant_context("assistant".into(), "old".into(), "new".into())
				.await
				.is_err()
		);

		store
			.acknowledge_assistant_context("assistant".into(), "old".into(), "new".into())
			.await
			.unwrap();
		store.save_assistant_bootstrap("assistant".into(), "new".into(), bootstrap).await.unwrap();
		store
			.activate_assistant_context("assistant".into(), "old".into(), "new".into())
			.await
			.unwrap();

		assert_eq!(
			store.get_agent_work_item("assistant".into()).await.unwrap().codex_thread_id.as_deref(),
			Some("new")
		);
		assert_eq!(store.agent_previous_threads("assistant".into()).await.unwrap(), ["old"]);
		assert!(store.get_agent_inbox_event(pending.id).await.unwrap().delivered_turn_id.is_none());
		assert!(
			store
				.assistant_external_memory_context("assistant".into(), "new".into())
				.await
				.unwrap()
		);
		assert!(
			store.assistant_bootstrap("assistant".into(), "new".into()).await.unwrap().is_some()
		);

		store.mark_assistant_bootstrap_sent("assistant".into(), "new".into()).await.unwrap();

		assert!(
			store.assistant_bootstrap("assistant".into(), "new".into()).await.unwrap().is_none()
		);
	}

	#[tokio::test]
	async fn assistant_delegation_keeps_original_authority_and_exact_creation_identity() {
		let (_dir, store, event) = setup().await;
		let mut item = AgentWorkItem {
			id: "delegated".into(),
			parent_goal_id: None,
			kind: AgentWorkKind::Goal,
			title: "Research".into(),
			instructions: "Inspect the source".into(),
			codex_thread_id: None,
			status: AgentWorkStatus::Wait,
			dispatch_state: AgentDispatchState::Idle,
			active_turn_id: None,
			next_check_at_micros: None,
			created_at_micros: 1,
			updated_at_micros: 1,
		};
		let input=EnqueueAgentEvent{source_event_id:"delegation".into(),work_item_id:item.id.clone(),event_kind:"assistant_instruction".into(),payload:serde_json::json!({"source":"assistant","delegatedBy":"assistant","authorityEventId":event,"text":item.instructions}).to_string()};

		store.create_delegated_agent(item.clone(), input.clone(), None).await.unwrap();
		store.create_delegated_agent(item.clone(), input.clone(), None).await.unwrap();

		let events = store.list_agent_wake_events(item.id.clone(), 100).await.unwrap();

		assert_eq!(events.len(), 1);
		assert_eq!(events[0].event_kind, "assistant_instruction");

		let work = decodex_core::work::Work {
			id: "delegated-work".into(),
			project_id: None,
			owner_agent_id: "delegated".into(),
			title: "Inspect source".into(),
			requirements: decodex_core::work::WorkRequirements {
				id: "r1".into(),
				goal: "Inspect the source".into(),
				criteria: "Report source evidence".into(),
				source: format!("event:{}", events[0].id),
			},
			state: decodex_core::work::WorkState::Open,
			reason: None,
			resume_condition: None,
			user_hold: false,
			assessment: None,
		};

		assert!(
			store
				.apply_work_command(
					"delegated".into(),
					"before-delivery".into(),
					decodex_core::work::WorkCommand::Create { work: work.clone() },
					false
				)
				.await
				.is_err()
		);

		store.begin_agent_thread_creation("delegated".into()).await.unwrap();
		store
			.acknowledge_agent_thread_creation("delegated".into(), "member-thread".into())
			.await
			.unwrap();
		store
			.begin_agent_dispatch_with_events("delegated".into(), vec![events[0].id])
			.await
			.unwrap();
		store.acknowledge_agent_dispatch("delegated".into(), "member-turn".into()).await.unwrap();
		store
			.apply_work_command(
				"delegated".into(),
				"create-work".into(),
				decodex_core::work::WorkCommand::Create { work },
				false,
			)
			.await
			.unwrap();

		assert!(
			store.get_agent_work_item("delegated".into()).await.unwrap().parent_goal_id.is_none()
		);

		item.id = "other".into();

		let mut changed = input;

		changed.work_item_id = item.id.clone();

		assert!(store.create_delegated_agent(item, changed, None).await.is_err());
	}

	#[tokio::test]
	async fn only_the_user_can_change_grok_and_the_codex_context_stays_open() {
		let (_dir, store, _) = setup().await;
		let before = store.assistant_state().await.unwrap();
		let mut settings = before.settings.clone();
		let selection =
			GrokSelection { model: "grok-example".into(), effort: Some("low".into()), speed: None };
		let save = |key: &str, settings, user| {
			store.apply_assistant_command(
				"assistant".into(),
				key.into(),
				AssistantCommand::Configure { settings },
				user,
			)
		};

		settings.grok = Some(GrokSelection { model: "auto".into(), ..selection.clone() });

		assert!(save("wrong-provider", settings.clone(), true).await.is_err());

		settings.grok = Some(selection);

		assert!(save("from-model", settings.clone(), false).await.is_err());
		assert_eq!(store.assistant_state().await.unwrap(), before);

		save("from-user", settings.clone(), true).await.unwrap();

		assert_eq!(store.assistant_state().await.unwrap().settings, settings);
		assert!(!store.assistant_refresh_due("assistant".into(), "old".into(), 0).await.unwrap());
		assert_eq!(
			store.get_agent_work_item("assistant".into()).await.unwrap().codex_thread_id.as_deref(),
			Some("old")
		);

		save("restore-default", before.settings.clone(), true).await.unwrap();

		assert_eq!(store.assistant_state().await.unwrap(), before);
	}

	#[tokio::test]
	async fn changing_only_the_interval_preserves_the_current_context() {
		let (_dir, store, _) = setup().await;
		let mut settings = store.assistant_settings("assistant".into()).await.unwrap().unwrap();

		assert_eq!(settings.renew_after_turns, 0);

		for interval in [24, 0] {
			settings.renew_after_turns = interval;

			store
				.apply_assistant_command(
					"assistant".into(),
					format!("interval-{interval}"),
					AssistantCommand::Configure { settings: settings.clone() },
					true,
				)
				.await
				.unwrap();

			assert!(
				!store
					.assistant_refresh_due("assistant".into(), "original".into(), interval)
					.await
					.unwrap()
			);
		}
	}

	#[tokio::test]
	async fn assistant_policy_changes_refresh_and_restart_chat_export_scope() {
		let (_dir, store, event) = setup().await;

		store
			.save_assistant_bootstrap(
				"assistant".into(),
				"old".into(),
				serde_json::json!({"externalMemory":true}),
			)
			.await
			.unwrap();

		assert!(!store.assistant_refresh_due("assistant".into(), "old".into(), 0).await.unwrap());

		store
			.apply_assistant_command(
				"assistant".into(),
				"mandate".into(),
				AssistantCommand::SetMandate {
					text: "Use the corrected continuing instructions".into(),
					replaces: None,
					authority_event_id: event,
				},
				false,
			)
			.await
			.unwrap();

		assert!(
			store.assistant_refresh_due("assistant".into(), "old".into(), 0).await.unwrap(),
			"changed continuing instructions require a safe fresh context even when periodic renewal is off"
		);

		let connection = |user: &str| AssistantCommand::Configure {
			settings: AssistantSettings {
				mandate: "Current instructions".into(),
				grok: None,
				renew_after_turns: 0,
				ragflow: Some(RagflowConnection {
					url: "https://ragflow.example.com".into(),
					credential_id: "a".repeat(64),
					user_id: user.into(),
					dataset_ids: vec![],
					memory_id: Some("dedicated".into()),
					ingest_chats: true,
				}),
			},
		};

		store
			.apply_assistant_command(
				"assistant".into(),
				"scope-a".into(),
				connection("user-a"),
				true,
			)
			.await
			.unwrap();
		store.enqueue_agent_event(EnqueueAgentEvent{source_event_id:"exchange-after-opt-in".into(),work_item_id:"assistant".into(),event_kind:"agent_turn_completed".into(),payload:serde_json::json!({"terminal":{"threadId":"old","turn":{"id":"completed","status":"completed"}}}).to_string()}).await.unwrap();

		assert!(
			store
				.assistant_export_turn("assistant".into(), "dedicated".into())
				.await
				.unwrap()
				.is_some()
		);

		store
			.apply_assistant_command(
				"assistant".into(),
				"scope-b".into(),
				connection("user-b"),
				true,
			)
			.await
			.unwrap();

		assert!(
			store
				.assistant_export_turn("assistant".into(), "dedicated".into())
				.await
				.unwrap()
				.is_none(),
			"changing the external user namespace must not export earlier pending chat history into that new scope"
		);
	}

	#[tokio::test]
	async fn automatic_export_advances_past_reserved_turns_after_restart() {
		for acknowledgment in [None, Some("queued")] {
			let (dir, store, _) = setup().await;

			store
				.save_assistant_bootstrap(
					"assistant".into(),
					"native".into(),
					serde_json::json!({"externalMemory":true}),
				)
				.await
				.unwrap();
			store
				.apply_assistant_command(
					"assistant".into(),
					"automatic".into(),
					AssistantCommand::Configure {
						settings: AssistantSettings {
							ragflow: Some(decodex_core::assistant::RagflowConnection {
								url: "https://ragflow.example.test/".into(),
								credential_id: "a".repeat(64),
								user_id: "user".into(),
								dataset_ids: vec![],
								memory_id: Some("personal".into()),
								ingest_chats: true,
							}),
							..Default::default()
						},
					},
					true,
				)
				.await
				.unwrap();

			for turn in ["first", "second"] {
				store.enqueue_agent_event(EnqueueAgentEvent {
					source_event_id:format!("completed-{turn}"),work_item_id:"assistant".into(),event_kind:"agent_turn_completed".into(),
					payload:serde_json::json!({"terminal":{"threadId":"native","turn":{"id":turn,"status":"completed"}}}).to_string()
				}).await.unwrap();
			}
			for turn in ["first", "second"] {
				let reopened =
					SqliteStore::open_test(&dir.path().join("assistant.sqlite3")).unwrap();

				assert_eq!(
					reopened
						.assistant_export_turn("assistant".into(), "personal".into())
						.await
						.unwrap(),
					Some(("native".into(), turn.into()))
				);

				let key = serde_json::json!(["export", "personal", "native", turn]).to_string();

				assert!(
					reopened
						.reserve_assistant_memory(
							"assistant".into(),
							key.clone(),
							serde_json::json!({
								"operation":"export","memoryId":"personal","threadId":"native","turnId":turn
							})
						)
						.await
						.unwrap()
				);

				if let Some(state) = acknowledgment {
					reopened
						.acknowledge_assistant_memory("assistant".into(), key, state.into())
						.await
						.unwrap();
				}
			}

			assert!(
				store
					.assistant_export_turn("assistant".into(), "personal".into())
					.await
					.unwrap()
					.is_none()
			);
		}
	}

	#[tokio::test]
	async fn automatic_memory_does_not_relearn_a_forget_turn_or_duplicate_explicit_remember() {
		for operation in ["remember", "forget"] {
			let (_dir, store, event) = setup().await;

			store
				.save_assistant_bootstrap(
					"assistant".into(),
					"old".into(),
					serde_json::json!({"externalMemory":true}),
				)
				.await
				.unwrap();
			store
				.apply_assistant_command(
					"assistant".into(),
					"automatic".into(),
					AssistantCommand::Configure {
						settings: AssistantSettings {
							ragflow: Some(decodex_core::assistant::RagflowConnection {
								url: "https://ragflow.example.test/".into(),
								credential_id: "a".repeat(64),
								user_id: "user".into(),
								dataset_ids: vec![],
								memory_id: Some("personal".into()),
								ingest_chats: true,
							}),
							..Default::default()
						},
					},
					true,
				)
				.await
				.unwrap();
			store.enqueue_agent_event(EnqueueAgentEvent {
				source_event_id:"completed-personal-dialogue".into(),work_item_id:"assistant".into(),event_kind:"agent_turn_completed".into(),
				payload:serde_json::json!({"terminal":{"threadId":"old","turn":{"id":"decision-turn","status":"completed"}}}).to_string()
			}).await.unwrap();

			assert!(
				store
					.assistant_export_turn("assistant".into(), "personal".into())
					.await
					.unwrap()
					.is_some()
			);

			store
				.reserve_assistant_memory(
					"assistant".into(),
					operation.into(),
					serde_json::json!({"operation":operation,"memoryId":"personal","authorityEventId":event}),
				)
				.await
				.unwrap();

			assert!(
				store
					.assistant_export_turn("assistant".into(), "personal".into())
					.await
					.unwrap()
					.is_none()
			);
		}
	}

	#[tokio::test]
	async fn reset_memory_clears_old_health_and_ignores_a_late_import_result() {
		let (_dir, store, _) = setup().await;
		let connection = decodex_core::assistant::RagflowConnection {
			url: "https://ragflow.example.test/".into(),
			credential_id: "a".repeat(64),
			user_id: "user".into(),
			dataset_ids: vec!["retained-knowledge".into()],
			memory_id: Some("old-memory".into()),
			ingest_chats: true,
		};
		let mut settings =
			AssistantSettings { ragflow: Some(connection.clone()), ..Default::default() };

		store
			.apply_assistant_command(
				"assistant".into(),
				"before-reset".into(),
				AssistantCommand::Configure { settings: settings.clone() },
				true,
			)
			.await
			.unwrap();
		store
			.assistant_memory_health(
				"assistant".into(),
				connection.clone(),
				MemoryImportStatus::Unavailable,
			)
			.await
			.unwrap();

		assert_eq!(
			store.assistant_state().await.unwrap().memory_status,
			Some(MemoryImportStatus::Unavailable)
		);

		let reset = settings.ragflow.as_mut().unwrap();

		reset.memory_id = Some("new-memory".into());
		reset.ingest_chats = false;

		store
			.apply_assistant_command(
				"assistant".into(),
				"after-reset".into(),
				AssistantCommand::Configure { settings: settings.clone() },
				true,
			)
			.await
			.unwrap();

		assert!(store.assistant_state().await.unwrap().memory_status.is_none());

		store
			.assistant_memory_health("assistant".into(), connection, MemoryImportStatus::Queued)
			.await
			.unwrap();

		let observed = store.assistant_state().await.unwrap();

		assert!(observed.memory_status.is_none());
		assert_eq!(observed.settings, settings);
	}

	#[tokio::test]
	async fn assistant_memory_unknown_and_queued_receipts_survive_reopen_without_replay() {
		let (dir, store, _) = setup().await;
		let request =
			serde_json::json!({"operation":"export","memoryId":"dedicated","turnId":"turn"});

		assert!(
			store
				.reserve_assistant_memory("assistant".into(), "exchange".into(), request.clone())
				.await
				.unwrap()
		);

		drop(store);

		let store = SqliteStore::open_test(&dir.path().join("assistant.sqlite3")).unwrap();

		assert!(
			!store
				.reserve_assistant_memory("assistant".into(), "exchange".into(), request.clone())
				.await
				.unwrap()
		);
		assert_eq!(
			store.assistant_memory_receipts("assistant".into()).await.unwrap()[0]["state"],
			"unknown"
		);

		store
			.acknowledge_assistant_memory("assistant".into(), "exchange".into(), "queued".into())
			.await
			.unwrap();

		assert_eq!(
			store.assistant_memory_receipts("assistant".into()).await.unwrap()[0]["state"],
			"queued"
		);
		assert!(
			!store
				.reserve_assistant_memory("assistant".into(), "exchange".into(), request)
				.await
				.unwrap()
		);
	}
}
