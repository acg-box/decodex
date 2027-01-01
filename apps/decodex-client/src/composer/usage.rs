//! Context and conversation totals for the exact selected thread.

use nsh_core::prelude::{
	self, Accessible as _, Bounds, Interactive as _, IntoElement, Memo, ParentElement as _, Points,
	Signal, Styled as _, view,
};
use time::OffsetDateTime;

use crate::{
	composer::{Client, TOOLBAR_LINE},
	islands, motion, overlay,
	timeline::metrics::{self},
};
use decodex_protocol::{
	AgentClient, AgentHistoryResult, AgentTimelinePage, AgentUsageEstimateResult, EntityId,
};

type Binding = (EntityId, EntityId, String);

const READING_GAP: f32 = 12.;

#[derive(Clone, PartialEq)]
struct Cost {
	label: String,
	detail: String,
}

#[derive(Clone, Debug, PartialEq)]
struct Context {
	full: String,
	compact: String,
	detail: String,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Fit {
	speed: bool,
	cost: bool,
	context: Option<ContextSize>,
}

#[derive(Clone, Debug, PartialEq)]
struct OutputSpeed {
	label: String,
	previous: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum ContextSize {
	Full,
	Compact,
}

pub(super) fn line(client: Client, room: Memo<f32>) -> impl IntoElement {
	let target = prelude::computed(move || {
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
	let usage = prelude::computed(move || context(client));
	let speed = prelude::computed(move || {
		let ((_, _, thread), _) = target.get()?;

		client.timeline.with(|pages| output(pages.last()?, &thread))
	});
	// Keep each control mounted while its neighbours update. The amount and
	// native counters arrive independently at the end of a turn.
	let visible = prelude::computed(move || {
		let width = super::measure_toolbar_labels();

		fit(
			room.get(),
			speed.with(|v| v.as_ref().map(|s| width(&s.label).max(width("888 tok/s")))),
			usage.with(|v| v.as_ref().map(|u| (width(&u.full), width(&u.compact)))),
			amount.with(|v| v.as_ref().map(|cost| width(&cost.label))),
		)
	});

	readings(visible, usage, amount, speed)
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

fn context(client: Client) -> Option<Context> {
	let history = client.history.get()?;
	let AgentHistoryResult::Available { usage: Some(usage), .. } = history.as_ref() else {
		return None;
	};
	let used = usage.context_tokens;
	let capacity = usage.context_window.filter(|&n| n > 0 && used > 0)?;
	let percent = u128::from(used) * 100 / u128::from(capacity);

	Some(Context {
		full: format!("{}/{}", metrics::meter_value(used), metrics::meter_value(capacity)),
		compact: if percent == 0 { "<1%".into() } else { format!("{percent}%") },
		detail: format!("Context: {used} of {capacity} tokens"),
	})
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

fn output(page: &AgentTimelinePage, thread: &str) -> Option<OutputSpeed> {
	if page.thread_id != thread {
		return None;
	}

	let metrics = *page.thread_metrics.as_deref()?;

	Some(OutputSpeed {
		label: islands::chat_speed(metrics)?,
		previous: !metrics.generating || !metrics.rate?.active,
	})
}

fn estimate(client: Client, target: Memo<Option<(Binding, Option<i64>)>>) -> Memo<Option<Cost>> {
	let amount: Signal<Option<(Binding, Cost)>> = prelude::signal(None);

	// Read when opening a conversation, then once when a turn finishes. Token deltas do
	// not trigger repeated billing requests, and a Side chat cannot inherit its source total.
	prelude::effect(move || {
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

		prelude::spawn(async move {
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

	prelude::computed(move || amount.get().map(|(_, cost)| cost))
}

fn digits(label: Memo<String>) -> impl IntoElement {
	motion::reading(
		move || label.get(),
		TOOLBAR_LINE,
		move |value| super::toolbar_text(value).tabular_nums(),
	)
}

// The first estimate arrives after the counters. Reveal its measured width,
// including the gap, without resizing the editor or reserving a blank field.
fn price(amount: Memo<Option<Cost>>, visible: Memo<Fit>) -> impl IntoElement {
	let label = prelude::computed(move || amount.get().map(|c| c.label).unwrap_or_default());
	let detail = move || amount.get().map(|c| c.detail).unwrap_or_default();
	let natural = prelude::signal(0_f32);
	let width = motion::extent(move || natural.get(), 220.);

	view()
		.flex_row()
		.flex_none()
		.overflow_hidden()
		.w(move || prelude::px(width.get()))
		.opacity(move || ((width.get() / natural.get().max(1.) - 0.6) * 2.5).clamp(0., 1.))
		.child(
			view()
				.flex_row()
				.flex_none()
				.pl(move || {
					prelude::px(if visible.get().context.is_some() { READING_GAP } else { 0. })
				})
				.on_layout(move |bounds: &Bounds<Points>| natural.set(bounds.size.width.0))
				.test_id("composer-conversation-cost")
				.label(detail)
				.tooltip(overlay::hint(detail))
				.child(digits(label)),
		)
}

fn readings(
	visible: Memo<Fit>,
	usage: Memo<Option<Context>>,
	amount: Memo<Option<Cost>>,
	speed: Memo<Option<OutputSpeed>>,
) -> impl IntoElement {
	prelude::when(
		move || visible.get() != Fit::default(),
		move || {
			view()
				.test_id("composer-usage-line")
				.flex_row()
				.items_center()
				.child(prelude::when(
					move || visible.get().context.is_some(),
					move || {
						let detail = move || usage.get().map(|v| v.detail).unwrap_or_default();
						let label =
							prelude::computed(move || match (usage.get(), visible.get().context) {
								(Some(value), Some(ContextSize::Full)) => value.full,
								(Some(value), Some(ContextSize::Compact)) => value.compact,
								_ => String::new(),
							});

						view()
							.test_id("composer-context")
							.label(detail)
							.tooltip(overlay::hint(detail))
							.child(digits(label))
					},
				))
				.child(prelude::when(move || visible.get().cost, move || price(amount, visible)))
				.child(prelude::when(
					move || visible.get().speed,
					move || {
						let label = prelude::computed(move || {
							speed.get().map(|s| s.label).unwrap_or_default()
						});
						let detail = move || {
							let previous = speed.with(|s| s.as_ref().is_some_and(|s| s.previous));
							let scope = if previous { "Last measured" } else { "Current" };

							format!("{scope} output speed in this chat ({})", label.get())
						};

						view()
							.test_id("composer-output-speed")
							.label(detail)
							.tooltip(overlay::hint(detail))
							.ml(move || {
								let fit = visible.get();

								prelude::px(if fit.cost || fit.context.is_some() {
									READING_GAP
								} else {
									0.
								})
							})
							.child(digits(label))
					},
				))
		},
	)
}

#[cfg(test)]
mod tests {
	use nsh_core::{
		ApproxTextEngine, Core, MountItem,
		element::Root,
		prelude::{
			self, Bounds, Component, Environment, IntoElement, NoEvent, ParentElement as _, Scope,
			Styled as _, view,
		},
	};

	use crate::{
		composer::{
			tests,
			usage::{self, ContextSize, Fit, OutputSpeed},
		},
		timeline::metrics,
	};
	use decodex_protocol::{
		AgentOutputRate, AgentThreadMetrics, AgentTimelinePage, AgentUsageEstimateResult, EntityId,
		ThreadUsageEstimate,
	};

	struct ReadingsFixture;
	impl Component for ReadingsFixture {
		type Event = NoEvent;
		type Props = ();

		fn view(_: (), _: Scope<NoEvent>) -> impl IntoElement {
			let visible = prelude::computed(|| Fit {
				speed: true,
				cost: true,
				context: Some(ContextSize::Full),
			});
			let usage = prelude::computed(|| {
				Some(super::Context {
					full: "26.7K/258.4K".into(),
					compact: "10%".into(),
					detail: "Context used".into(),
				})
			});
			let amount = prelude::computed(|| {
				Some(super::Cost { label: "≈$0.13".into(), detail: "Estimated cost".into() })
			});
			let speed = prelude::computed(|| {
				Some(OutputSpeed { label: "35 tok/s".into(), previous: true })
			});

			view()
				.size_full()
				.flex_row()
				.items_center()
				.child(super::readings(visible, usage, amount, speed))
		}
	}

	#[test]
	fn narrow_composers_keep_speed_and_reduce_context_to_a_percentage_before_hiding_cost() {
		let visible = |room| usage::fit(room, Some(52.), Some((100., 28.)), Some(40.));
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
			usage::fit(100., None, Some((100., 28.)), None),
			Fit { context: Some(ContextSize::Full), ..Fit::default() }
		);
		assert_eq!(usage::fit(40., None, None, Some(40.)), Fit { cost: true, ..Fit::default() });
	}

	#[test]
	fn live_context_keeps_the_decimal_position_when_a_value_is_whole() {
		assert_eq!(metrics::meter_value(39_000), "39.0K");
		assert_eq!(metrics::meter_value(39_100), "39.1K");
		assert_eq!(metrics::meter_value(258_400), "258.4K");
		assert_eq!(metrics::compact(39_000), "39K");
	}

	#[test]
	fn only_the_selected_thread_supplies_its_latest_measured_output_speed() {
		let mut page: AgentTimelinePage = serde_json::from_value(serde_json::json!({
			"thread_id":"visit","weather":{},"entries":[]
		}))
		.unwrap();

		assert_eq!(usage::output(&page, "visit"), None);

		let rate = AgentOutputRate {
			active: true,
			estimated: true,
			output_tokens: 129,
			duration_ms: 1_500,
			started_at_ms: 1_000,
			completed_at_ms: Some(2_500),
		};
		let metrics =
			AgentThreadMetrics { rate: Some(rate), generating: true, ..Default::default() };

		page.thread_metrics = Some(Box::new(metrics));

		let reading = |previous| Some(OutputSpeed { label: "86 tok/s".into(), previous });

		assert_eq!(usage::output(&page, "visit"), reading(false));
		assert_eq!(usage::output(&page, "earlier"), None);

		page.thread_metrics.as_mut().unwrap().generating = false;

		assert_eq!(usage::output(&page, "visit"), reading(true));

		// A new turn can be streaming before it has a measurement of its own.
		page.thread_metrics.as_mut().unwrap().generating = true;
		page.thread_metrics.as_mut().unwrap().rate.as_mut().unwrap().active = false;

		assert_eq!(usage::output(&page, "visit"), reading(true));

		page.thread_metrics.as_mut().unwrap().rate.as_mut().unwrap().estimated = false;

		assert_eq!(usage::output(&page, "visit"), None);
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

		assert!(usage::cost("research", "side-chat", result(Some(100))).is_none());
		assert!(usage::cost("other", "forecast", result(Some(100))).is_none());
		assert_eq!(usage::cost("research", "forecast", result(Some(0))).unwrap().label, "$0.00");
		assert_eq!(usage::cost("research", "forecast", result(None)).unwrap().label, "≈$1.23");
		assert_eq!(super::currency(100, true), "<$0.01");
		assert!(
			usage::cost("research", "forecast", AgentUsageEstimateResult::Unavailable).is_none()
		);
	}

	#[tokio::test]
	async fn the_three_readings_share_a_baseline_and_equal_gaps_without_visible_prefixes() {
		let window = prelude::size(prelude::px(480.), prelude::px(28.));
		let mut core = Core::new(ApproxTextEngine, window);

		core.set_environment(Environment {
			window,
			reduce_motion: true,
			pixel_ratio: 2.,
			..Default::default()
		});
		core.mount_root(&Root::new::<ReadingsFixture>(|| ()));

		// Motion lays out the digits independently, even when nothing is rolling.
		let mut runs = Vec::new();

		tests::layout_draft(&mut core, |item| {
			if let MountItem::Text { id, text, .. } = item {
				assert_eq!(text.spans[0].style.font_size, prelude::px(11.));
				assert_eq!(text.spans[0].style.line_height, prelude::px(16.));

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
			assert_eq!(frame.center().y, prelude::px(14.));

			if let Some(right) = end
				&& frame.left() > right
			{
				assert_eq!(frame.left() - right, prelude::px(12.));

				fields.push(String::new());
			}

			fields.last_mut().unwrap().push_str(text);

			end = Some(frame.right());
		}

		assert_eq!(fields, ["26.7K/258.4K", "≈$0.13", "35 tok/s"]);
	}
}
