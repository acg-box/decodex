//! Saved decisions for the isolated example. These records do not describe runnable commands.
use std::env;

use decodex_protocol::{
	AgentActionDto, AgentGuardianDetailResult, AgentGuardianReviewDto, AgentGuardianReviewsResult,
	AgentGuardianStatus, AgentGuardianSubmission, EntityId, QueryPayload, QueryResultPayload,
};

const FIRST: &str = "Action\nShow the water level chart for East Pier.\n\n";
const LAST: &str = "Findings\nThe original request did not mention East Pier.";
const ID: &str = "east-pier";

#[derive(Default)]
pub(super) struct Fixture {
	submitted: bool,
}
impl Fixture {
	pub(super) fn query(&self, request: QueryPayload) -> Option<QueryResultPayload> {
		match request {
			QueryPayload::GetAgentGuardianReviews { work_id, before } => {
				let first = before.is_none();
				let mut reviews = vec![];

				if enabled(&work_id) {
					let submitted = first && self.submitted;

					reviews.push(AgentGuardianReviewDto {
						row_id: if first { 2 } else { 1 },
						digest: if first { ID } else { "station" }.into(),
						action_label: if first { "Chart preview" } else { "Station details" }
							.into(),
						status: if first {
							AgentGuardianStatus::Denied
						} else {
							AgentGuardianStatus::Approved
						},
						risk_level: Some("low".into()),
						user_authorization: Some("unknown".into()),
						rationale: (!first).then(|| "The user requested a station name.".into()),
						action_json: (!first).then(|| r#"{"station":"East Pier"}"#.into()),
						details_unavailable: None,
						details_paged: first,
						current_process: true,
						submission: submitted.then_some(AgentGuardianSubmission::Submitted),
						submission_key: submitted.then(|| "sent".into()),
						can_approve: first && !submitted,
						approval_unavailable: None,
					});
				}

				Some(QueryResultPayload::AgentGuardianReviews(
					AgentGuardianReviewsResult::Available {
						reviews,
						next_before: (first && enabled(&work_id)).then_some(2),
					},
				))
			},
			QueryPayload::GetAgentGuardianDetail {
				work_id,
				review_row: 2,
				review_digest,
				offset,
			} if enabled(&work_id)
				&& review_digest.as_str() == ID
				&& (offset == 0 || offset == FIRST.len()) =>
				Some(QueryResultPayload::AgentGuardianDetail(
					AgentGuardianDetailResult::Available {
						row_id: 2,
						digest: ID.into(),
						total_bytes: FIRST.len() + LAST.len(),
						offset,
						text: if offset == 0 { FIRST } else { LAST }.into(),
						next_offset: (offset == 0).then_some(FIRST.len()),
					},
				)),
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

fn enabled(work: &EntityId) -> bool {
	env::args().any(|s| s == "--reviews") && work.as_str() == "tides"
}
