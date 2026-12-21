//! Context and conversation totals for the exact selected thread.
use std::f32::consts::{FRAC_PI_2, TAU};

use decodex_protocol::{AgentClient, AgentHistoryResult, AgentUsageEstimateResult, EntityId};
use nsh_core::prelude::{
	Accessible, Interactive, IntoElement, Memo, Painter, ParentElement, Signal, Styled, canvas,
	computed, dynamic, effect, font_scale, measure_text, px, rgb, rgba, signal, spawn, text, view,
};
use time::OffsetDateTime;

use super::{Client, hint, ink, muted};
use crate::timeline::compact;

#[derive(Clone, PartialEq)]
struct Cost {
	label: String,
	detail: String,
}

fn currency(micros: u64) -> String {
	if (1..10_000).contains(&micros) {
		return "< $0.01".into();
	}
	let cents = micros / 10_000 + u64::from(micros % 10_000 >= 5_000);
	format!("${}.{:02}", cents / 100, cents % 100)
}

fn dollars(micros: u64) -> String {
	let amount = format!("{}.{:06}", micros / 1_000_000, micros % 1_000_000);
	amount.trim_end_matches('0').trim_end_matches('.').into()
}

fn cost(work: &str, thread: &str, result: AgentUsageEstimateResult) -> Option<Cost> {
	let unavailable =
		|| Cost { label: "$–".into(), detail: "Conversation cost is not available.".into() };
	match result {
		AgentUsageEstimateResult::Available { work_id, estimate, .. } => {
			if work_id.as_str() != work || estimate.thread_id != thread {
				return None;
			}
			let Some(amount) = estimate.reported_usd_micros() else { return Some(unavailable()) };
			let prefix = if estimate.native_usage_usd_micros.is_some() { "" } else { "≈ " };
			Some(Cost {
				label: format!("{prefix}{}", currency(amount)),
				detail: format!("Conversation cost: ${} USD", dollars(amount)),
			})
		},
		AgentUsageEstimateResult::ApiEstimate { work_id, estimate, .. } => {
			if work_id.as_str() != work || estimate.thread_id != thread {
				return None;
			}
			let date =
				OffsetDateTime::from_unix_timestamp(estimate.pricing_checked_at_micros / 1_000_000)
					.map(|date| date.date().to_string())
					.unwrap_or_else(|_| "unavailable".into());
			let suffix = if estimate.partial { "+" } else { "" };
			let qualifier = if estimate.partial {
				"Some usage could not be priced."
			} else {
				"Tool charges are excluded."
			};
			Some(Cost {
				label: format!("≈ {}{suffix}", currency(estimate.usd_micros)),
				detail: format!(
					"API equivalent: ${} USD\nObserved responses: {}\nPrices checked: {date}\nText tokens only. {qualifier}",
					dollars(estimate.usd_micros),
					estimate.priced_responses
				),
			})
		},
		_ => Some(unavailable()),
	}
}

fn context(client: Client) -> Option<(String, String, f32)> {
	let history = client.history.get()?;
	let AgentHistoryResult::Available { usage: Some(usage), .. } = history.as_ref() else {
		return None;
	};
	let used = usage.context_tokens;
	let capacity = usage.context_window.filter(|&n| n > 0 && used > 0)?;
	Some((
		format!("CTX {} / {}", compact(used), compact(capacity)),
		format!("Context: {used} of {capacity} tokens"),
		(used as f32 / capacity as f32).min(1.),
	))
}

fn context_ring(fraction: f32) -> impl IntoElement {
	canvas(move || {
		let color = match (fraction, crate::dark()) {
			(0.9.., true) => 0xe19fa4,
			(0.9.., false) => 0xae3843,
			(0.7.., true) => 0xd6b99a,
			(0.7.., false) => 0x86581a,
			(_, true) => 0x9eb8df,
			(_, false) => 0x2d62a6,
		};
		Painter::new()
			.line_width(1.6f32)
			.stroke_color(rgba(0x8090ab44))
			.begin_path()
			.arc(8., 8., 5.7, 0., TAU)
			.stroke()
			.stroke_color(rgb(color))
			.begin_path()
			.arc(8., 8., 5.7, -FRAC_PI_2, TAU * fraction - FRAC_PI_2)
			.stroke()
	})
	.size(px(16.))
}

pub(super) fn line(client: Client, room: Memo<f32>) -> impl IntoElement {
	type Binding = (EntityId, EntityId, String);
	let amount: Signal<Option<(Binding, Cost)>> = signal(None);
	// Read when opening a conversation, then once when a turn finishes. Token deltas do
	// not trigger repeated billing requests, and a Side chat cannot inherit its source total.
	let target = computed(move || {
		let snapshot = client.snapshot.get()?;
		let id = client.selected.get()?;
		let work = snapshot.work_items.iter().find(|work| work.id == id)?;
		let revision = work.active_turn_id.is_none().then_some(work.updated_at_micros);
		Some((
			(
				snapshot.runtime_source.clone()?,
				EntityId::new(id).ok()?,
				work.codex_thread_id.clone()?,
			),
			revision,
		))
	});
	effect(move || {
		let (Some(profile), Some(binding)) = (client.profile.get(), target.get()) else {
			amount.set(None);
			return;
		};
		let (key, revision) = binding.clone();
		let work = key.1.clone();
		if amount.with_untracked(|seen| seen.as_ref().is_some_and(|(old, _)| old != &key)) {
			amount.set(None);
		}
		if revision.is_none() && amount.get_untracked().is_some() {
			return;
		}
		spawn(async move {
			let result =
				crate::background(
					async move { AgentClient::new(profile).usage_estimate(work).await },
				)
				.await;
			if target.get() == Some(binding) {
				let data = result
					.ok()
					.and_then(Result::ok)
					.unwrap_or(AgentUsageEstimateResult::Unavailable);
				amount.set(cost(key.1.as_str(), &key.2, data).map(|value| (key, value)));
			}
		});
	});
	let usage = computed(move || context(client));
	dynamic(move || {
		let tokens = usage.get();
		let cost = amount.get();
		if tokens.is_none() && cost.is_none() {
			return None;
		}
		let font = format!("{}px {}", 11. * font_scale(), crate::settings::font_family());
		let width = |label: &str| measure_text(&font, label).0.ceil();
		// The ring and its gap occupy 20 points. Include the gap between the metrics only
		// when both are present, plus 12 points of padding and 4 before dictation.
		let needed = tokens.as_ref().map_or(0., |(label, _, _)| width(label) + 20.)
			+ cost.as_ref().map_or(0., |(_, value)| width(&value.label))
			+ if tokens.is_some() && cost.is_some() { 24. } else { 16. };
		if room.get() < needed {
			return None;
		}
		Some(
			view()
				.test_id("composer-usage-line")
				.flex_row()
				.items_center()
				.gap(px(8.))
				.pl(px(8.))
				.pr(px(4.))
				.children(tokens.map(|(label, detail, fraction)| {
					view()
						.flex_row()
						.items_center()
						.gap(px(4.))
						.label(detail.clone())
						.tooltip(hint(detail))
						.child(context_ring(fraction))
						.child(
							text(label)
								.text_color(|| rgb(muted()))
								.text_size(px(11.))
								.line_height(px(16.)),
						)
				}))
				.children(cost.map(|(_, value)| {
					view()
						.test_id("composer-conversation-cost")
						.label(value.detail.clone())
						.tooltip(hint(value.detail))
						.child(
							text(value.label)
								.text_size(px(11.))
								.line_height(px(16.))
								.text_color(|| rgb(ink())),
						)
				})),
		)
	})
}

#[cfg(test)]
mod tests {
	use super::cost;
	use decodex_protocol::{AgentUsageEstimateResult, EntityId, ThreadUsageEstimate};

	#[test]
	fn cost_keeps_native_zero_distinct_from_estimates_and_rejects_a_different_thread() {
		let result = |native| AgentUsageEstimateResult::Available {
			work_id: EntityId::new("research").unwrap(),
			account_id: EntityId::new("account").unwrap(),
			observed_at_micros: 1,
			estimate: ThreadUsageEstimate {
				thread_id: "forecast".into(),
				estimated_usage_credits_micros: 0,
				estimated_usage_usd_micros: Some(1_234_567),
				native_usage_usd_micros: native,
				groups: vec![],
			},
		};
		assert!(cost("research", "side-chat", result(Some(100))).is_none());
		assert!(cost("other", "forecast", result(Some(100))).is_none());
		assert_eq!(cost("research", "forecast", result(Some(0))).unwrap().label, "$0.00");
		assert_eq!(cost("research", "forecast", result(None)).unwrap().label, "≈ $1.23");
		assert_eq!(
			cost("research", "forecast", AgentUsageEstimateResult::Unavailable).unwrap().label,
			"$–"
		);
	}
}
