//! Only the user links Works. A link never grants access to another Agent's evidence.
use rusqlite::{Connection, OptionalExtension as _};

use crate::works::{self, SqliteStore, StoreError, WORK_PAGE_SIZE, error, overview};
use decodex_core::work::{InputEvidence, Work, WorkCommand, WorkPortfolio, WorkResult, WorkState};

impl SqliteStore {
	/// Resolve evidence internally before the runtime rechecks it. Never expose a source to its
	/// consumer.
	pub async fn work_input_results(
		&self,
		actor: String,
		work: String,
		revision: String,
		checks: Vec<String>,
	) -> Result<Vec<WorkResult>, StoreError> {
		self.run(move |c| {
			let tx = c.transaction().map_err(error::sqlite_error)?;
			let w = works::owner(&tx, &work, &actor, &revision)?;

			verify(&tx, &w, &checks)?;

			let results = super::json_rows(
				&tx,
				"SELECT r.record_json FROM active_work_inputs i JOIN work_results r
                ON r.work_id=i.input_work_id AND r.id=i.result_id
                WHERE i.work_id=?1 AND i.status='checked' ORDER BY i.check_id",
				[work],
			)?;

			tx.commit().map_err(error::sqlite_error)?;

			Ok(results)
		})
		.await
	}
}

pub(super) fn apply(
	c: &Connection,
	actor: &str,
	command: WorkCommand,
	user: bool,
) -> Result<(), StoreError> {
	if !user {
		return Err(works::invalid("Only the user can change Work dependencies"));
	}

	match command {
		WorkCommand::LinkInput {
			id,
			work_id,
			expected_requirements,
			input_work_id,
			expected_input_requirements,
			required,
		} => {
			works::text(&id, 512)?;

			let w = works::owner(c, &work_id, actor, &expected_requirements)?;

			editable(&w)?;

			let source = works::read_work(c, &input_work_id)?;

			if source.id == w.id
				|| source.requirements.id != expected_input_requirements
				|| (required && source.state == WorkState::Cancelled)
			{
				return Err(works::conflict());
			}
			if required && cyclic(c, &work_id, &input_work_id)? {
				return Err(works::invalid(
					"These Works would wait for each other. Add a reference instead.",
				));
			}

			let full: bool = c
				.query_row(
					"SELECT count(*)>=?2 FROM work_links WHERE work_id=?1 AND removed_at_micros IS NULL",
					rusqlite::params![work_id, WORK_PAGE_SIZE as i64],
					|r| r.get(0),
				)
				.map_err(error::sqlite_error)?;

			if full {
				return Err(works::invalid(
					"This Work already has 100 inputs. Remove a link before adding another.",
				));
			}

			let now = crate::unix_micros()?;

			c.execute(
				"INSERT INTO work_links(id,work_id,requirements_id,input_work_id,
                    input_requirements_id,required,linked_at_micros)
                 VALUES(?1,?2,?3,?4,?5,?6,?7)",
				rusqlite::params![
					id,
					work_id,
					expected_requirements,
					input_work_id,
					expected_input_requirements,
					required,
					now
				],
			)
			.map_err(error::sqlite_error)?;
		},
		WorkCommand::UnlinkInput { work_id, expected_requirements, link_id } => {
			let w = works::owner(c, &work_id, actor, &expected_requirements)?;

			editable(&w)?;

			let count = c
				.execute(
					"UPDATE work_links SET removed_at_micros=max(linked_at_micros,?3)
                WHERE id=?1 AND work_id=?2 AND removed_at_micros IS NULL",
					rusqlite::params![link_id, work_id, crate::unix_micros()?],
				)
				.map_err(error::sqlite_error)?;

			if count != 1 {
				return Err(works::conflict());
			}
		},
		command @ WorkCommand::CheckInput { .. } => confirm(c, actor, command)?,
		_ => return Err(works::invalid("Expected a Work dependency command")),
	}

	Ok(())
}

// Compare the complete set, including changes made after the form opened or during a native read.
pub(super) fn verify(c: &Connection, w: &Work, expected: &[String]) -> Result<(), StoreError> {
	let mut statement = c
		.prepare(
			"SELECT check_id,status FROM active_work_inputs WHERE work_id=?1 AND required ORDER BY check_id",
		)
		.map_err(error::sqlite_error)?;
	let mut rows = statement.query([&w.id]).map_err(error::sqlite_error)?;
	let mut sorted = expected.iter().collect::<Vec<_>>();

	sorted.sort_unstable();

	let mut sorted = sorted.into_iter();

	while let Some(row) = rows.next().map_err(error::sqlite_error)? {
		if row.get::<_, String>(1).map_err(error::sqlite_error)? != "checked" {
			return Err(works::invalid("Check all required inputs before accepting delivery."));
		}
		if Some(&row.get::<_, String>(0).map_err(error::sqlite_error)?) != sorted.next() {
			return Err(works::conflict());
		}
	}

	if sorted.next().is_some() {
		return Err(works::conflict());
	}

	Ok(())
}

pub(super) fn read(
	c: &Connection,
	p: &mut WorkPortfolio,
	actor: Option<&str>,
	selected: &str,
) -> Result<(), StoreError> {
	p.input_gates=super::json_rows(c,
        "SELECT json_object('work_id',i.work_id,'check_id',CASE WHEN i.status='checked' THEN i.check_id END)
         FROM active_work_inputs i JOIN works w ON w.id=i.work_id
         WHERE i.work_id IN (SELECT value FROM json_each(?1)) AND i.required AND (?2 IS NULL OR w.owner_agent_id=?2)
         ORDER BY i.work_id,i.id LIMIT ?3",rusqlite::params![selected,actor,WORK_PAGE_SIZE as i64+1])?;

	overview::cap(&mut p.input_gates, &mut p.has_more);

	if actor.is_some() {
		return Ok(());
	}

	// Show incoming edges first so fan-out cannot obscure a required input.
	p.links=super::json_rows(c,
        "WITH edges AS (
            SELECT i.work_id,i.input_work_id AS related,i.id,i.status,i.changed_feedback_id,0 AS downstream
              FROM active_work_inputs i WHERE i.work_id IN(SELECT value FROM json_each(?1))
            UNION ALL
            SELECT i.input_work_id,i.work_id,i.id,i.status,i.changed_feedback_id,1 AS downstream
              FROM active_work_inputs i WHERE i.input_work_id IN(SELECT value FROM json_each(?1))
        )
        SELECT json_object('work_id',e.work_id,'id',e.id,'downstream',json(iif(e.downstream,'true','false')),
            'related_work_id',w.id,'related_title',w.title,'related_requirements_id',w.requirements_id,'state',e.status,'changed_feedback_id',e.changed_feedback_id)
        FROM edges e JOIN works w ON w.id=e.related
        ORDER BY e.downstream,e.status='reference',w.title,e.id LIMIT ?2",rusqlite::params![selected,WORK_PAGE_SIZE as i64+1])?;

	overview::cap(&mut p.links, &mut p.has_more);

	p.input_checks=super::json_rows(c,
        "SELECT json_object('work_id',k.work_id,'id',k.id,'link_id',k.link_id,'requirements_id',k.requirements_id,
            'input_work_id',k.input_work_id,'input_requirements_id',k.input_requirements_id,'checked_at_micros',k.checked_at_micros,
            'evidence',CASE WHEN k.result_id IS NULL THEN json_object('kind','decision','id',k.decision_id)
                          ELSE json_object('kind','result','id',k.result_id,'feedback_id',k.feedback_id) END,
            'assessment',k.assessment)
         FROM work_input_checks k LEFT JOIN active_work_inputs i ON i.id=k.link_id AND i.check_id=k.id
         WHERE k.work_id IN (SELECT value FROM json_each(?1))
         ORDER BY i.id IS NULL,k.rowid DESC LIMIT ?2",rusqlite::params![selected,WORK_PAGE_SIZE as i64+1])?;

	overview::cap(&mut p.input_checks, &mut p.has_more);

	Ok(())
}

fn confirm(c: &Connection, actor: &str, command: WorkCommand) -> Result<(), StoreError> {
	let WorkCommand::CheckInput {
		work_id,
		expected_requirements,
		link_id,
		expected_input_requirements,
		evidence,
		assessment,
	} = command
	else {
		return Err(works::conflict());
	};
	let w = works::owner(c, &work_id, actor, &expected_requirements)?;

	if w.user_hold || w.state == WorkState::Cancelled {
		return Err(works::conflict());
	}

	works::text(&assessment, 4_096)?;

	let source = c
		.query_row(
			"SELECT input_work_id FROM active_work_inputs
                 WHERE id=?1 AND work_id=?2 AND input_requirements_id=?3 AND status='review'",
			rusqlite::params![link_id, work_id, expected_input_requirements],
			|r| r.get::<_, String>(0),
		)
		.optional()
		.map_err(error::sqlite_error)?
		.ok_or_else(crate::works::conflict)?;
	let (result, decision, feedback) = match evidence {
		InputEvidence::Result { id, feedback_id } => {
			let upstream = works::read_work(c, &source)?;

			if upstream.state != WorkState::Completed
				|| !upstream.assessment.is_some_and(|a| {
					a.requirements_id == expected_input_requirements && a.result_ids.contains(&id)
				}) {
				return Err(works::invalid(
					"Select an accepted result from the current requirements.",
				));
			}

			let current:Option<String>=c.query_row(
                "SELECT id FROM current_result_reviews WHERE work_id=?1 AND requirements_id=?2 AND result_id=?3",
                rusqlite::params![source, expected_input_requirements, id], |r| r.get(0)
            ).optional().map_err(error::sqlite_error)?;

			if current != feedback_id {
				return Err(works::invalid(
					"The evidence changed. Refresh the source and check it again.",
				));
			}

			(Some(id), None, feedback_id)
		},
		InputEvidence::Decision { id } => {
			let confirmed: bool = c
				.query_row(
					"SELECT EXISTS(SELECT 1 FROM work_decisions WHERE id=?1 AND work_id=?2
                            AND requirements_id=?3 AND answer IS NOT NULL)",
					rusqlite::params![id, source, expected_input_requirements],
					|r| r.get(0),
				)
				.map_err(error::sqlite_error)?;

			if !confirmed {
				return Err(works::invalid(
					"Select a recorded answer from the current requirements.",
				));
			}

			(None, Some(id), None)
		},
	};
	let now = crate::unix_micros()?;

	c.execute(
		"INSERT INTO work_input_checks(link_id,work_id,input_work_id,requirements_id,
                    input_requirements_id,result_id,decision_id,assessment,checked_at_micros,feedback_id)
                 VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10)",
		rusqlite::params![
			link_id,
			work_id,
			source,
			expected_requirements,
			expected_input_requirements,
			result,
			decision,
			assessment,
			now,
			feedback
		],
	)
	.map_err(error::sqlite_error)?;

	Ok(())
}

fn editable(w: &Work) -> Result<(), StoreError> {
	if w.user_hold || !matches!(w.state, WorkState::Open | WorkState::Blocked) {
		return Err(works::conflict());
	}

	Ok(())
}

fn cyclic(c: &Connection, work: &str, input: &str) -> Result<bool, StoreError> {
	Ok(c.query_row(
		"WITH RECURSIVE predecessors(id) AS (
          SELECT ?1 UNION
          SELECT l.input_work_id FROM work_links l JOIN predecessors p ON l.work_id=p.id
          WHERE l.required AND l.removed_at_micros IS NULL
        ) SELECT EXISTS(SELECT 1 FROM predecessors WHERE id=?2)",
		rusqlite::params![input, work],
		|r| r.get(0),
	)
	.map_err(error::sqlite_error)?)
}
