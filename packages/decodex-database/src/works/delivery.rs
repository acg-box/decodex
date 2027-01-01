//! Read the exact current goal and user decisions before assessing a delivery.
use rusqlite::{Connection, OptionalExtension as _};

use crate::works::{self, SqliteStore, StoreError, commands, error};
use decodex_core::{
	BlobHash,
	work::{WorkCommand, WorkDecision, WorkRequirements},
};

/// Owner-visible requirements and answers. Private dependencies stay in the service.
pub struct WorkDelivery {
	/// Current criteria and original authority.
	pub requirements: WorkRequirements,
	/// User decisions for this revision only.
	pub decisions: Vec<WorkDecision>,
	/// Local evidence to check again inside the commit transaction.
	pub version: String,
}

impl SqliteStore {
	/// Check the same conditions as completion without creating a command receipt.
	pub async fn work_delivery(
		&self,
		actor: String,
		command: WorkCommand,
	) -> Result<WorkDelivery, StoreError> {
		let WorkCommand::Complete { work_id, expected_requirements, assessment } = command else {
			return Err(works::invalid("Select a delivery to review"));
		};

		self.run(move |c| {
			let tx = c.transaction().map_err(error::sqlite_error)?;
			let w = commands::check_delivery(
				&tx,
				&actor,
				&work_id,
				&expected_requirements,
				&assessment,
			)?;
			let (version, _) = evidence(&tx, &actor, &work_id)?.ok_or_else(super::conflict)?;
			let decisions = works::json_rows(
				&tx,
				"SELECT json_object('id',id,'work_id',work_id,'requirements_id',requirements_id,
				'question',question,'answer',answer,'requested_at_micros',requested_at_micros,
				'answered_at_micros',answered_at_micros) FROM work_decisions
				WHERE work_id=?1 AND requirements_id=?2 ORDER BY rowid",
				rusqlite::params![work_id, expected_requirements],
			)?;

			tx.commit().map_err(error::sqlite_error)?;

			Ok(WorkDelivery { requirements: w.requirements, decisions, version })
		})
		.await
	}

	/// Record the Agent assessment only if the evidence is still current.
	pub async fn accept_work_delivery(
		&self,
		actor: String,
		id: String,
		command: WorkCommand,
		version: String,
	) -> Result<(), StoreError> {
		self.commit_work_command(actor, id, command, false, Some(version), None).await
	}
}

/// Only observe local facts. Materials, results, decisions and feedback are append-only.
/// A pause defers observation. Neither the clock nor unrelated conversations are evidence.
pub(crate) fn evidence(
	c: &Connection,
	owner: &str,
	work: &str,
) -> Result<Option<(String, bool)>, StoreError> {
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
