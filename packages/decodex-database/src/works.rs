//! Durable Work ownership. Transactions fence requirements, requests and assessments.
mod chat;
mod collaboration;
mod commands;
pub(crate) mod delivery;
mod feedback;
mod inputs;
mod methods;
mod overview;
mod plans;
mod review;

use rusqlite::{Connection, OptionalExtension as _, Params, TransactionBehavior};
use serde::{Serialize, de::DeserializeOwned};

use crate::{DatabaseError, SqliteStore, StoreError, agent_schedule, error};
use decodex_core::work::{
	CollaborationInstruction, CollaborationRequest, CollaborationState, NativeAssignmentProof,
	NativeWorkDelivery, Work, WorkCommand, WorkPortfolio, WorkRequirements, WorkResult, WorkState,
};

use decodex_core::work::{WORK_PAGE_SIZE as PAGE_SIZE, WorkQuery};

impl SqliteStore {
	/// Read an exact committed business receipt before repeating external evidence checks.
	pub async fn work_command_applied(
		&self,
		actor: String,
		id: String,
		command: WorkCommand,
	) -> Result<bool, StoreError> {
		let json = encode(&command)?;

		self.run(move |c| command_applied(c, &actor, &id, &json)).await
	}

	/// Read current business state without touching native execution or admitting input.
	pub async fn work_portfolio(
		&self,
		work_id: Option<String>,
	) -> Result<WorkPortfolio, StoreError> {
		self.scoped_work_portfolio(work_id, None).await
	}

	async fn scoped_work_portfolio(
		&self,
		work_id: Option<String>,
		actor: Option<String>,
	) -> Result<WorkPortfolio, StoreError> {
		self.run(move |c| {
			let tx = c.transaction().map_err(error::sqlite_error)?;
			let actor = actor.as_deref();
			let page = overview::page(
				&tx,
				&WorkQuery::default(),
				actor.map_or(overview::Viewer::User, overview::Viewer::Agent),
				work_id.as_deref(),
			)?;
			let next = work_id.and_then(|_| page.works.first().map(|w| w.next));
			let mut p = overview::headers(page);
			p.next = next;
			p.summary_only = false;
			if !p.works.is_empty() {
				overview::details(&tx, &mut p, actor)?;
				if actor.is_none()
					&& p.next == Some(decodex_core::work::WorkNext::Decision)
					&& let Some(d) = p.decisions.iter().find(|d| {
						d.answer.is_none() && d.requirements_id == p.works[0].requirements.id
					})
					&& commands::startable(&tx, &d.work_id, Some(&d.id))?.is_some()
				{
					p.continue_after = Some(d.id.clone());
				}
			}
			tx.commit().map_err(error::sqlite_error)?;
			Ok(p)
		})
		.await
	}

	/// Apply one authorized, idempotent mutation. Native Result sources must be verified by the
	/// runtime first.
	pub async fn apply_work_command(
		&self,
		actor: String,
		command_id: String,
		command: WorkCommand,
		user_authority: bool,
	) -> Result<(), StoreError> {
		self.commit_work_command(actor, command_id, command, user_authority, None, None).await
	}

	/// Record all verified files from one immutable LayerFS revision or none of them.
	pub async fn record_draft_files(
		&self,
		thread: String,
		turn: String,
		actor: String,
		results: Vec<WorkResult>,
	) -> Result<(), StoreError> {
		self.run(move |c| {
			let tx = c
				.transaction_with_behavior(TransactionBehavior::Immediate)
				.map_err(error::sqlite_error)?;
			agent(&tx, &actor)?;
			let first = results.first().ok_or_else(conflict)?;
			let w = read_work(&tx, &first.work_id)?;
			for result in &results {
				let key = result.id.clone();
				let command = WorkCommand::RecordResult { result: result.clone() };
				let json = encode(&command)?;
				if command_applied(&tx, &actor, &key, &json)? {
					continue;
				}
				active(&w)?;
				if result.work_id != w.id
					|| result.requirements_id != w.requirements.id
					|| !matches!(result.source, decodex_core::work::ResultSource::Artifact { .. })
				{
					return Err(conflict());
				}
				commands::apply(&tx, &actor, &key, command, false)?;
				tx.execute(
					"INSERT INTO work_commands VALUES(?1,?2,?3)",
					rusqlite::params![key, actor, json],
				)
				.map_err(error::sqlite_error)?;
			}
			chat::draft(&tx, &thread, &turn, first)?;
			tx.commit().map_err(error::sqlite_error)?;
			Ok(())
		})
		.await
	}

	/// Repair missing reply references from local receipts without replaying a write.
	pub async fn restore_draft_links(
		&self,
		drafts: Vec<(String, String, WorkResult)>,
	) -> Result<(), StoreError> {
		if drafts.is_empty() {
			return Ok(());
		}
		self.run(move |c| {
			let tx = c.transaction().map_err(error::sqlite_error)?;
			for (thread, turn, result) in drafts {
				chat::draft(&tx, &thread, &turn, &result)?;
			}
			tx.commit().map_err(error::sqlite_error)?;
			Ok(())
		})
		.await
	}

	/// Check the exact owner, revision and assignment before importing any file.
	/// Roll back all effects. Publication checks the same rules again after I/O.
	pub async fn check_file_command(
		&self,
		actor: String,
		key: String,
		command: WorkCommand,
		user: bool,
	) -> Result<(), StoreError> {
		text(&key, 512)?;
		self.run(move |c| {
			let tx = c.transaction().map_err(error::sqlite_error)?;
			agent(&tx, &actor)?;
			commands::apply(&tx, &actor, &key, command, user)?;
			tx.rollback().map_err(error::sqlite_error)?;
			Ok(())
		})
		.await
	}

	/// Publish the verified LayerFS export while keeping the original command as the retry key.
	pub async fn apply_file_command(
		&self,
		actor: String,
		command_id: String,
		command: WorkCommand,
		user_authority: bool,
		export: String,
	) -> Result<(), StoreError> {
		self.commit_work_command(actor, command_id, command, user_authority, None, Some(export))
			.await
	}

	async fn commit_work_command(
		&self,
		actor: String,
		command_id: String,
		command: WorkCommand,
		user_authority: bool,
		reviewed: Option<String>,
		export: Option<String>,
	) -> Result<(), StoreError> {
		text(&command_id, 512)?;

		let json = encode(&command)?;

		self.run(move |c| {
			let tx = c
				.transaction_with_behavior(TransactionBehavior::Immediate)
				.map_err(crate::error::sqlite_error)?;

			agent(&tx, &actor)?;

			if command_applied(&tx, &actor, &command_id, &json)? {
				return Ok(());
			}

			let mut command = command;
			if let Some(export) = export {
				match &mut command {
					WorkCommand::RecordResult { result } => {
						let decodex_core::work::ResultSource::Artifact { path, .. } = &mut result.source
						else { return Err(conflict()) };
						*path = export;
					},
					WorkCommand::AddMaterial { material } if material.sha256.is_some() =>
						material.reference = export,
					_ => return Err(conflict()),
				}
			}
			let acceptance = match &command {
				WorkCommand::Complete { work_id, expected_requirements, .. } => {
					if !user_authority {
						let expected = reviewed.ok_or_else(|| {
							invalid("Review the delivery before accepting it.")
						})?;
						if delivery::evidence(&tx, &actor, work_id)? != Some((expected, false)) {
							return Err(invalid(
								"Work changed during review. Check the current delivery again.",
							));
						}
					}
					Some((work_id.clone(), expected_requirements.clone()))
				},
				_ if reviewed.is_some() => return Err(conflict()),
				_ => None,
			};
			let changed_work = match &command {
				WorkCommand::SetState { work_id, expected_requirements, .. }
				| WorkCommand::SetHold { work_id, expected_requirements, .. }
				| WorkCommand::Revise { work_id, expected_requirements, .. }
				| WorkCommand::Complete { work_id, expected_requirements, .. } => Some((work_id.clone(), expected_requirements.clone())),
				_ => None,
			};

			let review = match &command {
				WorkCommand::RecordResult { result }
                    if !user_authority && result.instruction_id.is_none()
                        && matches!(result.source, decodex_core::work::ResultSource::Artifact { .. }) =>
                    Some(chat::review(result, false)),
				_=>None
			};
			commands::apply(&tx, &actor, &command_id, command, user_authority)?;
			if let Some(link) = review {
				chat::attach(&tx,&actor,&command_id,link,None)?;
			}

			if let Some((work, revision)) = changed_work {
				crate::agent::retire_stale_instructions(&tx, Some(&work), None)?;
                tx.execute(
                    "UPDATE agent_inbox_events SET disposition='resolved',
                        disposition_note='This assignment ended or its requirements changed.',
                        disposed_at_micros=max(created_at_micros,?2)
                     WHERE (source_event_id IN (json_array('work_assigned',?3),json_array('work_assigned',?3,?1))
                        OR source_event_id IN (SELECT json_array('work_assigned',?3,?1,d.id)
                           FROM work_decisions d WHERE d.work_id=?3 AND d.requirements_id=?1 AND d.answer IS NOT NULL))
                     AND event_kind='followup_due'
                     AND disposition IS NULL AND delivered_turn_id IS NULL
                     AND NOT EXISTS(SELECT 1 FROM works w WHERE w.id=?3
                        AND w.owner_agent_id=agent_inbox_events.work_item_id
                        AND w.state IN('open','blocked')
                        AND w.requirements_id=json_extract(agent_inbox_events.payload,'$.requirementsId'))",
                    rusqlite::params![revision,crate::unix_micros()?,work],
                ).map_err(error::sqlite_error)?;
			}

			tx.execute(
				"INSERT INTO work_commands VALUES(?1,?2,?3)",
				rusqlite::params![command_id, actor, json],
            )
            .map_err(crate::error::sqlite_error)?;
            if let Some((work, requirements)) = acceptance {
                tx.execute("INSERT INTO work_acceptances(work_id,requirements_id,command_id,by_user,accepted_at_micros)
                    VALUES(?1,?2,?3,?4,?5)",rusqlite::params![work,requirements,command_id,user_authority,crate::unix_micros()?])
                    .map_err(crate::error::sqlite_error)?;
				if !user_authority {
					chat::link(&tx, &actor, &work, &command_id, None)?;
				}
            }
			tx.commit().map_err(crate::error::sqlite_error)?;

			Ok(())
		})
		.await
	}
}

impl SqliteStore {
	/// Return the current assignments for this turn. A pending request enters the
	/// recipient's overview on its own delivery, never on an earlier user turn.
	pub async fn agent_turn_work(
		&self,
		agent: String,
		events: &[i64],
	) -> Result<Option<WorkPortfolio>, StoreError> {
		let events = encode(&events)?;
		self.run(move |c| {
			let tx = c.transaction().map_err(error::sqlite_error)?;
			// Avoid the full Work query on an unrelated chat turn.
			let assigned: bool = tx
				.query_row(
					"SELECT EXISTS(SELECT 1 FROM works WHERE owner_agent_id=?1 AND state IN('open','blocked'))
					 OR EXISTS(SELECT 1 FROM collaboration_requests
					  WHERE recipient_agent_id=?1 AND state IN('pending','accepted'))",
					[&agent],
					|r| r.get(0),
				)
				.map_err(error::sqlite_error)?;
			let assistant = crate::assistant::identity(&tx, &agent)?.is_some();
			if !assigned {
				return Ok(assistant.then(|| overview::headers(Default::default())));
			}
			let page = overview::page(
				&tx,
				&WorkQuery::default(),
				overview::Viewer::Turn(&agent, &events),
				None,
			)?;
			let mut overview = overview::headers(page);
			if overview.works.is_empty() {
				return Ok(assistant.then_some(overview));
			}
			overview::requests(&tx, &mut overview, Some(&agent), Some(&events))?;
			Ok(Some(overview))
		})
		.await
	}

	/// Read only owned outcomes and current scoped requests. This grants no conversation history.
	pub async fn agent_work_portfolio(
		&self,
		agent_id: String,
		work_id: Option<String>,
	) -> Result<WorkPortfolio, StoreError> {
		self.scoped_work_portfolio(work_id, Some(agent_id)).await
	}

	/// Existing persistent collaborators. Native Subagents have separate execution ownership.
	pub async fn persistent_agents(&self) -> Result<Vec<(String, String)>, StoreError> {
		self.run(|c| {
			c.prepare(
				"SELECT a.id,w.title FROM agents a JOIN agent_work_items w ON w.id=a.id
				WHERE NOT EXISTS(SELECT 1 FROM agent_inbox_events e WHERE e.source_event_id=json_array('assistant_chat',a.id)
				AND e.event_kind='assistant_internal_chat' AND e.disposition='resolved') ORDER BY a.id",
			)
			.map_err(crate::error::sqlite_error)?
			.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
			.map_err(crate::error::sqlite_error)?
			.collect::<Result<_, _>>()
			.map_err(|e| error::sqlite_error(e).into())
		})
		.await
	}
}

impl SqliteStore {
	pub async fn native_contribution(
		&self,
		id: String,
	) -> Result<decodex_core::work::NativeContribution, StoreError> {
		self.run(move|c|c.query_row("SELECT id,work_id,requirements_id,instruction,child_thread_id,parent_turn_id,parent_item_id FROM native_work_contributions WHERE id=?1",[id],|r|Ok(decodex_core::work::NativeContribution{id:r.get(0)?,work_id:r.get(1)?,requirements_id:r.get(2)?,instruction:r.get(3)?,child_thread_id:r.get(4)?,parent_turn_id:r.get(5)?,parent_item_id:r.get(6)?})).map_err(|e|error::sqlite_error(e).into())).await
	}
}

impl SqliteStore {
	pub async fn agents(&self) -> Result<Vec<decodex_core::work::Agent>, StoreError> {
		self.run(|c| {
			let mut query = c
				.prepare(
					"SELECT a.id,w.title,w.codex_thread_id,a.assistant,m.conversation_id
				 FROM agents a JOIN agent_work_items w ON w.id=a.id
				 LEFT JOIN agent_managed_conversations m ON m.agent_id=a.id
				 ORDER BY a.id,m.conversation_id",
				)
				.map_err(error::sqlite_error)?;
			let mut rows = query.query([]).map_err(error::sqlite_error)?;
			let mut agents: Vec<decodex_core::work::Agent> = Vec::new();

			while let Some(row) = rows.next().map_err(error::sqlite_error)? {
				let id: String = row.get(0).map_err(error::sqlite_error)?;

				if agents.last().is_none_or(|agent| agent.id != id) {
					let scheduled_wakes = agent_schedule::wakes(c, &id)?;

					agents.push(decodex_core::work::Agent {
						scheduled_wakes,
						id,
						name: row.get(1).map_err(error::sqlite_error)?,
						native_thread_id: row.get(2).map_err(error::sqlite_error)?,
						assistant: row.get(3).map_err(error::sqlite_error)?,
						managed_conversation_ids: Vec::new(),
					});
				}

				if let Some(id) = row.get::<_, Option<String>>(4).map_err(error::sqlite_error)? {
					agents
						.last_mut()
						.expect("the row has an Agent")
						.managed_conversation_ids
						.push(id);
				}
			}

			Ok(agents)
		})
		.await
	}
}

impl SqliteStore {
	/// Read one exact retained Result from its Work, including older bounded-view entries.
	pub async fn work_result(&self, work: String, id: String) -> Result<WorkResult, StoreError> {
		self.run(move |c| {
			let record = c
				.query_row(
					"SELECT record_json FROM work_results WHERE work_id=?1 AND id=?2",
					rusqlite::params![work, id],
					|r| r.get::<_, String>(0),
				)
				.map_err(crate::error::sqlite_error)?;

			decode(record)
		})
		.await
	}
}

impl SqliteStore {
	/// Retain an observed native call only after its exact prompt matches saved attribution intent.
	pub async fn record_native_work_dispatch(
		&self,
		id: String,
		thread: String,
		turn: String,
		call: String,
	) -> Result<(), StoreError> {
		for value in [&id, &thread, &turn, &call] {
			text(value, 512)?;
		}

		self.run(move|c|{let n=c.execute("INSERT INTO native_work_dispatches(contribution_id,thread_id,turn_id,call_id) VALUES(?1,?2,?3,?4) ON CONFLICT(contribution_id) DO UPDATE SET thread_id=excluded.thread_id WHERE thread_id=excluded.thread_id AND turn_id=excluded.turn_id AND call_id=excluded.call_id",rusqlite::params![id,thread,turn,call]).map_err(crate::error::sqlite_error)?;if n!=1{return Err(conflict());}Ok(())}).await
	}

	/// Preserve the exact native receiving turn and message without replaying input.
	pub async fn record_native_work_delivery(
		&self,
		id: String,
		delivery: NativeWorkDelivery,
	) -> Result<(), StoreError> {
		for value in [
			&id,
			&delivery.parent_thread_id,
			&delivery.parent_turn_id,
			&delivery.child_thread_id,
			&delivery.child_turn_id,
			&delivery.message_id,
		] {
			text(value, 512)?;
		}

		self.run(move |c| {
			let n = c.execute(
				"INSERT INTO native_work_deliveries VALUES(?1,?2,?3,?4,?5,?6,?7) ON CONFLICT(contribution_id) DO UPDATE SET message_id=excluded.message_id WHERE parent_thread_id=excluded.parent_thread_id AND parent_turn_id=excluded.parent_turn_id AND child_thread_id=excluded.child_thread_id AND child_turn_id=excluded.child_turn_id AND message_id=excluded.message_id AND assignment_proof=excluded.assignment_proof",
				rusqlite::params![id, delivery.parent_thread_id, delivery.parent_turn_id, delivery.child_thread_id, delivery.child_turn_id, delivery.message_id, delivery.assignment_proof.as_str()],
			).map_err(crate::error::sqlite_error)?;

			if n != 1 { return Err(conflict()); }

			Ok(())
		}).await
	}

	/// Read retained inbound assignment identity. Missing evidence remains unknown.
	pub async fn native_work_delivery(
		&self,
		id: String,
	) -> Result<Option<NativeWorkDelivery>, StoreError> {
		self.run(move |c| {
			c.query_row(
				"SELECT parent_thread_id,parent_turn_id,child_thread_id,child_turn_id,message_id,assignment_proof FROM native_work_deliveries WHERE contribution_id=?1",
				[id], |r| Ok(NativeWorkDelivery { parent_thread_id:r.get(0)?, parent_turn_id:r.get(1)?, child_thread_id:r.get(2)?, child_turn_id:r.get(3)?, message_id:r.get(4)?, assignment_proof: if r.get::<_,String>(5)? == "native_task_name" {NativeAssignmentProof::NativeTaskName} else {NativeAssignmentProof::Plaintext} }),
			).optional().map_err(|e| error::sqlite_error(e).into())
		}).await
	}

	/// Read the exact retained dispatch receipt. Its absence never authorizes another spawn.
	pub async fn native_work_dispatch(
		&self,
		id: String,
	) -> Result<Option<(String, String, String)>, StoreError> {
		self.run(move |c| {
			c.query_row(
				"SELECT thread_id,turn_id,call_id FROM native_work_dispatches WHERE contribution_id=?1",
				[id],
				|r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
			)
			.optional()
			.map_err(|e| error::sqlite_error(e).into())
		})
		.await
	}
}

pub(crate) fn command_applied(
	c: &Connection,
	actor: &str,
	id: &str,
	json: &str,
) -> Result<bool, StoreError> {
	let saved = c
		.query_row("SELECT agent_id,command_json FROM work_commands WHERE id=?1", [id], |r| {
			Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
		})
		.optional()
		.map_err(error::sqlite_error)?;

	match saved {
		None => Ok(false),
		Some((saved_actor, saved_json)) if saved_actor == actor && saved_json == json => Ok(true),
		Some(_) => Err(conflict()),
	}
}

pub(crate) fn owner(
	c: &Connection,
	id: &str,
	agent: &str,
	revision: &str,
) -> Result<Work, StoreError> {
	let work = read_work(c, id)?;

	if work.owner_agent_id != agent || work.requirements.id != revision {
		return Err(conflict());
	}

	Ok(work)
}

pub(crate) fn active(work: &Work) -> Result<(), StoreError> {
	if work.state != WorkState::Open || work.user_hold {
		return Err(invalid("Work is not open"));
	}

	Ok(())
}

fn invalid(message: &'static str) -> StoreError {
	StoreError::InvalidInput(message)
}

fn conflict() -> StoreError {
	DatabaseError::Conflict.into()
}

fn text(value: &str, max: usize) -> Result<(), StoreError> {
	if value.trim().is_empty() || value.len() > max {
		return Err(invalid("invalid Work text or identity"));
	}

	Ok(())
}

fn encode<T>(value: &T) -> Result<String, StoreError>
where
	T: Serialize,
{
	let json = serde_json::to_string(value).map_err(|_| invalid("invalid Work record"))?;

	if json.len() > 65_536 {
		return Err(invalid("Work record exceeds 64 KiB"));
	}

	Ok(json)
}

fn decode<T>(value: String) -> Result<T, StoreError>
where
	T: DeserializeOwned,
{
	serde_json::from_str(&value).map_err(|_| invalid("invalid retained Work record"))
}

fn state_name(state: WorkState) -> &'static str {
	match state {
		WorkState::Open => "open",
		WorkState::Blocked => "blocked",
		WorkState::Completed => "completed",
		WorkState::Cancelled => "cancelled",
	}
}

fn parse_work_state(value: &str) -> Result<WorkState, StoreError> {
	match value {
		"open" => Ok(WorkState::Open),
		"blocked" => Ok(WorkState::Blocked),
		"completed" => Ok(WorkState::Completed),
		"cancelled" => Ok(WorkState::Cancelled),
		_ => Err(conflict()),
	}
}

fn read_work(c: &Connection, id: &str) -> Result<Work, StoreError> {
	let row=c.query_row("SELECT w.project_id,w.owner_agent_id,w.title,w.requirements_id,w.state,w.reason,w.resume_condition,w.user_hold,w.assessment_json,r.goal,r.criteria,r.source FROM works w JOIN work_requirements r ON r.work_id=w.id AND r.id=w.requirements_id WHERE w.id=?1",[id],|r| Ok((r.get::<_,Option<String>>(0)?,r.get::<_,String>(1)?,r.get::<_,String>(2)?,r.get::<_,String>(3)?,r.get::<_,String>(4)?,r.get::<_,Option<String>>(5)?,r.get::<_,Option<String>>(6)?,r.get::<_,bool>(7)?,r.get::<_,Option<String>>(8)?,r.get::<_,String>(9)?,r.get::<_,String>(10)?,r.get::<_,String>(11)?))).map_err(crate::error::sqlite_error)?;

	Ok(Work {
		id: id.into(),
		project_id: row.0,
		owner_agent_id: row.1,
		title: row.2,
		requirements: WorkRequirements { id: row.3, goal: row.9, criteria: row.10, source: row.11 },
		state: parse_work_state(&row.4)?,
		reason: row.5,
		resume_condition: row.6,
		user_hold: row.7,
		assessment: row.8.map(decode).transpose()?,
	})
}

fn agent(c: &Connection, id: &str) -> Result<(), StoreError> {
	if !c
		.query_row("SELECT EXISTS(SELECT 1 FROM agents WHERE id=?1)", [id], |r| r.get::<_, bool>(0))
		.map_err(crate::error::sqlite_error)?
	{
		return Err(invalid("expected an existing persistent Agent"));
	}

	Ok(())
}

fn requirements(c: &Connection, work: &str, r: &WorkRequirements) -> Result<(), StoreError> {
	text(&r.id, 512)?;
	text(&r.goal, 16_384)?;
	text(&r.criteria, 16_384)?;
	text(&r.source, 1_024)?;

	c.execute(
		"INSERT INTO work_requirements VALUES(?1,?2,?3,?4,?5)",
		rusqlite::params![work, r.id, r.goal, r.criteria, r.source],
	)
	.map_err(crate::error::sqlite_error)?;

	Ok(())
}

fn authority(c: &Connection, agent: &str, source: &str, user: bool) -> Result<(), StoreError> {
	if user {
		return Ok(());
	}

	let event =
		source.strip_prefix("event:").and_then(|s| s.parse::<i64>().ok()).ok_or_else(|| {
			invalid("cite an exact event:<id> user decision from the delivered inbox")
		})?;
	let valid=c.query_row("SELECT EXISTS(SELECT 1 FROM agent_inbox_events e JOIN agent_work_items a ON a.id=?1 WHERE e.id=?2 AND e.work_item_id=?1 AND e.event_kind IN('user_message','async_question_answer') AND e.delivered_turn_id IS NOT NULL AND e.delivered_turn_id<>'' AND (json_extract(e.payload,'$.source')='user' OR e.event_kind='async_question_answer'))",rusqlite::params![agent,event],|r|r.get::<_,bool>(0)).map_err(crate::error::sqlite_error)?;
	let delegated=c.query_row("SELECT EXISTS(SELECT 1 FROM agent_inbox_events e JOIN agent_inbox_events u ON u.id=json_extract(e.payload,'$.authorityEventId') AND u.work_item_id=json_extract(e.payload,'$.delegatedBy') WHERE e.id=?2 AND e.work_item_id=?1 AND e.event_kind='assistant_instruction' AND json_extract(e.payload,'$.source')='assistant' AND e.delivered_turn_id IS NOT NULL AND e.delivered_turn_id<>'' AND u.event_kind IN('user_message','async_question_answer') AND u.delivered_turn_id IS NOT NULL AND u.delivered_turn_id<>'' AND (json_extract(u.payload,'$.source')='user' OR u.event_kind='async_question_answer'))",rusqlite::params![agent,event],|r|r.get::<_,bool>(0)).map_err(error::sqlite_error)?;

	if !valid && !delegated {
		return Err(invalid("requirements need a current delivered user decision"));
	}

	Ok(())
}

fn request(c: &Connection, id: &str) -> Result<CollaborationRequest, StoreError> {
	let row=c.query_row("SELECT q.work_id,q.recipient_agent_id,q.instruction_id,q.state,q.required,q.outcome,q.note,i.requirements_id,i.text,i.material_ids_json,i.event_id,e.delivered_turn_id FROM collaboration_requests q JOIN collaboration_instructions i ON i.request_id=q.id AND i.id=q.instruction_id JOIN agent_inbox_events e ON e.id=i.event_id WHERE q.id=?1",[id],|r| Ok((r.get::<_,String>(0)?,r.get::<_,String>(1)?,r.get::<_,String>(2)?,r.get::<_,String>(3)?,r.get::<_,bool>(4)?,r.get::<_,Option<String>>(5)?,r.get::<_,Option<String>>(6)?,r.get::<_,String>(7)?,r.get::<_,String>(8)?,r.get::<_,String>(9)?,r.get::<_,i64>(10)?,r.get::<_,Option<String>>(11)?))).map_err(crate::error::sqlite_error)?;

	Ok(CollaborationRequest {
		id: id.into(),
		work_id: row.0,
		recipient_agent_id: row.1,
		instruction: CollaborationInstruction {
			id: row.2,
			requirements_id: row.7,
			text: row.8,
			material_ids: decode(row.9)?,
			event_id: Some(row.10),
			delivered_turn_id: row.11,
		},
		state: match row.3.as_str() {
			"pending" => CollaborationState::Pending,
			"accepted" => CollaborationState::Accepted,
			"returned" => CollaborationState::Returned,
			_ => CollaborationState::Closed,
		},
		required: row.4,
		outcome: row.5,
		note: row.6,
	})
}

fn ids(c: &Connection, sql: &str, values: impl Params) -> Result<Vec<String>, StoreError> {
	c.prepare(sql)
		.map_err(crate::error::sqlite_error)?
		.query_map(values, |r| r.get(0))
		.map_err(crate::error::sqlite_error)?
		.collect::<Result<_, _>>()
		.map_err(|e| error::sqlite_error(e).into())
}

fn json_rows<T>(c: &Connection, sql: &str, values: impl Params) -> Result<Vec<T>, StoreError>
where
	T: DeserializeOwned,
{
	ids(c, sql, values)?.into_iter().map(decode).collect()
}

#[cfg(test)] mod tests;
