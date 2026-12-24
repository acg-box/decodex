//! Saved decisions for the isolated example. These records do not describe runnable commands.
use decodex_protocol::{
	AgentActionDto, AgentGuardianDetailResult as Detail, AgentGuardianReviewDto as Review,
	AgentGuardianReviewsResult as Reviews, AgentGuardianStatus as Status,
	AgentGuardianSubmission as Submission, EntityId, QueryPayload as Query,
	QueryResultPayload as Result,
};

const FIRST: &str = "Action\nShow the water level chart for East Pier.\n\n";
const LAST: &str = "Findings\nThe original request did not mention East Pier.";
const ID: &str = "east-pier";
#[derive(Default)]
pub(super) struct Fixture {
	submitted: bool,
}

fn enabled(work: &EntityId) -> bool {
	std::env::args().any(|s| s == "--reviews") && work.as_str() == "tides"
}

impl Fixture {
	pub(super) fn query(&self, request: Query) -> Option<Result> {
		match request {
			Query::GetAgentGuardianReviews { work_id, before } => {
				let first = before.is_none();
				let mut reviews = vec![];
				if enabled(&work_id) {
					let submitted = first && self.submitted;
					reviews.push(Review {
						row_id: if first { 2 } else { 1 },
						digest: if first { ID } else { "station" }.into(),
						action_label: if first { "Chart preview" } else { "Station details" }
							.into(),
						status: if first { Status::Denied } else { Status::Approved },
						risk_level: Some("low".into()),
						user_authorization: Some("unknown".into()),
						rationale: (!first).then(|| "The user requested a station name.".into()),
						action_json: (!first).then(|| r#"{"station":"East Pier"}"#.into()),
						details_unavailable: None,
						details_paged: first,
						current_process: true,
						submission: submitted.then_some(Submission::Submitted),
						submission_key: submitted.then(|| "sent".into()),
						can_approve: first && !submitted,
						approval_unavailable: None,
					});
				}
				Some(Result::AgentGuardianReviews(Reviews::Available {
					reviews,
					next_before: (first && enabled(&work_id)).then_some(2),
				}))
			},
			Query::GetAgentGuardianDetail { work_id, review_row: 2, review_digest, offset }
				if enabled(&work_id)
					&& review_digest.as_str() == ID
					&& (offset == 0 || offset == FIRST.len()) =>
				Some(Result::AgentGuardianDetail(Detail::Available {
					row_id: 2,
					digest: ID.into(),
					total_bytes: FIRST.len() + LAST.len(),
					offset,
					text: if offset == 0 { FIRST } else { LAST }.into(),
					next_offset: (offset == 0).then_some(FIRST.len()),
				})),
			_ => None,
		}
	}

	pub(super) fn accept(&mut self, action: AgentActionDto) -> Option<EntityId> {
		if let AgentActionDto::ApproveGuardianDenial { work_id, review_row: 2, review_digest } =
			action
			&& enabled(&work_id)
			&& review_digest.as_str() == ID
			&& !self.submitted
		{
			self.submitted = true;
			Some(work_id)
		} else {
			None
		}
	}
}
