//! Selected Work evidence is read independently from the small chat snapshot.
use std::path::Path;

use serde_json::Value;
use sha2::{Digest as _, Sha256};

use crate::{agent::AgentCoordinator, agent_host::AgentHostError};
use decodex_core::work::{InputEvidence, WorkCommand};
use decodex_database::{AgentInboxEvent, SqliteStore, StoreError};
use decodex_protocol::{MAX_WORK_DETAIL_BYTES, WORK_DETAIL_PAGE_BYTES, WorkDetailResult};

/// Scheduled checks use the same event kind. Only a user assignment has this identity.
pub(crate) fn assigned_goal<'a>(event: &AgentInboxEvent, value: &'a Value) -> Option<&'a str> {
	let work = value["workId"].as_str()?;

	if event.event_kind != "followup_due"
		|| (event.source_event_id != serde_json::to_string(&("work_assigned", work)).ok()?
			&& event.source_event_id
				!= serde_json::to_string(&(
					"work_assigned",
					work,
					value["requirementsId"].as_str()?,
				))
				.ok()?
			&& event.source_event_id
				!= serde_json::to_string(&(
					"work_assigned",
					work,
					value["requirementsId"].as_str()?,
					value["decision"]["id"].as_str()?,
				))
				.ok()?)
	{
		return None;
	}

	value["instruction"].as_str()
}

pub(crate) fn starts_work(command: &WorkCommand) -> bool {
	matches!(
		command,
		WorkCommand::Assign { .. }
			| WorkCommand::Start { .. }
			| WorkCommand::StartPlan { .. }
			| WorkCommand::ResolvePlan { choice: decodex_core::work::PlanChoice::Start, .. }
	)
}

/// A user can maintain local records without activating a model or dispatching inbox events.
/// Commands that need native evidence or schedule delivery stay on the Agent host.
pub(crate) fn local(command: &WorkCommand) -> bool {
	if let WorkCommand::AddMaterial { material } = command {
		return material.sha256.is_none()
			&& !Path::new(&material.reference).is_absolute()
			&& !material.reference.starts_with("file:");
	}

	matches!(
		command,
		WorkCommand::Create { .. }
			| WorkCommand::ProposePlan { .. }
			| WorkCommand::ResolvePlan {
				choice: decodex_core::work::PlanChoice::Save
					| decodex_core::work::PlanChoice::Dismiss,
				..
			}
			| WorkCommand::PlanReview { .. }
			| WorkCommand::CancelReview { .. }
			| WorkCommand::RecordFeedback { .. }
			| WorkCommand::LinkInput { .. }
			| WorkCommand::UnlinkInput { .. }
			| WorkCommand::CheckInput { evidence: InputEvidence::Decision { .. }, .. }
			| WorkCommand::ShareOverview { .. }
			| WorkCommand::AskDecision { .. }
			| WorkCommand::AnswerDecision { .. }
			| WorkCommand::Revise { .. }
			| WorkCommand::SetState { .. }
			| WorkCommand::SetHold { .. }
			| WorkCommand::ReuseResult { .. }
	)
}

pub(crate) async fn save(
	store: &SqliteStore,
	agent_id: &str,
	key: String,
	command: WorkCommand,
) -> Result<String, AgentHostError> {
	store.apply_work_command(agent_id.into(),key,command,true).await.map_err(|error| {
        let reason = match error {
            StoreError::InvalidInput(reason) => reason,
            _ => "Work changed or the requested transition is invalid. Refresh its current requirements and evidence.",
        };

        AgentHostError::Rejected(reason)
    })?;

	Ok(agent_id.into())
}

pub(crate) async fn read(
	store: &SqliteStore,
	id: &str,
	expected: Option<&str>,
	offset: usize,
) -> WorkDetailResult {
	let Ok(mut portfolio) = store.work_portfolio(Some(id.into())).await else {
		return WorkDetailResult::Unavailable;
	};

	if portfolio.works.len() != 1 || portfolio.works[0].id != id {
		return WorkDetailResult::Unavailable;
	}

	let _ = AgentCoordinator::load_file_drafts(store, &mut portfolio).await;

	if offset == 0 && expected.is_none() {
		AgentCoordinator::restore_exports(store, &portfolio).await;
	}

	let Ok(text) = serde_json::to_string(&portfolio) else {
		return WorkDetailResult::Unavailable;
	};

	if text.len() > MAX_WORK_DETAIL_BYTES
		|| offset >= text.len()
		|| !text.is_char_boundary(offset)
		|| (offset > 0 && expected.is_none())
	{
		return WorkDetailResult::Unavailable;
	}

	let digest =
		Sha256::digest(text.as_bytes()).iter().map(|b| format!("{b:02x}")).collect::<String>();

	if expected.is_some_and(|d| d != digest) {
		return WorkDetailResult::Unavailable;
	}

	let mut end = (offset + WORK_DETAIL_PAGE_BYTES).min(text.len());

	while !text.is_char_boundary(end) {
		end -= 1;
	}

	WorkDetailResult::Page {
		digest,
		offset,
		total_bytes: text.len(),
		text: text[offset..end].into(),
		next_offset: (end < text.len()).then_some(end),
	}
}

#[cfg(test)]
mod tests {
	use crate::work_portfolio::{self, SqliteStore, WorkDetailResult};
	use decodex_core::{
		DecodexRoot,
		work::{Material, Work, WorkCommand, WorkRequirements, WorkState},
	};

	#[tokio::test]
	async fn selected_work_pages_keep_unicode_and_reject_a_changed_view() {
		let directory = tempfile::tempdir().expect("Work fixture");
		let root = DecodexRoot::new(directory.path().canonicalize().expect("Work fixture"))
			.expect("Work fixture");
		let store = SqliteStore::open(&root.paths()).expect("Work fixture");

		crate::agent::AgentCoordinator::reserve_root(&store, "sage", "Assist the user")
			.await
			.expect("Work fixture");

		let work = Work {
			id: "venue".into(),
			project_id: None,
			owner_agent_id: "sage".into(),
			title: "Venue".into(),
			requirements: WorkRequirements {
				id: "r1".into(),
				goal: "界".repeat(3_000),
				criteria: "Check capacity".into(),
				source: "Synthetic user decision".into(),
			},
			state: WorkState::Open,
			reason: None,
			resume_condition: None,
			user_hold: false,
			assessment: None,
		};

		store
			.apply_work_command("sage".into(), "create".into(), WorkCommand::Create { work }, true)
			.await
			.expect("Work fixture");

		let WorkDetailResult::Page { digest, text, next_offset: Some(next), .. } =
			work_portfolio::read(&store, "venue", None, 0).await
		else {
			panic!("first page")
		};
		let WorkDetailResult::Page { text: tail, next_offset: None, .. } =
			work_portfolio::read(&store, "venue", Some(&digest), next).await
		else {
			panic!("last page")
		};
		let portfolio: decodex_core::work::WorkPortfolio =
			serde_json::from_str(&(text + &tail)).expect("complete Work");

		assert_eq!(portfolio.works[0].requirements.goal, "界".repeat(3_000));
		assert_eq!(
			work_portfolio::read(&store, "venue", None, next).await,
			WorkDetailResult::Unavailable
		);

		store
			.apply_work_command(
				"sage".into(),
				"material".into(),
				WorkCommand::AddMaterial {
					material: Material {
						id: "venue-link".into(),
						work_id: "venue".into(),
						title: "Venue".into(),
						reference: "https://example.com/venue".into(),
						sha256: None,
					},
				},
				true,
			)
			.await
			.expect("Work fixture");

		assert_eq!(
			work_portfolio::read(&store, "venue", Some(&digest), next).await,
			WorkDetailResult::Unavailable
		);

		let overview = store.work_page(Default::default()).await.expect("Work fixture");

		assert_eq!(overview.works.len(), 1);
		assert_eq!(
			work_portfolio::read(&store, "missing", None, 0).await,
			WorkDetailResult::Unavailable
		);
	}
}
