//! Per-turn usage. A last-call share has a different denominator from the footer totals.

use std::time::Duration;

use decodex_protocol::{AgentSpendDto, AgentTurnTimingDto, AgentUsageDetailsDto};
use nsh_core::{
	canvas::{LineCap, LineJoin},
	prelude::{
		AccessibilityRole, Accessible, Align, AnyElement, Element, FluentBuilder, HintReason,
		Interactive, IntoElement, MacOsBackdrop, Painter, ParentElement, Placement, Point,
		PointerEvents, Points, Styled, Text, View, canvas, dynamic, element_ref, overlay, px, rgb,
		rgba, scroll, signal, text, view, when, window,
	},
};

use super::{ink, model::Metrics, muted};

const CLOCK: &str = "M5.5 1.25a4.25 4.25 0 1 1 0 8.5a4.25 4.25 0 1 1 0-8.5M5.5 2.5V5.5L7.5 6.5";
const STATUS: &str = "M5.5 2a3.5 3.5 0 1 1 0 7a3.5 3.5 0 1 1 0-7";
const INPUT: &str = "M5.5 9V2M2.5 5l3-3 3 3";
const OUTPUT: &str = "M5.5 2v7M2.5 6l3 3 3-3";
const SPEND: &str =
	"M2 3a3.5 1.5 0 1 1 7 0a3.5 1.5 0 1 1-7 0v4.5a3.5 1.5 0 0 0 7 0V3M2 5.25a3.5 1.5 0 0 0 7 0";

pub(crate) fn duration(ms: u64) -> String {
	if ms >= 86_400_000 {
		format!("{}d {}h", ms / 86_400_000, ms % 86_400_000 / 3_600_000)
	} else if ms >= 3_600_000 {
		format!("{}h {}m", ms / 3_600_000, ms % 3_600_000 / 60_000)
	} else if ms >= 60_000 {
		format!("{}m {}s", ms / 60_000, ms % 60_000 / 1_000)
	} else {
		let seconds = format!("{:.1}", ms as f64 / 1_000.);
		format!("{}s", seconds.trim_end_matches(".0"))
	}
}

pub(crate) fn compact(value: u64) -> String {
	let (scale, unit) = match value {
		0..1_000 => return value.to_string(),
		1_000..999_950 => (1_000., "K"),
		999_950..999_950_000 => (1_000_000., "M"),
		_ => (1_000_000_000., "B"),
	};
	let number = format!("{:.1}", value as f64 / scale);
	format!("{}{unit}", number.trim_end_matches(".0"))
}

fn tokens(value: u64) -> String {
	let digits = value.to_string();
	let mut label = String::new();
	for (i, digit) in digits.chars().enumerate() {
		if i > 0 && (digits.len() - i).is_multiple_of(3) {
			label.push(',');
		}
		label.push(digit);
	}
	format!("{label} tok")
}

fn price(spend: &AgentSpendDto) -> String {
	let micros = spend.usd_micros;
	let amount = if (1..10_000).contains(&micros) {
		"< $0.01".to_owned()
	} else {
		let cents = micros / 10_000 + u64::from(micros % 10_000 >= 5_000);
		format!("${}.{:02}", cents / 100, cents % 100)
	};
	let estimate = if spend.estimated { "≈ " } else { "" };
	let coverage = if spend.partial { "+" } else { "" };
	format!("{estimate}{amount}{coverage}")
}

fn reported<T>(value: Option<T>, format: impl FnOnce(T) -> String) -> String {
	value.map_or_else(|| "—".into(), format)
}

fn metric(path: &'static str, value: String) -> View {
	// Round the unavailable value up to one full icon cell. Fractional
	// advances otherwise pull each subsequent counter slightly to the left.
	let minimum = if value == "—" { 11. } else { 0. };
	view()
		.flex_none()
		.flex_row()
		.items_center()
		.gap(px(3.))
		.child(
			canvas(move || {
				let pen = Painter::new().stroke_color(rgb(muted()));
				let pen = if matches!(path, INPUT | OUTPUT) {
					pen.line_cap(LineCap::Round).line_join(LineJoin::Round)
				} else {
					pen
				};
				pen.stroke_svg(path)
			})
			.size(px(11.))
			.flex_none(),
		)
		.child(
			text(value)
				.min_w(px(minimum))
				.tabular_nums()
				.text_size(px(10.5))
				.line_height(px(14.))
				.number_of_lines(1),
		)
}

pub(super) fn preview(metrics: Option<&Metrics>, steps: usize) -> View {
	let usage = metrics.and_then(|m| m.usage.as_ref());
	let cells = [
		(
			"M5.5 1.25a4.25 4.25 0 1 1 0 8.5a4.25 4.25 0 1 1 0-8.5M5.5 3v2.5H3",
			reported(metrics.and_then(|m| m.started_at_micros), crate::sidebar::age),
		),
		(CLOCK, reported(metrics.and_then(|m| m.duration_ms), duration)),
		("M1 2h9M1 5.5h9M1 9h9", steps.to_string()),
		(INPUT, reported(usage.map(|u| u.input_tokens), compact)),
		(OUTPUT, reported(usage.map(|u| u.output_tokens), compact)),
	];
	view().flex_row().w_full().mt(px(8.)).text_color(|| rgb(muted())).children(
		cells.into_iter().map(|(glyph, value)| {
			view().flex_1().min_w_0().items_center().child(metric(glyph, value))
		}),
	)
}

pub(crate) fn voice(duration_ms: Option<u64>, spend: Option<&AgentSpendDto>) -> View {
	let elapsed = reported(duration_ms, duration);
	let cost = reported(spend, price);
	view()
		.label(format!("Voice call. Time {elapsed}. Spend {cost}."))
		.flex_row()
		.items_center()
		.h(px(24.))
		.gap(px(6.))
		.text_color(move || rgb(muted()))
		.child(metric(CLOCK, elapsed))
		.child(metric(SPEND, cost))
		.when_some(spend.filter(|s| !s.explanation.is_empty()), |v, s| {
			v.tooltip(
				view().max_w(px(264.)).p(px(8.)).child(note(&s.explanation).text_size(px(12.))),
			)
		})
}

/// A transient hint follows the native pointer and keyboard dwell. Only a pinned preview
/// participates in dismissal and receives presses.
pub(super) fn summary(metrics: &Metrics) -> AnyElement {
	let pinned = signal(false);
	let anchor = element_ref();
	let usage = metrics.usage.as_ref();
	let spend = usage.and_then(|u| u.details.as_ref()?.spend.as_ref());
	let input = usage.map(|u| u.input_tokens);
	let output = usage.map(|u| u.output_tokens);
	let (glyph, title, elapsed) = match (metrics.duration_ms, &metrics.status) {
		(None, Some(status)) => (STATUS, "Status", status.clone()),
		(ms, _) => (CLOCK, "Time", reported(ms, duration)),
	};
	let cost = reported(spend, price);
	let label = format!(
		"Turn metrics. {title} {elapsed}. Input {}. Output {}. Spend {cost}.",
		reported(input, tokens),
		reported(output, tokens)
	);
	let metrics = metrics.clone();

	view()
		.element_ref(&anchor)
		.role(AccessibilityRole::Button)
		.label(label)
		.focusable(true)
		.cursor_pointer()
		.flex_row()
		.items_center()
		.h(px(24.))
		.gap(px(6.))
		.text_color(move || rgb(muted()))
		.opacity(move || if pinned.get() { 1. } else { 0.85_f32 })
		.hover(|style| style.opacity(1.))
		.focus_visible(|style| style.opacity(1.))
		.on_press(move || pinned.update(|value| *value = !*value))
		.child(metric(glyph, elapsed))
		.child(metric(INPUT, reported(input, compact)))
		.child(metric(OUTPUT, reported(output, compact)))
		.child(metric(SPEND, cost))
		.child(dynamic(move || {
			let popup = overlay()
				.anchor(&anchor)
				.placement(Placement::Top)
				.align(Align::Start)
				.offset(px(8.))
				.margin(px(8.));
			if pinned.get() {
				popup
					.on_press_outside(move |_: &Point<Points>| pinned.set(false))
					.on_cancel(move || pinned.set(false))
					.child(details(&metrics))
			} else {
				let visible = signal(false);
				let data = metrics.clone();
				popup
					.hint(Duration::from_millis(80))
					.pointer_events(PointerEvents::None)
					.on_hint_show(move |_: &HintReason| visible.set(true))
					.on_hint_hide(move |_: &HintReason| visible.set(false))
					.child(when(visible, move || details(&data)))
			}
		}))
		.into_element()
}

type Row = (&'static str, String);

fn shares(usage: &AgentUsageDetailsDto) -> Vec<Row> {
	[
		("Cached input", usage.cached_input, usage.last_input),
		("Reasoning output", usage.reasoning_output, usage.last_output),
	]
	.into_iter()
	.filter_map(|(label, part, total)| {
		let value = part.filter(|n| *n > 0)?;
		let count = compact(value);
		let text = match total.filter(|total| *total > 0) {
			Some(total) => format!("{count} tok ({:.0}%)", value as f64 / total as f64 * 100.),
			None => format!("{count} tok"),
		};
		Some((label, text))
	})
	.collect()
}

fn activity(timing: &AgentTurnTimingDto) -> Vec<Row> {
	[
		("Output activity", timing.model_output_ms),
		("Tools", timing.tool_activity_ms),
		("Compaction", timing.compaction_ms),
		("Review", timing.auto_review_ms),
		("Waiting for you", timing.user_request_ms),
	]
	.into_iter()
	.filter_map(|(label, ms)| {
		let ms = ms.filter(|ms| *ms > 0)?;
		Some((label, if ms < 1_000 { format!("{ms}ms") } else { duration(ms) }))
	})
	.collect()
}

fn row((name, value): Row) -> View {
	view()
		.flex_row()
		.items_center()
		.justify_between()
		.min_h(px(20.))
		.gap(px(12.))
		.child(text(name))
		.child(text(value).tabular_nums())
}

fn note(value: impl Into<String>) -> Text {
	text(value.into()).text_color(move || rgb(muted()))
}

fn section(title: &'static str, rows: Vec<Row>) -> Option<View> {
	(!rows.is_empty()).then(|| {
		view()
			.child(note(title).text_size(px(11.)).line_height(px(14.)).mb(px(4.)))
			.children(rows.into_iter().map(row))
	})
}

fn details(metrics: &Metrics) -> View {
	let usage = metrics.usage.as_ref();
	let last = usage.and_then(|usage| usage.details.as_ref());
	let spend = last.and_then(|details| details.spend.as_ref());
	let mut totals = vec![
		("Time", reported(metrics.duration_ms, duration)),
		("Input", reported(usage.map(|usage| usage.input_tokens), tokens)),
		("Output", reported(usage.map(|usage| usage.output_tokens), tokens)),
		("Spend", reported(spend, price)),
	];
	if let Some(calls) = last.and_then(|details| details.responses) {
		totals.push(("Model calls", calls.to_string()));
	}
	let body = view()
		.p(px(12.))
		.gap(px(10.))
		.text_size(px(12.))
		.line_height(px(18.))
		.text_color(move || rgb(ink()))
		.child(view().children(totals.into_iter().map(row)))
		.when(usage.is_none(), |v| {
			v.child(note("Token usage has not been reported for this record."))
		})
		.when_some(spend, |v, spend| {
			v.when(!spend.explanation.trim().is_empty(), |v| v.child(note(&spend.explanation)))
				.when(spend.partial, |v| {
					v.child(note(
						"The plus sign marks a partial amount. Some requests could not be priced.",
					))
				})
		})
		.children(last.and_then(|data| section("Last model call", shares(data))))
		.children(
			metrics.timing.as_ref().and_then(|t| section("Activity (may overlap)", activity(t))),
		);

	view()
		.w(px(260.))
		.rounded(px(10.))
		.macos_backdrop(Some(MacOsBackdrop::default()))
		.bg(move || rgba(if crate::dark() { 0x211f28dd } else { 0xfcfcfddd }))
		.border(px(0.5))
		.border_color(move || rgba(if crate::dark() { 0xffffff30 } else { 0x17132026 }))
		.shadow_md()
		.child(scroll().max_h(move || window().height - px(56.)).child(body))
}

#[cfg(test)]
mod tests {
	use decodex_protocol::{AgentSpendDto, AgentTurnTimingDto, AgentUsageDetailsDto};
	use nsh_core::{ApproxTextEngine, Core, MountItem, element::Root, prelude::*};

	struct Footer;

	impl Component for Footer {
		type Event = NoEvent;
		type Props = ();

		fn view(_: (), _: Scope<NoEvent>) -> impl IntoElement {
			super::summary(&super::Metrics {
				duration_ms: Some(1_500),
				usage: Some(decodex_protocol::AgentTurnUsageDto {
					input_tokens: 1_280,
					output_tokens: 17,
					details: None,
				}),
				..Default::default()
			})
		}
	}

	#[test]
	fn pressing_the_footer_reveals_exact_counts_without_reflow() {
		let mut core = Core::new(ApproxTextEngine, size(px(480.), px(360.)));
		core.mount_root(&Root::new::<Footer>(|| ()));
		let initial = core.commit().expect("footer");
		let trigger = initial
			.items
			.iter()
			.find_map(|item| match item {
				MountItem::Create { id, .. } if core.listens(*id, EventKind::Press) => Some(*id),
				_ => None,
			})
			.expect("turn metrics button");
		let shows = |batch: &nsh_core::MountBatch, value: &str| {
			batch
				.items
				.iter()
				.any(|item| matches!(item, MountItem::Text { text, .. } if text.text == value))
		};
		assert!(shows(&initial, "1.3K"));
		assert!(!shows(&initial, "1,280 tok"));
		assert!(core.component_event(trigger, EventKind::Press, &EventPayload::None));
		let pinned = core.commit().expect("pinned details");
		assert!(shows(&pinned, "1,280 tok"));
		assert!(shows(&pinned, "17 tok"));
		assert!(
			!pinned
				.items
				.iter()
				.any(|item| matches!(item, MountItem::Frame { id, .. } if *id == trigger))
		);
	}

	#[test]
	fn missing_zero_and_partial_amounts_are_distinct() {
		let mut spend = AgentSpendDto {
			usd_micros: 0,
			estimated: false,
			partial: false,
			explanation: String::new(),
		};
		assert_eq!(super::reported(None, super::price), "—");
		assert_eq!(super::price(&spend), "$0.00");
		spend.usd_micros = 7_500;
		assert_eq!(super::price(&spend), "< $0.01");
		spend.usd_micros = 307_838;
		spend.estimated = true;
		spend.partial = true;
		assert_eq!(super::price(&spend), "≈ $0.31+");
	}

	#[test]
	fn token_shares_use_only_the_last_call() {
		let usage = AgentUsageDetailsDto {
			last_input: Some(100),
			cached_input: Some(80),
			last_output: Some(40),
			reasoning_output: Some(10),
			thread_total: Some(99_000),
			..Default::default()
		};
		assert_eq!(
			super::shares(&usage),
			[("Cached input", "80 tok (80%)".into()), ("Reasoning output", "10 tok (25%)".into())]
		);
		assert_eq!(super::tokens(1_201_987), "1,201,987 tok");
		assert_eq!(super::compact(999_950), "1M");
	}

	#[test]
	fn overlapping_activity_is_not_summed_or_inferred() {
		let timing = AgentTurnTimingDto {
			model_output_ms: Some(1_500),
			tool_activity_ms: Some(0),
			auto_review_ms: Some(42),
			..Default::default()
		};
		assert_eq!(
			super::activity(&timing),
			[("Output activity", "1.5s".into()), ("Review", "42ms".into())]
		);
		assert_eq!(super::reported(None, super::duration), "—");
		assert_eq!(super::duration(0), "0s");
		assert_eq!(super::duration(123 * 3_600_000 + 45 * 60_000), "5d 3h");
	}
}
