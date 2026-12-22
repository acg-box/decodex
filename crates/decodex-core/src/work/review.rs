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

/// A user's request to keep one completed public response as evidence for a new outcome.
#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct KeptResponse {
	/// Stable new outcome identity.
	pub id: String,
	/// Actual project at the time the user opened the form.
	pub project_id: Option<String>,
	/// The user-visible goal.
	pub title: String,
	/// How the user intends to judge the saved response.
	pub criteria: String,
	/// Original native conversation.
	pub thread_id: String,
	/// Original completed native turn.
	pub turn_id: String,
	/// Exact public answer in that turn.
	pub item_id: String,
	/// A short prefix for offline inspection. The original message remains authoritative.
	pub excerpt: String,
}

impl KeptResponse {
	/// Use the same bounded excerpt when displaying and verifying a public reply.
	pub fn excerpt(text: &str) -> String {
		text.trim().chars().take(640).collect()
	}
}
