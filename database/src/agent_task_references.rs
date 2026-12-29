//! Exact native-history grants carried by delivered user messages.

use std::collections::{BTreeMap, HashSet};

use rusqlite::{Connection, OptionalExtension as _};
use serde_json::Value;

use crate::{SqliteStore, StoreError, error};

// Only a receipt for this recipient and this exact user selection grants a read.
// Never follow the target to a replacement conversation.
const DELIVERED: &str = r#"
    SELECT w.id AS work,
           json_extract(CASE WHEN r.type='object' THEN r.value ELSE '{}' END, '$.threadId') AS thread,
           json_extract(CASE WHEN r.type='object' THEN r.value ELSE '{}' END, '$.title') AS reference_title,
           e.id AS event_id
    FROM agent_inbox_events e, json_each(
        CASE WHEN json_valid(e.payload) THEN e.payload ELSE '{}' END, '$.options.taskReferences'
    ) r
    JOIN agent_work_items w
      ON w.id=json_extract(CASE WHEN r.type='object' THEN r.value ELSE '{}' END, '$.workId')
    WHERE e.work_item_id=?1 AND e.delivery_work_item_id=?1 AND e.event_kind='user_message'
      AND e.delivered_turn_id IS NOT NULL AND e.delivered_turn_id<>''
      AND json_extract(CASE WHEN json_valid(e.payload) THEN e.payload ELSE '{}' END, '$.source')='user'
"#;

/// The binding that must stay valid while the manager reads a native conversation.
#[derive(Debug, Eq, PartialEq)]
pub struct AgentHistoryBinding {
	current_thread: Option<String>,
	assigned: bool,
	/// Only the owner can enumerate earlier thread revisions of this work.
	pub owned: bool,
	/// Title shown on the last delivered reference to this exact thread.
	pub reference_title: Option<String>,
}

impl SqliteStore {
	/// A delivered user message grants only the exact referenced work and thread.
	pub async fn agent_has_task_reference(
		&self,
		recipient: String,
		target: String,
		thread: String,
	) -> Result<bool, StoreError> {
		self.run(move |connection| {
			connection
				.query_row(
					&format!(
						"SELECT EXISTS(SELECT 1 FROM ({DELIVERED}) WHERE work=?2 AND thread=?3)"
					),
					rusqlite::params![recipient, target, thread],
					|row| row.get(0),
				)
				.map_err(|error| error::sqlite_error(error).into())
		})
		.await
	}

	/// Resolve the exact work that the user selected for this thread.
	pub async fn agent_task_reference_target(
		&self,
		recipient: String,
		thread: String,
	) -> Result<Option<String>, StoreError> {
		self.run(move |connection| {
			connection
				.query_row(
					&format!(
						"SELECT work FROM ({DELIVERED}) WHERE thread=?2 ORDER BY work LIMIT 1"
					),
					[recipient, thread],
					|row| row.get(0),
				)
				.optional()
				.map_err(|error| error::sqlite_error(error).into())
		})
		.await
	}

	/// Check an exact thread by following the task's ancestors up to the first manager.
	/// This is the reverse of the descent in `agent_history_scope`.
	pub async fn agent_history_binding(
		&self,
		manager: String,
		work: String,
		thread: String,
	) -> Result<Option<AgentHistoryBinding>, StoreError> {
		self.run(move |connection| {
			let sql = format!(
				r#"
				WITH RECURSIVE ancestors(id) AS (
				    SELECT ?2
				    UNION
				    SELECT w.parent_goal_id FROM ancestors a JOIN agent_work_items w ON w.id=a.id
				    WHERE w.parent_goal_id IS NOT NULL AND NOT EXISTS (SELECT 1 FROM agents WHERE id=a.id)
				), binding AS (
				    SELECT codex_thread_id,
				           EXISTS (SELECT 1 FROM ancestors WHERE id=?1) AS owned,
				           EXISTS (SELECT 1 FROM agent_managed_conversations
				                   WHERE agent_id=?1 AND conversation_id=?2) AS assigned
				    FROM agent_work_items WHERE id=?2 AND EXISTS (SELECT 1 FROM agents WHERE id=?1)
				)
				SELECT codex_thread_id,owned,assigned,reference_title FROM binding
				LEFT JOIN (SELECT reference_title,event_id FROM ({DELIVERED})
				           WHERE work=?2 AND thread=?3 ORDER BY event_id DESC LIMIT 1) ON true
				WHERE ((owned OR assigned) AND codex_thread_id=?3)
				   OR (owned AND EXISTS (SELECT 1 FROM agent_thread_revisions
				                         WHERE work_id=?2 AND old_thread_id=?3))
				   OR event_id IS NOT NULL"#
			);

			connection
				.prepare_cached(&sql)
				.map_err(error::sqlite_error)?
				.query_row([manager, work, thread], |row| {
					Ok(AgentHistoryBinding {
						current_thread: row.get(0)?,
						owned: row.get(1)?,
						assigned: row.get(2)?,
						reference_title: row
							.get::<_, Option<String>>(3)?
							.map(|s| crate::bounded_conversation_title(&s)),
					})
				})
				.optional()
				.map_err(|error| error::sqlite_error(error).into())
		})
		.await
	}

	/// Read the manager's searchable native thread IDs and their work IDs in one snapshot.
	/// Stop at other managers. Only owned work includes all previous thread revisions.
	pub async fn agent_history_scope(
		&self,
		manager: String,
	) -> Result<BTreeMap<String, String>, StoreError> {
		self.run(move |connection| {
			let sql = format!(
				r#"
				WITH RECURSIVE owned(id) AS (
				    SELECT id FROM agents WHERE id=?1
				    UNION
				    SELECT w.id FROM agent_work_items w JOIN owned o ON w.parent_goal_id=o.id
				    WHERE NOT EXISTS (SELECT 1 FROM agents a WHERE a.id=w.id)
				), selected(work,thread) AS (
				    SELECT w.id,w.codex_thread_id FROM agent_work_items w JOIN owned o ON o.id=w.id
				    UNION ALL
				    SELECT r.work_id,r.old_thread_id FROM agent_thread_revisions r JOIN owned o ON o.id=r.work_id
				    UNION ALL
				    SELECT w.id,w.codex_thread_id FROM agent_managed_conversations m
				    JOIN agent_work_items w ON w.id=m.conversation_id WHERE m.agent_id=?1
				    UNION ALL
				    SELECT work,thread FROM ({DELIVERED})
				)
				SELECT thread,min(work) FROM selected
				WHERE thread<>'' AND EXISTS (SELECT 1 FROM owned)
				GROUP BY thread"#
			);
			let mut query = connection.prepare_cached(&sql).map_err(error::sqlite_error)?;

			query
				.query_map([manager], |row| Ok((row.get(0)?, row.get(1)?)))
				.map_err(error::sqlite_error)?
				.collect::<Result<_, _>>()
				.map_err(|error| error::sqlite_error(error).into())
		})
		.await
	}
}

impl SqliteStore {
	/// Read a bounded set of reference receipts, including queued input.
	pub async fn agent_context_references(&self) -> Result<Vec<AgentContextReference>, StoreError> {
		self.run(|connection| {
            let mut statement = connection.prepare(
                "SELECT e.id,e.work_item_id,json_extract(r.value,'$.workId'),json_extract(r.value,'$.threadId'),CASE WHEN e.delivery_work_item_id=e.work_item_id THEN NULLIF(e.delivered_turn_id,'') END
                 FROM agent_inbox_events e, json_each(CASE WHEN json_valid(e.payload) THEN e.payload ELSE '{}' END,'$.options.taskReferences') r
                 WHERE e.event_kind='user_message' AND r.type='object'
                 AND json_extract(CASE WHEN json_valid(e.payload) THEN e.payload ELSE '{}' END,'$.source')='user'
                 AND (e.disposition IS NULL OR (e.delivery_work_item_id=e.work_item_id AND e.delivered_turn_id IS NOT NULL AND e.delivered_turn_id<>''))
                 ORDER BY e.id DESC LIMIT 501"
            ).map_err(error::sqlite_error)?;
            let rows = statement.query_map([], |row| Ok(AgentContextReference {
                event_id: row.get(0)?, recipient_work_id: row.get(1)?, source_work_id: row.get(2)?, source_thread_id: row.get(3)?, delivery_turn_id: row.get(4)?,
            })).map_err(error::sqlite_error)?;

            rows.collect::<Result<Vec<_>,_>>().map_err(|e| error::sqlite_error(e).into())
        }).await
	}
}

/// A persisted, explicitly selected context reference. Delivery is not proof of reading.
#[derive(Clone, Debug)]
pub struct AgentContextReference {
	pub event_id: i64,
	pub recipient_work_id: String,
	pub source_work_id: String,
	pub source_thread_id: String,
	pub delivery_turn_id: Option<String>,
}

/// Validate references in the same write transaction that accepts the user input.
pub(crate) fn validate_references(
	connection: &Connection,
	payload: &str,
) -> Result<(), StoreError> {
	let Ok(value) = serde_json::from_str::<Value>(payload) else {
		return Ok(());
	};
	let Some(references) = value.pointer("/options/taskReferences") else {
		return Ok(());
	};
	let references = references
		.as_array()
		.ok_or(StoreError::InvalidInput("task references must be an array"))?;

	if references.len() > 16 || (!references.is_empty() && value["source"] != "user") {
		return Err(StoreError::InvalidInput("invalid task reference authority or count"));
	}

	let mut seen = HashSet::new();

	for reference in references {
		let object =
			reference.as_object().ok_or(StoreError::InvalidInput("invalid task reference"))?;

		if object.len() != 3 {
			return Err(StoreError::InvalidInput("invalid task reference fields"));
		}

		let target = field(reference, "workId", 512)?;
		let thread = field(reference, "threadId", 512)?;
		let _title = field(reference, "title", 1_024)?;

		if !seen.insert((target, thread)) {
			return Err(StoreError::InvalidInput("duplicate task reference"));
		}

		let current: bool = connection
			.query_row(
				"SELECT EXISTS(SELECT 1 FROM agent_work_items WHERE id=?1 AND codex_thread_id=?2 UNION ALL SELECT 1 FROM agent_thread_revisions WHERE work_id=?1 AND old_thread_id=?2)",
				rusqlite::params![target, thread],
				|row| row.get(0),
			)
			.map_err(error::sqlite_error)?;

		if !current {
			return Err(StoreError::InvalidInput("referenced task changed; select it again"));
		}
	}

	Ok(())
}

fn field<'a>(reference: &'a Value, key: &str, max: usize) -> Result<&'a str, StoreError> {
	reference[key]
		.as_str()
		.filter(|s| !s.is_empty() && s.len() <= max)
		.ok_or(StoreError::InvalidInput("invalid task reference field"))
}
