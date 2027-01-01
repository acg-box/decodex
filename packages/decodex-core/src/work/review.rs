//! A personal overview is independent of private decision evidence.
use serde::{Deserialize, Serialize};

use crate::work::{WorkAssessment, WorkRequirements};

/// An explicit grant for one Work header and one requirements revision.
#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct WorkOverviewGrant {
	/// Outcome identity.
	pub work_id: String,
	/// Revision covered by the grant.
	pub requirements_id: String,
	/// Personal Assistant chosen by the user.
	pub assistant_id: String,
}

/// A durable business question. An answer cannot approve a native operation.
#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct WorkDecision {
	/// Stable question identity.
	pub id: String,
	/// Outcome identity.
	pub work_id: String,
	/// Revision against which the user makes the decision.
	pub requirements_id: String,
	/// Question as originally asked.
	pub question: String,
	/// When the owner requested a decision.
	pub requested_at_micros: i64,
	/// User's original answer, if any.
	pub answer: Option<String>,
	/// Acceptance time of the answer.
	pub answered_at_micros: Option<i64>,
}

/// An assessment of a specific revision. Later revisions leave the original judgment intact.
#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct WorkAcceptance {
	/// The selected Work.
	pub work_id: String,
	/// Requirements as they were when the outcome was delivered.
	pub requirements: WorkRequirements,
	/// Reason for acceptance, evidence identities and any limits.
	pub assessment: WorkAssessment,
	/// False when the owner submitted the assessment through a managed tool.
	pub by_user: bool,
	/// Local service receipt time.
	pub accepted_at_micros: i64,
}

/// A Result checked again against the selected requirements.
#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct WorkReuse {
	/// The selected Work.
	pub work_id: String,
	/// Requirements for which this check applies.
	pub requirements_id: String,
	/// A Result from another revision of this same Work.
	pub result_id: String,
	/// Why this Result still applies.
	pub assessment: String,
}

/// The user's answer to a specific question when starting or resuming the task.
#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct DecisionReply {
	/// Exact pending question.
	pub id: String,
	/// Answer for the current requirements.
	pub answer: String,
}
