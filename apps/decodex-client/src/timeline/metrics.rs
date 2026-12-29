//! Display the same completed turn on the footer, hover surface and keyboard preview.

use decodex_protocol::{AgentSpendDto, AgentTurnTimingDto, AgentTurnUsageDto};
use nsh_core::{
	canvas::{LineCap, LineJoin},
	prelude::{
		AccessibilityRole, Accessible, Align, AnyElement, Element, FluentBuilder, FontWeight,
		HintReason, Interactive, IntoElement, MouseEvent, Painter, ParentElement, Placement, Point,
		PointerEvents, Points, Signal, Styled, Text, View, canvas, dynamic, element_ref, overlay,
		px, rgb, scroll, signal, text, view, when, window,
	},
};

use super::{ink, model::Metrics, muted};

// Removing a suggested reply can move this answer's metrics under the stationary pointer.
#[derive(Clone, Copy)]
pub(crate) struct ReplyPress(pub Signal<Option<Point<Points>>>);

impl ReplyPress {
	fn moved(self, to: Point<Points>) {
		if self.0.get_untracked().is_some_and(|p| p != to) {
			self.0.set(None);
		}
	}

	fn allows(self, why: HintReason) -> bool {
		why == HintReason::Focus || self.0.get().is_none()
	}
}

const CLOCK: &str = "M5.5 1.25a4.25 4.25 0 1 1 0 8.5a4.25 4.25 0 1 1 0-8.5M5.5 2.5V5.5L7.5 6.5";
const STATUS: &str = "M5.5 2a3.5 3.5 0 1 1 0 7a3.5 3.5 0 1 1 0-7";
const INPUT: &str = "M5.5 9V2M2.5 5l3-3 3 3";
const OUTPUT: &str = "M5.5 2v7M2.5 6l3 3 3-3";
const SPEND: &str =
	"M2 3a3.5 1.5 0 1 1 7 0a3.5 1.5 0 1 1-7 0v4.5a3.5 1.5 0 0 0 7 0V3M2 5.25a3.5 1.5 0 0 0 7 0";

pub(crate) fn duration(ms: u64) -> String {
	if ms == 0 { "0s".into() } else { activity_elapsed(ms) }
}

pub(crate) fn activity_elapsed(ms: u64) -> String {
	match ms {
		0 => "<1ms".into(),
		1..1_000 => format!("{ms}ms"),
		1_000..60_000 => match (ms + 50) / 100 {
			600 => "1m".into(),
			tenths if tenths % 10 == 0 => format!("{}s", tenths / 10),
			tenths => format!("{}.{}s", tenths / 10, tenths % 10),
		},
		_ => {
			let (n, unit, remainder, next) = match ms {
				60_000..3_600_000 => (ms / 60_000, "m", ms / 1_000 % 60, "s"),
				3_600_000..86_400_000 => (ms / 3_600_000, "h", ms / 60_000 % 60, "m"),
				_ => (ms / 86_400_000, "d", ms / 3_600_000 % 24, "h"),
			};
			if remainder == 0 {
				format!("{n}{unit}")
			} else {
				format!("{n}{unit} {remainder}{next}")
			}
		},
	}
}

pub(crate) fn compact(value: u64) -> String {
	abbreviate(value, false)
}

pub(crate) fn meter_value(value: u64) -> String {
	abbreviate(value, true)
}

fn abbreviate(value: u64, fixed: bool) -> String {
	let (scale, unit) = match value {
		0..1_000 => return value.to_string(),
		1_000..999_950 => (1_000., "K"),
		999_950..999_950_000 => (1_000_000., "M"),
		_ => (1_000_000_000., "B"),
	};
	let number = format!("{:.1}", value as f64 / scale);
	let digits = if fixed { &number } else { number.trim_end_matches(".0") };
	format!("{digits}{unit}")
}

fn grouped(value: u64) -> String {
	let digits = value.to_string();
	let mut label = String::new();
	for (i, digit) in digits.chars().enumerate() {
		if i > 0 && (digits.len() - i).is_multiple_of(3) {
			label.push(',');
		}
		label.push(digit);
	}
	label
}

fn tokens(value: u64) -> String {
	format!("{} tok", grouped(value))
}

fn amount(spend: &AgentSpendDto) -> String {
	let micros = spend.usd_micros;
	let amount = if (1..10_000).contains(&micros) {
		"< $0.01".to_owned()
	} else {
		let cents = micros / 10_000 + u64::from(micros % 10_000 >= 5_000);
		format!("${}.{:02}", cents / 100, cents % 100)
	};
	let coverage = if spend.partial { "+" } else { "" };
	format!("{amount}{coverage}")
}

fn price(spend: &AgentSpendDto) -> String {
	let value = amount(spend);
	if spend.estimated && !value.starts_with('<') { format!("≈ {value}") } else { value }
}

fn metric(path: &'static str, value: String) -> View {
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
			text(value).tabular_nums().text_size(px(10.5)).line_height(px(14.)).number_of_lines(1),
		)
}

pub(super) fn preview(metrics: Option<&Metrics>, steps: usize) -> View {
	let usage = metrics.and_then(|m| m.usage.as_ref());
	let cells = [
		(
			"M5.5 1.25a4.25 4.25 0 1 1 0 8.5a4.25 4.25 0 1 1 0-8.5M5.5 3v2.5H3",
			metrics.and_then(|m| m.started_at_micros).map(crate::sidebar::age),
		),
		(CLOCK, metrics.and_then(|m| m.duration_ms).map(duration)),
		("M1 2h9M1 5.5h9M1 9h9", Some(steps.to_string())),
		(INPUT, usage.map(|u| compact(u.input_tokens))),
		(OUTPUT, usage.map(|u| compact(u.output_tokens))),
	];
	view().flex_row().w_full().mt(px(8.)).text_color(|| rgb(muted())).children(
		cells.into_iter().filter_map(|(glyph, value)| {
			Some(view().flex_1().min_w_0().items_center().child(metric(glyph, value?)))
		}),
	)
}

pub(super) fn voice(
	presentation: Option<&decodex_protocol::AgentVoicePresentation>,
	actions: View,
) -> AnyElement {
	// A call has its own elapsed-time estimate and no reported text-token counts.
	let metrics =
		Metrics { duration_ms: presentation.and_then(|p| p.duration_ms), ..Default::default() };
	record(&metrics, Some(actions), "Voice call", presentation.and_then(|p| p.spend.as_ref()))
}

pub(super) fn summary(metrics: &Metrics, actions: Option<View>) -> AnyElement {
	let spend = metrics.usage.as_ref().and_then(|u| u.details.as_ref()?.spend.as_ref());
	record(metrics, actions, "Turn metrics", spend)
}

/// A transient hint follows the native pointer and keyboard dwell. Only a pinned preview
/// participates in dismissal and receives presses.
fn record(
	metrics: &Metrics,
	actions: Option<View>,
	source: &str,
	spend: Option<&AgentSpendDto>,
) -> AnyElement {
	let active = signal(None);
	let usage = metrics.usage.as_ref();
	let mut label = format!("{source}.");
	let mut cells = Vec::new();
	if let Some(ms) = metrics.duration_ms {
		let elapsed = duration(ms);
		label.push_str(&format!(" Duration {elapsed}."));
		cells.push((CLOCK, elapsed));
	} else if let Some(status) = &metrics.status {
		label.push_str(&format!(" Status {status}."));
		cells.push((STATUS, status.clone()));
	}
	if let Some(usage) = usage {
		let (input, output) = (usage.input_tokens, usage.output_tokens);
		label.push_str(&format!(" Input {}. Output {}.", tokens(input), tokens(output)));
		cells.push((INPUT, compact(input)));
		cells.push((OUTPUT, compact(output)));
	}
	if let Some(spend) = spend {
		let cost = price(spend);
		label.push_str(&format!(" Spend {cost}."));
		cells.push((SPEND, cost));
	}
	let trigger = |end: bool, label: String, content: View| {
		let press = nsh_core::prelude::use_context::<ReplyPress>();
		let metrics = metrics.clone();
		let spend = spend.cloned();
		let anchor = element_ref();
		let pinned = move || active.get() == Some(end);
		content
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
			.opacity(move || if pinned() { 1. } else { 0.85_f32 })
			.hover(|style| style.opacity(1.))
			.focus_visible(|style| style.opacity(1.))
			.when_some(press, |item, click| {
				item.on_mouse_move(move |event: &MouseEvent| click.moved(event.page_position))
					.on_mouse_leave(move |_: &MouseEvent| click.0.set(None))
			})
			.on_press(move || active.update(|value| *value = (*value != Some(end)).then_some(end)))
			.child(dynamic(move || {
				let popup = overlay()
					.anchor(&anchor)
					.placement(Placement::Top)
					.align(if end { Align::End } else { Align::Start })
					.offset(px(8.))
					.margin(px(8.));
				if pinned() {
					crate::overlay::dismiss_on_dialog(active);
					popup
						.on_press_outside(move |_: &Point<Points>| active.set(None))
						.on_cancel(move || active.set(None))
						.child(details(&metrics, spend.as_ref()))
				} else {
					let reason = signal(None);
					let data = metrics.clone();
					let spend = spend.clone();
					popup
						.hint(crate::motion::HOVER_DELAY)
						.pointer_events(PointerEvents::None)
						.on_hint_show(move |why: &HintReason| reason.set(Some(*why)))
						.on_hint_hide(move |_: &HintReason| reason.set(None))
						.child(when(
							move || {
								active.get().is_none()
									&& reason.get().is_some_and(|why| {
										press.is_none_or(|click| click.allows(why))
									})
							},
							move || details(&data, spend.as_ref()),
						))
				}
			}))
	};
	let totals = (!cells.is_empty()).then(|| {
		trigger(
			false,
			label,
			view().children(cells.into_iter().map(|(glyph, value)| metric(glyph, value))),
		)
	});
	let ended = metrics.completed_at_micros.and_then(|at| {
		let clock = crate::catalog::reply_end(at, false)?;
		let full = crate::catalog::reply_end(at, true)?;
		Some(trigger(
			true,
			format!("Reply ended {full}"),
			view().child(
				text(clock)
					.tabular_nums()
					.text_size(px(10.5))
					.line_height(px(14.))
					.number_of_lines(1),
			),
		))
	});
	view()
		.min_h(px(24.))
		.flex_row()
		.items_center()
		.gap(px(6.))
		.flex_wrap()
		.children(totals)
		.children(actions)
		.children(ended)
		.into_element()
}

type Row = (&'static str, String);

#[derive(Clone, Copy)]
struct Share {
	count: u64,
	total: u64,
}

impl Share {
	fn cached(usage: &AgentTurnUsageDto) -> Option<Self> {
		Self::new(usage.details.as_ref()?.turn_cached_input?, usage.input_tokens)
	}

	fn reasoning(usage: &AgentTurnUsageDto) -> Option<Self> {
		Self::new(usage.details.as_ref()?.turn_reasoning_output?, usage.output_tokens)
	}

	fn new(count: u64, total: u64) -> Option<Self> {
		(total > 0 && count <= total).then_some(Self { count, total })
	}

	fn uncached(self) -> Self {
		Self { count: self.total - self.count, ..self }
	}

	fn percent(self) -> String {
		let tenths = (self.count as f64 * 1000. / self.total as f64).round() as u64;
		match tenths {
			0 if self.count > 0 => "<0.1%".into(),
			1_000 if self.count < self.total => ">99.9%".into(),
			_ => format!("{}%", tenths as f64 / 10.),
		}
	}

	fn row(self, label: &'static str) -> View {
		let share = note(format!("({})", self.percent())).text_size(px(11.));
		subrow(label, text(grouped(self.count)).text_color(|| rgb(ink())).child(share))
	}
}

fn activity(timing: &AgentTurnTimingDto) -> Vec<Row> {
	[
		("Generating", timing.model_output_ms),
		("Tools", timing.tool_activity_ms),
		("Compaction", timing.compaction_ms),
		("Review", timing.auto_review_ms),
		("Waiting for you", timing.user_request_ms),
	]
	.into_iter()
	.filter_map(|(label, ms)| {
		let ms = ms.filter(|ms| *ms > 0)?;
		Some((label, activity_elapsed(ms)))
	})
	.collect()
}

fn row((name, value): Row) -> View {
	view()
		.flex_row()
		.items_center()
		.justify_between()
		.min_h(px(20.))
		.gap(px(8.))
		.child(text(name))
		.child(text(value).tabular_nums().font_weight(FontWeight::MEDIUM))
}

fn note(value: impl Into<String>) -> Text {
	text(value.into()).text_color(move || rgb(muted()))
}

fn subrow(label: &'static str, value: Text) -> View {
	view()
		.min_h(px(18.))
		.flex_row()
		.items_center()
		.justify_between()
		.gap(px(6.))
		.text_color(|| rgb(muted()))
		.text_size(px(11.5))
		.child(text(label))
		.child(value.tabular_nums().text_right())
}

fn details(metrics: &Metrics, spend: Option<&AgentSpendDto>) -> View {
	let usage = metrics.usage.as_ref();
	let mut run = Vec::new();
	if let Some(ms) = metrics.duration_ms {
		run.push(row(("Duration", duration(ms))));
	} else if let Some(status) = &metrics.status {
		run.push(row(("Status", status.clone())));
	}
	for (label, value) in metrics.timing.iter().flat_map(activity) {
		run.push(subrow(label, text(value)));
	}
	if let Some(calls) = usage.and_then(|u| u.details.as_ref()?.responses) {
		run.push(subrow("Model calls", text(calls.to_string())));
	}

	let mut counts = Vec::new();
	if let Some(usage) = usage {
		counts.push(row(("Input tokens", grouped(usage.input_tokens))));
		if let Some(share) = Share::cached(usage) {
			counts.push(share.row("Cached"));
			counts.push(share.uncached().row("Uncached"));
		}
		counts.push(row(("Output tokens", grouped(usage.output_tokens))).mt(px(4.)));
		if let Some(share) = Share::reasoning(usage) {
			counts.push(share.row("Reasoning"));
		}
	}

	let mut receipt = Vec::new();
	if let Some(spend) = spend {
		receipt
			.push(row((if spend.estimated { "Estimated spend" } else { "Spend" }, amount(spend))));
	}
	if let Some(end) =
		metrics.completed_at_micros.and_then(|at| crate::catalog::reply_end(at, true))
	{
		receipt.push(subrow("Reply ended", text(end)));
	}

	let mut totals = view();
	for (index, rows) in
		[run, counts, receipt].into_iter().filter(|rows| !rows.is_empty()).enumerate()
	{
		if index > 0 {
			totals = totals.child(view().h(px(0.5)).my(px(5.)).bg(|| rgb(muted()).alpha(0.28)));
		}
		totals = totals.children(rows);
	}
	let body = view()
		.px(px(14.))
		.py(px(11.))
		.gap(px(10.))
		.text_size(px(12.))
		.line_height(px(18.))
		.text_color(move || rgb(ink()))
		.child(totals)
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
		});

	crate::overlay::Overlay::Panel
		.view()
		.w(px(260.))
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
			let open = signal(false);
			let footer = super::summary(
				&super::Metrics {
					duration_ms: Some(1_500),
					usage: Some(decodex_protocol::AgentTurnUsageDto {
						input_tokens: 1_280,
						output_tokens: 17,
						details: Some(AgentUsageDetailsDto {
							turn_cached_input: Some(1_024),
							turn_reasoning_output: Some(4),
							responses: Some(2),
							..Default::default()
						}),
					}),
					..Default::default()
				},
				None,
			);
			view()
				.child(footer)
				.child(view().label("Show dialog").on_press(move || open.set(true)))
				.child(when(
					move || open.get(),
					move || {
						crate::workspace::dialog(
							"Search",
							crate::workspace::Dialog::Search(computed(|| 190.)),
							move || open.set(false),
							text("Search results"),
						)
					},
				))
		}
	}

	#[test]
	fn a_footer_that_moves_under_a_reply_click_waits_for_pointer_motion() {
		crate::client::tests::run(|_| {
			let click = super::ReplyPress(signal(Some(point(px(60.), px(45.)))));
			click.moved(point(px(60.), px(45.)));
			assert!(!click.allows(HintReason::Instant));
			assert!(!click.allows(HintReason::Pointer));
			assert!(click.allows(HintReason::Focus));
			click.moved(point(px(64.), px(45.)));
			assert!(click.allows(HintReason::Pointer));
		});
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
				MountItem::ViewProps { id, props }
					if props
						.accessibility
						.label
						.as_deref()
						.is_some_and(|s| s.starts_with("Turn metrics.")) =>
					Some(*id),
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
		assert!(!shows(&initial, "—"));
		assert!(!shows(&initial, "Input tokens"));
		assert!(core.component_event(trigger, EventKind::Press, &EventPayload::None));
		let pinned = core.commit().expect("pinned details");
		assert!(shows(&pinned, "Input tokens"));
		assert!(shows(&pinned, "1,280"));
		assert!(shows(&pinned, "Output tokens"));
		assert!(shows(&pinned, "17"));
		let text_id = |label: &str| {
			pinned
				.items
				.iter()
				.find_map(|item| match item {
					MountItem::Text { id, text, .. } if text.text == label => Some(*id),
					_ => None,
				})
				.unwrap_or_else(|| panic!("missing {label}"))
		};
		let right = |label: &str| {
			let bounds = core.measure(text_id(label)).expect("text bounds");
			bounds.page.x.0 + bounds.frame.size.width.0
		};
		for value in ["1,024(80%)", "256(20%)", "17", "4(23.5%)", "2"] {
			assert!((right(value) - right("1,280")).abs() <= 1., "right edge of {value}");
		}
		assert!(
			!pinned
				.items
				.iter()
				.any(|item| matches!(item, MountItem::Frame { id, .. } if *id == trigger))
		);
		// A shortcut opens a dialog without an intervening outside press.
		let command = initial
			.items
			.iter()
			.find_map(|item| match item {
				MountItem::ViewProps { id, props }
					if props.accessibility.label.as_deref() == Some("Show dialog") =>
					Some(*id),
				_ => None,
			})
			.expect("dialog action");
		assert!(core.component_event(command, EventKind::Press, &EventPayload::None));
		let dialog = core.commit().expect("search");
		assert!(shows(&dialog, "Search results"));
		assert!(core.measure(text_id("1,280")).is_none(), "the old panel must not cover results");
	}

	#[test]
	fn missing_zero_and_partial_amounts_are_distinct() {
		let mut spend = AgentSpendDto {
			usd_micros: 0,
			estimated: false,
			partial: false,
			explanation: String::new(),
		};
		assert_eq!(super::price(&spend), "$0.00");
		spend.usd_micros = 7_500;
		assert_eq!(super::price(&spend), "< $0.01");
		spend.estimated = true;
		assert_eq!(super::price(&spend), "< $0.01");
		spend.usd_micros = 307_838;
		spend.partial = true;
		assert_eq!(super::price(&spend), "≈ $0.31+");
	}

	#[test]
	fn shares_use_only_verified_turn_counters_and_keep_observed_zero() {
		use super::Share;
		let mut usage = decodex_protocol::AgentTurnUsageDto {
			input_tokens: 1_250,
			output_tokens: 200,
			details: Some(AgentUsageDetailsDto {
				last_input: Some(100),
				cached_input: Some(80),
				last_output: Some(40),
				reasoning_output: Some(10),
				..Default::default()
			}),
		};
		assert!(Share::cached(&usage).is_none() && Share::reasoning(&usage).is_none());
		let details = usage.details.as_mut().unwrap();
		details.turn_cached_input = Some(0);
		details.turn_reasoning_output = Some(34);
		assert_eq!(Share::cached(&usage).unwrap().percent(), "0%");
		assert_eq!(Share::cached(&usage).unwrap().uncached().percent(), "100%");
		assert_eq!(Share::reasoning(&usage).unwrap().percent(), "17%");
		assert!(Share::new(1, 0).is_none() && Share::new(4, 3).is_none());
		assert_eq!(Share::new(1, 1_000_000).unwrap().percent(), "<0.1%");
		assert_eq!(Share::new(999_999, 1_000_000).unwrap().percent(), ">99.9%");
	}
	#[test]
	fn elapsed_time_uses_short_accurate_units() {
		for (ms, label) in [
			(0, "<1ms"),
			(9, "9ms"),
			(999, "999ms"),
			(1_000, "1s"),
			(1_056, "1.1s"),
			(59_980, "1m"),
			(60_000, "1m"),
			(96_742, "1m 36s"),
			(3_600_003, "1h"),
			(3_666_000, "1h 1m"),
		] {
			assert_eq!(super::activity_elapsed(ms), label);
		}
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
			[("Generating", "1.5s".into()), ("Review", "42ms".into())]
		);
		assert_eq!(super::duration(0), "0s");
		assert_eq!(super::duration(123 * 3_600_000 + 45 * 60_000), "5d 3h");
	}
}
