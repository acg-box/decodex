//! A local view of authorized outcomes. No thread contents or execution identities.
use super::{InputState, WORK_PAGE_SIZE, WorkPage, WorkQuery};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;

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
		let mut ids = HashSet::new();
		for row in &self.page.works {
			if matches!(&query.scope, WorkScope::Owner(id) if &row.owner_agent_id != id) {
				return false;
			}
			ids.insert(&row.id);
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
