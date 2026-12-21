//! Title-bar activities share the same native material, input policy and moving bounds.
#[cfg(test)] mod fixtures;
mod geometry;
mod performance;
mod progress;
pub(crate) mod status;
mod work;

use std::time::Duration;

use nsh_core::prelude::{
	AccessibilityRole, AccessibilityState, Accessible, Bounds, FontWeight, Interactive,
	IntoElement, IntoReactive, Memo, MouseEvent, ParentElement, Points, SharedString, Signal,
	Styled, Text, View, cleanup, computed, dynamic, effect, global, provide_context, px, rgb, rgba,
	scroll, signal, spawn, text, timer, view, when,
};

use self::geometry::{Frame, HEIGHT, Layout};
use crate::{
	Client,
	settings::{self, accent, ink, muted},
};
pub(crate) use progress::{Roster, progress};
pub(crate) use work::Observations;

#[derive(Clone, Copy)]
struct DebugMode(bool);

impl Default for DebugMode {
	fn default() -> Self {
		let value = settings::preference("debugMode", None);
		Self(matches!(value.as_deref(), Some("true" | "1" | "YES")))
	}
}

pub(crate) fn debug_enabled() -> bool {
	global::<DebugMode>().get().0
}

pub(crate) fn set_debug(enabled: bool) {
	settings::preference("debugMode", Some(if enabled { "true" } else { "false" }));
	global::<DebugMode>().set(DebugMode(enabled));
	if !enabled {
		close(Kind::Debug);
	}
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Kind {
	Work,
	Debug,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
enum Expansion {
	#[default]
	Closed,
	Pending(Kind),
	Preview(Kind),
	Pinned(Kind),
}

impl Expansion {
	fn active(self, kind: Kind) -> bool {
		matches!(self,Self::Preview(id)|Self::Pinned(id) if id==kind)
	}

	fn hover(self, kind: Kind, inside: bool) -> Self {
		match self {
			Self::Pinned(_) => self,
			Self::Pending(id) | Self::Preview(id) if id == kind =>
				if inside {
					self
				} else {
					Self::Closed
				},
			_ if inside => Self::Pending(kind),
			_ => self,
		}
	}

	fn clicked(self, kind: Kind) -> Self {
		if self == Self::Pinned(kind) { Self::Closed } else { Self::Pinned(kind) }
	}
}

pub(crate) fn dismiss() -> bool {
	let state = global::<Expansion>();
	let open = state.get_untracked() != Expansion::Closed;

	if open {
		state.set(Expansion::Closed);
	}
	open
}

fn close(kind: Kind) {
	let current = global::<Expansion>().get_untracked();
	if current.active(kind) || current == Expansion::Pending(kind) {
		dismiss();
	}
}

#[derive(Clone, Default, PartialEq)]
struct Readout {
	value: String,
	label: String,
	live_total: Option<String>,
	fields: Vec<(&'static str, String)>,
	live: Vec<(String, String)>,
	history: Vec<f32>,
}

#[derive(Clone, Copy)]
struct Aggregate(Memo<Option<Readout>>);

pub(crate) fn install(client: Client) {
	let roster = progress::observe(client);
	provide_context(roster);
	provide_context(Aggregate(work::observe(client, roster)));
}

pub(crate) fn title(client: Client) -> impl IntoElement {
	let room = signal(0_f32);
	let minima = signal([0_f32; 2]);
	let Aggregate(work) = nsh_core::prelude::use_context().unwrap_or_else(|| {
		install(client);
		nsh_core::prelude::use_context().expect("title observations")
	});
	let present = computed(move || work.with(Option::is_some));
	let paired = computed(move || present.get() && debug_enabled());

	view()
		.flex_1()
		.min_w(px(0.))
		.h(px(40.))
		.relative()
		.z_index(10)
		.on_layout(move |frame: &Bounds<Points>| room.set(frame.size.width.0))
		.child(when(
			move || present.get(),
			move || {
				pill(
					Kind::Work,
					room,
					paired,
					minima,
					computed(move || work.get().unwrap_or_default()),
				)
			},
		))
		.child(when(debug_enabled, move || {
			let metrics = performance::observe(client);
			let content = computed(move || {
				let data = metrics.get();
				Readout {
					value: data.summary,
					label: "Frame rate".into(),
					fields: data.rows,
					history: data.history,
					..Default::default()
				}
			});
			pill(Kind::Debug, room, paired, minima, content)
		}))
}

fn pill(
	kind: Kind,
	room: Signal<f32>,
	paired: Memo<bool>,
	minima: Signal<[f32; 2]>,
	content: Memo<Readout>,
) -> View {
	let state = global::<Expansion>();
	let open = computed(move || state.get().active(kind));
	let layout = computed(move || content.with(|data| Layout::measure(data, kind)));
	let minimum = computed(move || layout.get().minimal);
	effect(move || {
		let width = minimum.get();
		minima.update(|values| values[kind as usize] = width);
	});
	let target = computed(move || {
		let slot = geometry::slot(room.get(), paired.get(), minima.get());
		layout.get().target(slot, open.get())
	});
	let frame = geometry::animate(target);
	let expanded = computed(move || target.get().height > HEIGHT);
	let pending = computed(move || state.get() == Expansion::Pending(kind));

	// The pending state owns its timer. An exit, click or Escape cancels it.
	effect(move || {
		if pending.get() {
			spawn(async move {
				timer(Duration::from_millis(80)).await;
				if pending.get_untracked() {
					state.set(Expansion::Preview(kind));
				}
			});
		}
	});
	cleanup(move || close(kind));
	let name = match kind {
		Kind::Work => "Work activity",
		Kind::Debug => "Performance",
	};
	let symbol = match kind {
		Kind::Work => "activity-work",
		Kind::Debug => "activity-performance",
	};

	view()
		.absolute()
		.top(px(6.))
		.left(move || px(geometry::left(kind, room.get(), paired.get(), frame.get().width)))
		.w(move || px(frame.get().width))
		.h(move || px(frame.get().height))
		.rounded(move || px(14. + 6. * frame.get().fraction))
		.overflow_hidden()
		.window_drag(false)
		.on_mouse_enter(move |_: &MouseEvent| state.update(|s| *s = s.hover(kind, true)))
		.on_mouse_leave(move |_: &MouseEvent| state.update(|s| *s = s.hover(kind, false)))
		.child(dynamic(move || {
			crate::material(
				view().absolute().inset_0().rounded(move || px(14. + 6. * frame.get().fraction)),
				settings::overlay_material(),
				settings::overlay_clear_glass(),
			)
		}))
		.child(
			view()
				.h(px(HEIGHT))
				.w_full()
				.flex_none()
				.relative()
				.role(AccessibilityRole::Button)
				.focusable(true)
				.cursor_pointer()
				.label(move || {
					content.with(|data| match &data.live_total {
						Some(total) => format!("{name}. {}. {} {total}", data.value, data.label),
						None => format!("{name}. {} {}", data.label, data.value),
					})
				})
				.accessibility_state(move || AccessibilityState {
					expanded: Some(expanded.get()),
					..Default::default()
				})
				.focus_visible(|s| s.bg(rgba(0x6898ef38)))
				.on_blur(move || close(kind))
				.on_press(move || state.update(|s| *s = s.clicked(kind)))
				.child(
					view()
						.absolute()
						.top(px(7.))
						.left(move || px(((frame.get().width - 14.) / 2.).min(9.)))
						.child(dynamic(move || crate::icon(symbol, 14., accent))),
				)
				.child(header(kind, content, layout, frame)),
		)
		.child(when(
			move || frame.get().height > HEIGHT,
			move || {
				view()
					.absolute()
					.top(px(HEIGHT + 4.))
					.left(px(12.))
					.w(move || px(layout.get().expanded - 24.))
					.opacity(move || ((frame.get().fraction - 0.55) / 0.45).clamp(0., 1.))
					.child(dynamic(move || content.with(|data| details(data, layout.get()))))
			},
		))
}

fn parts(value: &str) -> (&str, f32, &str) {
	match value.rsplit_once(' ') {
		Some((n, "tok")) => (n, 3., "tok"),
		Some((n, unit)) => (n, 4., unit),
		None => (value, 0., ""),
	}
}

fn measurement(value: &str) -> View {
	let (number, gap, unit) = parts(value);
	view()
		.flex_row()
		.items_center()
		.gap(px(gap))
		.child(caption(number.to_owned()).font_weight(FontWeight::MEDIUM))
		.child(caption(unit.to_owned()).text_color(|| rgb(muted())))
}

fn header(kind: Kind, content: Memo<Readout>, layout: Memo<Layout>, frame: Signal<Frame>) -> View {
	let slots = computed(move || layout.get().header(kind, frame.get().width));
	view()
		.absolute()
		.inset_0()
		.opacity(move || if frame.get().width >= layout.get().minimal { 1.0f32 } else { 0.0 })
		.child(
			view()
				.absolute()
				.left(move || px(slots.get().label))
				.h(px(HEIGHT))
				.justify_center()
				.opacity(move || slots.get().opacity)
				.child(
					caption(move || content.with(|d| d.label.clone()))
						.text_color(move || rgb(muted())),
				),
		)
		.child(
			view()
				.absolute()
				.left(move || px(slots.get().value))
				.h(px(HEIGHT))
				.justify_center()
				.child(dynamic(move || content.with(|d| measurement(&d.value)))),
		)
		.child(dynamic(move || {
			content.with(|data| {
				data.live_total.as_deref().map(|total| {
					view()
						.absolute()
						.right(px(13.))
						.h(px(HEIGHT))
						.justify_center()
						.opacity(move || slots.get().opacity)
						.child(measurement(total))
				})
			})
		}))
}

fn caption(label: impl IntoReactive<SharedString>) -> Text {
	text(label)
		.font_family(settings::font_family)
		.text_size(px(11.))
		.line_height(px(14.))
		.number_of_lines(1)
		.tabular_nums()
		.text_color(move || rgb(ink()))
}

fn details(data: &Readout, layout: Layout) -> View {
	let mut rows = view().gap(px(8.));
	for fields in data.fields.chunks(2) {
		let mut row = view().flex_row().gap(px(16.)).h(px(28.));
		for (i, (label, value)) in fields.iter().enumerate() {
			row = row.child(
				view()
					.w(px(layout.columns[i]))
					.flex_none()
					.child(caption(*label).text_color(move || rgb(muted())))
					.child(caption(value.clone()).font_weight(FontWeight::MEDIUM)),
			);
		}
		rows = rows.child(row);
	}
	if !data.live.is_empty() {
		let entries = data.live.iter().map(|(name, action)| {
			view()
				.flex_row()
				.items_center()
				.h(px(22.))
				.gap(px(8.))
				.child(caption(name.clone()).font_weight(FontWeight::MEDIUM).flex_1().min_w_0())
				.child(caption(action.clone()).text_color(move || rgb(muted())))
		});
		rows = rows.child(scroll().max_h(px(88.)).child(view().children(entries)));
	}
	if !data.history.is_empty() {
		rows =
			rows.child(
				view()
					.flex_row()
					.items_end()
					.h(px(24.))
					.gap(px(1.))
					.role(AccessibilityRole::Image)
					.label("Recent frame rate relative to display refresh")
					.children(data.history.iter().map(|&v| {
						view().flex_1().h(px(v * 24.)).rounded(px(1.)).bg(rgb(accent()))
					})),
			);
	}
	rows
}

#[cfg(test)]
mod tests {
	use super::{
		Expansion,
		Kind::{Debug, Work},
	};

	#[test]
	fn token_totals_and_speed_keep_distinct_unit_spacing() {
		assert_eq!(super::parts("12 tok"), ("12", 3., "tok"));
		assert_eq!(super::parts("0.0 tok/s"), ("0.0", 4., "tok/s"));
		assert_eq!(super::parts("—"), ("—", 0., ""));
	}

	#[test]
	fn stale_exit_and_clicks_do_not_reopen_the_other_island() {
		let pending = Expansion::Closed.hover(Work, true);
		assert_eq!(pending.hover(Work, false), Expansion::Closed);
		let next = pending.hover(Debug, true);
		assert_eq!(next.hover(Work, false), Expansion::Pending(Debug));
		let click = Expansion::Preview(Debug).clicked(Debug);
		assert_eq!(click.hover(Debug, false).hover(Work, true), Expansion::Pinned(Debug));
		assert_eq!(click.clicked(Work), Expansion::Pinned(Work));
		assert_eq!(click.clicked(Debug), Expansion::Closed);
	}

	#[test]
	fn reduced_motion_opens_the_readout_on_the_press_frame() {
		use super::{Readout, pill};
		use nsh_core::{
			ApproxTextEngine, Core, MountItem,
			element::{Environment, Root},
			prelude::*,
		};

		struct Activity;
		impl Component for Activity {
			type Event = NoEvent;
			type Props = ();

			fn view(_: (), _: Scope<NoEvent>) -> impl IntoElement {
				let data = computed(|| Readout {
					label: "Total".into(),
					value: "8 tok".into(),
					fields: vec![("Input", "5".into()), ("Output", "3".into())],
					..Default::default()
				});
				view().size_full().relative().child(pill(
					Work,
					signal(320.),
					computed(|| false),
					signal([0.; 2]),
					data,
				))
			}
		}
		let mut core = Core::new(ApproxTextEngine, size(px(320.), px(240.)));
		core.set_environment(Environment { reduce_motion: true, ..Default::default() });
		core.mount_root(&Root::new::<Activity>(|| ()));
		let first = core.commit().expect("compact island");
		let trigger = first
			.items
			.iter()
			.find_map(|item| match item {
				MountItem::ViewProps { id, props }
					if props.accessibility.label.as_deref()
						== Some("Work activity. Total 8 tok") =>
					Some(*id),
				_ => None,
			})
			.expect("work activity");
		assert!(
			!first
				.items
				.iter()
				.any(|item| matches!(item,MountItem::Text{text,..}if text.text=="Input"))
		);
		assert!(core.component_event(trigger, EventKind::Press, &EventPayload::None));
		let open = core.commit().expect("expanded island");
		assert!(
			open.items
				.iter()
				.any(|item| matches!(item,MountItem::Text{text,..}if text.text=="Input"))
		);
	}
}
