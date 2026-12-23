//! Review labels come from the native activity for this turn. A title, task or
//! ordinary reply mentioning a review does not establish a reviewer role.
#[cfg(test)] mod tests;

use std::collections::{BTreeMap, HashMap};

use decodex_protocol::{
	AgentDispatchStateDto as Dispatch, AgentReviewActivity as Step, AgentWorkItemDto,
	NativeAgentDto,
};
use nsh_core::prelude::{Memo, computed, use_context};

use super::{Brief, Operation, OperationKind, Row};
use crate::{
	Client,
	islands::{Observations, Roster},
};

#[derive(Clone, PartialEq)]
pub(in crate::work) struct Entry {
	pub work: String,
	pub title: String,
	pub phase: &'static str,
	pub agent: Option<NativeAgentDto>,
	pub summary: String,
}

fn title(step: &Step, native: bool) -> Option<String> {
	match (native, step) {
		(true, Step::Reviewer { role }) => {
			let name = role.trim().replace('_', " ");
			let mut chars = name.chars();
			let role: String = chars.next()?.to_uppercase().chain(chars).collect();
			Some(format!("{role} review"))
		},
		(false, Step::Prepare) => Some("Review setup".to_owned()),
		(false, Step::Assess) => Some("Review findings".to_owned()),
		_ => None,
	}
}

#[derive(Clone, Copy, PartialEq)]
enum Phase {
	Preparing,
	Waiting,
	Assessing,
	Idle,
	Reviewing,
	Reported,
	Paused,
	Approval,
	Question,
}
impl Phase {
	fn label(self) -> &'static str {
		match self {
			Self::Preparing => "Preparing review",
			Self::Waiting => "Waiting for review",
			Self::Assessing => "Assessing findings",
			Self::Idle => "Awaiting next step",
			Self::Reviewing => "Reviewing",
			Self::Reported => "Report ready",
			Self::Paused => "Review paused",
			Self::Approval => "Needs approval",
			Self::Question => "Needs your answer",
		}
	}
}

fn child_phase(child: &NativeAgentDto, brief: &Brief) -> Phase {
	match child.status.as_str() {
		"waitingOnApproval" => Phase::Approval,
		"waitingOnUserInput" => Phase::Question,
		"running" | "active" | "inProgress" => Phase::Reviewing,
		_ if brief.operation.as_ref().is_some_and(|op| op.kind == OperationKind::Result) =>
			Phase::Reported,
		_ => Phase::Paused,
	}
}

pub(in crate::work) fn assignment(
	child: &NativeAgentDto,
	brief: &Brief,
) -> Option<(String, &'static str)> {
	Some((title(brief.review.as_ref()?, true)?, child_phase(child, brief).label()))
}

fn reviewers<'a>(
	thread: &'a str,
	agents: &'a [NativeAgentDto],
	briefs: &'a HashMap<String, Brief>,
) -> impl Iterator<Item = (&'a NativeAgentDto, &'a Step, Phase)> {
	agents.iter().filter(move |a| a.parent_thread_id == thread).filter_map(|child| {
		let brief = briefs.get(&child.thread_id)?;
		let step @ Step::Reviewer { .. } = brief.review.as_ref()? else { return None };
		Some((child, step, child_phase(child, brief)))
	})
}

fn lead_phase(
	thread: &str,
	step: &Step,
	running: bool,
	agents: &[NativeAgentDto],
	briefs: &HashMap<String, Brief>,
) -> Phase {
	if !running {
		return Phase::Idle;
	}
	let mut reported = false;
	for (_, _, phase) in reviewers(thread, agents, briefs) {
		match phase {
			Phase::Reported => reported = true,
			Phase::Paused => {},
			_ => return Phase::Waiting,
		}
	}
	if reported && matches!(step, Step::Assess) { Phase::Assessing } else { Phase::Preparing }
}

pub(super) fn annotate(
	rows: &mut [Row],
	briefs: &HashMap<String, Brief>,
	children: &BTreeMap<String, Vec<NativeAgentDto>>,
) {
	for row in rows {
		let Some(step) = row.brief.review.as_ref() else { continue };
		let Some(title) = title(step, row.native.is_some()) else { continue };
		let phase = if let Some(child) = &row.native {
			row.task = title;
			child_phase(child, &row.brief)
		} else if row.status == "Needs you" || row.brief.has_question() {
			// Keep the actionable native question above any review phase.
			continue;
		} else if let Some(thread) = &row.thread {
			lead_phase(
				thread,
				step,
				matches!(row.status.as_str(), "Running" | "Starting"),
				children.get(&row.work).map_or(&[], Vec::as_slice),
				briefs,
			)
		} else {
			continue;
		};
		row.brief.operation = Some(Operation {
			id: "review".into(),
			kind: OperationKind::Action,
			text: phase.label().to_owned(),
		});
	}
}

fn lead_review(
	work: &AgentWorkItemDto,
	agents: &[NativeAgentDto],
	briefs: &HashMap<String, Brief>,
) -> Option<(String, Phase)> {
	let thread = work.codex_thread_id.as_ref()?;
	let brief = briefs.get(thread)?;
	if work.active_turn_id.as_ref().is_some_and(|turn| turn != &brief.turn) || brief.has_question()
	{
		return None;
	}
	let step = brief.review.as_ref()?;
	let running = matches!(work.dispatch_state, Dispatch::Running | Dispatch::Dispatching);
	Some((title(step, false)?, lead_phase(thread, step, running, agents, briefs)))
}

/// A waiting parent still has a running native turn. Show the more specific
/// reason when the graph and inspector share a current review observation.
pub(in crate::work) struct OwnerReview {
	pub status: &'static str,
	pub waiting_on: Vec<(NativeAgentDto, String)>,
}

pub(in crate::work) fn owner_review(work: &AgentWorkItemDto) -> Option<OwnerReview> {
	let roster = use_context::<Roster>()?.0.get().filter(|c| c.owner == work.id && !c.partial)?;
	use_context::<Observations>()?.0.with(|briefs| {
		let (_, phase) = lead_review(work, &roster.agents, briefs)?;
		let mut waiting_on = Vec::new();
		if phase == Phase::Waiting {
			let thread = work.codex_thread_id.as_deref()?;
			for (child, step, state) in reviewers(thread, &roster.agents, briefs) {
				if !matches!(state, Phase::Paused | Phase::Reported)
					&& let Some(name) = title(step, true)
				{
					waiting_on.push((child.clone(), name));
				}
			}
		}
		Some(OwnerReview { status: phase.label(), waiting_on })
	})
}

// The activity indicator already observes these sources. Opening the inspector
// must not start a second poller or read any plugin files.
pub(in crate::work) fn current(client: Client) -> Memo<Vec<Entry>> {
	let observations = use_context::<Observations>();
	let roster = use_context::<Roster>();
	computed(move || {
		let mut rows = Vec::new();
		let Some(Observations(facts)) = observations else { return rows };
		let Some(snapshot) = client.snapshot.get() else { return rows };
		let Some(id) = client.selected.get() else { return rows };
		let Some(work) = snapshot.work_items.iter().find(|w| w.id == id) else { return rows };
		if work.codex_thread_id.is_none() {
			return rows;
		}
		if snapshot.connection_initializing || snapshot.archived_work_ids.contains(&id) {
			return rows;
		}
		let agents = roster
			.and_then(|r| r.0.get())
			.filter(|c| c.owner == id)
			.map(|c| c.agents)
			.unwrap_or_default();
		facts.with(|briefs| {
			for agent in &agents {
				let Some(brief) = briefs.get(&agent.thread_id) else { continue };
				let Some((title, phase)) = assignment(agent, brief) else {
					continue;
				};
				let summary = brief
					.operation
					.as_ref()
					.filter(|op| op.kind == OperationKind::Result)
					.map_or_else(|| agent.title.clone(), |op| op.text.clone());
				rows.push(Entry {
					work: id.clone(),
					title,
					phase,
					agent: Some(agent.clone()),
					summary,
				});
			}
			if !snapshot.pending_events.iter().any(|e| e.work_item_id == id)
				&& !super::has_request(client, &id)
				&& let Some((title, phase)) = lead_review(work, &agents, briefs)
				&& phase != Phase::Waiting
			{
				rows.push(Entry {
					work: id,
					title,
					phase: phase.label(),
					agent: None,
					summary: work.title.clone(),
				});
			}
		});
		rows
	})
}
