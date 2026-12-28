//! Evidence collected after a delivery. A personal preference cannot validate a prediction.
use serde::{Deserialize, Serialize};

/// A user-authorized checkpoint on one accepted Result.
#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ReviewPoint {
	/// Optional paired comparison. A normal forecast only needs the expectation.
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub methods: Option<Box<MethodCheck>>,
	/// Stable local identity.
	pub id: String,
	/// Original outcome.
	pub work_id: String,
	/// Requirements used for acceptance.
	pub requirements_id: String,
	/// Exact accepted evidence.
	pub result_id: String,
	/// Local calendar date in YYYY-MM-DD form.
	pub review_on: String,
	/// Expected effect and the basis for comparison.
	pub expected: String,
}

/// An existing checkpoint and its disposition.
#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct SavedReviewPoint {
	/// Original comparison, unchanged by later observations.
	pub point: ReviewPoint,
	/// The comparison is still open and the local review date has arrived.
	pub due: bool,
	/// Day the paired predictions were saved, in the service's calendar at that time.
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub planned_on: Option<String>,
	/// Original receipt time.
	pub created_at_micros: i64,
	/// User cancellation. No background model request exists to stop.
	pub cancelled_at_micros: Option<i64>,
	/// The exact comparison that finished this check.
	pub feedback_id: Option<String>,
}

/// What the later evidence can establish about the prediction.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Comparison {
	/// The observation met the original expectation.
	Met,
	/// The observation did not meet the original expectation.
	Missed,
	/// The necessary evidence was missing.
	Unknown,
	/// The measures, population or periods did not match.
	Incomparable,
}

/// Two approaches recorded for one new case before the observation.
/// The parent review supplies one common criterion, date and accepted evidence.
#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct MethodCheck {
	/// Earlier finding that motivated the change, from this exact delivery.
	pub feedback_id: String,
	/// New population, task or period to check.
	pub case_name: String,
	/// Conditions where this change may apply.
	pub scope: String,
	/// The existing approach and its prediction or output.
	pub baseline: String,
	/// The proposed approach and its prediction or output.
	pub proposed: String,
}

/// Human comparison using the criterion recorded before the outcome.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum MethodResult {
	/// The previous method did better.
	Baseline,
	/// The proposed method did better.
	Proposed,
	/// Both methods performed equally well.
	Tie,
	/// Comparable evidence favored different methods on different measures.
	Mixed,
	/// Evidence was missing.
	Unknown,
	/// The measures or populations did not match.
	Incomparable,
}

/// A local conclusion for the recorded scope. It does not change instructions.
#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(tag = "choice", rename_all = "snake_case", deny_unknown_fields)]
pub enum MethodDecision {
	/// Keep collecting evidence.
	Undecided,
	/// Retain the proposed method within the stated limits.
	Keep,
	/// Retain the proposed method only under more specific conditions.
	Narrow {
		/// The new limits.
		scope: String,
	},
	/// Stop using the proposed method in this context.
	Retire,
}

/// Only an observed outcome can finish a planned comparison.
#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum FeedbackKind {
	/// A comparison to the original expectation.
	Outcome {
		/// Exact review point.
		review_id: String,
		/// The user's conclusion about the evidence.
		comparison: Comparison,
	},
	/// Compare two methods on one fresh case. The original delivery is unchanged.
	Methods {
		/// The paired checkpoint.
		review_id: String,
		/// Which method worked better, if known.
		result: MethodResult,
		/// The user's scoped conclusion.
		decision: MethodDecision,
	},
	/// A factual correction with a source.
	Correction,
	/// Later evidence without a prearranged comparison. It does not change the original verdict.
	Observation,
	/// A user preference, scoped to the selected Result.
	Preference,
}

impl FeedbackKind {
	/// Recheck only downstream choices that relied on this particular delivery.
	pub fn requires_input_review(&self) -> bool {
		matches!(self, Self::Correction | Self::Outcome { comparison: Comparison::Missed, .. })
	}
}

/// New evidence about a specific delivery. Adding a note does not edit or reopen the Work.
#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct WorkFeedback {
	/// Stable receipt identity.
	pub id: String,
	/// Original outcome.
	pub work_id: String,
	/// Original reviewed revision.
	pub requirements_id: String,
	/// Exact accepted Result.
	pub result_id: String,
	/// Local calendar date of the observation.
	pub observed_on: String,
	/// Evidence or missing evidence. Include the relevant period or conditions.
	pub finding: String,
	/// Supporting source. Optional for preferences and missing evidence.
	pub source: Option<String>,
	/// How this evidence applies.
	pub feedback: FeedbackKind,
}

/// A shortcut on the native reply that delivered Work or proposed a note about it.
#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(untagged, deny_unknown_fields)]
pub enum WorkTurnLink {
	/// One immutable result on this reply. A file version uses its first result.
	Review {
		/// The task owned by this conversation.
		work_id: String,
		/// The requirements in effect when the owner delivered the result.
		requirements_id: String,
		/// Anchor for the exact version, never a lookup for the latest result.
		result_id: String,
		/// Whether the result must resolve to a complete file version.
		file_version: bool,
	},
	/// A result or a proposed note on that result.
	Delivery {
		/// Owned Work that the user can open.
		work_id: String,
		/// Title at the time of the reply.
		title: String,
		/// Only a user action can record an editable proposal as feedback.
		#[serde(default, skip_serializing_if = "Option::is_none")]
		draft: Option<Box<WorkFeedback>>,
		/// The user recorded this proposal, possibly with edits.
		#[serde(default)]
		feedback_saved: bool,
	},
	/// A proposed or saved plan, using its current review state.
	Plan {
		/// Stable proposal identifier.
		plan_id: String,
		/// Title at the time of the proposal.
		title: String,
		/// True after the user saves or starts the plan.
		#[serde(default)]
		saved: bool,
	},
}

/// One explicit decision to try a method again. An example belongs to the old case.
#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct RetainedMethod {
	/// Saved user decision for this exact comparison.
	pub feedback_id: String,
	/// Owner of both the old and proposed Work.
	pub owner_agent_id: String,
	/// None means unprojected Work only.
	pub project_id: Option<String>,
	/// Original delivery. The reference grants no access to its history.
	pub work_id: String,
	/// Name to show in the chooser.
	pub title: String,
	/// Date of the observation.
	pub observed_on: String,
	/// Effective scope after the user's decision.
	pub scope: String,
	/// The common measure for comparing both methods.
	pub criterion: String,
	/// Original proposal, including its old prediction. Do not use it as the new goal.
	pub prior_example: String,
	/// Source of the later observation.
	pub source: String,
}

impl RetainedMethod {
	/// Preserve the exact link in the existing requirements record.
	pub fn reference(&self) -> String {
		format!("feedback:{}", self.feedback_id)
	}
}
