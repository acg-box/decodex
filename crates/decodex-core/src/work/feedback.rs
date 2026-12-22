//! Evidence collected after a delivery. A personal preference cannot validate a prediction.
use serde::{Deserialize, Serialize};

/// A user-authorized checkpoint on one accepted Result.
#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ReviewPoint {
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
	/// A factual correction with a source.
	Correction,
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
