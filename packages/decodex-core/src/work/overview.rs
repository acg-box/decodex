//! A Work list is a query about outcomes, independent of native thread activity.
use std::collections::HashSet;

use serde::{Deserialize, Serialize};

use crate::work::{PlanLabel, WorkState};

/// Maximum number of Work headers in a list response.
pub const WORK_PAGE_SIZE: usize = 100;

/// Restrictions on an already authorized Work list. The service supplies the viewer.
#[derive(Clone, Debug, Default, Eq, PartialEq, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct WorkQuery {
	/// Restrict the list to one exact project.
	pub project_id: Option<String>,
	/// Literal title text. Local users can also search current previews, questions,
	/// blockers, goals, criteria and result filenames.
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
	/// Local reply links can change the delivery view without committing a Work command.
	#[serde(default)]
	pub latest_reply_link: i64,
	/// Receipt updates can change the open detail without a new Work command.
	#[serde(default)]
	pub draft_revision: u64,
	/// Current action addresses and recent assessment receipts, without private text.
	#[serde(default, skip_serializing_if = "Vec::is_empty")]
	pub notices: Vec<WorkNotice>,
	/// Refresh the open list at the start of each local day, even without a mutation.
	#[serde(default, skip_serializing_if = "String::is_empty")]
	pub local_day: String,
}
impl WorkStatus {
	/// A destination appears once even if more than one action is possible there.
	pub fn is_valid(&self) -> bool {
		let mut seen = HashSet::new();

		self.revision >= 0
			&& self.notices.len() <= WORK_PAGE_SIZE
			&& self.notices.iter().all(|n| {
				n.sequence > 0
					&& !n.target.is_empty()
					&& n.target.len() <= 512
					&& n.question_owner.as_ref().is_none_or(|owner| {
						n.kind == WorkNoticeKind::Decision
							&& !owner.is_empty()
							&& owner.len() <= 512
					})
					&& n.input_version.len() <= 80
					&& (n.kind == WorkNoticeKind::Input || n.input_version.is_empty())
					&& (!matches!(n.kind, WorkNoticeKind::Plan | WorkNoticeKind::Delivery)
						|| n.sequence <= self.revision)
					&& seen.insert((n.kind == WorkNoticeKind::Plan, &n.target))
			})
	}

	/// First target of this kind, in presentation order.
	pub fn first(&self, kind: WorkNoticeKind) -> Option<&WorkNotice> {
		self.notices.iter().find(|n| n.kind == kind)
	}
}

/// The owning detail view determines what the user may actually do.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum WorkNoticeKind {
	/// An explicit unanswered decision.
	Decision,
	/// A proposed plan awaiting authorization.
	Plan,
	/// A new or changed dependency needs checking.
	Input,
	/// An outcome comparison is due.
	Review,
	/// The current requirements have an accepted assessment.
	Delivery,
}

/// A local navigation target. The snapshot carries no Work text.
#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct WorkNotice {
	/// Owner chat for a pending question. No question text enters the snapshot.
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub question_owner: Option<String>,
	/// Which record owns the action.
	pub kind: WorkNoticeKind,
	/// Plan ID for a proposal, Work ID for all other kinds.
	pub target: String,
	/// The source receipt. For a delivery this is the committed command revision.
	pub sequence: i64,
	/// Rechecking the same link can concern different requirements or feedback.
	#[serde(default, skip_serializing_if = "String::is_empty")]
	pub input_version: String,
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
impl WorkFilter {
	/// Apply the same status rules to service rows and incoming client responses.
	pub fn matches(self, row: &WorkCard) -> bool {
		match self {
			Self::All => true,
			Self::Due => row.review_due_on.is_some(),
			// A changed prerequisite still affects a prior outcome while
			// there is nothing available for the user to check.
			Self::Inputs =>
				row.next == WorkNext::Inputs
					|| (row.next == WorkNext::Waiting && row.state == WorkState::Completed),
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
	/// Local acceptance time for the completed revision, in Unix microseconds.
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub accepted_at_micros: Option<i64>,
	/// Short assessment in the local user's list. This never enters Agent context.
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub delivery_preview: Option<String>,
	/// The latest unsaved suggestion on the local user's list. It is not an observation.
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub draft_preview: Option<String>,
	/// A local search hit outside the title. Excludes directory paths and file contents.
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub search_excerpt: Option<String>,
	/// Plan membership is private to the local overview.
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub plan: Option<PlanLabel>,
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
			|| self.search_excerpt.as_ref().is_some_and(|s| s.to_lowercase().contains(folded))
			|| self.plan.as_ref().is_some_and(|p| p.title.to_lowercase().contains(folded))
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
		let mut ids = HashSet::new();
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
					&& row
						.accepted_at_micros
						.is_none_or(|time| row.state == WorkState::Completed && time > 0)
					&& row.delivery_preview.as_ref().is_none_or(|s| s.len() <= 1_024)
					&& row.draft_preview.as_ref().is_none_or(|s| s.len() <= 1_024)
					&& row
						.search_excerpt
						.as_ref()
						.is_none_or(|s| !search.is_empty() && s.len() <= 1_024)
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
