//! Chat activity and optional diagnostics occupy one title-bar surface.

pub(crate) mod progress;
pub(crate) mod status;

mod geometry;
mod performance;
mod work;

pub(crate) use self::{
	progress::{Roster, progress},
	work::{Observations, chat_speed},
};

use nsh_core::{
	element,
	prelude::{
		self, AccessibilityRole, AccessibilityState, Accessible, Bounds, FontWeight, Interactive,
		IntoElement, IntoReactive, Memo, MouseEvent, ParentElement, Point, Points, SharedString,
		Signal, Styled, Text, View,
	},
};

use self::{
	geometry::{Frame, HEIGHT, ICON_GAP, LABEL_X, Layout, PAD, SYMBOL},
	progress::Tasks,
};
use crate::{
	Client,
	motion::{self, HOVER_DELAY},
	overlay::{self, Overlay},
	settings::{self, accent},
};

#[derive(Clone, Copy)]
struct DebugMode(bool);
impl Default for DebugMode {
	fn default() -> Self {
		let value = settings::preference("debugMode", None);

		Self(matches!(value.as_deref(), Some("true" | "1" | "YES")))
	}
}

#[derive(Clone, Default, PartialEq)]
struct Readout {
	value: String,
	label: String,
	rate: Option<String>,
	fields: Vec<(&'static str, String)>,
	live: Vec<(String, String)>,
}

#[derive(Clone, Copy)]
struct Aggregate(Memo<Option<Readout>>);

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
enum Expansion {
	#[default]
	Closed,
	Pending,
	Preview,
	Pinned,
}
impl Expansion {
	fn active(self) -> bool {
		matches!(self, Self::Preview | Self::Pinned)
	}

	fn hover(self, inside: bool) -> Self {
		match (self, inside) {
			(Self::Pinned, _) => self,
			(Self::Closed, true) => Self::Pending,
			(_, false) => Self::Closed,
			_ => self,
		}
	}

	fn clicked(self) -> Self {
		if self == Self::Pinned { Self::Closed } else { Self::Pinned }
	}
}

pub(crate) fn debug_enabled() -> bool {
	prelude::global::<DebugMode>().get().0
}

pub(crate) fn set_debug(enabled: bool) {
	settings::preference("debugMode", Some(if enabled { "true" } else { "false" }));
	prelude::global::<DebugMode>().set(DebugMode(enabled));
}

pub(crate) fn dismiss() -> bool {
	let state = prelude::global::<Expansion>();
	let open = state.get_untracked() != Expansion::Closed;

	if open {
		state.set(Expansion::Closed);
	}

	open
}

pub(crate) fn install(client: Client) {
	let roster = progress::observe(client);

	prelude::provide_context(roster);
	prelude::provide_context(Tasks::new(client));
	prelude::provide_context(Aggregate(work::observe(client, roster)));
}

pub(crate) fn title(client: Client) -> View {
	let slot = prelude::signal(Bounds::<Points>::default());
	let Aggregate(chat) = prelude::use_context().unwrap_or_else(|| {
		install(client);

		prelude::use_context().expect("title observations")
	});
	let stats = performance::observe(client);
	let diagnostics = prelude::computed(move || debug_enabled().then(|| stats.get()));

	prelude::view()
		.flex_1()
		.min_w(prelude::px(0.))
		.h(prelude::px(40.))
		.on_layout(move |frame: &Bounds<Points>| slot.set(*frame))
		.child(prelude::when(
			move || chat.with(Option::is_some) || debug_enabled(),
			move || pill(slot, chat, diagnostics),
		))
}

fn pill(
	slot: Signal<Bounds<Points>>,
	chat: Memo<Option<Readout>>,
	diagnostics: Memo<Option<performance::Readout>>,
) -> impl IntoElement {
	let state = prelude::global::<Expansion>();
	let layout = prelude::computed(move || {
		chat.with(|chat| {
			diagnostics.with(|perf| {
				Layout::measure(
					chat.as_ref(),
					perf.as_ref(),
					slot.get().size.width.0,
					element::window().height.0 - 12.,
				)
			})
		})
	});
	let target = prelude::computed(move || layout.get().target(state.get().active()));
	let frame = geometry::animate(target);
	let expanded = prelude::computed(move || target.get().height > HEIGHT);
	let pending = prelude::computed(move || state.get() == Expansion::Pending);

	prelude::effect(move || {
		if pending.get() {
			prelude::set_timeout(HOVER_DELAY, move || {
				if pending.get_untracked() {
					state.set(Expansion::Preview);
				}
			});
		}
	});
	prelude::cleanup(|| {
		dismiss();
	});

	let radius = move || {
		let pill = HEIGHT / 2.;

		prelude::px(pill + (Overlay::Panel.radius() - pill) * frame.get().fraction)
	};
	let description = move || pill_description(chat, diagnostics);
	let surface = overlay::floating_panel(move || expanded.get())
		.size_full()
		.rounded(radius)
		.overflow_hidden()
		.window_drag(false)
		.on_mouse_enter(move |_: &MouseEvent| state.update(|s| *s = s.hover(true)))
		.on_mouse_leave(move |_: &MouseEvent| state.update(|s| *s = s.hover(false)))
		.child(prelude::dynamic(move || {
			overlay::backdrop(prelude::view().absolute().inset_0().rounded(radius))
		}))
		.child(
			prelude::view()
				.h(prelude::px(HEIGHT))
				.w_full()
				.flex_none()
				.relative()
				.role(AccessibilityRole::Button)
				.focusable(true)
				.cursor_pointer()
				.label(description)
				.accessibility_state(move || AccessibilityState {
					expanded: Some(expanded.get()),
					..Default::default()
				})
				.focus_visible(|s| s.bg(prelude::rgba(0x6898ef38)))
				.on_blur(move || {
					dismiss();
				})
				.on_press(move || state.update(|s| *s = s.clicked()))
				.child(header(chat, diagnostics, layout, frame)),
		)
		.child(prelude::when(
			move || frame.get().height > HEIGHT,
			move || {
				prelude::view()
					.absolute()
					.top(prelude::px(HEIGHT + 4.))
					.left(prelude::px(12.))
					.w(move || prelude::px((layout.get().expanded - 24.).max(0.)))
					.h(move || prelude::px((frame.get().height - HEIGHT - 12.).max(0.)))
					.opacity(move || ((frame.get().fraction - 0.55) / 0.45).clamp(0., 1.))
					.child(motion::scroll().flex_1().min_h(prelude::px(0.)).child(details(
						chat,
						diagnostics,
						layout,
					)))
			},
		));

	// A fixed overlay stays in this window. Keep the header mounted and let
	// NSH watch outside presses and Escape only while the details are open.
	prelude::overlay()
		.absolute()
		.top(prelude::px(6.))
		.left(move || {
			let slot = slot.get();

			prelude::px(slot.origin.x.0 + (slot.size.width.0 - frame.get().width) / 2.)
		})
		.w(move || prelude::px(frame.get().width))
		.h(move || prelude::px(frame.get().height))
		.closing(move || !expanded.get())
		.on_press_outside(move |_: &Point<Points>| state.set(Expansion::Closed))
		.on_cancel(move || state.set(Expansion::Closed))
		.child(surface)
}

fn pill_description(
	chat: Memo<Option<Readout>>,
	diagnostics: Memo<Option<performance::Readout>>,
) -> String {
	let mut label = chat.with(|data| match data {
		Some(d) => match &d.rate {
			Some(rate) =>
				format!("Chat activity. {}. Combined output {rate}. {}", d.value, d.label),
			None => format!("Chat activity. {}. {}", d.value, d.label),
		},
		None => String::new(),
	});

	diagnostics.with(|data| {
		if let Some(d) = data {
			if !label.is_empty() {
				label.push_str(". ");
			}

			label.push_str("Frame rate. ");
			label.push_str(&d.summary);
		}
	});

	label
}

fn parts(value: &str) -> (&str, f32, &str) {
	match value.split_once(' ') {
		Some((n, "tok")) => (n, 3., "tok"),
		Some((n, unit)) => (n, 4., unit),
		None => (value, 0., ""),
	}
}

fn live_measurement(value: impl Fn() -> String + Copy + 'static) -> View {
	prelude::view()
		.flex_row()
		.items_center()
		.gap(prelude::px(4.))
		.child(motion::reading(
			move || parts(&value()).0.to_owned(),
			14.,
			|digits| caption(digits).font_weight(FontWeight::MEDIUM),
		))
		.child(
			caption(move || parts(&value()).2.to_owned())
				.text_color(|| prelude::rgb(settings::muted())),
		)
}

// Keep the last observation mounted while it fades out. The accessible name
// above always comes from the current snapshot.
fn header(
	chat: Memo<Option<Readout>>,
	diagnostics: Memo<Option<performance::Readout>>,
	layout: Memo<Layout>,
	frame: Signal<Frame>,
) -> View {
	let count = prelude::signal(String::new());
	let speed = prelude::signal(String::new());
	let fps = prelude::signal(String::new());

	prelude::effect(move || {
		chat.with(|d| {
			if let Some(d) = d
				&& let Some(rate) = &d.rate
			{
				count.set(d.value.clone());
				speed.set(rate.clone());
			}
		})
	});
	prelude::effect(move || {
		diagnostics.with(|data| {
			if let Some(d) = data {
				fps.set(d.summary.clone());
			}
		})
	});

	let line = || prelude::view().absolute().h(prelude::px(HEIGHT)).justify_center();

	prelude::view()
		.absolute()
		.inset_0()
		.accessibility_elements_hidden(true)
		.child(prelude::when(
			move || chat.with(Option::is_some),
			move || {
				prelude::view()
					.absolute()
					.inset_0()
					.child(
						line().left(prelude::px(PAD)).child(prelude::dynamic(|| {
							crate::icon("activity-work", SYMBOL, accent)
						})),
					)
					.child(
						line()
							.left(prelude::px(LABEL_X))
							.opacity(move || (1. - frame.get().live * 2.).max(0.))
							.child(caption("Idle").font_weight(FontWeight::MEDIUM)),
					)
					.child(prelude::when(
						move || frame.get().live > 0.,
						move || {
							line()
								.left(prelude::px(LABEL_X))
								.opacity(move || (2. * frame.get().live - 1.).max(0.))
								.child(live_measurement(move || count.get()))
						},
					))
					.child(prelude::when(
						move || frame.get().rate > 0.,
						move || {
							line()
								.left(move || prelude::px(layout.get().rate_left()))
								.opacity(move || frame.get().rate)
								.child(live_measurement(move || speed.get()))
						},
					))
			},
		))
		.child(prelude::when(
			move || frame.get().fps > 0.,
			move || {
				line()
					.right(prelude::px(PAD))
					.opacity(move || frame.get().fps)
					.child(frame_rate(layout, move || fps.get()))
			},
		))
}

fn frame_rate(layout: Memo<Layout>, value: impl Fn() -> String + Copy + 'static) -> View {
	// Animating the monitor would add presented frames to its own sample.
	prelude::view()
		.flex_row()
		.items_center()
		.child(prelude::dynamic(|| crate::icon("activity-performance", SYMBOL, accent)))
		.child(
			caption(move || parts(&value()).0.to_owned())
				.font_weight(FontWeight::MEDIUM)
				.ml(prelude::px(ICON_GAP))
				.w(move || prelude::px(layout.get().fps_digits))
				.text_center(),
		)
		.child(caption("FPS").ml(prelude::px(3.)).text_color(|| prelude::rgb(settings::muted())))
}

fn caption(label: impl IntoReactive<SharedString>) -> Text {
	prelude::text(label)
		.font_family(settings::font_family)
		.text_size(prelude::px(11.))
		.line_height(prelude::px(14.))
		.number_of_lines(1)
		.tabular_nums()
		.text_color(move || prelude::rgb(settings::ink()))
}

fn metric(value: impl Fn() -> String + Copy + 'static) -> View {
	prelude::view().label(value).child(motion::reading(value, 14., |digits| {
		caption(digits).font_weight(FontWeight::MEDIUM)
	}))
}

fn fields(
	names: Vec<&'static str>,
	value: impl Fn(usize) -> View + Copy + 'static,
	layout: Memo<Layout>,
) -> View {
	// Only crossing the column breakpoint rebuilds these rows. A new reading
	// updates the digits without replacing the labels or scroll container.
	let single = prelude::computed(move || layout.get().single_column);

	prelude::view().gap(prelude::px(8.)).child(prelude::dynamic(move || {
		let columns = if single.get() { 1 } else { 2 };

		prelude::view().gap(prelude::px(8.)).children(names.chunks(columns).enumerate().map(
			|(line, fields)| {
				let mut row = prelude::view().flex_row().gap(prelude::px(16.)).h(prelude::px(28.));

				for (i, name) in fields.iter().enumerate() {
					let cell = prelude::view()
						.flex_1()
						.min_w_0()
						.child(caption(*name).text_color(move || prelude::rgb(settings::muted())))
						.child(value(line * columns + i));

					row = row.child(cell);
				}

				row
			},
		))
	}))
}

fn details(
	chat: Memo<Option<Readout>>,
	diagnostics: Memo<Option<performance::Readout>>,
	layout: Memo<Layout>,
) -> View {
	prelude::view()
		.gap(prelude::px(8.))
		.child(prelude::when(
			move || chat.with(Option::is_some),
			move || chat_details(chat, layout),
		))
		.child(prelude::when(
			move || diagnostics.with(Option::is_some),
			move || performance_details(diagnostics, layout),
		))
}

fn chat_details(chat: Memo<Option<Readout>>, layout: Memo<Layout>) -> View {
	let names = chat.with_untracked(|d| {
		d.as_ref().map(|d| d.fields.iter().map(|f| f.0).collect()).unwrap_or_default()
	});
	let live = prelude::computed(move || {
		chat.with(|d| d.as_ref().map(|d| d.live.clone()).unwrap_or_default())
	});
	let stacked = prelude::computed(move || layout.get().stack_live);

	prelude::view()
		.gap(prelude::px(8.))
		.child(prelude::when(
			move || layout.get().extra_rate,
			move || {
				metric(move || {
					chat.with(|d| d.as_ref().and_then(|d| d.rate.clone()).unwrap_or_default())
				})
			},
		))
		.child(
			metric(move || {
				chat.with(|d| d.as_ref().map(|d| d.label.clone()).unwrap_or_default())
			})
			.tooltip(overlay::hint(
				"Usage across unarchived chats and observed agents. Input includes cached tokens. Output includes reasoning tokens.",
			)),
		)
		.child(fields(
			names,
			move |index| {
				metric(move || {
					chat.with(|d| {
						d.as_ref()
							.and_then(|d| d.fields.get(index))
							.map(|f| f.1.clone())
							.unwrap_or_default()
					})
				})
			},
			layout,
		))
		.child(prelude::when(
			move || live.with(|l| !l.is_empty()),
			move || {
				prelude::dynamic(move || {
					let stack = stacked.get();

					prelude::view().children(live.get().into_iter().map(move |(name, action)| {
						let name = caption(name).font_weight(FontWeight::MEDIUM);
						let status = caption(action).text_color(move || prelude::rgb(settings::muted()));

						if stack {
							prelude::view()
								.min_h(prelude::px(36.))
								.justify_center()
								.child(name)
								.child(status.number_of_lines(2))
						} else {
							prelude::view()
								.flex_row()
								.items_center()
								.h(prelude::px(22.))
								.gap(prelude::px(8.))
								.child(name.flex_1().min_w_0())
								.child(status)
						}
					}))
				})
			},
		))
}

fn performance_details(
	diagnostics: Memo<Option<performance::Readout>>,
	layout: Memo<Layout>,
) -> View {
	let names = diagnostics.with_untracked(|d| {
		d.as_ref().map(|d| d.rows.iter().map(|f| f.0).collect()).unwrap_or_default()
	});
	let chart_width = prelude::signal(0_f32);
	let explanation =
		"Frames displayed per second over the last 16 seconds. A still window can show 0 FPS.";

	prelude::view()
		.gap(prelude::px(8.))
		.child(
			prelude::view()
				.flex_row()
				.items_center()
				.gap(prelude::px(8.))
				.tooltip(overlay::hint(explanation))
				.child(
					caption(move || {
						if layout.get().extra_fps {
							diagnostics
								.with(|p| p.as_ref().map(|d| d.summary.clone()).unwrap_or_default())
						} else {
							"FPS".to_owned()
						}
					})
					.text_color(|| prelude::rgb(settings::muted())),
				)
				.child(
					prelude::view()
						.flex_1()
						.min_w_0()
						.on_layout(move |r: &Bounds<Points>| chart_width.set(r.size.width.0))
						.child(prelude::dynamic(move || {
							diagnostics.with(|p| {
								let history =
									p.as_ref().map(|p| p.history.as_slice()).unwrap_or_default();

								performance::sparkline(history, chart_width.get()).into_element()
							})
						})),
				),
		)
		.child(fields(
			names,
			move |index| {
				prelude::view().child(
					caption(move || {
						diagnostics.with(|d| {
							d.as_ref()
								.and_then(|d| d.rows.get(index))
								.map(|f| f.1.clone())
								.unwrap_or_default()
						})
					})
					.font_weight(FontWeight::MEDIUM),
				)
			},
			layout,
		))
}

#[cfg(test)]
mod tests {
	use nsh_core::{
		ApproxTextEngine, Core, MountItem,
		element::{Environment, Root},
		keymap::{KeyMatch, Keystroke},
		prelude::{
			self, AccessibilityRole, Accessible as _, Component, EventKind, EventPayload,
			Interactive as _, IntoElement, NoEvent, ParentElement as _, Scope, Styled as _,
			component, view,
		},
	};

	use crate::islands::{self, Expansion, Readout, performance};

	struct ActivityFixture;
	impl Component for ActivityFixture {
		type Event = NoEvent;
		type Props = ();

		fn view(_: (), _: Scope<NoEvent>) -> impl IntoElement {
			let data = prelude::computed(|| {
				Some(Readout {
					label: "Total 8 tok".into(),
					value: "2 live chats".into(),
					rate: Some("120 tok/s".into()),
					fields: vec![("Input", "5".into()), ("Output", "3".into())],
					..Default::default()
				})
			});

			view().size_full().relative().child(islands::pill(
				prelude::signal(prelude::bounds(
					prelude::point(prelude::px(0.), prelude::px(0.)),
					prelude::size(prelude::px(320.), prelude::px(40.)),
				)),
				data,
				prelude::computed(|| None),
			))
		}
	}

	#[test]
	fn token_totals_and_speed_keep_distinct_unit_spacing() {
		assert_eq!(super::parts("12 tok"), ("12", 3., "tok"));
		assert_eq!(super::parts("0.0 tok/s"), ("0.0", 4., "tok/s"));
		assert_eq!(super::parts("2 live chats"), ("2", 4., "live chats"));
		assert_eq!(super::parts("—"), ("—", 0., ""));
	}

	#[test]
	fn chat_and_performance_share_one_preview_and_pin() {
		let pending = Expansion::Closed.hover(true);

		assert_eq!(pending.hover(false), Expansion::Closed);

		let pinned = Expansion::Preview.clicked();

		assert_eq!(pinned.hover(false).hover(true), Expansion::Pinned);
		assert_eq!(pinned.clicked(), Expansion::Closed);
	}

	#[test]
	fn new_usage_rolls_inside_the_open_details_without_remounting_labels() {
		#[component]
		fn Details() -> impl IntoElement {
			let tokens = prelude::signal(97);
			let content = prelude::computed(move || {
				Some(super::Readout {
					label: format!("Total {} tok", tokens.get()),
					value: "1 live chat".into(),
					fields: vec![("Output", tokens.get().to_string())],
					..Default::default()
				})
			});
			let layout = prelude::computed(move || {
				content.with(|d| super::Layout::measure(d.as_ref(), None, 320., 228.))
			});

			view()
				.label("Update")
				.role(AccessibilityRole::Button)
				.on_press(move || tokens.set(98))
				.child(super::details(content, prelude::computed(|| None), layout))
		}

		let mut core =
			Core::new(ApproxTextEngine, prelude::size(prelude::px(320.), prelude::px(240.)));

		core.mount_root(&Root::of::<Details>());

		let initial = core.commit().unwrap();
		let label = initial
			.items
			.iter()
			.find_map(|item| match item {
				MountItem::Text { id, text, .. } if text.text == "Output" => Some(*id),
				_ => None,
			})
			.unwrap();
		let trigger = initial
			.items
			.iter()
			.find_map(|item| match item {
				MountItem::ViewProps { id, props }
					if props.accessibility.label.as_deref() == Some("Update") =>
					Some(*id),
				_ => None,
			})
			.unwrap();

		assert!(core.component_event(trigger, EventKind::Press, &EventPayload::None));

		let changed = core.commit().unwrap();

		assert!(!changed.items.iter().any(|i| matches!(i,
			MountItem::Delete { id } | MountItem::Remove { id } if *id == label)));
		assert!(changed.items.iter().any(|i| matches!(i,
			MountItem::AccessibilityLabel { label, .. } if label.as_deref() == Some("98"))));
		assert!(changed.items.iter().any(|i| matches!(i,
			MountItem::AnimationBindings { bindings, .. } if !bindings.is_empty())));
	}

	#[test]
	fn the_same_header_toggles_both_sections_and_keeps_its_identity_when_diagnostics_change() {
		#[component]
		fn Dashboard() -> impl IntoElement {
			let on = prelude::signal(false);
			let chat = prelude::computed(|| {
				Some(Readout {
					value: "0 live chats".into(),
					label: "Total 19 tok".into(),
					fields: vec![("Input", "14".into()), ("Output", "5".into())],
					..Default::default()
				})
			});
			let debug = prelude::computed(move || {
				on.get().then(|| performance::Readout {
					summary: "120 FPS".into(),
					rows: vec![("System GPU", "4%".into()), ("UI CPU", "7%".into())],
					..Default::default()
				})
			});

			view()
				.size_full()
				.relative()
				.child(islands::pill(
					prelude::signal(prelude::bounds(
						prelude::point(prelude::px(0.), prelude::px(0.)),
						prelude::size(prelude::px(390.), prelude::px(40.)),
					)),
					chat,
					debug,
				))
				.child(
					view()
						.label("Diagnostics")
						.role(AccessibilityRole::Button)
						.on_press(move || on.set(!on.get_untracked())),
				)
		}

		let window = prelude::size(prelude::px(390.), prelude::px(360.));
		let mut core = Core::new(ApproxTextEngine, window);

		core.set_environment(Environment { window, reduce_motion: true, ..Default::default() });
		core.mount_root(&Root::of::<Dashboard>());

		let first = core.commit().unwrap();
		let node = |name: &str| {
			first
				.items
				.iter()
				.find_map(|item| match item {
					MountItem::ViewProps { id, props }
						if props.accessibility.label.as_deref() == Some(name) =>
						Some(*id),
					_ => None,
				})
				.unwrap()
		};
		let island = node("Chat activity. 0 live chats. Total 19 tok");
		let toggle = node("Diagnostics");
		let has = |batch: &nsh_core::MountBatch, expected: &str| {
			batch
				.items
				.iter()
				.any(|item| matches!(item,MountItem::Text{text,..} if text.text==expected))
		};

		assert!(has(&first, "Idle"));
		assert!(!has(&first, "FPS"));
		assert!(core.component_event(toggle, EventKind::Press, &EventPayload::None));

		let paired = core.commit().unwrap();

		assert!(has(&paired, "FPS"));
		assert!(paired.items.iter().any(|item|matches!(item,MountItem::AccessibilityLabel{id,label} if *id==island && label.as_deref()==Some("Chat activity. 0 live chats. Total 19 tok. Frame rate. 120 FPS"))));
		assert!(!paired.items.iter().any(|item| matches!(item,MountItem::ViewProps{props,..} if props.accessibility.role==AccessibilityRole::Button)));
		assert!(core.component_event(island, EventKind::Press, &EventPayload::None));

		let open = core.commit().unwrap();

		assert!(has(&open, "Input") && has(&open, "System GPU") && has(&open, "FPS"));
		assert!(core.component_event(toggle, EventKind::Press, &EventPayload::None));

		let after = core.commit().unwrap();

		assert!(
			!after.items.iter().any(
				|item| matches!(item,MountItem::Delete{id}|MountItem::Remove{id} if *id==island)
			)
		);
		assert!(core.component_event(island, EventKind::Press, &EventPayload::None));
	}

	#[test]
	fn reduced_motion_opens_on_press_and_escape_closes_while_editing() {
		let window = prelude::size(prelude::px(320.), prelude::px(240.));
		let mut core = Core::new(ApproxTextEngine, window);

		core.set_environment(Environment { window, reduce_motion: true, ..Default::default() });
		core.mount_root(&Root::new::<ActivityFixture>(|| ()));

		let first = core.commit().expect("compact island");
		let trigger = first
			.items
			.iter()
			.find_map(|item| match item {
				MountItem::ViewProps { id, props }
					if props.accessibility.label.as_deref()
						== Some(
							"Chat activity. 2 live chats. Combined output 120 tok/s. Total 8 tok",
						) =>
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

		let escape = Keystroke::parse_with("escape", true).unwrap();
		let editing = |batch: &nsh_core::MountBatch| {
			batch.items.iter().rev().find_map(|i| match i {
				MountItem::Keymap(keys) =>
					Some(keys.find_in(nsh_core::ROOT_ID, escape, true, false)),
				_ => None,
			})
		};
		let Some(KeyMatch::Fire(binding)) = editing(&open) else {
			panic!("The open island must take Escape with the editor focused");
		};
		let point = prelude::point(prelude::px(10.), prelude::px(200.));

		assert!(core.presses_on_native(trigger, point).is_empty());

		let outside = core.presses_on_native(nsh_core::ROOT_ID, point);

		assert_eq!(outside.len(), 1);
		assert!(core.component_event(
			nsh_core::ROOT_ID,
			EventKind::KeyCommand,
			&EventPayload::Value(nsh_core::PayloadValue::Number(f64::from(binding))),
		));

		// Dispatch the cancellation that NSH posts to the top overlay.
		let mut events = Vec::new();

		core.take_events(&mut events);

		let (surface, _) = &outside[0];

		assert!(events.iter().any(|e| matches!(e,
			nsh_core::element::JsEvent::Event(id, EventKind::Cancel, _) if id == surface
		)));
		assert!(core.component_event(*surface, EventKind::Cancel, &EventPayload::None));
		assert_eq!(editing(&core.commit().unwrap()), Some(KeyMatch::None));
		assert!(core.component_event(trigger, EventKind::Press, &EventPayload::None));

		core.commit().unwrap();

		let shown = core.presses_on_native(nsh_core::ROOT_ID, point);

		assert!(core.component_event(shown[0].0, EventKind::PressOutside, &shown[0].1));
		assert_eq!(editing(&core.commit().unwrap()), Some(KeyMatch::None));
	}
}
#[cfg(test)] mod fixtures;
