use rusqlite::{Connection, Transaction};

use crate::{
	EnqueueAgentEvent, StoreError, agent, error,
	works::{self, collaboration},
};
use decodex_core::work::{
	DecisionReply, Material, NativeContribution, Work, WorkAssessment, WorkCommand, WorkNext,
	WorkRequirements, WorkResult, WorkState,
};

pub(super) fn apply(
	c: &Transaction<'_>,
	actor: &str,
	command_id: &str,
	command: WorkCommand,
	user: bool,
) -> Result<(), StoreError> {
	match command {
		WorkCommand::ProposePlan { plan } =>
			works::plans::propose(c, actor, command_id, &plan, user),
		WorkCommand::ResolvePlan { proposal_id, expected_project_id, choice } =>
			works::plans::resolve(
				c,
				actor,
				&proposal_id,
				expected_project_id.as_deref(),
				choice,
				user,
			),
		WorkCommand::StartPlan { proposal_id, expected_project_id, expected_revision } =>
			works::plans::start(
				c,
				actor,
				&proposal_id,
				expected_project_id.as_deref(),
				expected_revision,
				user,
			),
		command @ (WorkCommand::PlanReview { .. }
		| WorkCommand::CancelReview { .. }
		| WorkCommand::RecordFeedback { .. }) => works::feedback::apply(c, actor, command, user),
		command @ (WorkCommand::LinkInput { .. }
		| WorkCommand::CheckInput { .. }
		| WorkCommand::UnlinkInput { .. }) => works::inputs::apply(c, actor, command, user),
		WorkCommand::KeepResponse { response } => keep_response(c, actor, response, user),
		WorkCommand::ShareOverview { work_id, expected_requirements, assistant_id, shared } => {
			let w = works::owner(c, &work_id, actor, &expected_requirements)?;
			works::review::share(c, &w, &assistant_id, shared, user)
		},
		WorkCommand::AskDecision { id, work_id, expected_requirements, question } => {
			let w = works::owner(c, &work_id, actor, &expected_requirements)?;
			works::review::ask(c, &w, &id, &question)
		},
		WorkCommand::AnswerDecision { id, work_id, expected_requirements, answer } => {
			let w = works::owner(c, &work_id, actor, &expected_requirements)?;
			works::review::answer(c, &w, &id, &answer, user)
		},
		WorkCommand::PrepareSubagent { contribution: b } => prepare_subagent(c, actor, b),
		WorkCommand::BindSubagent {
			contribution_id,
			parent_turn_id,
			parent_item_id,
			child_thread_id,
		} => bind_subagent(
			c,
			actor,
			contribution_id,
			parent_turn_id,
			parent_item_id,
			child_thread_id,
		),
		WorkCommand::Create { work } => create(c, actor, &work, user),
		WorkCommand::Assign { work } => {
			if !user {
				return Err(works::invalid("assigning Work requires a user decision"));
			}
			works::plans::check_project(c, actor, work.project_id.as_deref())?;
			create(c, actor, &work, true)?;
			queue(c, &work)
		},
		WorkCommand::Start { work_id, expected_requirements, reply } => {
			if !user {
				return Err(works::invalid("assigning Work requires a user decision"));
			}
			let w = works::owner(c, &work_id, actor, &expected_requirements)?;
			works::active(&w)?;
			works::plans::check_project(c, actor, w.project_id.as_deref())?;
			if let Some(id) = w.requirements.method_decision() {
				works::methods::check(c, actor, w.project_id.as_deref(), id)?;
			}
			if let Some(ref r) = reply {
				works::review::answer(c, &w, &r.id, &r.answer, user)?;
			}
			// The preview is advisory. If any gate changed, roll back the answer too.
			let next = startable(c, &w.id, None)?;
			if next != Some(WorkNext::Ready)
				&& !(reply.is_some() && next == Some(WorkNext::Assigned))
			{
				return Err(works::conflict());
			}
			enqueue(c, &w, reply.as_ref(), next == Some(WorkNext::Assigned))
		},
		WorkCommand::Revise { work_id, expected_requirements, requirements: r } =>
			revise(c, actor, work_id, expected_requirements, r, user),
		WorkCommand::SetHold { work_id, expected_requirements, held } => {
			if !user {
				return Err(works::invalid("Only the user can pause or release Work"));
			}
			let w = works::owner(c, &work_id, actor, &expected_requirements)?;
			if !matches!(w.state, WorkState::Open | WorkState::Blocked) || w.user_hold == held {
				return Err(works::conflict());
			}
			c.execute(
				"UPDATE works SET user_hold=?2 WHERE id=?1",
				rusqlite::params![work_id, held],
			)
			.map_err(crate::error::sqlite_error)?;
			Ok(())
		},
		command @ WorkCommand::SetState { .. } => set_state(c, actor, command, user),
		WorkCommand::AddMaterial { material } => add_material(c, actor, material),
		WorkCommand::RecordResult { result } => record_result(c, actor, result),
		WorkCommand::ReuseResult { work_id, expected_requirements, result_id, assessment } =>
			reuse_result(c, actor, work_id, expected_requirements, result_id, assessment),
		WorkCommand::Complete { work_id, expected_requirements, assessment } =>
			complete(c, actor, work_id, expected_requirements, assessment),
		command => collaboration::apply(c, actor, command),
	}
}

fn prepare_subagent(c: &Connection, actor: &str, b: NativeContribution) -> Result<(), StoreError> {
	let w = works::owner(c, &b.work_id, actor, &b.requirements_id)?;

	works::active(&w)?;
	works::text(&b.id, 512)?;
	works::text(&b.instruction, 16_384)?;

	if b.child_thread_id.is_some() || b.parent_turn_id.is_some() || b.parent_item_id.is_some() {
		return Err(works::invalid("new native contribution must be unbound"));
	}

	c.execute("INSERT INTO native_work_contributions(id,work_id,requirements_id,instruction) VALUES(?1,?2,?3,?4)",rusqlite::params![b.id,b.work_id,b.requirements_id,b.instruction]).map_err(error::sqlite_error)?;

	Ok(())
}

fn bind_subagent(
	c: &Connection,
	actor: &str,
	contribution_id: String,
	parent_turn_id: String,
	parent_item_id: String,
	child_thread_id: String,
) -> Result<(), StoreError> {
	let (work, revision): (String, String) = c
		.query_row(
			"SELECT work_id,requirements_id FROM native_work_contributions WHERE id=?1",
			[&contribution_id],
			|r| Ok((r.get(0)?, r.get(1)?)),
		)
		.map_err(error::sqlite_error)?;

	works::owner(c, &work, actor, &revision)?;

	let n=c.execute("UPDATE native_work_contributions SET child_thread_id=?2,parent_turn_id=?3,parent_item_id=?4 WHERE id=?1 AND child_thread_id IS NULL",rusqlite::params![contribution_id,child_thread_id,parent_turn_id,parent_item_id]).map_err(error::sqlite_error)?;

	if n != 1 {
		return Err(works::conflict());
	}

	Ok(())
}

/// Only an explicit reply may resume a previously delivered assignment.
/// Never stack another turn on a pending dispatch.
pub(super) fn startable(
	c: &Connection,
	work: &str,
	preview_answer: Option<&str>,
) -> Result<Option<WorkNext>, StoreError> {
	use works::overview::Viewer;
	let viewer = preview_answer.map_or(Viewer::User, Viewer::AfterAnswer);
	let page = works::overview::page(c, &Default::default(), viewer, Some(work))?;
	let Some(card) = page.works.first().filter(|card| card.plan.is_none()) else { return Ok(None) };
	if card.next == WorkNext::Assigned {
		let pending: bool = c
			.query_row(
				"SELECT EXISTS(SELECT 1 FROM agent_inbox_events e
			 WHERE e.work_item_id=?1 AND e.event_kind='followup_due'
			 AND e.disposition IS NULL AND e.delivered_turn_id IS NULL
			 AND instr(e.source_event_id,'[\"work_assigned\",')=1
			 AND CASE WHEN json_valid(e.payload) THEN json_extract(e.payload,'$.workId')=?2
			 AND json_extract(e.payload,'$.requirementsId')=?3 END)",
				rusqlite::params![card.owner_agent_id, work, card.requirements_id],
				|row| row.get(0),
			)
			.map_err(error::sqlite_error)?;
		if pending {
			return Ok(None);
		}
	}
	Ok(matches!(card.next, WorkNext::Ready | WorkNext::Assigned).then_some(card.next))
}

pub(super) fn queue(c: &Transaction<'_>, work: &Work) -> Result<(), StoreError> {
	enqueue(c, work, None, false)
}

fn enqueue(
	c: &Transaction<'_>,
	work: &Work,
	reply: Option<&DecisionReply>,
	resume: bool,
) -> Result<(), StoreError> {
	let source = match reply.filter(|_| resume) {
		Some(reply) =>
			serde_json::json!(["work_assigned", work.id, work.requirements.id, reply.id]),
		None => serde_json::json!(["work_assigned", work.id, work.requirements.id]),
	};
	let mut payload = serde_json::json!({
		"workId": work.id, "requirementsId": work.requirements.id,
		"instruction": work.requirements.goal, "criteria": work.requirements.criteria,
		"source": work.requirements.source,
	});
	if let Some(reply) = reply {
		let question: String = c
			.query_row(
				"SELECT question FROM work_decisions WHERE id=?1 AND work_id=?2 AND requirements_id=?3",
				rusqlite::params![reply.id, work.id, work.requirements.id],
				|row| row.get(0),
			)
			.map_err(error::sqlite_error)?;
		payload["decision"] =
			serde_json::json!({"id":reply.id,"question":question,"answer":reply.answer});
	}
	let event = EnqueueAgentEvent {
		source_event_id: source.to_string(),
		work_item_id: work.owner_agent_id.clone(),
		event_kind: "followup_due".into(),
		payload: payload.to_string(),
	};

	agent::insert_event(c, event, false)?;

	Ok(())
}
pub(super) fn create(
	c: &Connection,
	actor: &str,
	work: &Work,
	user: bool,
) -> Result<(), StoreError> {
	works::text(&work.id, 512)?;
	works::text(&work.title, 120)?;

	if work.owner_agent_id != actor
		|| work.state != WorkState::Open
		|| work.assessment.is_some()
		|| work.user_hold
		|| work.reason.is_some()
		|| work.resume_condition.is_some()
	{
		return Err(works::invalid("new Work must be open and owned by its creating Agent"));
	}

	works::authority(c, actor, &work.requirements.source, user)?;
	if let Some(id) = work.requirements.method_decision() {
		works::methods::check(c, actor, work.project_id.as_deref(), id)?;
	}

	c.execute("INSERT INTO works(id,project_id,owner_agent_id,title,requirements_id,state) VALUES(?1,?2,?3,?4,?5,'open')",rusqlite::params![work.id,work.project_id,actor,work.title,work.requirements.id]).map_err(error::sqlite_error)?;

	works::requirements(c, &work.id, &work.requirements)?;

	Ok(())
}

fn revise(
	c: &Connection,
	actor: &str,
	work_id: String,
	expected_requirements: String,
	r: WorkRequirements,
	user: bool,
) -> Result<(), StoreError> {
	let w = works::owner(c, &work_id, actor, &expected_requirements)?;

	if w.state == WorkState::Cancelled {
		return Err(works::invalid("cancelled Work needs a new authorized assignment"));
	}

	works::authority(c, actor, &r.source, user)?;
	if let Some(id) = r.method_decision() {
		works::methods::check(c, actor, w.project_id.as_deref(), id)?;
	}
	works::requirements(c, &work_id, &r)?;

	c.execute("UPDATE agent_inbox_events SET disposition='resolved',disposition_note='Requirements changed before admission; owner must issue a current instruction',disposed_at_micros=max(created_at_micros,?2) WHERE disposition IS NULL AND delivered_turn_id IS NULL AND id IN(SELECT i.event_id FROM collaboration_instructions i JOIN collaboration_requests q ON q.id=i.request_id WHERE q.work_id=?1)",rusqlite::params![work_id,crate::unix_micros()?]).map_err(error::sqlite_error)?;
	c.execute("UPDATE works SET requirements_id=?2,state='open',reason=NULL,resume_condition=NULL,assessment_json=NULL WHERE id=?1",rusqlite::params![work_id,r.id]).map_err(error::sqlite_error)?;

	Ok(())
}

fn set_state(
	c: &Transaction<'_>,
	actor: &str,
	command: WorkCommand,
	user: bool,
) -> Result<(), StoreError> {
	let WorkCommand::SetState { work_id, expected_requirements, state, reason, resume_condition } =
		command
	else {
		return Err(works::invalid("expected state change"));
	};
	let w = works::owner(c, &work_id, actor, &expected_requirements)?;

	if state == WorkState::Completed
		|| w.state == WorkState::Completed
		|| w.state == WorkState::Cancelled
	{
		return Err(works::invalid(
			"completion needs an assessment; reopening needs authorized requirements",
		));
	}
	if w.user_hold && !(user && state == WorkState::Cancelled) {
		return Err(works::invalid("a user hold requires explicit user release"));
	}
	if state == WorkState::Open && (reason.is_some() || resume_condition.is_some()) {
		return Err(works::invalid("Open Work cannot have a blocker"));
	}
	if state == WorkState::Blocked {
		works::text(reason.as_deref().unwrap_or_default(), 4_096)?;
		works::text(resume_condition.as_deref().unwrap_or_default(), 4_096)?;
	}
	if state == WorkState::Cancelled {
		works::text(reason.as_deref().unwrap_or_default(), 4_096)?;
		collaboration::cancel_work(c, &work_id)?;
		crate::agent_schedule::cancel_matching(c, actor, Some(&work_id), &work_id)?;
	}

	c.execute(
		"UPDATE works SET state=?2,reason=?3,resume_condition=?4,user_hold=0 WHERE id=?1",
		rusqlite::params![work_id, works::state_name(state), reason, resume_condition],
	)
	.map_err(error::sqlite_error)?;

	Ok(())
}

fn add_material(c: &Connection, actor: &str, material: Material) -> Result<(), StoreError> {
	let w = works::read_work(c, &material.work_id)?;

	works::owner(c, &w.id, actor, &w.requirements.id)?;
	works::active(&w)?;
	works::text(&material.id, 512)?;
	works::text(&material.title, 1_024)?;
	works::text(&material.reference, 4_096)?;

	c.execute(
		"INSERT INTO work_materials VALUES(?1,?2,?3)",
		rusqlite::params![material.id, material.work_id, works::encode(&material)?],
	)
	.map_err(error::sqlite_error)?;

	Ok(())
}

fn record_result(c: &Connection, actor: &str, result: WorkResult) -> Result<(), StoreError> {
	works::text(&result.id, 512)?;
	works::text(&result.summary, 16_384)?;

	if let Some(binding) = &result.native_contribution_id {
		let valid=c.query_row("SELECT EXISTS(SELECT 1 FROM native_work_contributions WHERE id=?1 AND work_id=?2 AND requirements_id=?3 AND child_thread_id IS NOT NULL)",rusqlite::params![binding,result.work_id,result.requirements_id],|r|r.get::<_,bool>(0)).map_err(error::sqlite_error)?;

		if !valid {
			return Err(works::invalid("native Result requires its exact bound contribution"));
		}
	}

	if result.agent_id != actor {
		return Err(works::invalid("a Result belongs to its actual contributing Agent"));
	}

	let w = works::read_work(c, &result.work_id)?;

	// Old and cancelled contributions are history. They cannot change current business
	// state.
	if let Some(instruction) = &result.instruction_id {
		collaboration::returned(c, actor, &w, &result, instruction)?;
	} else if w.owner_agent_id != actor {
		return Err(works::invalid("foreign Work requires an exact Collaboration instruction"));
	}

	c.execute(
		"INSERT INTO work_results VALUES(?1,?2,?3,?4,?5,?6)",
		rusqlite::params![
			result.id,
			result.work_id,
			result.requirements_id,
			result.instruction_id,
			actor,
			works::encode(&result)?
		],
	)
	.map_err(error::sqlite_error)?;

	Ok(())
}

fn reuse_result(
	c: &Connection,
	actor: &str,
	work_id: String,
	expected_requirements: String,
	result_id: String,
	assessment: String,
) -> Result<(), StoreError> {
	let w = works::owner(c, &work_id, actor, &expected_requirements)?;

	works::active(&w)?;
	works::text(&assessment, 16_384)?;

	let belongs = c
		.query_row(
			"SELECT EXISTS(SELECT 1 FROM work_results WHERE id=?1 AND work_id=?2 AND requirements_id<>?3)",
			rusqlite::params![result_id, work_id, expected_requirements],
			|r| r.get::<_, bool>(0),
		)
		.map_err(error::sqlite_error)?;

	if !belongs {
		return Err(works::conflict());
	}

	c.execute(
		"INSERT INTO work_result_reuse VALUES(?1,?2,?3,?4)",
		rusqlite::params![work_id, expected_requirements, result_id, assessment],
	)
	.map_err(error::sqlite_error)?;

	Ok(())
}

pub(super) fn check_delivery(
	c: &Connection,
	actor: &str,
	work_id: &str,
	expected_requirements: &str,
	assessment: &WorkAssessment,
) -> Result<Work, StoreError> {
	let w = works::owner(c, work_id, actor, expected_requirements)?;

	works::active(&w)?;

	works::inputs::verify(c, &w, &assessment.input_check_ids)?;
	if works::review::pending(c, &w)? {
		return Err(works::invalid("A current decision still needs the user"));
	}
	if assessment.requirements_id != expected_requirements
		|| assessment.result_ids.is_empty()
		|| assessment.result_ids.len() > 100
		|| assessment.result_ids.iter().collect::<std::collections::HashSet<_>>().len()
			!= assessment.result_ids.len()
		|| assessment.limits.len() > 16_384
	{
		return Err(works::conflict());
	}

	works::text(&assessment.summary, 16_384)?;

	for id in &assessment.result_ids {
		let valid=c.query_row("SELECT EXISTS(SELECT 1 FROM work_results r WHERE r.id=?1 AND r.work_id=?2 AND (r.requirements_id=?3 OR EXISTS(SELECT 1 FROM work_result_reuse v WHERE v.result_id=r.id AND v.work_id=r.work_id AND v.requirements_id=?3)))",rusqlite::params![id,work_id,expected_requirements],|r|r.get::<_,bool>(0)).map_err(error::sqlite_error)?;

		if !valid {
			return Err(works::invalid(
				"completion needs related Results checked against current requirements",
			));
		}
	}

	let waiting=c.query_row("SELECT EXISTS(SELECT 1 FROM collaboration_requests WHERE work_id=?1 AND required=1 AND state<>'closed')",[&work_id],|r|r.get::<_,bool>(0)).map_err(error::sqlite_error)?;

	if waiting {
		return Err(works::invalid("assess or cancel required contributions before completion"));
	}

	Ok(w)
}

fn complete(
	c: &Connection,
	actor: &str,
	work_id: String,
	expected_requirements: String,
	assessment: WorkAssessment,
) -> Result<(), StoreError> {
	check_delivery(c, actor, &work_id, &expected_requirements, &assessment)?;
	c.execute("UPDATE works SET state='completed',reason=NULL,resume_condition=NULL,assessment_json=?2 WHERE id=?1",rusqlite::params![work_id,works::encode(&assessment)?]).map_err(error::sqlite_error)?;

	Ok(())
}

/// Bind the Work and Result together. A changed project or a rebound thread
/// between native readback and commit must not leave a partial outcome.
fn keep_response(
	c: &Connection,
	actor: &str,
	response: decodex_core::work::KeptResponse,
	user: bool,
) -> Result<(), StoreError> {
	use decodex_core::work::{ResultSource, WorkRequirements};
	if !user {
		return Err(works::invalid("Keeping a response requires an explicit user action"));
	}
	works::text(&response.excerpt, 2560)?;
	for id in [&response.thread_id, &response.turn_id, &response.item_id] {
		works::text(id, 512)?;
	}
	let current: bool = c
		.query_row(
			"SELECT EXISTS(SELECT 1 FROM agent_work_items a
        LEFT JOIN project_agents p ON p.agent_id=a.id
        WHERE a.id=?1 AND a.codex_thread_id=?2 AND p.project_id IS ?3)",
			rusqlite::params![actor, response.thread_id, response.project_id],
			|r| r.get(0),
		)
		.map_err(crate::error::sqlite_error)?;
	if !current {
		return Err(works::conflict());
	}
	let work = Work {
		id: response.id.clone(),
		project_id: response.project_id,
		owner_agent_id: actor.into(),
		title: response.title.clone(),
		requirements: WorkRequirements {
			id: "r1".into(),
			goal: response.title,
			criteria: response.criteria,
			source: "user".into(),
		},
		state: WorkState::Open,
		reason: None,
		resume_condition: None,
		user_hold: false,
		assessment: None,
	};
	let result = WorkResult {
		id: response.id,
		work_id: work.id.clone(),
		requirements_id: work.requirements.id.clone(),
		summary: response.excerpt,
		agent_id: actor.into(),
		native_contribution_id: None,
		instruction_id: None,
		limits: "Saved response excerpt. Open the original message for the full answer.".into(),
		source: ResultSource::NativeItem {
			thread_id: response.thread_id,
			turn_id: response.turn_id,
			item_id: response.item_id,
		},
	};
	create(c, actor, &work, user)?;
	record_result(c, actor, result)
}
