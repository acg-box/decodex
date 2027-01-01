//! A plan stores a proposal, not permission to execute. The local decision creates
//! the graph inside the same transaction and uses normal assignment admission.
use std::collections::HashMap;

use rusqlite::{Connection, OptionalExtension as _, Transaction};
use sha2::{Digest as _, Sha256};

use crate::works::{self, StoreError, chat, commands, error, inputs};
use decodex_core::work::{
	PlanAssignment, PlanChoice, PlanProposal, PlanStart, PlanSummary, WORK_PAGE_SIZE, Work,
	WorkCommand, WorkMapQuery, WorkPlan, WorkRequirements, WorkScope, WorkState, WorkTurnLink,
};

pub(super) fn check_project(
	c: &Connection,
	actor: &str,
	project: Option<&str>,
) -> Result<(), StoreError> {
	if let Some(project) = project {
		let member: bool = c
			.query_row(
				"SELECT EXISTS(SELECT 1 FROM projects p WHERE p.id=?1 AND
                (p.lead_agent_id=?2 OR EXISTS(SELECT 1 FROM project_agents a
                  WHERE a.project_id=p.id AND a.agent_id=?2)))",
				rusqlite::params![project, actor],
				|r| r.get(0),
			)
			.map_err(error::sqlite_error)?;

		if !member {
			return Err(works::invalid("The owner does not belong to this project."));
		}
	}

	Ok(())
}

pub(super) fn propose(
	c: &Connection,
	actor: &str,
	id: &str,
	plan: &WorkPlan,
	user: bool,
) -> Result<(), StoreError> {
	works::authority(c, actor, &plan.source, user)?;

	check_scope(c, actor, plan)?;

	c.execute(
		"INSERT INTO work_plans(command_id,project_id,title,state) VALUES(?1,?2,?3,'draft')",
		rusqlite::params![id, plan.project_id, plan.title],
	)
	.map_err(error::sqlite_error)?;

	if !user {
		chat::attach(
			c,
			actor,
			id,
			WorkTurnLink::Plan { saved: false, plan_id: id.to_owned(), title: plan.title.clone() },
			None,
		)?;
	}

	Ok(())
}

pub(super) fn pending(
	c: &Connection,
	query: &WorkMapQuery,
) -> Result<Vec<PlanSummary>, StoreError> {
	if query.after.is_some() || matches!(query.scope, WorkScope::Plan(_)) {
		return Ok(Vec::new());
	}

	let owner = match &query.scope {
		WorkScope::Owner(id) => Some(id),
		_ => None,
	};
	let mut statement = c.prepare_cached(
		"SELECT p.command_id,cmd.agent_id,p.project_id,p.title,json_array_length(cmd.command_json,'$.plan.steps')
		 FROM work_plans p JOIN work_commands cmd ON cmd.id=p.command_id
		 WHERE p.state='draft' AND (?1 IS NULL OR p.project_id=?1) AND (?2 IS NULL OR cmd.agent_id=?2)
		 ORDER BY cmd.rowid LIMIT ?3"
	).map_err(error::sqlite_error)?;

	statement
		.query_map(
			rusqlite::params![query.scope.project_id(), owner, WORK_PAGE_SIZE as i64],
			|row| {
				Ok(PlanSummary {
					id: row.get(0)?,
					owner_agent_id: row.get(1)?,
					project_id: row.get(2)?,
					title: row.get(3)?,
					outcomes: usize::from(row.get::<_, u8>(4)?),
				})
			},
		)
		.map_err(error::sqlite_error)?
		.collect::<Result<_, _>>()
		.map_err(|e| error::sqlite_error(e).into())
}

pub(super) fn draft(c: &Connection, id: &str) -> Result<Option<Box<PlanProposal>>, StoreError> {
	let selected = c
		.query_row(
			"SELECT cmd.agent_id,cmd.command_json,p.project_id FROM work_plans p
		 JOIN work_commands cmd ON cmd.id=p.command_id WHERE p.state='draft' AND p.command_id=?1",
			[id],
			|r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
		)
		.optional()
		.map_err(error::sqlite_error)?;
	let Some((owner_agent_id, json, project)) = selected else { return Ok(None) };
	let WorkCommand::ProposePlan { mut plan } = works::decode(json)? else {
		return Err(works::conflict());
	};

	// The immutable receipt keeps the original project. The current plan can be detached.
	plan.project_id = project;

	Ok(Some(Box::new(PlanProposal { id: id.into(), owner_agent_id, plan })))
}

pub(super) fn preview(c: &Connection, id: &str) -> Result<PlanStart, StoreError> {
	let assignments: Vec<PlanAssignment> = super::json_rows(
		c,
		"SELECT json_object('work_id',w.id,'goal',r.goal,'criteria',r.criteria)
         FROM works w JOIN work_requirements r ON r.work_id=w.id AND r.id=w.requirements_id
         JOIN work_plan_items m ON m.work_id=w.id
         WHERE m.plan_id=?1 AND w.state IN ('open','blocked') ORDER BY m.position",
		rusqlite::params![id],
	)?;

	Ok(PlanStart { revision: revision(c)?, assignments })
}

pub(super) fn start(
	c: &Transaction<'_>,
	actor: &str,
	id: &str,
	project: Option<&str>,
	expected: i64,
	user: bool,
) -> Result<(), StoreError> {
	let plan = authorized(c, actor, id, "saved", project, user)?;

	check_scope(c, actor, &plan)?;

	let current = preview(c, id)?;

	if expected != current.revision || current.assignments.is_empty() {
		return Err(works::conflict());
	}

	for a in current.assignments {
		let work = super::read_work(c, &a.work_id)?;

		if work.owner_agent_id != actor || work.project_id != plan.project_id {
			return Err(works::conflict());
		}

		commands::queue(c, &work)?;
	}

	c.execute("UPDATE work_plans SET state='started' WHERE command_id=?1", [id])
		.map_err(error::sqlite_error)?;

	Ok(())
}

pub(super) fn resolve(
	c: &Transaction<'_>,
	actor: &str,
	proposal_id: &str,
	project: Option<&str>,
	choice: PlanChoice,
	user: bool,
) -> Result<(), StoreError> {
	let plan = authorized(c, actor, proposal_id, "draft", project, user)?;

	if choice == PlanChoice::Dismiss {
		c.execute("DELETE FROM work_plans WHERE command_id=?1", [proposal_id])
			.map_err(error::sqlite_error)?;

		return Ok(());
	}

	check_scope(c, actor, &plan)?;

	c.execute("UPDATE work_plans SET state='saved' WHERE command_id=?1", [proposal_id])
		.map_err(error::sqlite_error)?;

	let digest: String =
		Sha256::digest(proposal_id.as_bytes()).iter().map(|b| format!("{b:02x}")).collect();
	let prefix = format!("plan-{digest}");
	let mut previous = HashMap::<String, String>::new();

	for (n, step) in plan.steps.into_iter().enumerate() {
		let id = format!("{prefix}-{n}");
		let work = Work {
			id: id.clone(),
			project_id: plan.project_id.clone(),
			owner_agent_id: actor.into(),
			title: step.title,
			requirements: WorkRequirements {
				id: "r1".into(),
				goal: step.goal,
				criteria: step.criteria,
				source: plan.source.clone(),
			},
			state: WorkState::Open,
			reason: None,
			resume_condition: None,
			user_hold: false,
			assessment: None,
		};

		commands::create(c, actor, &work, true)?;

		c.execute(
			"INSERT INTO work_plan_items(work_id,plan_id,position) VALUES(?1,?2,?3)",
			rusqlite::params![id, proposal_id, n as i64],
		)
		.map_err(error::sqlite_error)?;

		for (i, key) in step.depends_on.iter().enumerate() {
			let provider = previous.get(key).ok_or_else(crate::works::conflict)?;

			inputs::apply(
				c,
				actor,
				WorkCommand::LinkInput {
					id: format!("{id}-input-{i}"),
					work_id: id.clone(),
					expected_requirements: "r1".into(),
					input_work_id: provider.clone(),
					expected_input_requirements: "r1".into(),
					required: true,
				},
				true,
			)?;
		}

		previous.insert(step.key, id);
	}

	if choice == PlanChoice::Start {
		start(c, actor, proposal_id, project, revision(c)?, user)?;
	}

	Ok(())
}

fn check_scope(c: &Connection, actor: &str, plan: &WorkPlan) -> Result<(), StoreError> {
	plan.validate().map_err(crate::works::invalid)?;

	check_project(c, actor, plan.project_id.as_deref())
}

fn authorized(
	c: &Connection,
	actor: &str,
	id: &str,
	state: &str,
	project: Option<&str>,
	user: bool,
) -> Result<WorkPlan, StoreError> {
	if !user {
		return Err(works::invalid("Only the user can resolve a plan."));
	}

	let json: String = c.query_row(
        "SELECT cmd.command_json FROM work_plans p JOIN work_commands cmd ON cmd.id=p.command_id
          WHERE p.command_id=?1 AND cmd.agent_id=?2 AND p.state=?3 AND p.project_id IS ?4",
        rusqlite::params![id, actor, state, project], |r|r.get(0),
    ).optional().map_err(error::sqlite_error)?.ok_or_else(crate::works::conflict)?;
	let WorkCommand::ProposePlan { mut plan } = works::decode(json)? else {
		return Err(works::conflict());
	};

	plan.project_id = project.map(str::to_owned);

	Ok(plan)
}

fn revision(c: &Connection) -> Result<i64, StoreError> {
	Ok(c.query_row("SELECT coalesce(max(rowid),0) FROM work_commands", [], |r| r.get(0))
		.map_err(error::sqlite_error)?)
}
