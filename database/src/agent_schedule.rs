//! Independent Agent duties share the Assistant's durable journal and due-check tick.
use rusqlite::{Connection, OptionalExtension as _, Transaction, TransactionBehavior};

use crate::{
	EnqueueAgentEvent, SqliteStore, StoreError, agent,
	assistant::{self},
	error,
};
use decodex_core::{BlobHash, agent_schedule::AgentWake};
use serde_json::{Value, json};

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
			save(&tx, &owner, &receipt, KIND, &wake.id, json!(wake))?;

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

			let receipt = json!([KIND, "cancel", owner, key]).to_string();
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

	let mut entry = json!({"id":id, "value":value});
	if !value.is_null() {
		let wake: AgentWake = serde_json::from_value(value).map_err(|_| invalid())?;
		if wake.id.trim().is_empty()
			|| wake.id.len() > 128
			|| wake.instruction.trim().is_empty()
			|| wake.instruction.len() > 8_192
			|| !wake.due_at_micros.is_some_and(|due| due > crate::unix_micros().unwrap_or(i64::MAX))
			|| wake.interval_seconds.is_some_and(|s| s < 60)
		{
			return Err(invalid());
		}
		if let Some(work) = wake.watch_work_id.as_deref() {
			let Some((baseline, _)) =
				evidence(tx, owner, work)?.filter(|_| wake.interval_seconds.is_some())
			else {
				return Err(StoreError::InvalidInput(
					"a change check needs a recurring schedule and a Work owned by this Agent",
				));
			};
			entry["baseline"] = Value::String(baseline);
		}
	}
	// A replacement or cancellation must not leak an old check out of a busy inbox.
	if let Some(event) = pending_check(tx, owner, kind, id)? {
		tx.execute(
			"UPDATE agent_inbox_events SET disposition='resolved',
			disposition_note='This check was cancelled or replaced.',
			disposed_at_micros=max(created_at_micros,?2) WHERE id=?1",
			rusqlite::params![event, crate::unix_micros()?],
		)
		.map_err(error::sqlite_error)?;
	}
	assistant::record(tx, owner, key, kind, entry)
}

/// Only observe local facts. Materials, results, decisions and feedback are append-only.
/// A pause defers observation. Neither the clock nor unrelated conversations are evidence.
fn evidence(c: &Connection, owner: &str, work: &str) -> Result<Option<(String, bool)>, StoreError> {
	c.query_row(
		"SELECT json_array(w.requirements_id,w.state,w.reason,w.resume_condition,
		(SELECT count(*) FROM work_materials m WHERE m.work_id=w.id),
		(SELECT count(*) FROM work_results r WHERE r.work_id=w.id),
		(SELECT count(*) FROM work_result_reuse v WHERE v.work_id=w.id),
		(SELECT count(*) FROM work_feedback f WHERE f.work_id=w.id),
		(SELECT json_array(count(*),count(answer)) FROM work_decisions d
		 WHERE d.work_id=w.id AND d.requirements_id=w.requirements_id),
		(SELECT json_group_array(json_array(i.id,i.input_requirements_id,i.check_id,
			i.changed_feedback_id,i.status) ORDER BY i.id)
		 FROM active_work_inputs i WHERE i.work_id=w.id)
	), w.user_hold FROM works w WHERE w.id=?1 AND w.owner_agent_id=?2 AND w.state<>'cancelled'",
		[work, owner],
		|r| {
			let facts: String = r.get(0)?;
			Ok((BlobHash::digest(facts.as_bytes()).to_hex(), r.get(1)?))
		},
	)
	.optional()
	.map_err(|e| error::sqlite_error(e).into())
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
			AND json_type(payload,'$.watchWorkId')='text' END LIMIT 1",
		[owner, source(kind), id],
		|r| r.get(0),
	)
	.optional()
	.map_err(|e| error::sqlite_error(e).into())
}

pub(crate) fn enqueue_due(tx: &Transaction<'_>, now: i64) -> Result<(), StoreError> {
	for owner in owners(tx)? {
		check_due(tx, &owner, KIND, now)?;
	}
	if let Some(owner) = tx
		.query_row("SELECT id FROM agents WHERE assistant=1", [], |r| r.get::<_, String>(0))
		.optional()
		.map_err(error::sqlite_error)?
	{
		check_due(tx, &owner, ASSISTANT_KIND, now)?;
	}
	Ok(())
}

fn check_due(tx: &Transaction<'_>, owner: &str, kind: &str, now: i64) -> Result<(), StoreError> {
	for mut entry in assistant::entries(tx, owner, kind)? {
		let mut wake: AgentWake =
			serde_json::from_value(entry["value"].take()).map_err(|_| invalid())?;
		let Some(due) = wake.due_at_micros.filter(|due| *due <= now) else {
			continue;
		};
		let key = json!([source(kind), owner, wake.id, due]).to_string();

		let mut send = true;
		if let Some(work) = wake.watch_work_id.as_deref() {
			match evidence(tx, owner, work)? {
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
			let mut payload = json!({"wakeId":wake.id,"instruction":wake.instruction,
				"authorityEventId":wake.authority_event_id,"dueAtMicros":due,
				"notificationPolicy":"Notify only on a meaningful change, result, failure or required user action."});
			if let Some(work) = &wake.watch_work_id {
				payload["watchWorkId"] = json!(work);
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
		entry["value"] = json!(wake);
		assistant::record(tx, owner, &format!("{key}:advance"), kind, entry)?;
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
			let key = json!([kind, "end", owner, receipt, wake.id, wake.due_at_micros]).to_string();
			save(tx, owner, &key, kind, &wake.id, Value::Null)?;
		}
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

fn owners(c: &Connection) -> Result<Vec<String>, StoreError> {
	c.prepare("SELECT DISTINCT e.work_item_id FROM agent_inbox_events e JOIN agents a ON a.id=e.work_item_id WHERE e.event_kind=?1 ORDER BY e.work_item_id")
		.map_err(error::sqlite_error)?.query_map([KIND], |r|r.get(0)).map_err(error::sqlite_error)?
		.collect::<Result<Vec<_>,_>>().map_err(|e|error::sqlite_error(e).into())
}
