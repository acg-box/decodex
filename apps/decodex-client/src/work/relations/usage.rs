//! Only recorded work enters the allocation. Unknown values are not zero.
use super::{Stage, controls::button};
use crate::{
	icon,
	settings::{self, ink, muted},
};
use nsh_base::{PopoverEvent, popover};
use nsh_core::prelude::{
	AccessibilityRole, AccessibilityState, Accessible, Align, Element, FontWeight, Interactive,
	IntoElement, Memo, MouseEvent, ParentElement, Placement, ReadSignal, Styled, View, computed,
	dynamic, each, px, rgb, rgba, signal, text, view, when,
};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Metric {
	Tokens,
	Time,
	Speed,
}

impl Metric {
	pub(super) fn contribution(self, brief: &super::data::Brief) -> Option<u64> {
		match self {
			Self::Tokens => brief.tokens,
			Self::Time => brief.time(),
			// Rates cannot be combined into a distribution.
			Self::Speed => None,
		}
		.filter(|&n| n > 0)
	}

	pub(super) fn label(self, brief: &super::data::Brief) -> Option<String> {
		match self {
			Self::Tokens => {
				let n = self.contribution(brief)?;
				let amount =
					if n < 1000 { n.to_string() } else { super::geometry::compact(n as f64) };
				Some(format!("{amount} tok"))
			},
			Self::Time => self.contribution(brief).map(crate::timeline::metrics::duration),
			Self::Speed => brief
				.rate()
				.filter(|v| *v > 0.)
				.map(|v| format!("{} tok/s", super::geometry::compact(v))),
		}
	}
}

pub(super) fn options(stage: Stage, show_layout: Memo<bool>) -> impl IntoElement {
	let prefs = stage.options;
	let show = stage.menu;
	let choices = [None, Some(Metric::Tokens), Some(Metric::Time), Some(Metric::Speed)];
	let buttons = choices.map(|_| nsh_core::prelude::element_ref());
	popover()
		.placement(Placement::Bottom)
		.align(Align::End)
		.margin(px(8.))
		.offset(px(4.))
		.open(move || Some(show.get()))
		.on_open(move || {
			let i =
				choices.iter().position(|m| *m == prefs.get_untracked().metric).unwrap_or_default();
			buttons[i].focus()
		})
		.on_open_change(move |event: &PopoverEvent| {
			if let PopoverEvent::OpenChange(open, _) = event {
				show.set(*open);
			}
		})
		.popup_class(|| {
			Some(
				if settings::reduced_motion() {
					"duration-0"
				} else {
					"transition-opacity duration-[160ms] ease-out"
				}
				.into(),
			)
		})
		.popup_starting_class("opacity-0")
		.popup_ending_class("opacity-0")
		.trigger(
			view()
				.size(px(24.))
				.rounded(px(5.))
				.items_center()
				.justify_center()
				.cursor_pointer()
				.label("Graph options")
				.tooltip(
					view().px(px(8.)).py(px(6.)).child(text("Graph options").text_size(px(12.))),
				)
				.focusable(true)
				.role(AccessibilityRole::Button)
				.hover(|v| v.bg(rgba(0x8897ad35)))
				.child(dynamic(|| icon("settings", 14., muted))),
		)
		.child(
			crate::material(
				view().rounded(px(10.)).w(|| px(settings::control_size(180.) + 18.)).p(px(6.)),
				settings::overlay_material(),
				settings::overlay_clear_glass(),
			)
			.child(when(move || !show_layout.get(), move || super::controls::layout(stage)))
			.child(view().items_center().py(px(4.)).child(super::controls::presentation(stage)))
			.child(view().w_full().h(px(0.5)).my(px(4.)).bg(rgba(0x88888844)))
			.children(choices.into_iter().enumerate().map(move |(i, metric)| {
				let name = match metric {
					None => "Hide usage",
					Some(Metric::Tokens) => "Tokens",
					Some(Metric::Time) => "Agent time",
					Some(Metric::Speed) => "Token speed",
				};
				let missing = computed(move || {
					metric.is_some_and(|metric| {
						stage
							.source
							.with(|s| !s.rows.iter().any(|r| metric.label(&r.brief).is_some()))
					})
				});
				button(name, move || {
					prefs.update(|p| p.metric = metric);
					show.set(false);
				})
				.w_full()
				.element_ref(&buttons[i])
				.disabled(missing)
				.opacity(move || if missing.get() { 0.4_f32 } else { 1. })
				.accessibility_state(move || AccessibilityState {
					selected: prefs.get().metric == metric,
					disabled: missing.get(),
					..Default::default()
				})
				.flex_row()
				.justify_between()
				.px(px(8.))
				.child(text(name).text_size(px(12.)).text_color(|| rgb(ink())))
				.child(when(
					move || prefs.get().metric == metric,
					|| text("✓").text_size(px(12.)).text_color(|| rgb(ink())),
				))
			})),
		)
}

#[derive(Clone, PartialEq)]
struct Segment {
	rank: usize,
	key: String,
	number: String,
	percent: String,
	title: String,
	share: f32,
}

fn share(value: u64, total: u128) -> (f32, String) {
	let ratio = value as f64 / total as f64;
	(ratio as f32, if ratio < 0.005 { "<1%".into() } else { format!("{:.0}%", ratio * 100.) })
}

pub(super) fn distribution(s: Stage) -> impl IntoElement {
	let rows = computed(move || {
		let data = s.source.get();
		let Some(metric) = s.options.get().metric else { return Vec::new() };
		let time = metric == Metric::Time;
		let mut entries = data
			.rows
			.iter()
			.filter_map(|row| Some((row, metric.contribution(&row.brief)?)))
			.collect::<Vec<_>>();
		entries.sort_by_key(|(r, amount)| {
			(
				std::cmp::Reverse(*amount),
				r.number.trim_start_matches('A').parse::<u32>().unwrap_or(u32::MAX),
			)
		});
		let total = entries.iter().map(|(_, amount)| *amount as u128).sum::<u128>();
		entries
			.into_iter()
			.enumerate()
			.map(|(rank, (row, amount))| {
				let (share, percent) = share(amount, total);
				let measure = if time {
					format!("{} agent time", crate::timeline::metrics::duration(amount))
				} else {
					format!("{amount} recorded tokens, including cached input")
				};
				let title = format!(
					"{}: {}\n{} ({} of recorded {})",
					row.number,
					row.title,
					measure,
					percent,
					if time { "agent time" } else { "tokens" }
				);
				Segment {
					rank,
					key: row.key.clone(),
					number: row.number.clone(),
					share,
					percent,
					title,
				}
			})
			.collect::<Vec<_>>()
	});
	let gap =
		computed(move || (s.viewport.get().0 / rows.with(Vec::len).max(1) as f32 * 0.15).min(4.));
	when(
		move || rows.with(|data| data.len() > 1),
		move || {
			view()
				.flex_none()
				.w_full()
				.h(px(32.))
				.pt(px(3.))
				.pb(px(6.))
				.px(px(12.))
				.justify_center()
				.child(
					view()
						.flex_row()
						.w_full()
						.items_center()
						.gap(move || px(gap.get()))
						.child(each(rows, |v: &Segment| v.rank, move |v, _| segment(s, v))),
				)
		},
	)
}

fn segment(s: Stage, row: ReadSignal<Segment>) -> View {
	// Animate one continuous partition. Keying by rank prevents crossing hit targets.
	let weight = crate::motion::extent(move || row.with(|r| r.share), 200.);
	let width = signal(0_f32);
	let active = computed(move || s.picked.get().key() == row.get().key);
	view()
		.role(AccessibilityRole::Button)
		.focusable(true)
		.cursor_pointer()
		.w(px(0.))
		.min_w_0()
		.flex_grow(move || weight.get())
		.h(px(23.))
		.justify_end()
		.gap(px(4.))
		.overflow_hidden()
		.on_layout(move |b: &nsh_core::prelude::Bounds<nsh_core::prelude::Points>| {
			width.set(b.size.width.0)
		})
		.label(move || row.get().title)
		.tooltip(view().p(px(6.)).child(text(move || row.get().title).text_size(px(11.))))
		.on_press(move || s.pick(&row.get_untracked().key, false))
		.on_mouse_enter(move |_: &MouseEvent| s.hover.set(Some(row.get_untracked().key)))
		.on_mouse_leave(move |_: &MouseEvent| s.hover.set(None))
		.child(
			view()
				.flex_row()
				.items_center()
				.gap(px(6.))
				.text_size(px(10.5))
				.line_height(px(15.))
				.font_weight(FontWeight::MEDIUM)
				.child(when(
					move || width.get() >= 22.,
					move || {
						text(move || row.get().number)
							.text_color(move || rgb(if active.get() { ink() } else { muted() }))
					},
				))
				.child(when(
					move || width.get() >= 48.,
					move || text(move || row.get().percent).text_color(|| rgb(ink())),
				)),
		)
		.child(
			view()
				.w_full()
				.h(px(2.))
				.rounded(px(1.))
				.transition_colors()
				.duration(|| if settings::reduced_motion() { 0. } else { 200_f32 })
				.bg(move || {
					rgb(if active.get() {
						settings::accent()
					} else if s.hover.get().as_deref() == Some(&row.get().key) {
						ink()
					} else {
						settings::palette().blue
					})
				}),
		)
}

#[cfg(test)]
mod tests {
	use super::{super::data::Brief, Metric};
	use decodex_protocol::AgentThreadMetrics;

	#[test]
	fn missing_data_and_zero_never_produce_a_label_or_an_empty_bar() {
		let mut brief = Brief::default();
		for count in [None, Some(0)] {
			brief.metrics(
				count,
				Some(AgentThreadMetrics { completed_ms: count, ..Default::default() }),
			);
			for metric in [Metric::Tokens, Metric::Time, Metric::Speed] {
				assert!(metric.label(&brief).is_none());
				assert!(metric.contribution(&brief).is_none());
			}
		}
		brief.metrics(
			Some(2571),
			Some(AgentThreadMetrics { completed_ms: Some(320), ..Default::default() }),
		);
		assert_eq!(Metric::Tokens.label(&brief).as_deref(), Some("2.6K tok"));
		assert_eq!(Metric::Time.label(&brief).as_deref(), Some("320ms"));
		assert_eq!(Metric::Speed.label(&brief), None);
	}

	#[test]
	fn allocation_shows_positive_small_shares_and_large_totals() {
		assert_eq!(super::share(1, 1000).1, "<1%");
		assert_eq!(super::share(u64::MAX, 2 * u64::MAX as u128), (0.5, "50%".into()));
	}
}
