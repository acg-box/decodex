//! Context and conversation totals for the exact selected thread.

use decodex_protocol::{AgentClient, AgentHistoryResult, AgentUsageEstimateResult, EntityId};
use nsh_core::prelude::{
	Accessible, Bounds, Interactive, IntoElement, Memo, ParentElement, Points, Signal, Styled,
	computed, effect, font_scale, measure_text, px, rgb, signal, spawn, text, view, when,
};
use time::OffsetDateTime;

use super::{Client, hint, toolbar_ink};
use crate::timeline::metrics::meter_value;

#[derive(Clone, PartialEq)]
struct Cost {
	label: String,
	detail: String,
}

fn currency(micros: u64, estimated: bool) -> String {
	if (1..10_000).contains(&micros) {
		return "<$0.01".into();
	}
	let cents = micros / 10_000 + u64::from(micros % 10_000 >= 5_000);
	let prefix = if estimated { "≈" } else { "" };
	format!("{prefix}${}.{:02}", cents / 100, cents % 100)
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
			let estimated = estimate.native_usage_usd_micros.is_none();
			let title = if estimated { "Estimated conversation cost" } else { "Conversation cost" };
			Some(Cost {
				label: currency(amount, estimated),
				detail: format!("{title}: ${} USD", dollars(amount)),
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
				label: format!("{}{suffix}", currency(estimate.usd_micros, true)),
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

#[derive(Clone, Debug, PartialEq)]
struct Context {
	full: String,
	compact: String,
	detail: String,
}

fn context(client: Client) -> Option<Context> {
	let history = client.history.get()?;
	let AgentHistoryResult::Available { usage: Some(usage), .. } = history.as_ref() else {
		return None;
	};
	let used = usage.context_tokens;
	let capacity = usage.context_window.filter(|&n| n > 0 && used > 0)?;
	let percent = u128::from(used) * 100 / u128::from(capacity);
	Some(Context {
		full: format!("{}/{}", meter_value(used), meter_value(capacity)),
		compact: if percent == 0 { "<1%".into() } else { format!("{percent}%") },
		detail: format!("Context: {used} of {capacity} tokens"),
	})
}

const READING_GAP: f32 = 12.;

#[derive(Clone, Copy, Debug, PartialEq)]
enum ContextSize {
	Full,
	Compact,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Fit {
	speed: bool,
	cost: bool,
	context: Option<ContextSize>,
}

// Keep the chat's speed beside the actions. Reserve a percentage before
// the price, then expand the context to exact usage if there is room.
fn fit(room: f32, speed: Option<f32>, context: Option<(f32, f32)>, cost: Option<f32>) -> Fit {
	let mut free = room;
	let mut gap = 0.;
	let mut take = |width: f32| {
		if width + gap > free {
			return false;
		}
		free -= width + gap;
		gap = READING_GAP;
		true
	};
	let speed = speed.is_some_and(&mut take);
	let context = context.filter(|&(_, compact)| take(compact));
	let cost = cost.is_some_and(&mut take);
	let context =
		context.map(
			|(full, compact)| {
				if full - compact <= free { ContextSize::Full } else { ContextSize::Compact }
			},
		);
	Fit { speed, cost, context }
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

fn digits(label: Memo<String>) -> impl IntoElement {
	crate::motion::reading(
		move || label.get(),
		16.,
		move |value| {
			text(value)
				.tabular_nums()
				.text_size(px(11.))
				.line_height(px(16.))
				.text_color(|| rgb(toolbar_ink()))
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
				.pl(move || px(if visible.get().context.is_some() { READING_GAP } else { 0. }))
				.on_layout(move |bounds: &Bounds<Points>| natural.set(bounds.size.width.0))
				.test_id("composer-conversation-cost")
				.label(detail)
				.tooltip(hint(detail))
				.child(digits(label)),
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
			speed.with(|v| v.as_ref().map(|s| width(&s.label).max(width("888 tok/s")))),
			usage.with(|v| v.as_ref().map(|u| (width(&u.full), width(&u.compact)))),
			amount.with(|v| v.as_ref().map(|cost| width(&cost.label))),
		)
	});
	readings(visible, usage, amount, speed)
}

fn readings(
	visible: Memo<Fit>,
	usage: Memo<Option<Context>>,
	amount: Memo<Option<Cost>>,
	speed: Memo<Option<OutputSpeed>>,
) -> impl IntoElement {
	when(
		move || visible.get() != Fit::default(),
		move || {
			view()
				.test_id("composer-usage-line")
				.flex_row()
				.items_center()
				.child(when(
					move || visible.get().context.is_some(),
					move || {
						let detail = move || usage.get().map(|v| v.detail).unwrap_or_default();
						let label = computed(move || match (usage.get(), visible.get().context) {
							(Some(value), Some(ContextSize::Full)) => value.full,
							(Some(value), Some(ContextSize::Compact)) => value.compact,
							_ => String::new(),
						});
						view()
							.test_id("composer-context")
							.label(detail)
							.tooltip(hint(detail))
							.child(digits(label))
					},
				))
				.child(when(move || visible.get().cost, move || price(amount, visible)))
				.child(when(
					move || visible.get().speed,
					move || {
						let label =
							computed(move || speed.get().map(|s| s.label).unwrap_or_default());
						let detail = move || {
							let previous = speed.with(|s| s.as_ref().is_some_and(|s| s.previous));
							let scope = if previous { "Last measured" } else { "Current" };
							format!("{scope} output speed in this chat ({})", label.get())
						};
						view()
							.test_id("composer-output-speed")
							.label(detail)
							.tooltip(hint(detail))
							.ml(move || {
								let fit = visible.get();
								px(if fit.cost || fit.context.is_some() { READING_GAP } else { 0. })
							})
							.child(digits(label))
					},
				))
		},
	)
}

#[cfg(test)]
mod tests {
	use super::{ContextSize, Fit, OutputSpeed, cost, fit, output};
	use decodex_protocol::{
		AgentOutputRate, AgentThreadMetrics, AgentTimelinePage, AgentUsageEstimateResult, EntityId,
		ThreadUsageEstimate,
	};

	#[test]
	fn narrow_composers_keep_speed_and_reduce_context_to_a_percentage_before_hiding_cost() {
		let visible = |room| fit(room, Some(52.), Some((100., 28.)), Some(40.));
		let full = Fit { speed: true, context: Some(ContextSize::Full), cost: true };
		let compact = Fit { context: Some(ContextSize::Compact), ..full };
		assert_eq!(visible(216.), full);
		assert_eq!(visible(215.), compact);
		assert_eq!(visible(144.), compact);
		assert_eq!(visible(143.), Fit { cost: false, ..compact });
		assert_eq!(visible(91.), Fit { speed: true, ..Fit::default() });
		assert_eq!(visible(28.), Fit { speed: false, cost: false, ..compact });
		assert_eq!(visible(27.), Fit::default());
		assert_eq!(
			fit(100., None, Some((100., 28.)), None),
			Fit { context: Some(ContextSize::Full), ..Fit::default() }
		);
		assert_eq!(fit(40., None, None, Some(40.)), Fit { cost: true, ..Fit::default() });
	}

	#[tokio::test]
	async fn the_three_readings_share_a_baseline_and_equal_gaps_without_visible_prefixes() {
		use nsh_core::{ApproxTextEngine, Core, MountItem, element::Root, prelude::*};

		struct Readings;
		impl Component for Readings {
			type Event = NoEvent;
			type Props = ();

			fn view(_: (), _: Scope<NoEvent>) -> impl IntoElement {
				let visible =
					computed(|| Fit { speed: true, cost: true, context: Some(ContextSize::Full) });
				let usage = computed(|| {
					Some(super::Context {
						full: "26.7K/258.4K".into(),
						compact: "10%".into(),
						detail: "Context used".into(),
					})
				});
				let amount = computed(|| {
					Some(super::Cost { label: "≈$0.13".into(), detail: "Estimated cost".into() })
				});
				let speed =
					computed(|| Some(OutputSpeed { label: "35 tok/s".into(), previous: true }));
				view()
					.size_full()
					.flex_row()
					.items_center()
					.child(super::readings(visible, usage, amount, speed))
			}
		}

		let window = size(px(480.), px(28.));
		let mut core = Core::new(ApproxTextEngine, window);
		core.set_environment(Environment {
			window,
			reduce_motion: true,
			pixel_ratio: 2.,
			..Default::default()
		});
		core.mount_root(&Root::new::<Readings>(|| ()));
		// Motion lays out the digits independently, even when nothing is rolling.
		let mut runs = Vec::new();
		super::super::tests::layout_draft(&mut core, |item| {
			if let MountItem::Text { id, text, .. } = item {
				runs.push((id, text));
			}
		});
		let mut glyphs: Vec<_> = runs
			.iter()
			.filter_map(|(id, text)| {
				let m = core.measure(*id)?;
				Some((Bounds::new(m.page, m.frame.size), text.text.as_str()))
			})
			.collect();
		glyphs.sort_by(|a, b| a.0.left().0.total_cmp(&b.0.left().0));
		let mut fields = vec![String::new()];
		let mut end = None;
		for (frame, text) in glyphs {
			assert_eq!(frame.center().y, px(14.));
			if let Some(right) = end
				&& frame.left() > right
			{
				assert_eq!(frame.left() - right, px(12.));
				fields.push(String::new());
			}
			fields.last_mut().unwrap().push_str(text);
			end = Some(frame.right());
		}
		assert_eq!(fields, ["26.7K/258.4K", "≈$0.13", "35 tok/s"]);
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
		assert_eq!(cost("research", "forecast", result(None)).unwrap().label, "≈$1.23");
		assert_eq!(super::currency(100, true), "<$0.01");
		assert!(cost("research", "forecast", AgentUsageEstimateResult::Unavailable).is_none());
	}
}
