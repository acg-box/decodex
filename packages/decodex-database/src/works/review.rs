//! Decisions and Assistant grants are scoped to immutable requirements.
use rusqlite::Connection;

use crate::works::{self, StoreError, error, overview};
use decodex_core::work::{Work, WorkDecision, WorkOverviewGrant, WorkPortfolio, WorkState};

pub(super) fn share(
	c: &Connection,
	w: &Work,
	assistant: &str,
	shared: bool,
	user: bool,
) -> Result<(), StoreError> {
	if !user || w.owner_agent_id == assistant {
		return Err(works::invalid("Only the user can share a Work with a separate Assistant"));
	}

	let changed=if shared {
        c.execute(
            "INSERT INTO work_overview_grants(work_id,requirements_id,assistant_id,granted_at_micros)
             SELECT ?1,?2,id,?4 FROM agents WHERE id=?3 AND assistant=1",
            rusqlite::params![w.id,w.requirements.id,assistant,crate::unix_micros()?])
    } else {
        c.execute(
            "DELETE FROM work_overview_grants WHERE work_id=?1 AND requirements_id=?2 AND assistant_id=?3",
            rusqlite::params![w.id,w.requirements.id,assistant])
    }.map_err(error::sqlite_error)?;

	if changed != 1 {
		return Err(works::conflict());
	}

	Ok(())
}

pub(super) fn ask(c: &Connection, w: &Work, id: &str, question: &str) -> Result<(), StoreError> {
	works::text(id, 512)?;
	works::text(question, 4_096)?;

	if !matches!(w.state, WorkState::Open | WorkState::Blocked) || w.user_hold {
		return Err(works::conflict());
	}

	c.execute(
		"INSERT INTO work_decisions(id,work_id,requirements_id,question,requested_at_micros)
         VALUES(?1,?2,?3,?4,?5)",
		rusqlite::params![id, w.id, w.requirements.id, question, crate::unix_micros()?],
	)
	.map_err(error::sqlite_error)?;

	Ok(())
}

pub(super) fn answer(
	c: &Connection,
	w: &Work,
	id: &str,
	answer: &str,
	user: bool,
) -> Result<(), StoreError> {
	if !user || !matches!(w.state, WorkState::Open | WorkState::Blocked) {
		return Err(works::invalid("Only the user can answer a current question"));
	}

	works::text(answer, 4_096)?;

	let saved = c
		.execute(
			"UPDATE work_decisions SET answer=?4,answered_at_micros=max(requested_at_micros,?5)
         WHERE id=?1 AND work_id=?2 AND requirements_id=?3 AND answer IS NULL",
			rusqlite::params![id, w.id, w.requirements.id, answer, crate::unix_micros()?],
		)
		.map_err(error::sqlite_error)?;

	if saved != 1 {
		return Err(works::conflict());
	}

	Ok(())
}

pub(super) fn pending(c: &Connection, w: &Work) -> Result<bool, StoreError> {
	c.query_row(
		"SELECT EXISTS(SELECT 1 FROM work_decisions WHERE work_id=?1 AND requirements_id=?2
        AND answer IS NULL)",
		rusqlite::params![w.id, w.requirements.id],
		|r| r.get(0),
	)
	.map_err(|e| error::sqlite_error(e).into())
}

pub(super) fn read(
	c: &Connection,
	p: &mut WorkPortfolio,
	actor: Option<&str>,
	selected: &str,
) -> Result<(), StoreError> {
	if actor.is_none() {
		let mut grants = c
			.prepare(
				"SELECT g.work_id,g.requirements_id,g.assistant_id FROM work_overview_grants g
             JOIN works w ON w.id=g.work_id AND w.requirements_id=g.requirements_id
             JOIN agents a ON a.id=g.assistant_id AND a.assistant=1
             WHERE g.work_id IN (SELECT value FROM json_each(?1)) ORDER BY g.work_id",
			)
			.map_err(error::sqlite_error)?;

		p.overview_grants = grants
			.query_map([selected], |r| {
				Ok(WorkOverviewGrant {
					work_id: r.get(0)?,
					requirements_id: r.get(1)?,
					assistant_id: r.get(2)?,
				})
			})
			.map_err(error::sqlite_error)?
			.collect::<Result<Vec<_>, _>>()
			.map_err(error::sqlite_error)?;
	}

	let mut q=c.prepare(
        "SELECT d.id,d.work_id,d.requirements_id,d.question,d.requested_at_micros,d.answer,d.answered_at_micros
         FROM work_decisions d JOIN works w ON w.id=d.work_id
         WHERE d.work_id IN (SELECT value FROM json_each(?1)) AND (?2 IS NULL OR w.owner_agent_id=?2)
         ORDER BY d.requirements_id=w.requirements_id DESC,d.answer IS NULL DESC,d.rowid DESC LIMIT ?3"
    ).map_err(error::sqlite_error)?;

	p.decisions = q
		.query_map(rusqlite::params![selected, actor, super::WORK_PAGE_SIZE as i64 + 1], |r| {
			Ok(WorkDecision {
				id: r.get(0)?,
				work_id: r.get(1)?,
				requirements_id: r.get(2)?,
				question: r.get(3)?,
				requested_at_micros: r.get(4)?,
				answer: r.get(5)?,
				answered_at_micros: r.get(6)?,
			})
		})
		.map_err(error::sqlite_error)?
		.collect::<Result<Vec<_>, _>>()
		.map_err(error::sqlite_error)?;

	overview::cap(&mut p.decisions, &mut p.has_more);

	let bindings = rusqlite::params![selected, actor, super::WORK_PAGE_SIZE as i64 + 1];

	// The command receipt holds the exact accepted assessment. No second copy can drift.
	p.acceptances = super::json_rows(c,
        "SELECT json_object('work_id',a.work_id,'by_user',json(iif(a.by_user,'true','false')),
            'accepted_at_micros',a.accepted_at_micros,
            'requirements',json_object('id',r.id,'goal',r.goal,'criteria',r.criteria,'source',r.source),
            'assessment',json_extract(cmd.command_json,'$.assessment'))
         FROM work_acceptances a JOIN work_commands cmd ON cmd.id=a.command_id
         JOIN work_requirements r ON r.work_id=a.work_id AND r.id=a.requirements_id
         JOIN works w ON w.id=a.work_id
         WHERE a.work_id IN (SELECT value FROM json_each(?1)) AND (?2 IS NULL OR w.owner_agent_id=?2)
         ORDER BY a.rowid DESC LIMIT ?3", bindings)?;

	overview::cap(&mut p.acceptances, &mut p.has_more);

	p.reuses=super::json_rows(c,
        "SELECT json_object('work_id',u.work_id,'requirements_id',u.requirements_id,
            'result_id',u.result_id,'assessment',u.assessment)
         FROM work_result_reuse u JOIN works w ON w.id=u.work_id AND w.requirements_id=u.requirements_id
         WHERE u.work_id IN (SELECT value FROM json_each(?1)) AND (?2 IS NULL OR w.owner_agent_id=?2)
         ORDER BY u.rowid DESC LIMIT ?3",bindings)?;

	overview::cap(&mut p.reuses, &mut p.has_more);

	Ok(())
}
