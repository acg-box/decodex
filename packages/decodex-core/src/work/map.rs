//! A local view of authorized outcomes. No thread contents or execution identities.
use std::collections::HashSet;

use serde::{Deserialize, Serialize};

use crate::work::{
	InputState, PlanProposal, PlanStart, PlanSummary, WORK_PAGE_SIZE, WorkPage, WorkQuery,
};

/// Bound unusually dense pages independently of the number of outcomes.
pub const WORK_MAP_LINK_LIMIT: usize = WORK_PAGE_SIZE * 2;

/// A local selection narrows the user's list. It never grants an Agent access.
#[derive(Clone, Debug, Default, Eq, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum WorkScope {
	/// The user's own overview across projects.
	#[default]
	All,
	/// Explicit project membership.
	Project(String),
	/// Outcomes assigned to a single Agent.
	Owner(String),
	/// One proposed, saved or started plan. Only the local user can select a plan.
	Plan(String),
}
impl WorkScope {
	/// Only an explicit project selection assigns new Work to a project.
	pub fn project_id(&self) -> Option<&str> {
		match self {
			Self::Project(id) => Some(id),
			_ => None,
		}
	}
}

/// A page for both the inspector and the Work graph.
#[derive(Clone, Debug, Default, Eq, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct WorkMapQuery {
	/// Local user scope.
	pub scope: WorkScope,
	/// Last visible Work on the preceding page.
	pub after: Option<String>,
}
impl WorkMapQuery {
	/// Reuse the Work list's project and continuation constraints.
	pub fn list(&self) -> WorkQuery {
		WorkQuery {
			project_id: self.scope.project_id().map(str::to_owned),
			after: self.after.clone(),
			..WorkQuery::default()
		}
	}

	/// Apply the same ID bounds to project and owner filters.
	pub fn is_valid(&self) -> bool {
		self.list().is_valid()
			&& match &self.scope {
				WorkScope::Plan(id) =>
					self.after.is_none() && !id.trim().is_empty() && id.len() <= 512,
				WorkScope::Owner(id) => !id.trim().is_empty() && id.len() <= 512,
				_ => true,
			}
	}
}

/// A directed input on this page. The selected Work reader owns the full evidence.
#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct WorkDependency {
	/// Outcome that supplies evidence.
	pub input_work_id: String,
	/// Outcome that uses the evidence.
	pub work_id: String,
	/// References do not gate an outcome.
	pub state: InputState,
	/// An earlier check needs to be repeated after feedback.
	pub changed: bool,
}

/// One snapshot of the local user's list and its direct links.
#[derive(Clone, Debug, Default, Eq, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct WorkMap {
	/// Instructions appear only when the local user opens one saved plan.
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub start: Option<PlanStart>,
	/// Pending drafts on the first page only. They are not active Work.
	#[serde(default, skip_serializing_if = "Vec::is_empty")]
	pub proposals: Vec<PlanSummary>,
	/// Full review text for a single proposal requested by its exact ID.
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub draft: Option<Box<PlanProposal>>,
	/// Outcomes in attention order with active chains ahead of independent ready items.
	pub page: WorkPage,
	/// Only links with both endpoints in this page.
	pub links: Vec<WorkDependency>,
	/// At least one link crosses this page or exceeds the display limit.
	pub more_links: bool,
}
impl WorkMap {
	/// Reject mismatched pages, duplicate links and targets outside this selection.
	pub fn matches_query(&self, query: &WorkMapQuery) -> bool {
		if !query.is_valid()
			|| !self.page.matches_query(&query.list())
			|| self.links.len() > WORK_MAP_LINK_LIMIT
		{
			return false;
		}

		let mut drafts = HashSet::new();

		if let Some(draft) = &self.draft
			&& (!matches!(&query.scope, WorkScope::Plan(id) if id == &draft.id)
				|| !self.page.works.is_empty()
				|| self.page.next_after.is_some()
				|| draft.owner_agent_id.trim().is_empty()
				|| draft.owner_agent_id.len() > 512
				|| draft.plan.validate().is_err())
		{
			return false;
		}

		if self.proposals.len() > WORK_PAGE_SIZE
			|| (!self.proposals.is_empty() && query.after.is_some())
			|| self.proposals.iter().any(|p| {
				p.id.trim().is_empty()
					|| p.id.len() > 512
					|| !drafts.insert(&p.id)
					|| p.owner_agent_id.trim().is_empty()
					|| p.owner_agent_id.len() > 512
					|| p.title.trim().is_empty()
					|| p.title.len() > 120
					|| !(2..=16).contains(&p.outcomes)
					|| p.project_id
						.as_ref()
						.is_some_and(|id| id.trim().is_empty() || id.len() > 512)
					|| match &query.scope {
						WorkScope::Owner(id) => id != &p.owner_agent_id,
						WorkScope::Project(id) => Some(id) != p.project_id.as_ref(),
						WorkScope::All => false,
						WorkScope::Plan(_) => true,
					}
			}) {
			return false;
		}

		let mut ids = HashSet::new();

		for row in &self.page.works {
			if matches!(&query.scope, WorkScope::Owner(id) if &row.owner_agent_id != id) {
				return false;
			}

			ids.insert(&row.id);
		}

		if let WorkScope::Plan(id) = &query.scope {
			let Some(first) = self.page.works.first() else {
				return self.start.is_none() && self.links.is_empty() && !self.more_links;
			};
			let Some(label) = &first.plan else { return false };

			if &label.id != id
				|| self.page.works.len() > 16
				|| self.page.works.iter().any(|w| {
					w.plan.as_ref() != Some(label)
						|| w.owner_agent_id != first.owner_agent_id
						|| w.project_id != first.project_id
				})
				|| self.start.is_some() == label.started
			{
				return false;
			}

			if let Some(start) = &self.start {
				let mut expected: HashSet<_> = self
					.page
					.works
					.iter()
					.filter(|c| {
						matches!(c.state, super::WorkState::Open | super::WorkState::Blocked)
					})
					.map(|c| &c.id)
					.collect();

				if start.revision <= 0
					|| start.assignments.len() != expected.len()
					|| start.assignments.iter().any(|a| {
						!expected.remove(&a.work_id)
							|| a.goal.trim().is_empty()
							|| a.criteria.trim().is_empty()
					}) {
					return false;
				}
			}
		} else if self.start.is_some() {
			return false;
		}

		let mut pairs = HashSet::new();

		self.links.iter().all(|edge| {
			edge.input_work_id != edge.work_id
				&& ids.contains(&edge.input_work_id)
				&& ids.contains(&edge.work_id)
				&& pairs.insert((&edge.input_work_id, &edge.work_id))
		})
	}
}
