//! Keep the label fixed. Page by whole cards only when the dates do not fit together.
use std::{cell::Cell, rc::Rc, time::Instant};

use gpui::{
	Anchor, App, Context, Div, Entity, EntityId, IntoElement, MouseButton, MouseDownEvent, Pixels,
	RenderOnce, Role, ScrollDelta, ScrollEvent, ScrollHandle, SharedString, Stateful, TouchPhase,
	Window,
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
	ui_motion::{self, HintArea, HoverHint as _},
	ui_scroll,
	ui_theme::{self, TEXT, typography},
};
use decodex_protocol::ResetCardDescriptorDto;

const ARROW_WIDTH: f32 = 16.;

pub(super) struct Chip {
	pub card: ResetCardDescriptorDto,
	pub enabled: bool,
	pub confirmation: Option<String>,
	pub content: Stateful<Div>,
}

#[derive(IntoElement)]
pub(super) struct Strip {
	pub account: SharedString,
	pub chips: Vec<Chip>,
	pub progress: Option<usize>,
	pub palette: MenuPalette,
	pub hint_area: Option<HintArea>,
}
impl RenderOnce for Strip {
	fn render(self, w: &mut Window, cx: &mut App) -> impl IntoElement {
		let account = self.account;
		let palette = self.palette;
		let state = w.use_keyed_state((account.clone(), 0), cx, |_, _| State::default());
		let scroll = state.read(cx).scroll.clone();
		let now = cx.background_executor().now();

		state.update(cx, |s, cx| s.advance(now, w, cx));

		let owner = w.current_view();
		let count = self.chips.len();
		let arrows = count > 1 && state.read(cx).arrows;
		let can_choose = self.chips.iter().any(|chip| chip.enabled);
		let gap = gpui::px(4. * count.saturating_sub(1) as f32);
		let natural = Rc::new(Cell::new(gap));
		let mut focused = None;
		let mut confirmation = None;
		let mut viewport = viewport(&state, count, owner, cx);

		for (ix, chip) in self.chips.into_iter().enumerate() {
			let Chip { card, enabled, content, .. } = chip;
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
				focused = Some((card, ix));
				confirmation = chip.confirmation;
			}

			let measured = natural.clone();
			let slot = gpui::div()
				.flex_none()
				.flex()
				.items_center()
				.justify_center()
				.when(arrows, |v| v.w_full())
				.child(content.when(enabled, |b| b.track_focus(&focus)))
				.on_children_prepainted(move |children, _, _| {
					if let Some(bounds) = children.first() {
						measured.set(measured.get() + bounds.size.width);
					}
				});

			viewport = viewport.child(slot);
		}

		state.update(cx, |s, _| s.follow_focus(focused, now));

		let back = scroll.offset().x < gpui::px(-0.5);
		let next = scroll.offset().x + scroll.max_offset().x > gpui::px(0.5);
		let group = state.clone();

		gpui::div()
			.w_full()
			.min_w_0()
			.h(typography::control_height(22.))
			.flex_none()
			.flex()
			.items_center()
			.child(
				super::card_label(true)
					.mr(gpui::px(4.))
					.flex_none()
					.whitespace_nowrap()
					.child("Reset")
					.id("reset-card-symbol")
					.debug_selector(|| "reset-card-symbol".into())
					.text_color(palette.secondary)
					.when(can_choose, |label| {
						label.status_hint_in(
							"Choose a card by its expiry date to reset this account’s limits.",
							self.hint_area.as_ref(),
						)
					}),
			)
			.children(confirmation.filter(|_| w.last_input_was_keyboard()).map(keyboard_target))
			.children(arrows.then(|| {
				page_button(true, back, state.clone(), owner, palette, self.hint_area.as_ref())
			}))
			.child(viewport)
			.children(arrows.then(|| {
				page_button(false, next, state.clone(), owner, palette, self.hint_area.as_ref())
			}))
			.on_children_prepainted(move |_, w, cx| {
				if focused.is_some() && w.last_input_was_keyboard() {
					w.request_autoscroll(scroll.bounds());
				}

				// Measure the dates without the pager so its own width cannot cause overflow.
				let buttons = if arrows { 2. * ARROW_WIDTH } else { 0. };
				let available = scroll.bounds().size.width + gpui::px(buttons);
				let overflow = count > 1 && natural.get() > available;
				let endpoints_changed = back != (scroll.offset().x < gpui::px(-0.5))
					|| next != (scroll.offset().x + scroll.max_offset().x > gpui::px(0.5));
				let changed = group.update(cx, |s, _| s.fit(overflow, self.progress, now));

				if changed || (arrows && endpoints_changed) {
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
	progress: Option<usize>,
	focused: Option<ResetCardDescriptorDto>,
}
impl State {
	fn fit(&mut self, arrows: bool, progress: Option<usize>, now: Instant) -> bool {
		if self.arrows != arrows {
			self.arrows = arrows;
			self.progress = None;

			return true;
		}
		if self.progress == progress {
			return false;
		}

		// Wait for the paged layout before revealing an in-flight reset or its receipt.
		// Reveal it only once so the user can still browse other dates.
		self.progress = progress;

		arrows && self.focused.is_none() && progress.is_some_and(|ix| self.reveal(ix, None, now))
	}

	fn follow_focus(&mut self, focused: Option<(ResetCardDescriptorDto, usize)>, now: Instant) {
		if let Some((card, ix)) = focused
			&& self.focused != Some(card)
		{
			self.reveal(ix, None, now);
		}

		self.focused = focused.map(|(card, _)| card);
	}

	fn interrupt(&mut self, event: &MouseDownEvent, count: usize, now: Instant) -> bool {
		// Show the full expiry before a click can arm or confirm a clipped card.
		if self.motion.take().is_some() {
			self.page(0., now);

			return true;
		}

		event.button == MouseButton::Left
			&& (0..count).any(|ix| self.reveal(ix, Some(event.position.x), now))
	}

	fn wheel(&mut self, e: &ScrollEvent, now: Instant) -> bool {
		if !self.arrows {
			return false;
		}

		let d = e.delta.pixel_delta(gpui::px(12.));
		let delta = if d.x.abs() > d.y.abs() { d.x } else { d.y };

		if matches!(e.delta, ScrollDelta::Lines(_)) && delta != gpui::px(0.) {
			return self.page(f32::from(delta).signum(), now);
		}

		let moved = self.move_by(delta.into(), false, now);

		if matches!(e.touch_phase, TouchPhase::Ended) {
			return self.page(0., now) || moved;
		}

		moved
	}

	fn page(&mut self, direction: f32, now: Instant) -> bool {
		let width = f32::from(self.scroll.bounds().size.width).max(1.);
		let current = f32::from(self.scroll.offset().x);
		let base = self.motion.take().map_or(current, |motion| motion.to);
		let target = ((base / width).round() + direction) * width;

		self.move_by(target - current, true, now)
	}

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

	fn reveal(&mut self, ix: usize, pointer: Option<Pixels>, now: Instant) -> bool {
		let Some(b) = self.scroll.bounds_for_item(ix) else { return false };
		let offset = self.scroll.offset().x;
		let viewport = self.scroll.bounds();
		let left = b.left() + offset;
		let right = b.right() + offset;

		if pointer.is_some_and(|x| x < left || x > right) {
			return false;
		}

		let delta = if left < viewport.left() || b.size.width > viewport.size.width {
			viewport.left() - left
		} else {
			(viewport.right() - right).min(gpui::px(0.))
		};

		delta.abs() > gpui::px(0.5) && self.move_by(delta.into(), false, now)
	}
}

/// The account name may be above the viewport when keyboard focus reaches the card.
fn keyboard_target(text: String) -> impl IntoElement {
	let hint = ui_theme::menu_outline(gpui::div())
		.debug_selector(|| "reset-confirmation-target".into())
		.max_w(gpui::px(246.))
		.px(gpui::px(8.))
		.py(gpui::px(5.))
		.bg(ui_theme::popover_surface())
		.text_color(ui_theme::rgb(TEXT))
		.text_size(typography::text_size(10.5))
		.line_height(typography::text_size(14.))
		.shadow_md()
		.child(text);

	gpui::div().absolute().top_0().left_0().child(gpui::deferred(
		gpui::anchored()
			.anchor(Anchor::BottomLeft)
			.offset(gpui::point(gpui::px(0.), gpui::px(-4.)))
			.snap_to_window_with_margin(gpui::px(12.))
			.child(hint),
	))
}

fn viewport(state: &Entity<State>, count: usize, owner: EntityId, cx: &App) -> Stateful<Div> {
	let wheel = state.clone();
	let stop = state.clone();
	let layout = state.read(cx);

	gpui::div()
		.id("reset-card-viewport")
		.debug_selector(|| "reset-card-viewport".into())
		.min_w_0()
		.flex_1()
		.h_full()
		.flex()
		.items_center()
		.when(!layout.arrows, |v| v.gap(gpui::px(4.)))
		.overflow_hidden()
		.track_scroll(&layout.scroll)
		.capture_any_mouse_down(move |e, _, cx| {
			if stop.update(cx, |s, cx| s.interrupt(e, count, cx.background_executor().now())) {
				cx.stop_propagation();
				cx.notify(owner);
			}
		})
		.on_scroll(move |e, _, cx| {
			let now = cx.background_executor().now();

			if wheel.update(cx, |s, _| s.wheel(e, now)) {
				cx.stop_propagation();
				cx.notify(owner);
			}
		})
}

fn page_button(
	previous: bool,
	enabled: bool,
	state: Entity<State>,
	owner: EntityId,
	palette: MenuPalette,
	hint_area: Option<&HintArea>,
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
				.status_hint_in(label, hint_area)
				.hover(move |s| s.bg(palette.primary.opacity(0.08)))
				.active(move |s| s.bg(palette.primary.opacity(0.16)))
				.focus_visible(move |s| s.border_1().border_color(palette.accent))
				.on_click(move |_, _, cx| {
					let now = cx.background_executor().now();

					state.update(cx, |s, _| {
						s.page(sign, now);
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

	use gpui::{
		Context, Render, ScrollDelta, ScrollEvent, ScrollSource, StatefulInteractiveElement as _,
		TouchPhase,
	};

	use crate::{
		shell::reset_cards::menu_strip::{
			InteractiveElement, IntoElement, MenuPalette, ParentElement, ResetCardDescriptorDto,
			Strip, Styled, Window,
		},
		ui_frame::{self},
	};

	struct Fixture {
		width: f32,
		count: i64,
		progress: Option<usize>,
		parent_wheel: Rc<Cell<usize>>,
		clicks: Rc<Cell<usize>>,
	}
	impl Render for Fixture {
		fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
			let parent_wheel = self.parent_wheel.clone();
			let chips = (0..self.count)
				.map(|n| {
					let clicks = self.clicks.clone();

					super::Chip {
						card: ResetCardDescriptorDto::new(n, 300 + n).unwrap(),
						enabled: true,
						confirmation: None,
						content: gpui::div()
							.id(("card", n as usize))
							.flex_none()
							.debug_selector(move || format!("card-{n}"))
							.w(gpui::px(83.))
							.h(gpui::px(20.))
							.on_click(move |_, _, _| clicks.update(|count| count + 1))
							.child(format!("Dec {}, 16:15", n + 3)),
					}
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
					progress: self.progress,
					hint_area: None,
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
	fn the_leading_icon_stays_in_place_across_card_counts_and_widths(
		cx: &mut gpui::TestAppContext,
	) {
		let (view, w) = cx.add_window_view(|_, _| Fixture {
			width: 230.,
			count: 1,
			progress: None,
			parent_wheel: Rc::default(),
			clicks: Rc::default(),
		});

		w.update(ui_frame::draw_current_frame);
		w.update(ui_frame::draw_frame);

		let icon = w.debug_bounds("reset-card-icon").unwrap();
		let origin = w.debug_bounds("card-0").unwrap();

		for (width, count, last) in [
			(230., 2, Some("card-1")),
			(188., 4, None),
			(440., 4, Some("card-3")),
			(230., 1, Some("card-0")),
		] {
			view.update(w, |v, cx| {
				v.count = count;
				v.width = width;

				cx.notify();
			});

			w.update(ui_frame::draw_current_frame);
			w.update(ui_frame::draw_frame);
			w.update(ui_frame::draw_frame);

			let viewport = w.debug_bounds("reset-card-viewport").unwrap();
			let first = w.debug_bounds("card-0").unwrap();

			assert_eq!(w.debug_bounds("reset-card-icon"), Some(icon), "{count} cards at {width}");
			assert_eq!(w.debug_bounds("reset-cards-next").is_none(), last.is_some());
			assert_eq!(first.intersect(&viewport), first);

			if let Some(last) = last {
				assert_eq!(first, origin);

				let last = w.debug_bounds(last).unwrap();

				assert_eq!(last.intersect(&viewport), last);
			}
		}
	}

	#[gpui::test]
	fn reopening_reveals_the_active_card_once_and_still_allows_paging(
		cx: &mut gpui::TestAppContext,
	) {
		let (_view, w) = cx.add_window_view(|_, _| Fixture {
			width: 188.,
			count: 4,
			progress: Some(2),
			parent_wheel: Rc::default(),
			clicks: Rc::default(),
		});

		w.update(ui_frame::draw_current_frame);
		w.update(ui_frame::draw_frame);
		w.update(ui_frame::draw_frame);

		let viewport = w.debug_bounds("reset-card-viewport").unwrap();
		let active = w.debug_bounds("card-2").unwrap();
		let previous = w.debug_bounds("reset-cards-previous").unwrap();

		assert_eq!(active.intersect(&viewport), active);

		w.simulate_click(previous.center(), Default::default());
		w.executor().advance_clock(Duration::from_millis(350));
		w.update(ui_frame::draw_frame);
		w.update(ui_frame::draw_frame);

		assert_eq!(w.debug_bounds("card-1"), Some(active));
	}

	#[gpui::test]
	fn clicking_a_clipped_date_only_reveals_the_card(cx: &mut gpui::TestAppContext) {
		let clicks = Rc::new(Cell::new(0));
		let (_view, w) = cx.add_window_view(|_, _| Fixture {
			width: 188.,
			count: 4,
			progress: None,
			parent_wheel: Rc::default(),
			clicks: clicks.clone(),
		});

		w.update(ui_frame::draw_current_frame);
		w.update(ui_frame::draw_frame);

		let viewport = w.debug_bounds("reset-card-viewport").unwrap();

		for (name, direction) in [("card-1", -0.5), ("card-0", 0.5)] {
			w.simulate_event(ScrollEvent {
				position: viewport.center(),
				delta: ScrollDelta::Pixels(gpui::point(
					viewport.size.width * direction,
					gpui::px(0.),
				)),
				touch_phase: TouchPhase::Moved,
				..Default::default()
			});
			w.update(ui_frame::draw_current_frame);

			let partial = w.debug_bounds(name).unwrap();
			let visible = partial.intersect(&viewport);

			assert!(visible.size.width > gpui::px(0.) && visible.size.width < partial.size.width);

			w.simulate_click(visible.center(), Default::default());
			w.update(ui_frame::draw_current_frame);

			assert_eq!(clicks.get(), 0);

			let full = w.debug_bounds(name).unwrap();

			assert_eq!(full.intersect(&viewport), full);

			w.simulate_click(full.center(), Default::default());

			assert_eq!(clicks.replace(0), 1);
		}
	}

	#[gpui::test]
	fn a_trackpad_release_and_repeated_page_clicks_settle_on_whole_cards(
		cx: &mut gpui::TestAppContext,
	) {
		let (_view, w) = cx.add_window_view(|_, _| Fixture {
			width: 220.,
			count: 4,
			progress: None,
			parent_wheel: Rc::default(),
			clicks: Rc::default(),
		});

		w.update(ui_frame::draw_current_frame);
		w.update(ui_frame::draw_frame);

		let slot = w.debug_bounds("card-0").unwrap();
		let viewport = w.debug_bounds("reset-card-viewport").unwrap();
		let next = w.debug_bounds("reset-cards-next").unwrap().center();

		for (phase, distance) in [(TouchPhase::Moved, -0.65), (TouchPhase::Ended, 0.)] {
			w.simulate_event(ScrollEvent {
				position: viewport.center(),
				delta: ScrollDelta::Pixels(gpui::point(
					viewport.size.width * distance,
					gpui::px(0.),
				)),
				touch_phase: phase,
				..Default::default()
			});
			w.update(ui_frame::draw_current_frame);
		}

		w.executor().advance_clock(Duration::from_millis(350));
		w.update(ui_frame::draw_frame);

		assert_eq!(w.debug_bounds("card-1"), Some(slot));

		for _ in 0..2 {
			w.simulate_click(next, Default::default());
			w.executor().advance_clock(Duration::from_millis(45));
			w.update(ui_frame::draw_frame);
		}

		w.executor().advance_clock(Duration::from_millis(350));
		w.update(ui_frame::draw_frame);

		assert_eq!(w.debug_bounds("card-3"), Some(slot));
	}

	#[gpui::test]
	fn menu_strip_scrolls_four_dates_in_one_row_and_releases_the_wheel_at_the_edge(
		cx: &mut gpui::TestAppContext,
	) {
		let parent_wheel = Rc::new(Cell::new(0));
		let (view, w) = cx.add_window_view(|_, _| Fixture {
			width: 220.,
			count: 4,
			progress: None,
			parent_wheel: parent_wheel.clone(),
			clicks: Rc::default(),
		});

		w.update(ui_frame::draw_current_frame);
		w.update(ui_frame::draw_frame);

		let viewport = w.debug_bounds("reset-card-viewport").unwrap();
		let label = w.debug_bounds("reset-card-symbol").unwrap();

		assert_eq!(viewport.size.height, gpui::px(22.));
		assert!(label.right() < viewport.left());

		let first = w.debug_bounds("card-0").unwrap();

		assert_eq!(first.intersect(&viewport), first);
		assert!(w.debug_bounds("card-1").unwrap().left() >= viewport.right());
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

		assert_eq!(w.debug_bounds("card-1").unwrap(), first);
		assert_eq!(w.debug_bounds("reset-card-symbol").unwrap(), label);
		assert!(w.debug_bounds("card-0").unwrap().right() <= viewport.left());
		assert!(w.debug_bounds("card-2").unwrap().left() >= viewport.right());

		scroll(w, -700., 0.);

		let end = w.debug_bounds("card-3").unwrap();

		assert_eq!(end, first);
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

		assert_eq!(w.debug_bounds("card-3").unwrap(), first);

		view.update(w, |v, cx| {
			v.width = 440.;

			cx.notify();
		});

		w.update(ui_frame::draw_current_frame);
		w.update(ui_frame::draw_frame);

		assert!(w.debug_bounds("reset-cards-next").is_none());
		assert_eq!(
			w.debug_bounds("card-0").unwrap().right() + gpui::px(4.),
			w.debug_bounds("card-1").unwrap().left()
		);
		assert!(
			w.debug_bounds("card-3").unwrap().right()
				<= w.debug_bounds("reset-card-viewport").unwrap().right()
		);

		scroll(w, 0., -30.);

		assert_eq!(parent_wheel.get(), 2);
	}
}
