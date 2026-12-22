//! A personal overview is independent of private decision evidence.
use serde::{Deserialize, Serialize};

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
