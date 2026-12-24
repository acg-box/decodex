//! A dependency connects two outcomes, even if one Agent owns both.
use serde::{Deserialize, Serialize};

/// The item the user checked in an upstream revision.
#[derive(Clone, Debug, Eq, Hash, PartialEq, Deserialize, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum InputEvidence {
	/// One of the Results named by the accepted assessment.
	Result {
		/// Exact Result identity.
		id: String,
		/// The latest correction or missed expectation visible at confirmation.
		#[serde(default, skip_serializing_if = "Option::is_none")]
		feedback_id: Option<String>,
	},
	/// A recorded user decision. The user can apply it before the upstream Work finishes.
	Decision {
		/// Exact answered question.
		id: String,
	},
}

/// Current state of one active relationship.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum InputState {
	/// A reference never blocks work.
	Reference,
	/// The source cannot currently supply any eligible evidence.
	Waiting,
	/// An accepted Result or answer needs a fresh check for this revision.
	Review,
	/// The exact evidence has been checked for the current pair of revisions.
	Checked,
}

/// A relationship from the perspective of a selected Work. This detail is private to the user.
#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct WorkLink {
	/// Selected Work.
	pub work_id: String,
	/// Immutable link identity, also used to remove this particular relationship.
	pub id: String,
	/// True when the selected Work supplies the input.
	pub downstream: bool,
	/// The other endpoint.
	pub related_work_id: String,
	/// Current title of the other endpoint.
	pub related_title: String,
	/// Current requirements of the other endpoint.
	pub related_requirements_id: String,
	/// Status of the input for the consumer.
	pub state: InputState,
	/// A correction or missed expectation recorded since the last check.
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub changed_feedback_id: Option<String>,
}

/// Immutable reason for using a particular upstream Result or answer.
#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct WorkInputCheck {
	/// Consumer.
	pub work_id: String,
	/// Opaque receipt identifier.
	pub id: String,
	/// Link in force when the check was made.
	pub link_id: String,
	/// Revision of the consumer.
	pub requirements_id: String,
	/// Original supplying Work.
	pub input_work_id: String,
	/// Original supplying requirements.
	pub input_requirements_id: String,
	/// Exact accepted evidence.
	pub evidence: InputEvidence,
	/// Why this input fits the consumer's requirements.
	pub assessment: String,
	/// Time of the explicit check.
	pub checked_at_micros: i64,
}

/// The owner can see that a check is required without receiving private upstream content.
#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct WorkInputGate {
	/// Consumer.
	pub work_id: String,
	/// Missing while the input is unsettled. Pass the current receipts with an assessment.
	pub check_id: Option<String>,
}
