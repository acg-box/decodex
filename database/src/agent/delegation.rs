//! A parent receives results only while its explicit assignment is outstanding.
use rusqlite::Connection;

use crate::{StoreError, error};

// A parent link alone (for example a side chat) is never a delegation.
// Only an admitted instruction on the exact receiving thread can route a result.
pub(super) fn record_delivery(c: &Connection, work: &str, thread: &str) -> Result<(), StoreError> {
	c.execute(
		"INSERT INTO agent_delegations(work_id,instruction_event_id)
		 SELECT w.id,e.id FROM agent_work_items w JOIN agent_inbox_events e ON e.work_item_id=w.id
		 WHERE w.id=?1 AND w.parent_goal_id IS NOT NULL AND e.delivery_work_item_id=w.id
		   AND e.event_kind='work_instruction' AND e.disposition IS NULL AND e.delivered_turn_id=''
		   AND json_valid(e.payload) AND json_extract(e.payload,'$.source')='agent'
		   AND json_extract(e.payload,'$.threadId')=?2
		 ORDER BY e.id DESC LIMIT 1
		 ON CONFLICT(work_id) DO UPDATE SET instruction_event_id=excluded.instruction_event_id",
		rusqlite::params![work, thread],
	)
	.map_err(error::sqlite_error)?;

	Ok(())
}

pub(super) fn awaiting_result(c: &Connection, work: &str) -> Result<bool, StoreError> {
	c.query_row("SELECT EXISTS(SELECT 1 FROM agent_delegations WHERE work_id=?1)", [work], |row| {
		row.get(0)
	})
	.map_err(|error| error::sqlite_error(error).into())
}

pub(super) fn accept(c: &Connection, work: &str, result: i64) -> Result<(), StoreError> {
	// An older result cannot retire a newer assignment dispatched during its review.
	c.execute(
		"DELETE FROM agent_delegations WHERE work_id=?1 AND instruction_event_id<?2",
		rusqlite::params![work, result],
	)
	.map_err(crate::error::sqlite_error)?;

	Ok(())
}
