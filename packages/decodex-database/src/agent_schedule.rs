//! Independent Agent duties share the Assistant's durable journal and due-check tick.
use rusqlite::{Connection, OptionalExtension as _, Transaction, TransactionBehavior};
use serde_json::Value;

use crate::{
	EnqueueAgentEvent, SqliteStore, StoreError, agent, agent_deliveries,
	assistant::{self, chats, review, review::Review},
	error,
	works::delivery,
};
use decodex_core::agent_schedule::AgentWake;

pub(crate) const ASSISTANT_KIND: &str = "assistant_internal_wake";

const KIND: &str = "agent_internal_wake";

impl SqliteStore {
	/// Save a direct user-selected duty without selecting or changing a personal Assistant.
	pub async fn schedule_agent_wake(
		&self,
		owner: String,
		key: String,
		wake: AgentWake,
	) -> Result<(), StoreError> {
		self.run(move |c| {
			let tx = c
				.transaction_with_behavior(TransactionBehavior::Immediate)
				.map_err(error::sqlite_error)?;

			require_agent(&tx, &owner)?;

			let receipt = serde_json::json!([KIND, "schedule", owner, key]).to_string();

			save(&tx, &owner, &receipt, KIND, &wake.id, serde_json::json!(wake))?;

			tx.commit().map_err(error::sqlite_error)?;

			Ok(())
		})
		.await
	}

	/// Cancel one duty. An admitted native turn is not interrupted.
	pub async fn cancel_agent_wake(
		&self,
		owner: String,
		key: String,
		wake_id: String,
	) -> Result<(), StoreError> {
		self.run(move |c| {
			let tx = c
				.transaction_with_behavior(TransactionBehavior::Immediate)
				.map_err(error::sqlite_error)?;

			require_agent(&tx, &owner)?;

			let receipt = serde_json::json!([KIND, "cancel", owner, key]).to_string();

			save(&tx, &owner, &receipt, KIND, &wake_id, Value::Null)?;

			tx.commit().map_err(error::sqlite_error)?;

			Ok(())
		})
		.await
	}
}

pub(crate) fn wakes(c: &Connection, owner: &str) -> Result<Vec<AgentWake>, StoreError> {
	assistant::records(c, owner, KIND)
}

/// Keep service observations outside the caller's value and its idempotency comparison.
pub(crate) fn save(
	tx: &Transaction<'_>,
	owner: &str,
	key: &str,
	kind: &str,
	id: &str,
	value: Value,
) -> Result<(), StoreError> {
	let previous = tx
		.query_row(
			"SELECT payload FROM agent_inbox_events WHERE source_event_id=?1",
			[key],
			|row| row.get::<_, String>(0),
		)
		.optional()
		.map_err(error::sqlite_error)?;

	if let Some(previous) = previous {
		let recorded: Value = serde_json::from_str(&previous).map_err(|_| invalid())?;

		return if recorded["id"] == id && recorded["value"] == value {
			Ok(())
		} else {
			Err(StoreError::IdempotencyConflict)
		};
	}

	let mut entry = serde_json::json!({"id":id, "value":value});

	if !value.is_null() {
		let now = crate::unix_micros()?;
		let wake: AgentWake = serde_json::from_value(value).map_err(|_| invalid())?;

		if wake.id.trim().is_empty()
			|| wake.id.len() > 128
			|| wake.instruction.trim().is_empty()
			|| wake.instruction.len() > 8_192
			|| wake.due_at_micros.is_none_or(|due| due <= now)
			|| wake.interval_seconds.is_some_and(|s| s < 60)
		{
			return Err(invalid());
		}
		if !wake.watch_thread_ids.is_empty() {
			if kind != ASSISTANT_KIND
				|| wake.watch_work_id.is_some()
				|| wake.interval_seconds.is_none()
				|| wake.watch_thread_ids.len() > 20
			{
				return Err(invalid());
			}

			let bindings = chats::watch_bindings(tx, owner, &wake)?;

			if let Some(criteria) = &wake.review_criteria {
				Review::new(criteria.clone(), wake.authority_event_id)?;

				entry["watchKey"] = serde_json::json!(key);
			}

			entry["baseline"] = chat_changes(tx, &bindings)?;
			entry["watchThreads"] = bindings;
		} else if wake.review_criteria.is_some() {
			return Err(invalid());
		}

		if let Some(work) = wake.watch_work_id.as_deref() {
			let Some((baseline, _)) =
				delivery::evidence(tx, owner, work)?.filter(|_| wake.interval_seconds.is_some())
			else {
				return Err(StoreError::InvalidInput(
					"a change check needs a recurring schedule and a Work owned by this Agent",
				));
			};

			entry["baseline"] = Value::String(baseline);
		}
	}

	// A replacement or cancellation must not leak an old check out of a busy inbox.
	if let Some(entry) = assistant::current(tx, owner, kind, id)?
		&& let Some(previous) = entry["watchKey"].as_str()
	{
		review::cancel_watch(tx, owner, previous)?;
	}
	if let Some(event) = pending_check(tx, owner, kind, id)? {
		tx.execute(
			"UPDATE agent_inbox_events SET disposition='resolved',
			disposition_note='This check was cancelled or replaced.',
			disposed_at_micros=max(created_at_micros,?2) WHERE id=?1",
			rusqlite::params![event, crate::unix_micros()?],
		)
		.map_err(error::sqlite_error)?;
	}

	clear_cursor(tx, owner, kind, id)?;

	assistant::record(tx, owner, key, kind, entry)
}

pub(crate) fn enqueue_due(tx: &Transaction<'_>, now: i64) -> Result<(), StoreError> {
	for kind in [KIND, ASSISTANT_KIND] {
		for owner in owners(tx, kind)? {
			if kind == KIND || assistant::identity(tx, &owner)?.is_some() {
				check_due(tx, &owner, kind, now)?;
			}
		}
	}

	Ok(())
}

pub(crate) fn cancel_matching(
	tx: &Transaction<'_>,
	owner: &str,
	work: Option<&str>,
	receipt: &str,
) -> Result<(), StoreError> {
	for kind in [KIND, ASSISTANT_KIND] {
		for wake in assistant::records::<AgentWake>(tx, owner, kind)? {
			if wake.due_at_micros.is_none()
				|| work.is_some() && wake.watch_work_id.as_deref() != work
			{
				continue;
			}

			let key = serde_json::json!([kind, "end", owner, receipt, wake.id, wake.due_at_micros])
				.to_string();

			save(tx, owner, &key, kind, &wake.id, Value::Null)?;
		}
	}

	Ok(())
}

pub(crate) fn owners(c: &Connection, kind: &str) -> Result<Vec<String>, StoreError> {
	c.prepare("SELECT a.id FROM agents a WHERE EXISTS(SELECT 1 FROM agent_inbox_events e WHERE e.work_item_id=a.id AND e.event_kind=?1) ORDER BY a.id")
		.map_err(error::sqlite_error)?.query_map([kind], |r|r.get(0)).map_err(error::sqlite_error)?
		.collect::<Result<Vec<_>,_>>().map_err(|e|error::sqlite_error(e).into())
}

/// A check with no delivery is a cursor, not a receipt. Replace only this private
/// observation in the same transaction. Never prune commands or actual occurrences.
fn clear_cursor(
	tx: &Transaction<'_>,
	owner: &str,
	kind: &str,
	id: &str,
) -> Result<String, StoreError> {
	let key = serde_json::json!([kind, "cursor", owner, id]).to_string();

	tx.execute(
		"DELETE FROM agent_inbox_events WHERE source_event_id=?1 AND work_item_id=?2
		AND event_kind=?3 AND disposition='resolved' AND delivered_turn_id IS NULL",
		[&key, owner, kind],
	)
	.map_err(error::sqlite_error)?;

	Ok(key)
}

fn source(kind: &str) -> &'static str {
	if kind == ASSISTANT_KIND { "assistant_wake_due" } else { "agent_wake_due" }
}

fn pending_check(
	c: &Connection,
	owner: &str,
	kind: &str,
	id: &str,
) -> Result<Option<i64>, StoreError> {
	c.query_row(
		"SELECT id FROM agent_inbox_events WHERE work_item_id=?1 AND event_kind='followup_due'
		AND disposition IS NULL AND delivered_turn_id IS NULL
		AND CASE WHEN json_valid(payload) AND json_valid(source_event_id) THEN
			json_extract(source_event_id,'$[0]')=?2 AND json_extract(payload,'$.wakeId')=?3
			AND (json_type(payload,'$.watchWorkId')='text' OR json_type(payload,'$.watchThreads')='array') END LIMIT 1",
		[owner, source(kind), id],
		|r| r.get(0),
	)
	.optional()
	.map_err(|e| error::sqlite_error(e).into())
}

// A change to usage, a title, a progress event or a read receipt is quiet.
// Use delivery state for decisions, including approvals on child threads.
fn chat_changes(tx: &Transaction<'_>, bindings: &Value) -> Result<Value, StoreError> {
	let sql = format!(
		"{} SELECT w.codex_thread_id,
		(SELECT max(e.id) FROM agent_inbox_events e WHERE e.work_item_id=w.id
		 AND e.event_kind IN ('agent_turn_completed','worker_turn_completed')),
		d.needs_input OR d.blocked OR d.uncertain OR w.status='user_decision'
		FROM deliveries d JOIN agent_work_items w ON d.owner_id=w.id
		LEFT JOIN project_agents pa ON pa.agent_id=w.id LEFT JOIN projects p ON p.id=pa.project_id
		JOIN json_each(?6) b ON json_extract(b.value,'$[0]')=w.codex_thread_id
		 AND json_extract(b.value,'$[1]') IS p.native_project_id
		WHERE NOT EXISTS(SELECT 1 FROM agent_inbox_events e WHERE e.work_item_id=w.id
		 AND e.event_kind='thread_delete_requested')",
		agent_deliveries::deliveries()
	);
	let mut statement = tx.prepare_cached(&sql).map_err(error::sqlite_error)?;
	let mut rows = statement
		.query(rusqlite::params![None::<String>, 0, 0, 0, None::<String>, bindings.to_string()])
		.map_err(error::sqlite_error)?;
	let mut result = serde_json::json!({});

	while let Some(row) = rows.next().map_err(error::sqlite_error)? {
		let thread: String = row.get(0).map_err(error::sqlite_error)?;
		let terminal: Option<i64> = row.get(1).map_err(error::sqlite_error)?;
		let pending: bool = row.get(2).map_err(error::sqlite_error)?;

		result[thread] = serde_json::json!([terminal, pending]);
	}

	Ok(result)
}

fn check_due(tx: &Transaction<'_>, owner: &str, kind: &str, now: i64) -> Result<(), StoreError> {
	for mut entry in assistant::entries(tx, owner, kind)? {
		let mut wake: AgentWake =
			serde_json::from_value(entry["value"].take()).map_err(|_| invalid())?;
		let Some(due) = wake.due_at_micros.filter(|due| *due <= now) else {
			continue;
		};
		let key = serde_json::json!([source(kind), owner, wake.id, due]).to_string();
		let mut send = true;

		if !wake.watch_thread_ids.is_empty() {
			let changes = chat_changes(tx, &entry["watchThreads"])?;
			let active = changes.as_object().expect("chat observations");

			if active.is_empty() {
				save(tx, owner, &format!("{key}:cancel"), kind, &wake.id, Value::Null)?;

				continue;
			}

			send = false;

			for (id, state) in active {
				let old = &entry["baseline"][id];

				if state[1] == true {
					send |= old[1] != true || state[0] != old[0];
				} else if let Some(result) = state[0].as_i64()
					&& state[0] != old[0]
				{
					// A delegated answer already has its own return path, including
					// capacity retries. Never start another cycle on a correction.
					let returned = tx.query_row(
						"SELECT EXISTS(SELECT 1 FROM agent_inbox_events WHERE work_item_id=?1
						 AND event_kind='assistant_result' AND json_extract(payload,'$.resultId')=?2)",
						rusqlite::params![owner,result], |r|r.get::<_,bool>(0)
					).map_err(error::sqlite_error)?;

					if !returned {
						if let Some(watch) = entry["watchKey"].as_str() {
							review::watch_result(tx, owner, watch, id, result)?;
						} else {
							send = true;
						}
					}
				}
			}

			send &= pending_check(tx, owner, kind, &wake.id)?.is_none();
			entry["baseline"] = changes;
		}

		if let Some(work) = wake.watch_work_id.as_deref() {
			match delivery::evidence(tx, owner, work)? {
				None => {
					save(tx, owner, &format!("{key}:cancel"), kind, &wake.id, Value::Null)?;

					continue;
				},
				Some((baseline, false)) if entry["baseline"] != baseline => {
					// A queued check will read the latest Work. Never reuse an in-flight input.
					send = pending_check(tx, owner, kind, &wake.id)?.is_none();
					entry["baseline"] = Value::String(baseline);
				},
				_ => send = false,
			}
		}

		if send {
			let mut payload = serde_json::json!({"wakeId":wake.id,"instruction":wake.instruction,
				"authorityEventId":wake.authority_event_id,"dueAtMicros":due,
				"notificationPolicy":"Notify only on a meaningful change, result, failure or required user action."});

			if !wake.watch_thread_ids.is_empty() {
				payload["watchThreads"] = entry["watchThreads"].clone();
			}

			if let Some(work) = &wake.watch_work_id {
				payload["watchWorkId"] = serde_json::json!(work);
			}

			agent::insert_event(
				tx,
				EnqueueAgentEvent {
					source_event_id: key.clone(),
					work_item_id: owner.into(),
					event_kind: "followup_due".into(),
					payload: payload.to_string(),
				},
				false,
			)?;
		}

		wake.due_at_micros = wake.interval_seconds.and_then(|s| {
			let period = i64::from(s) * 1_000_000;

			if kind == ASSISTANT_KIND {
				return now.checked_add(period);
			}

			// Preserve the Agent's UTC cadence when occurrences are missed.
			due.checked_add(((now - due) / period).checked_add(1)?.checked_mul(period)?)
		});

		let cursor = if wake.watch_work_id.is_some() || !wake.watch_thread_ids.is_empty() {
			Some(clear_cursor(tx, owner, kind, &wake.id)?)
		} else {
			None
		};
		// The history query joins an actual delivery to its exact :advance record.
		let next = cursor.filter(|_| !send).unwrap_or_else(|| format!("{key}:advance"));

		entry["value"] = serde_json::json!(wake);

		assistant::record(tx, owner, &next, kind, entry)?;
	}

	Ok(())
}

fn invalid() -> StoreError {
	StoreError::InvalidInput("invalid scheduled duty or Agent")
}

fn require_agent(c: &Connection, owner: &str) -> Result<(), StoreError> {
	if c.query_row("SELECT EXISTS(SELECT 1 FROM agents WHERE id=?1)", [owner], |r| {
		r.get::<_, bool>(0)
	})
	.map_err(error::sqlite_error)?
	{
		Ok(())
	} else {
		Err(invalid())
	}
}
