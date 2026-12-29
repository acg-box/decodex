//! Context and conversation totals for the exact selected thread.
use std::f32::consts::{FRAC_PI_2, TAU};

use decodex_protocol::{AgentClient, AgentHistoryResult, AgentUsageEstimateResult, EntityId};
use nsh_core::prelude::{
	Accessible, Bounds, Interactive, IntoElement, Memo, Painter, ParentElement, Points, Signal,
	Styled, canvas, computed, effect, font_scale, measure_text, px, rgb, rgba, signal, spawn, text,
	view, when,
};
use time::OffsetDateTime;

use super::{Client, hint, ink, muted};
use crate::timeline::metrics::meter_value;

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
	match result {
		AgentUsageEstimateResult::Available { work_id, estimate, .. } => {
			if work_id.as_str() != work || estimate.thread_id != thread {
				return None;
			}
			let amount = estimate.reported_usd_micros()?;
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
		_ => None,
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
		format!("CTX {} / {}", meter_value(used), meter_value(capacity)),
		format!("Context: {used} of {capacity} tokens"),
		(used as f32 / capacity as f32).min(1.),
	))
}

fn context_ring(progress: impl Fn() -> f32 + 'static) -> impl IntoElement {
	let shown = crate::motion::extent(progress, 240.);
	canvas(move || {
		let fraction = shown.get();
		let colors = crate::settings::palette();
		let color = match fraction {
			0.9.. => colors.status_error,
			0.7.. => colors.status_warning,
			_ => colors.status_info,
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

#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Fit {
	speed: bool,
	ring: bool,
	cost: bool,
	context: bool,
}

// Keep the controls anchored. A context ring can stand alone when its label
// would compete with the selected conversation's output speed.
fn fit(room: f32, speed: Option<f32>, context: Option<f32>, cost: Option<f32>) -> Fit {
	let mut free = room - 16.;
	let mut gap = 0.;
	let mut take = |width: f32| {
		if width + gap > free {
			return false;
		}
		free -= width + gap;
		gap = 8.;
		true
	};
	let speed = speed.is_some_and(&mut take);
	let ring = context.is_some() && take(16.);
	let cost = cost.is_some_and(&mut take);
	let context = ring && context.is_some_and(|width| width + 4. <= free);
	Fit { speed, ring, cost, context }
}

#[derive(Clone, Debug, PartialEq)]
struct OutputSpeed {
	label: String,
	previous: bool,
}

fn output(page: &decodex_protocol::AgentTimelinePage, thread: &str) -> Option<OutputSpeed> {
	if page.thread_id != thread {
		return None;
	}
	let metrics = *page.thread_metrics.as_deref()?;
	Some(OutputSpeed {
		label: crate::islands::chat_speed(metrics)?,
		previous: !metrics.generating || !metrics.rate?.active,
	})
}

type Binding = (EntityId, EntityId, String);

fn estimate(client: Client, target: Memo<Option<(Binding, Option<i64>)>>) -> Memo<Option<Cost>> {
	let amount: Signal<Option<(Binding, Cost)>> = signal(None);
	// Read when opening a conversation, then once when a turn finishes. Token deltas do
	// not trigger repeated billing requests, and a Side chat cannot inherit its source total.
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
	computed(move || amount.get().map(|(_, cost)| cost))
}

fn digits(label: Memo<String>, color: impl Fn() -> u32 + Copy + 'static) -> impl IntoElement {
	crate::motion::reading(
		move || label.get(),
		16.,
		move |value| {
			text(value)
				.tabular_nums()
				.text_size(px(11.))
				.line_height(px(16.))
				.text_color(move || rgb(color()))
		},
	)
}

// The first estimate arrives after the counters. Reveal its measured width,
// including the gap, without resizing the editor or reserving a blank field.
fn price(amount: Memo<Option<Cost>>, visible: Memo<Fit>) -> impl IntoElement {
	let label = computed(move || amount.get().map(|c| c.label).unwrap_or_default());
	let detail = move || amount.get().map(|c| c.detail).unwrap_or_default();
	let natural = signal(0_f32);
	let width = crate::motion::extent(move || natural.get(), 220.);
	view()
		.flex_row()
		.flex_none()
		.overflow_hidden()
		.w(move || px(width.get()))
		.opacity(move || ((width.get() / natural.get().max(1.) - 0.6) * 2.5).clamp(0., 1.))
		.child(
			view()
				.flex_row()
				.flex_none()
				.pl(move || px(if visible.get().speed || visible.get().ring { 8. } else { 0. }))
				.on_layout(move |bounds: &Bounds<Points>| natural.set(bounds.size.width.0))
				.test_id("composer-conversation-cost")
				.label(detail)
				.tooltip(hint(detail))
				.child(digits(label, ink)),
		)
}

pub(super) fn line(client: Client, room: Memo<f32>) -> impl IntoElement {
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
	let amount = estimate(client, target);
	let usage = computed(move || context(client));
	let speed = computed(move || {
		let ((_, _, thread), _) = target.get()?;
		client.timeline.with(|pages| output(pages.last()?, &thread))
	});
	// Keep each control mounted while its neighbours update. The amount and
	// native counters arrive independently at the end of a turn.
	let visible = computed(move || {
		let font = format!("{}px {}", 11. * font_scale(), crate::settings::font_family());
		let width = |label: &str| measure_text(&font, label).0.ceil();
		fit(
			room.get(),
			// Reserve the qualifier in both states so it cannot displace the context or cost.
			speed.with(|v| {
				v.as_ref().map(|s| {
					width("Last") + 3. * font_scale() + width(&s.label).max(width("888 tok/s"))
				})
			}),
			usage.with(|v| v.as_ref().map(|(label, _, _)| width(label))),
			amount.with(|v| v.as_ref().map(|cost| width(&cost.label))),
		)
	});

	when(
		move || visible.get() != Fit::default(),
		move || {
			view()
				.test_id("composer-usage-line")
				.flex_row()
				.items_center()
				.px(px(8.))
				.child(when(
					move || visible.get().speed,
					move || {
						let label =
							computed(move || speed.get().map(|s| s.label).unwrap_or_default());
						let previous =
							move || speed.with(|s| s.as_ref().is_some_and(|s| s.previous));
						let detail = move || {
							let scope = if previous() { "Last measured" } else { "Current" };
							format!("{scope} output speed in this chat ({})", label.get())
						};
						view()
							.test_id("composer-output-speed")
							.label(detail)
							.tooltip(hint(detail))
							.flex_row()
							.items_center()
							.gap(|| px(3. * font_scale()))
							.child(
								text("Last")
									.accessibility_elements_hidden(true)
									.text_size(px(11.))
									.line_height(px(16.))
									.text_color(|| rgb(muted()))
									.transition_opacity()
									.duration(super::motion_ms)
									.ease_out()
									.opacity(move || f32::from(previous())),
							)
							.child(digits(label, muted))
					},
				))
				.child(when(
					move || visible.get().ring,
					move || {
						let detail = move || usage.get().map(|v| v.1).unwrap_or_default();
						view()
							.flex_row()
							.items_center()
							.ml(move || px(if visible.get().speed { 8. } else { 0. }))
							.gap(px(4.))
							.label(detail)
							.tooltip(hint(detail))
							.child(context_ring(move || {
								usage.with(|u| u.as_ref().map_or(0., |v| v.2))
							}))
							.child(when(
								move || visible.get().context,
								move || {
									let label = computed(move || {
										usage.get().map(|v| v.0).unwrap_or_default()
									});
									digits(label, muted)
								},
							))
					},
				))
				.child(when(move || visible.get().cost, move || price(amount, visible)))
		},
	)
}

#[cfg(test)]
mod tests {
	use super::{Fit, OutputSpeed, cost, fit, output};
	use decodex_protocol::{
		AgentOutputRate, AgentThreadMetrics, AgentTimelinePage, AgentUsageEstimateResult, EntityId,
		ThreadUsageEstimate,
	};

	#[test]
	fn narrow_composers_reduce_context_to_its_ring_before_hiding_speed() {
		let visible = |room| fit(room, Some(52.), Some(100.), Some(40.));
		assert_eq!(visible(244.), Fit { speed: true, ring: true, context: true, cost: true });
		assert_eq!(visible(243.), Fit { speed: true, ring: true, context: false, cost: true });
		assert_eq!(visible(139.), Fit { speed: true, ring: true, ..Fit::default() });
		assert_eq!(visible(91.), Fit { speed: true, ..Fit::default() });
		assert_eq!(visible(31.), Fit::default());
		assert_eq!(
			fit(136., None, Some(100.), None),
			Fit { context: true, ring: true, ..Fit::default() }
		);
	}

	#[test]
	fn live_context_keeps_the_decimal_position_when_a_value_is_whole() {
		assert_eq!(super::meter_value(39_000), "39.0K");
		assert_eq!(super::meter_value(39_100), "39.1K");
		assert_eq!(super::meter_value(258_400), "258.4K");
		assert_eq!(crate::timeline::metrics::compact(39_000), "39K");
	}

	#[test]
	fn only_the_selected_thread_supplies_its_latest_measured_output_speed() {
		let mut page: AgentTimelinePage = serde_json::from_value(serde_json::json!({
			"thread_id":"visit","weather":{},"entries":[]
		}))
		.unwrap();
		assert_eq!(output(&page, "visit"), None);
		let rate = AgentOutputRate {
			active: true,
			estimated: true,
			output_tokens: 129,
			duration_ms: 1500,
			started_at_ms: 1000,
			completed_at_ms: Some(2500),
		};
		let metrics =
			AgentThreadMetrics { rate: Some(rate), generating: true, ..Default::default() };
		page.thread_metrics = Some(Box::new(metrics));
		let reading = |previous| Some(OutputSpeed { label: "86 tok/s".into(), previous });
		assert_eq!(output(&page, "visit"), reading(false));
		assert_eq!(output(&page, "earlier"), None);
		page.thread_metrics.as_mut().unwrap().generating = false;
		assert_eq!(output(&page, "visit"), reading(true));
		// A new turn can be streaming before it has a measurement of its own.
		page.thread_metrics.as_mut().unwrap().generating = true;
		page.thread_metrics.as_mut().unwrap().rate.as_mut().unwrap().active = false;
		assert_eq!(output(&page, "visit"), reading(true));
		page.thread_metrics.as_mut().unwrap().rate.as_mut().unwrap().estimated = false;
		assert_eq!(output(&page, "visit"), None);
	}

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
		assert!(cost("research", "forecast", AgentUsageEstimateResult::Unavailable).is_none());
	}
}
