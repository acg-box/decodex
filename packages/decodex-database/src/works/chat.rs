//! Reply shortcuts use resolved internal receipts. They never queue input or grant authority.
use rusqlite::{Connection, OptionalExtension as _, TransactionBehavior};

use crate::works::{self, SqliteStore, StoreError, error, feedback};
use decodex_core::{
	BlobHash,
	work::{FeedbackKind, WorkFeedback, WorkResult, WorkTurnLink},
};

impl SqliteStore {
	/// Prepare an editable note in the owner's current reply. The user records feedback separately.
	pub async fn propose_work_feedback(
		&self,
		actor: String,
		thread: String,
		turn: String,
		command: String,
		entry: WorkFeedback,
	) -> Result<(), StoreError> {
		works::text(&command, 512)?;

		if !matches!(
			entry.feedback,
			FeedbackKind::Observation | FeedbackKind::Correction | FeedbackKind::Preference
		) {
			return Err(works::invalid("Only the user can compare outcomes or choose a method."));
		}

		works::text(&entry.finding, 3_072)?;

		if let Some(source) = &entry.source {
			works::text(source, 1_024)?;
		}

		self.run(move |c| {
			let tx = c
				.transaction_with_behavior(TransactionBehavior::Immediate)
				.map_err(error::sqlite_error)?;

			feedback::validate(&tx, &actor, &entry)?;

			let work = entry.work_id.clone();

			link(&tx, &actor, &work, &command, Some((&thread, &turn, entry)))?;

			tx.commit().map_err(error::sqlite_error)?;

			Ok(())
		})
		.await
	}
}

pub(super) fn link(
	c: &Connection,
	actor: &str,
	work: &str,
	command: &str,
	proposal: Option<(&str, &str, WorkFeedback)>,
) -> Result<(), StoreError> {
	// Keep the files at their original answer. A later confirmation needs no
	// second link to a task panel. Feedback proposals still need their own UI.
	if proposal.is_none() && c.query_row(
        "SELECT EXISTS(SELECT 1 FROM works w JOIN agent_inbox_events e ON e.work_item_id=w.owner_agent_id
         WHERE w.id=?1 AND w.owner_agent_id=?2 AND e.event_kind='assistant_internal_work_link'
         AND json_extract(e.payload,'$.work_id')=w.id
         AND json_extract(e.payload,'$.requirements_id')=w.requirements_id
         AND json_extract(e.payload,'$.result_id') IN (SELECT value FROM json_each(w.assessment_json,'$.result_ids')))",
        rusqlite::params![work,actor],|row|row.get::<_,bool>(0)
    ).map_err(error::sqlite_error)? {
        return Ok(());
    }

	let title = c
		.query_row(
			"SELECT title FROM works WHERE id=?1 AND owner_agent_id=?2",
			rusqlite::params![work, actor],
			|r| r.get(0),
		)
		.map_err(error::sqlite_error)?;
	let expected = proposal.as_ref().map(|(thread, turn, _)| (*thread, *turn));
	let draft = proposal.map(|(_, _, entry)| Box::new(entry));

	attach(
		c,
		actor,
		command,
		WorkTurnLink::Delivery { work_id: work.into(), title, draft, feedback_saved: false },
		expected,
	)
}

pub(super) fn attach(
	c: &Connection,
	actor: &str,
	command: &str,
	link: WorkTurnLink,
	expected: Option<(&str, &str)>,
) -> Result<(), StoreError> {
	let active: Option<(String, String)> = c
		.query_row(
			"SELECT codex_thread_id,active_turn_id FROM agent_work_items
         WHERE id=?1 AND codex_thread_id IS NOT NULL AND dispatch_state='running'",
			[actor],
			|r| Ok((r.get(0)?, r.get(1)?)),
		)
		.optional()
		.map_err(error::sqlite_error)?;
	let stale = || works::invalid("The original reply is no longer active.");
	let Some((thread, turn)) = active else {
		// An acceptance can stand alone. Never attach a draft to an unrelated later reply.
		return if expected.is_none() { Ok(()) } else { Err(stale()) };
	};

	if expected.is_some_and(|(t, r)| thread != t || turn != r) {
		return Err(stale());
	}

	let key =
		BlobHash::digest(works::encode(&(actor, command, expected.is_some()))?.as_bytes()).to_hex();

	insert(c, actor, &thread, &turn, &key, &link, expected.is_some())
}

pub(super) fn review(result: &WorkResult, file_version: bool) -> WorkTurnLink {
	WorkTurnLink::Review {
		work_id: result.work_id.clone(),
		requirements_id: result.requirements_id.clone(),
		result_id: result.id.clone(),
		file_version,
	}
}

// A writer can return after its caller has finished or started another turn.
// The receipt identifies the original turn. Never infer it from current focus.
pub(super) fn draft(
	c: &Connection,
	thread: &str,
	turn: &str,
	result: &WorkResult,
) -> Result<(), StoreError> {
	let actor = &result.agent_id;
	let key = BlobHash::digest(works::encode(&("draft", actor, &result.id))?.as_bytes()).to_hex();
	let valid: bool = c.query_row(
		"SELECT EXISTS(SELECT 1 FROM work_results r JOIN works w ON w.id=r.work_id
		 WHERE r.id=?1 AND r.work_id=?2 AND w.owner_agent_id=?3 AND r.record_json=?4
		 AND NOT EXISTS(SELECT 1 FROM agent_inbox_events WHERE source_event_id=json_array('work/turn',?5,?6)||'/'||?7)
		 AND (EXISTS(SELECT 1 FROM agent_work_items WHERE id=?3 AND codex_thread_id=?5 AND active_turn_id=?6 AND dispatch_state='running')
		      OR EXISTS(SELECT 1 FROM agent_inbox_events WHERE source_event_id=json_array('turn/completed',?5,?6)
		        AND work_item_id=?3 AND event_kind IN ('agent_turn_completed','worker_turn_completed'))))",
		rusqlite::params![result.id,result.work_id,actor,works::encode(result)?,thread,turn,key], |row|row.get(0)
	).map_err(error::sqlite_error)?;

	if valid {
		insert(c, actor, thread, turn, &key, &review(result, true), false)?;
	}

	Ok(())
}

fn insert(
	c: &Connection,
	actor: &str,
	thread: &str,
	turn: &str,
	key: &str,
	link: &WorkTurnLink,
	required: bool,
) -> Result<(), StoreError> {
	let payload = works::encode(link)?;
	let now = crate::unix_micros()?;
	// Limit the optional controls on one timeline boundary. Keep a confirmed
	// delivery even without a shortcut. A draft needs the same receipt in
	// both views, so tell the caller if it cannot be stored.
	let (count, bytes): (u32, u32) = c
		.query_row(
			"SELECT count(*),coalesce(sum(length(CAST(payload AS BLOB))),0) FROM agent_inbox_events
		 WHERE source_event_id BETWEEN json_array('work/turn',?1,?2)||'/'
		 AND json_array('work/turn',?1,?2)||'/~'
		 AND source_event_id<>json_array('work/turn',?1,?2)||'/'||?3",
			rusqlite::params![thread, turn, key],
			|r| Ok((r.get(0)?, r.get(1)?)),
		)
		.map_err(error::sqlite_error)?;

	if count >= 8 || bytes as usize + payload.len() > 12 * 1_024 {
		return if !required {
			Ok(())
		} else {
			Err(works::invalid(
				"This reply cannot hold another feedback draft. Use a shorter note or a new reply.",
			))
		};
	}

	// The suffix is hexadecimal. The timeline can use one indexed prefix range per turn.
	let inserted = c.execute(
        "INSERT INTO agent_inbox_events(source_event_id,work_item_id,event_kind,payload,created_at_micros,
            disposition,disposition_note,disposed_at_micros)
         VALUES(json_array('work/turn',?1,?2)||'/'||?3,?4,'assistant_internal_work_link',?5,?6,
            'resolved','Linked to the original reply.',?6)
         ON CONFLICT(source_event_id) DO NOTHING",
        rusqlite::params![thread,turn,key,actor,payload,now],
    ).map_err(error::sqlite_error)?;

	if inserted == 0 {
		let same: bool = c.query_row(
            "SELECT work_item_id=?4 AND payload=?5 AND event_kind='assistant_internal_work_link'
            FROM agent_inbox_events WHERE source_event_id=json_array('work/turn',?1,?2)||'/'||?3",
            rusqlite::params![thread,turn,key,actor,payload], |r| r.get(0),
        ).map_err(error::sqlite_error)?;

		if !same {
			return Err(super::conflict());
		}
	}

	Ok(())
}
