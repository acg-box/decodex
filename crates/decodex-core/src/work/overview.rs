//! A Work list is a query about outcomes, independent of native thread activity.
use super::WorkState;
use serde::{Deserialize, Serialize};

/// Maximum number of Work headers in a list response.
pub const WORK_PAGE_SIZE: usize = 100;

/// Restrictions on an already authorized Work list. The service supplies the viewer.
#[derive(Clone, Debug, Default, Eq, PartialEq, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct WorkQuery {
	/// Restrict the list to one exact project.
	pub project_id: Option<String>,
	/// Literal text in a title. No query language or wildcard expansion.
	pub search: String,
	/// Status or next action.
	pub filter: WorkFilter,
	/// Last visible Work on the previous page. Restart the query if it disappears.
	pub after: Option<String>,
}

impl WorkQuery {
	/// Check limits at the transport and storage boundaries.
	pub fn is_valid(&self) -> bool {
		self.search.len() <= 512
			&& [self.after.as_deref(), self.project_id.as_deref()]
				.into_iter()
				.flatten()
				.all(|s| !s.trim().is_empty() && s.len() <= 512)
	}
}

/// A lightweight read for the local client. No titles or question text enter ordinary chat.
#[derive(Clone, Debug, Default, Eq, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct WorkStatus {
	/// Last committed Work command.
	pub revision: i64,
	/// Oldest visible proposal receipt. No plan text enters the chat snapshot.
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub pending_plan: Option<i64>,
	/// The newest unanswered question on active Work.
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub decision: Option<WorkNotice>,
	/// A required input has a current answer or result to check. Local navigation only.
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub input: Option<WorkNotice>,
	/// Oldest scheduled review due on the user's calendar.
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub review: Option<WorkNotice>,
	/// Refresh the open list at the start of each local day, even without a mutation.
	#[serde(default, skip_serializing_if = "String::is_empty")]
	pub local_day: String,
}

/// A local navigation target for the notification center. The snapshot carries no Work text.
#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct WorkNotice {
	/// Open this Work to read the current request.
	pub work_id: String,
	/// Local row identity so dismissing a question does not hide a new one.
	pub sequence: i64,
}

/// Status and next-action choices available to list readers.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum WorkFilter {
	/// A planned comparison is due, independent of delivery state.
	Due,
	/// Check an input that can affect the current outcome.
	Inputs,
	/// Only current decisions that need the user.
	Decision,
	/// All visible outcomes.
	#[default]
	All,
	/// Open outcomes, including those with evidence to review.
	Open,
	/// A concrete blocker with a resume condition.
	Blocked,
	/// Only the user can lift the hold.
	Paused,
	/// Completed against the current requirements.
	Completed,
	/// Cancelled outcomes.
	Cancelled,
	/// The owner has evidence to assess.
	Review,
	/// Work that can continue.
	Ready,
	/// Waiting for a prerequisite or another contributor.
	Waiting,
}

/// What a returning viewer can do next. This never initiates execution.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum WorkNext {
	/// Review a new or changed prerequisite.
	Inputs,
	/// The user must answer one or more questions.
	Decision,
	/// An explicit user hold remains in effect.
	Paused,
	/// The accountable Agent must assess returned evidence.
	Review,
	/// A recorded blocker prevents progress.
	Blocked,
	/// The user saved the plan but has not authorized dispatch.
	Saved,
	/// A current assignment exists. This does not imply a running native turn.
	Assigned,
	/// No outstanding prerequisite prevents progress.
	Ready,
	/// Wait for a required contribution.
	Waiting,
	/// No further action is due.
	Finished,
}

/// A bounded, current Work projection. Read the selected Work for full details.
#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct WorkCard {
	/// Plan membership is private to the local overview.
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub plan: Option<super::PlanLabel>,
	/// Earliest outstanding comparison date that has arrived. Only for the user and owner.
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub review_due_on: Option<String>,
	/// A bounded preview of a pending choice. Never shown to a summary-only viewer.
	#[serde(skip_serializing_if = "Option::is_none")]
	pub question: Option<String>,
	/// Stable Work identity.
	pub id: String,
	/// Project that contains the outcome, if any.
	pub project_id: Option<String>,
	/// Accountable persistent Agent.
	pub owner_agent_id: String,
	/// Short outcome label.
	pub title: String,
	/// Current immutable requirements revision.
	pub requirements_id: String,
	/// Current business state.
	pub state: WorkState,
	/// Next action for this viewer.
	pub next: WorkNext,
	/// Bounded excerpt of the recorded reason when visible to this viewer.
	pub reason: Option<String>,
	/// Bounded excerpt of the condition that would unblock the Work.
	pub resume_condition: Option<String>,
	/// Most recent eligible Result. This reference grants no access by itself.
	pub result_id: Option<String>,
}

impl WorkCard {
	/// The caller trims and folds the query once for the whole page.
	pub fn matches_search(&self, folded: &str) -> bool {
		folded.is_empty()
			|| self.title.to_lowercase().contains(folded)
			|| self.plan.as_ref().is_some_and(|p| p.title.to_lowercase().contains(folded))
	}
}

impl WorkFilter {
	/// Apply the same status rules to service rows and incoming client responses.
	pub fn matches(self, row: &WorkCard) -> bool {
		match self {
			Self::All => true,
			Self::Due => row.review_due_on.is_some(),
			Self::Inputs => row.next == WorkNext::Inputs,
			Self::Decision => row.next == WorkNext::Decision,
			Self::Open => row.state == WorkState::Open && row.next != WorkNext::Paused,
			Self::Blocked => row.next == WorkNext::Blocked,
			Self::Paused => row.next == WorkNext::Paused,
			Self::Completed => row.state == WorkState::Completed,
			Self::Cancelled => row.state == WorkState::Cancelled,
			Self::Review => row.next == WorkNext::Review,
			Self::Ready =>
				matches!(row.next, WorkNext::Ready | WorkNext::Saved | WorkNext::Assigned),
			Self::Waiting => row.next == WorkNext::Waiting,
		}
	}
}

/// A page of authorized outcomes in attention order.
#[derive(Clone, Debug, Default, Eq, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct WorkPage {
	/// The visible results after filtering and before the continuation.
	pub works: Vec<WorkCard>,
	/// Pass this last visible ID as the next query's after field.
	pub next_after: Option<String>,
}

impl WorkPage {
	/// Reject a response for another filter, a repeated cursor or an invalid page.
	pub fn matches_query(&self, query: &WorkQuery) -> bool {
		let mut ids = std::collections::HashSet::new();
		let search = query.search.trim().to_lowercase();
		self.works.len() <= WORK_PAGE_SIZE
			&& self.works.iter().all(|row| {
				!row.id.is_empty()
					&& row.id.len() <= 512
					&& ids.insert(&row.id)
					&& !row.title.trim().is_empty()
					&& row.title.len() <= 120
					&& !row.owner_agent_id.is_empty()
					&& !row.requirements_id.is_empty()
					&& query.after.as_ref() != Some(&row.id)
					&& query
						.project_id
						.as_ref()
						.is_none_or(|id| row.project_id.as_ref() == Some(id))
					&& query.filter.matches(row)
					&& row.matches_search(&search)
					&& row.plan.as_ref().is_none_or(|p| {
						!p.title.trim().is_empty()
							&& p.title.len() <= 120
							&& !p.id.trim().is_empty()
							&& p.id.len() <= 512
					})
			})
			&& self.next_after.as_ref().is_none_or(|next| {
				self.works.len() == WORK_PAGE_SIZE
					&& self.works.last().is_some_and(|row| &row.id == next)
			})
	}
}
