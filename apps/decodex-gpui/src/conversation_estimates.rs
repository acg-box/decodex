//! Menu-bar presentation of the existing source-bound conversation estimates.
use std::time::Duration;

use decodex_protocol::{
	AgentClient, AgentSnapshotResult, AgentUsageEstimateResult, ClientFailure, ClientProfile,
	EntityId,
};

/// Source-validated recent conversation estimates.
#[derive(Default)]
pub struct ConversationEstimates {
	pub available: bool,
	pub rows: Vec<Row>,
	pub more_available: bool,
}

pub struct Row {
	work_id: String,
	pub title: String,
	pub account_id: Option<EntityId>,
	pub usd_micros: Option<u64>,
	pub native_usd_micros: Option<u64>,
	pub api_equivalent: bool,
	pub partial: bool,
}

pub async fn read(profile: ClientProfile) -> Result<ConversationEstimates, ClientFailure> {
	let client = AgentClient::new(profile.clone());
	let AgentSnapshotResult::Available(snapshot) = client.query().await? else {
		return Ok(ConversationEstimates::default());
	};
	if snapshot.runtime_source.is_none() {
		return Ok(ConversationEstimates::default());
	}
	let mut work: Vec<_> = snapshot
		.work_items
		.iter()
		.filter(|work| {
			work.codex_thread_id.is_some()
				&& snapshot.agents.iter().any(|agent| agent.id == work.id)
		})
		.collect();
	work.sort_by(|a, b| {
		b.updated_at_micros.cmp(&a.updated_at_micros).then_with(|| a.id.cmp(&b.id))
	});
	let more_available = work.len() > 8;
	let mut reads = tokio::task::JoinSet::new();
	for (index, work) in work.into_iter().take(8).enumerate() {
		let profile = profile.clone();
		let (id, title) = (work.id.clone(), work.title.clone());
		reads.spawn(async move {
			let result = tokio::time::timeout(
				Duration::from_secs(20),
				AgentClient::new(profile).usage_estimate(
					decodex_protocol::EntityId::new(&id).expect("validated snapshot work"),
				),
			)
			.await;
			let mut row = Row {
				work_id: id,
				title,
				account_id: None,
				usd_micros: None,
				native_usd_micros: None,
				api_equivalent: false,
				partial: false,
			};
			if let Ok(Ok(result)) = result {
				match result {
					AgentUsageEstimateResult::Available { account_id, estimate, .. } => {
						row.account_id = Some(account_id);
						row.usd_micros = estimate.estimated_usage_usd_micros;
						row.native_usd_micros = estimate.native_usage_usd_micros;
					},
					AgentUsageEstimateResult::ApiEstimate { account_id, estimate, .. } => {
						row.account_id = Some(account_id);
						row.usd_micros = Some(estimate.usd_micros);
						row.api_equivalent = true;
						row.partial = estimate.partial;
					},
					_ => {},
				}
			}
			(index, row)
		});
	}
	let mut rows = Vec::new();
	while let Some(result) = reads.join_next().await {
		let Ok(row) = result else {
			return Ok(ConversationEstimates::default());
		};
		rows.push(row);
	}
	let AgentSnapshotResult::Available(after) = client.query().await? else {
		return Ok(ConversationEstimates::default());
	};
	if after.runtime_source != snapshot.runtime_source
		|| rows.iter().any(|(_, row)| {
			let original = snapshot
				.work_items
				.iter()
				.find(|work| work.id == row.work_id)
				.and_then(|work| work.codex_thread_id.as_ref());
			after
				.work_items
				.iter()
				.find(|work| work.id == row.work_id)
				.and_then(|work| work.codex_thread_id.as_ref())
				!= original
		}) {
		return Ok(ConversationEstimates::default());
	}
	rows.sort_by_key(|(index, _)| *index);
	Ok(ConversationEstimates {
		available: true,
		rows: rows.into_iter().map(|(_, row)| row).collect(),
		more_available,
	})
}
