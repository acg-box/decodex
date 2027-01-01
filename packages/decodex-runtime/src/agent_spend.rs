//! Enrich reply history from ordered native token observations for the exact thread.
use std::collections::{BTreeMap, BTreeSet};

use serde::Deserialize;

use crate::{agent_api_pricing, agent_host::AgentHost, agent_usage_estimate};
use decodex_codex::ThreadTokenUsage;
use decodex_database::AgentCostObservation;
use decodex_protocol::{
	AgentHistoryResult, AgentSpendDto, AgentThreadTokenBreakdown, AgentTimelineContent,
	AgentTimelineResult, AgentTurnUsageDto,
};

type Usage<'a> = (String, String, &'a mut AgentTurnUsageDto);

impl AgentHost {
	pub(crate) async fn enrich_timeline_spend(&self, work: &str, result: &mut AgentTimelineResult) {
		self.enrich_spend(work, timeline_usages(result)).await;

		// Optional details must not replace or shorten native conversation content.
		if serde_json::to_vec(result).is_ok_and(|bytes| bytes.len() > 60 * 1_024) {
			clear_enrichment(timeline_usages(result));
		}
	}

	pub(crate) async fn enrich_history_spend(&self, work: &str, history: &mut AgentHistoryResult) {
		let Ok(owner) = self.store.get_agent_work_item(work.into()).await else { return };
		let Some(thread) = owner.codex_thread_id else { return };

		self.enrich_spend(work, history_usages(history, &thread)).await;

		if serde_json::to_vec(history).is_ok_and(|bytes| bytes.len() > 60 * 1_024) {
			clear_enrichment(history_usages(history, &thread));
		}
	}

	async fn enrich_spend(&self, work: &str, mut usages: Vec<Usage<'_>>) {
		if usages.is_empty() {
			return;
		}

		let catalog = self.api_prices.snapshot().await;
		let threads = usages.iter().map(|(thread, _, _)| thread.clone()).collect::<BTreeSet<_>>();

		for thread in threads {
			let Some(before) = self.timeline_source(work, &thread).await else { continue };
			let Ok((rows, truncated)) =
				self.store.read_agent_cost_observations(work.into(), thread.clone()).await
			else {
				continue;
			};
			let estimates = agent_api_pricing::calculate_turns(&catalog, &thread, &rows, truncated);
			let tokens = turn_breakdowns(&rows);

			if self
				.timeline_source(work, &thread)
				.await
				.is_none_or(|after| !agent_usage_estimate::same_owner(&before, &after))
			{
				continue;
			}

			for (_, turn, usage) in usages.iter_mut().filter(|(source, _, _)| source == &thread) {
				if let Some(delta) = tokens.get(turn) {
					add_turn_breakdown(usage, delta);
				}
				if let Some(estimate) = estimates.get(turn) {
					usage.details.get_or_insert_with(Default::default).spend =
						Some(AgentSpendDto {
							usd_micros: estimate.usd_micros,
							estimated: true,
							partial: estimate.partial,
							explanation: String::new(),
						});
				}
			}
		}
	}
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Observation {
	turn_id: String,
	token_usage: ThreadTokenUsage,
}

// A thread is serialized. Use the sample before the first update and the final cumulative
// counters, like Codex's turn metrics. Repeated notifications need not represent new calls.
fn turn_breakdowns(rows: &[AgentCostObservation]) -> BTreeMap<String, AgentThreadTokenBreakdown> {
	let mut previous = Some(AgentThreadTokenBreakdown::default());
	let mut bounds = BTreeMap::new();

	for row in rows.iter().filter(|row| row.kind == "token_usage") {
		let Some(observation) = serde_json::from_str::<Observation>(&row.payload)
			.ok()
			.filter(|o| o.token_usage.is_valid())
		else {
			previous = None;

			continue;
		};
		let total = observation.token_usage.total;
		let current = AgentThreadTokenBreakdown {
			input_tokens: total.input_tokens,
			cached_input_tokens: total.cached_input_tokens,
			output_tokens: total.output_tokens,
			reasoning_output_tokens: total.reasoning_output_tokens,
		};
		let before = previous.replace(current);
		let (start, end) = bounds.entry(observation.turn_id).or_insert((before, before));

		// A reset or a different turn inside the interval invalidates this turn only.
		if *end != before || before.and_then(|prior| difference(current, prior)).is_none() {
			*start = None;
		}

		*end = Some(current);
	}

	bounds
		.into_iter()
		.filter_map(|(id, (start, end))| Some((id, difference(end?, start?)?)))
		.collect()
}

fn difference(
	after: AgentThreadTokenBreakdown,
	before: AgentThreadTokenBreakdown,
) -> Option<AgentThreadTokenBreakdown> {
	Some(AgentThreadTokenBreakdown {
		input_tokens: after.input_tokens.checked_sub(before.input_tokens)?,
		cached_input_tokens: after.cached_input_tokens.checked_sub(before.cached_input_tokens)?,
		output_tokens: after.output_tokens.checked_sub(before.output_tokens)?,
		reasoning_output_tokens: after
			.reasoning_output_tokens
			.checked_sub(before.reasoning_output_tokens)?,
	})
}

fn add_turn_breakdown(usage: &mut AgentTurnUsageDto, delta: &AgentThreadTokenBreakdown) {
	// The saved turn counters independently establish coverage, including for the first turn.
	if delta.input_tokens != usage.input_tokens
		|| delta.output_tokens != usage.output_tokens
		|| delta.cached_input_tokens > usage.input_tokens
		|| delta.reasoning_output_tokens > usage.output_tokens
	{
		return;
	}

	let details = usage.details.get_or_insert_default();

	details.turn_cached_input = Some(delta.cached_input_tokens);
	details.turn_reasoning_output = Some(delta.reasoning_output_tokens);
}

fn timeline_usages(result: &mut AgentTimelineResult) -> Vec<Usage<'_>> {
	match result {
		AgentTimelineResult::Available { page, .. } => page
			.entries
			.iter_mut()
			.filter_map(|entry| {
				let thread = page.source_threads.get(&entry.position).unwrap_or(&page.thread_id);

				content_usage(&mut entry.content, thread)
			})
			.collect(),
		AgentTimelineResult::Saved { items, thread_id, .. }
		| AgentTimelineResult::Summary { items, thread_id, .. } =>
			items.iter_mut().filter_map(|content| content_usage(content, thread_id)).collect(),
		_ => Vec::new(),
	}
}

fn content_usage<'a>(content: &'a mut AgentTimelineContent, thread: &str) -> Option<Usage<'a>> {
	match content {
		AgentTimelineContent::TurnBoundary {
			turn_id, completed: true, usage: Some(usage), ..
		} => Some((thread.into(), turn_id.clone(), usage)),
		_ => None,
	}
}

fn history_usages<'a>(history: &'a mut AgentHistoryResult, thread: &str) -> Vec<Usage<'a>> {
	let AgentHistoryResult::Available { entries, .. } = history else { return Vec::new() };

	entries
		.iter_mut()
		.filter_map(|entry| {
			Some((
				entry.native_source.as_ref().map_or(thread, |source| &source.thread_id).into(),
				entry.turn_id.clone()?,
				entry.usage.as_mut()?,
			))
		})
		.collect()
}

fn clear_enrichment(usages: Vec<Usage<'_>>) {
	for (_, _, usage) in usages {
		if let Some(details) = usage.details.as_mut() {
			details.spend = None;
			details.turn_cached_input = None;
			details.turn_reasoning_output = None;
		}
	}
}

#[cfg(test)]
mod tests {
	use crate::agent_host::spend::{self, AgentCostObservation, AgentTurnUsageDto};

	fn sample(
		turn: &str,
		input: u64,
		cached: u64,
		output: u64,
		reasoning: u64,
	) -> AgentCostObservation {
		// The most recent response can remain unchanged across cumulative updates.
		let payload = serde_json::json!({"turnId":turn,"tokenUsage":{
			"total":{"totalTokens":input + output,"inputTokens":input,"cachedInputTokens":cached,
				"outputTokens":output,"reasoningOutputTokens":reasoning},
			"last":{"totalTokens":12,"inputTokens":10,"cachedInputTokens":0,
				"outputTokens":2,"reasoningOutputTokens":0}
		}});

		AgentCostObservation { kind: "token_usage".into(), payload: payload.to_string() }
	}

	#[test]
	fn complete_turn_uses_native_deltas_without_prices_or_last_response_substitution() {
		let deltas = spend::turn_breakdowns(&[
			sample("before", 1_000, 800, 200, 50),
			sample("turn", 1_300, 1_000, 260, 80),
			sample("turn", 1_300, 1_000, 260, 80),
			sample("turn", 1_500, 1_200, 300, 85),
			sample("next", 1_510, 1_200, 302, 85),
		]);
		let mut usage = AgentTurnUsageDto { input_tokens: 500, output_tokens: 100, details: None };

		spend::add_turn_breakdown(&mut usage, &deltas["turn"]);

		let details = usage.details.unwrap();

		assert_eq!(details.turn_cached_input, Some(400));
		assert_eq!(details.turn_reasoning_output, Some(35));
		assert_eq!(deltas["before"].cached_input_tokens, 800);
		assert_eq!(deltas["next"].reasoning_output_tokens, 0);
	}

	#[test]
	fn unknown_coverage_and_counter_resets_cannot_create_a_turn_breakdown() {
		let deltas = spend::turn_breakdowns(&[
			sample("partial", 1_200, 920, 400, 300),
			sample("reset", 1_300, 940, 450, 310),
			sample("reset", 1_400, 910, 500, 320),
			sample("reset", 1_500, 950, 550, 330),
			sample("next", 1_510, 950, 552, 330),
		]);
		let mut usage = AgentTurnUsageDto { input_tokens: 200, output_tokens: 100, details: None };

		spend::add_turn_breakdown(&mut usage, &deltas["partial"]);

		assert!(usage.details.is_none());
		assert!(!deltas.contains_key("reset"));
		assert_eq!(deltas["next"].cached_input_tokens, 0);
	}
}
