//! A proposed workflow is private to its owner and the local user until confirmed.
//! Its dependencies connect durable outcomes. They do not mirror native tool calls.
use std::collections::HashSet;

use serde::{Deserialize, Serialize};

/// A proposed plan in a local list. Only an exact review reads its instructions.
#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct PlanSummary {
	/// The immutable proposal command.
	pub id: String,
	/// Existing Agent that would own every outcome.
	pub owner_agent_id: String,
	/// Current project. This can change if the original project is removed.
	pub project_id: Option<String>,
	/// User-visible name.
	pub title: String,
	/// Number of proposed outcomes.
	pub outcomes: usize,
}
impl PlanSummary {
	/// The selected header must still describe the full proposal before review.
	pub fn matches(&self, draft: &PlanProposal) -> bool {
		self.id == draft.id
			&& self.owner_agent_id == draft.owner_agent_id
			&& self.project_id == draft.plan.project_id
			&& self.title == draft.plan.title
			&& self.outcomes == draft.plan.steps.len()
	}
}

/// An outcome in a proposed plan. Keys have meaning only within this draft.
#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct PlanStep {
	/// Stable key for edges in this proposal.
	pub key: String,
	/// Label in Work.
	pub title: String,
	/// Instruction to the owner if the user starts the plan.
	pub goal: String,
	/// Evidence needed to finish.
	pub criteria: String,
	/// Earlier outcomes whose evidence needs a check first.
	#[serde(default)]
	pub depends_on: Vec<String>,
}

/// A plan can have several independent starting points and several final outcomes.
#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct WorkPlan {
	/// A short description of the requested goal.
	pub title: String,
	/// Optional project the proposer belongs to.
	pub project_id: Option<String>,
	/// Original user request, not permission to execute.
	pub source: String,
	/// Providers precede their consumers. The order alone creates no dependencies.
	pub steps: Vec<PlanStep>,
}
impl WorkPlan {
	/// Validate once at submission and again at the local protocol boundary.
	pub fn validate(&self) -> Result<(), &'static str> {
		let text = |s: &str, max| !s.trim().is_empty() && s.len() <= max;

		if !text(&self.title, 120)
			|| !text(&self.source, 1_024)
			|| self.project_id.as_deref().is_some_and(|s| !text(s, 512))
		{
			return Err("Give the plan a title and cite the original request.");
		}
		if !(2..=16).contains(&self.steps.len()) {
			return Err("A plan needs 2 to 16 outcomes. Use one Work for a single outcome.");
		}

		let mut earlier = HashSet::new();

		for step in &self.steps {
			if !text(&step.key, 64)
				|| step.key.trim() != step.key
				|| earlier.contains(step.key.as_str())
				|| !text(&step.title, 120)
				|| !text(&step.goal, 2_048)
				|| !text(&step.criteria, 2_048)
			{
				return Err(
					"Give each outcome a unique key, a short title, a goal and completion criteria.",
				);
			}

			let mut inputs = HashSet::new();

			if step
				.depends_on
				.iter()
				.any(|key| !earlier.contains(key.as_str()) || !inputs.insert(key))
			{
				return Err(
					"List each required input once. Put each provider before its consumers.",
				);
			}

			earlier.insert(step.key.as_str());
		}

		Ok(())
	}
}

/// Only an explicit local choice can create Work or queue assignments.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum PlanChoice {
	/// Keep the outcomes and their input checks without waking an Agent.
	Save,
	/// Queue the plan for the proposing Agent under existing dispatch rules.
	Start,
	/// Remove the draft from the review queue.
	Dismiss,
}

/// An immutable draft returned to the local user.
#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct PlanProposal {
	/// The proposal command is its identity. A revision needs a new one.
	pub id: String,
	/// Existing Agent that would own every outcome.
	pub owner_agent_id: String,
	/// Full text shown before approval.
	pub plan: WorkPlan,
}

/// A stable link back to a plan in local Work views.
#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct PlanLabel {
	/// Original proposal ID, independent of the display name.
	pub id: String,
	/// The user can find all outcomes with this name.
	pub title: String,
	/// True once the local user authorizes assignment.
	pub started: bool,
}

/// The current instructions for one unfinished outcome at the time of review.
#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct PlanAssignment {
	/// The Work to assign.
	pub work_id: String,
	/// Current goal, including any revisions after the user saved the plan.
	pub goal: String,
	/// Current acceptance criteria.
	pub criteria: String,
}

/// Only a request for a specific saved plan can return its current instructions.
#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct PlanStart {
	/// The local command sequence at review time.
	pub revision: i64,
	/// Open or blocked outcomes. Dispatch still checks holds and required inputs.
	pub assignments: Vec<PlanAssignment>,
}
