//! Only recorded work enters the allocation. Unknown values are not zero.
use std::cmp::Reverse;

use nsh_core::prelude::{
	self, AccessibilityRole, AccessibilityState, Accessible as _, Bounds, Element as _, FontWeight,
	Interactive as _, IntoElement, Memo, MouseEvent, ParentElement as _, Points, ReadSignal,
	Styled as _, View,
};

use crate::{
	motion,
	overlay::{self, Overlay},
	settings::{self},
	timeline::metrics,
	work::relations::{Stage, controls, data::Brief, geometry},
	workspace,
};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Metric {
	Tokens,
	Time,
	Speed,
}
impl Metric {
	pub(super) fn contribution(self, brief: &Brief) -> Option<u64> {
		match self {
			Self::Tokens => brief.tokens,
			Self::Time => brief.time(),
			// Rates cannot be combined into a distribution.
			Self::Speed => None,
		}
		.filter(|&n| n > 0)
	}

	pub(super) fn label(self, brief: &Brief) -> Option<String> {
		match self {
			Self::Tokens => {
				let n = self.contribution(brief)?;
				let amount = if n < 1_000 { n.to_string() } else { geometry::compact(n as f64) };

				Some(format!("{amount} tok"))
			},
			Self::Time => self.contribution(brief).map(crate::timeline::metrics::duration),
			Self::Speed =>
				brief.rate().filter(|v| *v > 0.).map(|v| format!("{} tok/s", geometry::compact(v))),
		}
	}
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

pub(super) fn options(stage: Stage, show_layout: Memo<bool>) -> impl IntoElement {
	let prefs = stage.options;
	let show = stage.menu;
	let choices = [None, Some(Metric::Tokens), Some(Metric::Time), Some(Metric::Speed)];
	let buttons = choices.map(|_| prelude::element_ref());

	overlay::popover(show)
		.on_open(move || {
			let i =
				choices.iter().position(|m| *m == prefs.get_untracked().metric).unwrap_or_default();

			buttons[i].focus()
		})
		.trigger(workspace::toolbar_menu("Graph options", show).child(crate::icon(
			"settings",
			14.,
			move || if show.get() { settings::accent() } else { settings::muted() },
		)))
		.child(
			Overlay::Menu
				.view()
				.w(|| prelude::px(settings::control_size(180.) + 18.))
				.p(prelude::px(6.))
				.child(prelude::when(
					move || !show_layout.get(),
					move || super::controls::layout(stage),
				))
				.child(
					prelude::view()
						.items_center()
						.py(prelude::px(4.))
						.child(super::controls::presentation(stage)),
				)
				.child(
					prelude::view()
						.w_full()
						.h(prelude::px(0.5))
						.my(prelude::px(4.))
						.bg(prelude::rgba(0x88888844)),
				)
				.children(choices.into_iter().enumerate().map(move |(i, metric)| {
					let name = match metric {
						None => "Hide usage",
						Some(Metric::Tokens) => "Tokens",
						Some(Metric::Time) => "Agent time",
						Some(Metric::Speed) => "Token speed",
					};
					let missing = prelude::computed(move || {
						metric.is_some_and(|metric| {
							stage
								.source
								.with(|s| !s.rows.iter().any(|r| metric.label(&r.brief).is_some()))
						})
					});

					controls::dock_button(name, move || {
						prefs.update(|p| p.metric = metric);

						show.set(false);
					})
					.w_full()
					.element_ref(&buttons[i])
					.focus_visible(overlay::focus_choice)
					.disabled(missing)
					.opacity(move || if missing.get() { 0.4_f32 } else { 1. })
					.accessibility_state(move || AccessibilityState {
						selected: prefs.get().metric == metric,
						disabled: missing.get(),
						..Default::default()
					})
					.flex_row()
					.justify_between()
					.px(prelude::px(8.))
					.child(
						prelude::text(name)
							.text_size(prelude::px(12.))
							.text_color(|| prelude::rgb(settings::ink())),
					)
					.child(prelude::when(
						move || prefs.get().metric == metric,
						|| {
							prelude::text("✓")
								.text_size(prelude::px(12.))
								.text_color(|| prelude::rgb(settings::ink()))
						},
					))
				})),
		)
}

pub(super) fn distribution(s: Stage) -> impl IntoElement {
	let rows = prelude::computed(move || {
		let data = s.source.get();
		let Some(metric) = s.options.get().metric else { return Vec::new() };
		let time = metric == Metric::Time;
		let mut entries = data
			.rows
			.iter()
			.filter_map(|row| Some((row, metric.contribution(&row.brief)?)))
			.collect::<Vec<_>>();

		entries.sort_by_key(|(r, amount)| {
			(Reverse(*amount), r.number.trim_start_matches('A').parse::<u32>().unwrap_or(u32::MAX))
		});

		let total = entries.iter().map(|(_, amount)| *amount as u128).sum::<u128>();

		entries
			.into_iter()
			.enumerate()
			.map(|(rank, (row, amount))| {
				let (share, percent) = share(amount, total);
				let measure = if time {
					format!("{} agent time", metrics::duration(amount))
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
	let gap = prelude::computed(move || {
		(s.viewport.get().0 / rows.with(Vec::len).max(1) as f32 * 0.15).min(4.)
	});

	prelude::when(
		move || rows.with(|data| data.len() > 1),
		move || {
			prelude::view()
				.flex_none()
				.w_full()
				.h(prelude::px(32.))
				.pt(prelude::px(3.))
				.pb(prelude::px(6.))
				.px(prelude::px(12.))
				.justify_center()
				.child(
					prelude::view()
						.flex_row()
						.w_full()
						.items_center()
						.gap(move || prelude::px(gap.get()))
						.child(prelude::each(
							rows,
							|v: &Segment| v.rank,
							move |v, _| segment(s, v),
						)),
				)
		},
	)
}

fn share(value: u64, total: u128) -> (f32, String) {
	let ratio = value as f64 / total as f64;

	(ratio as f32, if ratio < 0.005 { "<1%".into() } else { format!("{:.0}%", ratio * 100.) })
}

fn segment(s: Stage, row: ReadSignal<Segment>) -> View {
	// Animate one continuous partition. Keying by rank prevents crossing hit targets.
	let weight = motion::extent(move || row.with(|r| r.share), 200.);
	let width = prelude::signal(0_f32);
	let active = prelude::computed(move || s.picked.get().key() == row.get().key);

	prelude::view()
		.role(AccessibilityRole::Button)
		.focusable(true)
		.cursor_pointer()
		.w(prelude::px(0.))
		.min_w_0()
		.flex_grow(move || weight.get())
		.h(prelude::px(23.))
		.justify_end()
		.gap(prelude::px(4.))
		.overflow_hidden()
		.on_layout(move |b: &Bounds<Points>| width.set(b.size.width.0))
		.label(move || row.get().title)
		.tooltip(overlay::hint(move || row.get().title))
		.on_press(move || s.pick(&row.get_untracked().key, false))
		.on_mouse_enter(move |_: &MouseEvent| s.hover.set(Some(row.get_untracked().key)))
		.on_mouse_leave(move |_: &MouseEvent| s.hover.set(None))
		.child(
			prelude::view()
				.flex_row()
				.items_center()
				.gap(prelude::px(6.))
				.text_size(prelude::px(10.5))
				.line_height(prelude::px(15.))
				.font_weight(FontWeight::MEDIUM)
				.child(prelude::when(
					move || width.get() >= 22.,
					move || {
						prelude::text(move || row.get().number).text_color(move || {
							prelude::rgb(if active.get() {
								settings::ink()
							} else {
								settings::muted()
							})
						})
					},
				))
				.child(prelude::when(
					move || width.get() >= 48.,
					move || {
						prelude::text(move || row.get().percent)
							.text_color(|| prelude::rgb(settings::ink()))
					},
				)),
		)
		.child(
			prelude::view()
				.w_full()
				.h(prelude::px(2.))
				.rounded(prelude::px(1.))
				.transition_colors()
				.duration(|| if settings::reduced_motion() { 0. } else { 200_f32 })
				.bg(move || {
					prelude::rgb(if active.get() {
						settings::accent()
					} else if s.hover.get().as_deref() == Some(&row.get().key) {
						settings::ink()
					} else {
						settings::palette().blue
					})
				}),
		)
}

#[cfg(test)]
mod tests {
	use crate::work::relations::{data::Brief, usage::Metric};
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
			Some(2_571),
			Some(AgentThreadMetrics { completed_ms: Some(320), ..Default::default() }),
		);

		assert_eq!(Metric::Tokens.label(&brief).as_deref(), Some("2.6K tok"));
		assert_eq!(Metric::Time.label(&brief).as_deref(), Some("320ms"));
		assert_eq!(Metric::Speed.label(&brief), None);
	}

	#[test]
	fn allocation_shows_positive_small_shares_and_large_totals() {
		assert_eq!(super::share(1, 1_000).1, "<1%");
		assert_eq!(super::share(u64::MAX, 2 * u64::MAX as u128), (0.5, "50%".into()));
	}
}
