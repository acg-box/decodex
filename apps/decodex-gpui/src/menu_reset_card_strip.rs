//! The menu has one 22-point reset card strip. Page buttons use 80% of the visible width.
use std::time::Instant;

use gpui::{
	App, Context, Div, Entity, EntityId, IntoElement, RenderOnce, Role, ScrollHandle, SharedString,
	Stateful, Window,
	prelude::{
		FluentBuilder as _, InteractiveElement, ParentElement, StatefulInteractiveElement as _,
		Styled,
	},
};

use crate::{
	shell::{
		reset_cards::MenuPalette,
		workspace_symbols::{self, Symbol},
	},
	ui_motion::{self, HoverHint as _},
	ui_scroll,
};
use decodex_protocol::ResetCardDescriptorDto;

pub(super) type Chip = (ResetCardDescriptorDto, bool, Stateful<Stateful<Div>>);

const ARROW_WIDTH: f32 = 16.;

#[derive(IntoElement)]
pub(super) struct Strip {
	pub account: SharedString,
	pub chips: Vec<Chip>,
	pub palette: MenuPalette,
}
impl RenderOnce for Strip {
	fn render(self, w: &mut Window, cx: &mut App) -> impl IntoElement {
		let account = self.account;
		let palette = self.palette;
		let state = w.use_keyed_state((account.clone(), 0), cx, |_, _| State::default());
		let scroll = state.read(cx).scroll.clone();
		let now = cx.background_executor().now();

		state.update(cx, |s, cx| s.advance(now, w, cx));

		let arrows = state.read(cx).arrows;
		let owner = w.current_view();
		let wheel = state.clone();
		let stop = state.clone();
		let last = self.chips.len(); // The reset symbol occupies child zero.
		let mut focused = None;
		let mut viewport = gpui::div()
			.id("reset-card-viewport")
			.debug_selector(|| "reset-card-viewport".into())
			.min_w_0()
			.flex_1()
			.h_full()
			.flex()
			.items_center()
			.gap(gpui::px(4.))
			.overflow_hidden()
			.track_scroll(&scroll)
			.capture_any_mouse_down(move |_, _, cx| {
				if stop.update(cx, |s, _| s.motion.take().is_some()) {
					cx.stop_propagation();
					cx.notify(owner);
				}
			})
			.on_scroll(move |e, _, cx| {
				let d = e.delta.pixel_delta(gpui::px(12.));
				let delta = if d.x.abs() > d.y.abs() { d.x } else { d.y };
				let now = cx.background_executor().now();

				if wheel.update(cx, |s, _| s.move_by(delta.into(), ui_scroll::smooth(e.delta), now))
				{
					cx.stop_propagation();
					cx.notify(owner);
				}
			})
			.child(
				gpui::div()
					.flex_none()
					.text_color(palette.secondary)
					.child(workspace_symbols::icon_sized(Symbol::ResetCards, 11.)),
			);

		for (ix, (card, enabled, chip)) in self.chips.into_iter().enumerate() {
			let key = SharedString::from(format!(
				"reset-chip-{account}-{}-{:?}",
				card.granted_at_unix_seconds(),
				card.expires_at_unix_seconds()
			));
			let focus = w
				.use_keyed_state(key, cx, |_, cx| cx.focus_handle().tab_stop(true))
				.read(cx)
				.clone();

			if enabled && focus.is_focused(w) {
				focused = Some((card, ix + 1));
			}

			viewport = viewport.child(chip.when(enabled, |b| b.track_focus(&focus)));
		}

		state.update(cx, |s, _| {
			reveal_focused_card(&scroll, now, focused, s);

			s.focused = focused.map(|(card, _)| card);
		});

		let back = scroll.offset().x < gpui::px(-0.5);
		let next = scroll.offset().x + scroll.max_offset().x > gpui::px(0.5);
		let group = state.clone();

		gpui::div()
			.w_full()
			.min_w_0()
			.h(gpui::px(22.))
			.flex_none()
			.flex()
			.items_center()
			.children(arrows.then(|| page_button(true, back, state.clone(), owner, palette)))
			.child(viewport)
			.children(arrows.then(|| page_button(false, next, state.clone(), owner, palette)))
			.on_children_prepainted(move |_, w, cx| {
				let (Some(first), Some(end)) =
					(scroll.bounds_for_item(0), scroll.bounds_for_item(last))
				else {
					return;
				};
				let available = scroll.bounds().size.width
					+ gpui::px(if arrows { 2. * ARROW_WIDTH } else { 0. });
				let overflow = end.right() - first.left() > available;
				let endpoints_changed = back != (scroll.offset().x < gpui::px(-0.5))
					|| next != (scroll.offset().x + scroll.max_offset().x > gpui::px(0.5));

				if arrows != overflow || (arrows && endpoints_changed) {
					group.update(cx, |s, _| s.arrows = overflow);

					w.request_animation_frame();
				}
			})
			.id(SharedString::from(format!("reset-cards-{account}")))
			.role(Role::Group)
			.aria_label("Reset cards")
	}
}

#[derive(Default)]
struct State {
	scroll: ScrollHandle,
	motion: Option<ui_scroll::Motion>,
	arrows: bool,
	focused: Option<ResetCardDescriptorDto>,
}
impl State {
	fn advance(&mut self, now: Instant, window: &mut Window, cx: &mut Context<Self>) {
		if let Some(motion) = &self.motion {
			let (x, moving) =
				if ui_scroll::enabled() { motion.sample(now) } else { (motion.to, false) };

			self.scroll.set_offset(gpui::point(
				gpui::px(x.clamp(-f32::from(self.scroll.max_offset().x).max(0.), 0.)),
				gpui::px(0.),
			));

			if moving {
				ui_motion::request_frame(window, cx);
			} else {
				self.motion = None;
			}
		}
	}

	fn move_by(&mut self, delta: f32, animate: bool, now: Instant) -> bool {
		let current = f32::from(self.scroll.offset().x);
		let maximum = f32::from(self.scroll.max_offset().x).max(0.);
		let target = (current + delta).clamp(-maximum, 0.);

		if current == target {
			return false;
		}
		if animate && ui_scroll::enabled() {
			ui_motion::begin_interaction();

			self.motion
				.get_or_insert_with(|| ui_scroll::Motion::new(current, now))
				.retarget(current, delta, maximum, now);
		} else {
			self.motion = None;

			self.scroll.set_offset(gpui::point(gpui::px(target), gpui::px(0.)));
		}

		true
	}
}

fn reveal_focused_card(
	scroll: &ScrollHandle,
	now: Instant,
	focused: Option<(ResetCardDescriptorDto, usize)>,
	s: &mut State,
) {
	if let Some((card, ix)) = focused
		&& s.focused != Some(card)
		&& let Some(b) = scroll.bounds_for_item(ix)
	{
		let offset = scroll.offset().x;
		let viewport = scroll.bounds();
		let delta = if b.left() + offset < viewport.left() {
			viewport.left() - b.left() - offset
		} else {
			(viewport.right() - b.right() - offset).min(gpui::px(0.))
		};

		s.move_by(delta.into(), false, now);
	}
}

fn page_button(
	previous: bool,
	enabled: bool,
	state: Entity<State>,
	owner: EntityId,
	palette: MenuPalette,
) -> impl IntoElement {
	let (id, label, symbol, sign) = if previous {
		("reset-cards-previous", "Previous reset cards", Symbol::Back, 1.)
	} else {
		("reset-cards-next", "Next reset cards", Symbol::Forward, -1.)
	};

	gpui::div()
		.id(id)
		.debug_selector(move || id.into())
		.role(Role::Button)
		.aria_label(label)
		.tab_index(0)
		.tab_stop(enabled)
		.w(gpui::px(ARROW_WIDTH))
		.h_full()
		.flex_none()
		.flex()
		.items_center()
		.justify_center()
		.rounded(gpui::px(5.))
		.text_color(palette.secondary)
		.opacity(if enabled { 1. } else { 0.4 })
		.when(enabled, |b| {
			b.cursor_pointer()
				.hover_hint(label)
				.hover(move |s| s.bg(palette.primary.opacity(0.08)))
				.active(move |s| s.bg(palette.primary.opacity(0.16)))
				.focus_visible(move |s| s.border_1().border_color(palette.accent))
				.on_click(move |_, _, cx| {
					let now = cx.background_executor().now();

					state.update(cx, |s, _| {
						let delta = sign * 0.8 * f32::from(s.scroll.bounds().size.width);

						s.move_by(delta, true, now);
					});

					cx.stop_propagation();
					cx.notify(owner);
				})
		})
		.child(workspace_symbols::icon_sized(symbol, 9.))
}

#[cfg(test)]
mod tests {
	use std::{cell::Cell, rc::Rc, time::Duration};

	use gpui::{Context, Render, ScrollDelta, ScrollEvent, ScrollSource, TouchPhase};

	use crate::{
		shell::reset_cards::menu_strip::{
			InteractiveElement, IntoElement, MenuPalette, ParentElement, ResetCardDescriptorDto,
			Strip, Styled, Window,
		},
		ui_frame::{self},
	};

	struct Fixture {
		width: f32,
		parent_wheel: Rc<Cell<usize>>,
	}
	impl Render for Fixture {
		fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
			let parent_wheel = self.parent_wheel.clone();
			let chips = (0..4)
				.map(|n| {
					(
						ResetCardDescriptorDto::new(n, 300 + n).unwrap(),
						true,
						gpui::div()
							.id(("chip", n as usize))
							.id(("card", n as usize))
							.flex_none()
							.debug_selector(move || format!("card-{n}"))
							.w(gpui::px(83.))
							.h(gpui::px(20.))
							.child(format!("Dec {}, 16:15", n + 3)),
					)
				})
				.collect();

			gpui::div()
				.id("parent")
				.w(gpui::px(self.width))
				.h(gpui::px(100.))
				.on_scroll(move |_, _, _| parent_wheel.update(|n| n + 1))
				.child(Strip {
					account: "fixture".into(),
					chips,
					palette: MenuPalette {
						primary: gpui::rgb(0xffffff),
						secondary: gpui::rgb(0xaaaaaa),
						date: gpui::rgb(0xd6b99a),
						accent: gpui::rgb(0x3388ff),
						warning: gpui::rgb(0xff8800),
					},
				})
		}
	}

	#[gpui::test]
	fn menu_strip_scrolls_four_dates_in_one_row_and_releases_the_wheel_at_the_edge(
		cx: &mut gpui::TestAppContext,
	) {
		let parent_wheel = Rc::new(Cell::new(0));
		let (view, w) =
			cx.add_window_view(|_, _| Fixture { width: 220., parent_wheel: parent_wheel.clone() });

		w.update(ui_frame::draw_current_frame);
		w.update(ui_frame::draw_frame);

		let viewport = w.debug_bounds("reset-card-viewport").unwrap();

		assert_eq!(viewport.size, gpui::size(gpui::px(188.), gpui::px(22.)));

		let first = w.debug_bounds("card-0").unwrap();

		assert_eq!(first.right() + gpui::px(4.), w.debug_bounds("card-1").unwrap().left());
		assert_eq!(first.top(), w.debug_bounds("card-3").unwrap().top());
		assert!(w.debug_bounds("card-3").unwrap().left() >= viewport.right());

		let scroll = |w: &mut gpui::VisualTestContext, horizontal, vertical| {
			w.simulate_event(ScrollEvent {
				position: viewport.center(),
				delta: ScrollDelta::Pixels(gpui::point(gpui::px(horizontal), gpui::px(vertical))),
				modifiers: Default::default(),
				touch_phase: TouchPhase::Moved,
				source: ScrollSource::Pointer,
			});
			w.update(ui_frame::draw_current_frame);
		};
		let next = w.debug_bounds("reset-cards-next").unwrap().center();

		w.simulate_click(next, Default::default());
		w.executor().advance_clock(Duration::from_millis(350));
		w.update(ui_frame::draw_frame);

		let page = first.left() - w.debug_bounds("card-0").unwrap().left();

		assert!((f32::from(page) - 0.8 * 188.).abs() <= 1., "page distance: {page:?}");

		scroll(w, -360., 0.);

		let end = w.debug_bounds("card-3").unwrap();

		assert!((end.right() - viewport.right()).abs() <= gpui::px(1.));
		assert_eq!(end.top(), first.top());
		assert_eq!(parent_wheel.get(), 0);

		scroll(w, 0., -20.);

		assert_eq!(parent_wheel.get(), 1);

		scroll(w, 0., 500.);

		assert_eq!(w.debug_bounds("card-0").unwrap(), first);
		assert_eq!(parent_wheel.get(), 1);

		// Keyboard traversal must reveal dates whose targets are outside the clip.
		w.update(|w, cx| w.blur(cx));

		for _ in 0..4 {
			w.update(|w, cx| w.focus_next(cx));
			w.update(ui_frame::draw_current_frame);
		}

		assert!(
			(w.debug_bounds("card-3").unwrap().right() - viewport.right()).abs() <= gpui::px(1.)
		);

		view.update(w, |v, cx| {
			v.width = 440.;

			cx.notify();
		});

		w.update(ui_frame::draw_current_frame);
		w.update(ui_frame::draw_frame);

		assert!(w.debug_bounds("reset-cards-next").is_none());
		assert!(
			w.debug_bounds("card-3").unwrap().right()
				<= w.debug_bounds("reset-card-viewport").unwrap().right()
		);

		scroll(w, 0., -30.);

		assert_eq!(parent_wheel.get(), 2);
	}
}
