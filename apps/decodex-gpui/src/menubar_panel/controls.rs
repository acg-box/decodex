//! Menu feedback animates the artwork inside a stationary accessible target.
use std::{
	mem,
	time::{Duration, Instant},
};

use Symbol::{AccountLogout, AccountSignIn, AccountSwitch, Close, Confirm, PowerOff, PowerOn};
use gpui::{Element, Interactivity, MouseButton, RenderOnce, Rgba, StyleRefinement};

use crate::{
	shell::{
		menubar_panel,
		menubar_panel::{
			AnyElement, App, Context, Div, FluentBuilder, FontWeight, InteractiveElement,
			IntoElement, ParentElement, SharedString, Stateful, StatefulInteractiveElement, Styled,
			Window, modal::Layer, workspace_symbols,
		},
		workspace_symbols::Symbol,
	},
	ui_feedback::Tone,
	ui_motion::{self, HoverHint as _, Tween},
	ui_theme::{self, HOVER_FILL},
};

#[derive(Clone, Copy)]
pub(super) enum Artwork {
	Symbol(Symbol, f32, Option<Rgba>),
	Notice(Tone, Rgba),
	#[cfg(test)]
	Swatch(Rgba),
}
impl Artwork {
	// Swift's compact account buttons brighten only their glyph. The header
	// and notice buttons use a press effect and their ordinary hover hint.
	fn interaction(self, hover: f32, press: f32) -> (f32, f32) {
		let (opacity, scale) = match self {
			Self::Symbol(PowerOn | PowerOff | AccountSignIn | AccountLogout | Confirm, ..) =>
				(0.85 + 0.15 * hover, 0.94),
			Self::Symbol(AccountSwitch, ..) | Self::Notice(..) => (1., 0.94),
			#[cfg(test)]
			Self::Swatch(_) => (1., 0.94),
			Self::Symbol(Close, ..) => (1., 0.9),
			Self::Symbol(..) => (0.9, 0.92),
		};

		(opacity * (1. - 0.3 * press), 1. - (1. - scale) * press)
	}

	pub(super) fn tint(self, color: Rgba) -> Self {
		match self {
			Self::Symbol(s, size, _) => Self::Symbol(s, size, Some(color)),
			Self::Notice(tone, _) => Self::Notice(tone, color),
			#[cfg(test)]
			Self::Swatch(_) => Self::Swatch(color),
		}
	}

	fn same_symbol(self, other: Self) -> bool {
		match (self, other) {
			(Self::Symbol(a, _, _), Self::Symbol(b, _, _)) => a as usize == b as usize,
			(Self::Notice(a, _), Self::Notice(b, _)) => a == b,
			#[cfg(test)]
			(Self::Swatch(_), Self::Swatch(_)) => true,
			_ => false,
		}
	}

	fn draw(self, scale: f32) -> AnyElement {
		match self {
			Self::Symbol(s, size, Some(color)) =>
				workspace_symbols::icon_with_color(s, size * scale, color).into_any_element(),
			Self::Symbol(s, size, None) => workspace_symbols::icon_sized(s, size * scale),
			#[cfg(test)]
			Self::Swatch(color) => gpui::div().size(gpui::px(12. * scale)).bg(color).into_any_element(),
			Self::Notice(tone, color) =>
				tone.icon().size(gpui::px(13. * scale)).text_color(color).into_any_element(),
		}
	}
}

impl IntoElement for Artwork {
	type Element = AnyElement;

	fn into_element(self) -> Self::Element {
		self.draw(1.)
	}
}

#[derive(IntoElement)]
pub(super) struct Button {
	base: Stateful<Div>,
	enabled: bool,
	pub(super) artwork: Option<Artwork>,
	link: Option<Rgba>,
}
impl Button {
	pub(super) fn new(base: Stateful<Div>, enabled: bool) -> Self {
		Self { base, enabled, artwork: None, link: None }
	}

	pub(super) fn link(mut self, color: Rgba) -> Self {
		self.link = Some(color);

		self
	}
}

impl RenderOnce for Button {
	fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
		let id = Element::id(&self.base).expect("menu buttons have stable identifiers");
		let state = window.use_keyed_state(id, cx, |_, _| State::new(self.artwork));
		let now = cx.background_executor().now();
		let (hover, press, replace, old, moving) = state.update(cx, |s, _| {
			s.retarget(self.enabled, self.artwork, now);

			(
				s.hover.sample(now),
				s.press.sample(now),
				s.replace.sample(now),
				s.previous,
				s.hover.moving(now) || s.press.moving(now) || s.replace.moving(now),
			)
		});

		if moving {
			ui_motion::request_frame(window, cx);
		}

		let mut button = self.base;

		if let Some(art) = self.artwork {
			let layer = |art: Artwork, opacity: f32| {
				let (ink, scale) = art.interaction(hover, press);

				gpui::div()
					.col_start(1)
					.row_start(1)
					.flex()
					.items_center()
					.justify_center()
					.opacity(opacity * ink)
					.child(art.draw(scale * (0.92 + 0.08 * opacity)))
			};

			button = button.child(
				gpui::div()
					.grid()
					.grid_cols(1)
					.children(old.map(|art| layer(art, 1. - replace)))
					.child(layer(art, replace)),
			);
		}

		if !self.enabled {
			return button;
		}

		let hover_state = state.clone();
		let down = state.clone();
		let up = state.clone();
		let outside = state.clone();
		let key_down = state.clone();

		button
			.when(self.artwork.is_none() && hover > 0., |b| {
				if let Some(color) = self.link {
					b.underline().text_decoration_color(color.opacity(hover))
				} else {
					b.relative().child(
						gpui::div()
							.absolute()
							.inset_0()
							.rounded(gpui::px(5.))
							.bg(ui_theme::rgba(HOVER_FILL).opacity(hover)),
					)
				}
			})
			.when(self.artwork.is_none() && press > 0., |b| b.opacity(1. - 0.30 * press))
			.on_hover(move |hover, _, cx| {
				if hover_state.read(cx).hovered != *hover {
					ui_motion::begin_interaction();

					hover_state.update(cx, |s, cx| {
						s.hovered = *hover;

						if !*hover {
							s.pressed = false;
						}

						cx.notify();
					});
				}
			})
			.on_key_down(move |e, _, cx| {
				if !e.keystroke.modifiers.modified()
					&& ["space", "enter"].contains(&e.keystroke.key.as_str())
					&& !e.is_held
				{
					key_down.update(cx, |s, cx| s.set_pressed(true, cx));
				}
			})
			.capture_key_up(move |_, _, cx| {
				if state.read(cx).pressed {
					state.update(cx, |s, cx| s.set_pressed(false, cx));
				}
			})
			.on_mouse_down(MouseButton::Left, move |_, _, cx| {
				down.update(cx, |s, cx| s.set_pressed(true, cx));
			})
			.capture_any_mouse_up(move |event, _, cx| {
				// A successful click consumes the bubble phase.
				if event.button == MouseButton::Left && up.read(cx).pressed {
					up.update(cx, |s, cx| s.set_pressed(false, cx));
				}
			})
			.on_mouse_up_out(MouseButton::Left, move |_, _, cx| {
				if outside.read(cx).pressed {
					outside.update(cx, |s, cx| s.set_pressed(false, cx));
				}
			})
	}
}

impl Styled for Button {
	fn style(&mut self) -> &mut StyleRefinement {
		self.base.style()
	}
}

impl InteractiveElement for Button {
	fn interactivity(&mut self) -> &mut Interactivity {
		self.base.interactivity()
	}
}

impl StatefulInteractiveElement for Button {}

impl ParentElement for Button {
	fn extend(&mut self, children: impl IntoIterator<Item = AnyElement>) {
		self.base.extend(children);
	}
}

struct State {
	hovered: bool,
	pressed: bool,
	hover: Tween,
	press: Tween,
	symbol: Option<Artwork>,
	previous: Option<Artwork>,
	replace: Tween,
}
impl State {
	fn new(symbol: Option<Artwork>) -> Self {
		Self {
			hovered: false,
			pressed: false,
			hover: Tween::panel_width(0.).duration(Duration::from_millis(160)),
			press: Tween::new(0.).duration(Duration::from_millis(80)),
			symbol,
			previous: None,
			replace: Tween::new(1.),
		}
	}

	fn retarget(&mut self, enabled: bool, artwork: Option<Artwork>, now: Instant) {
		if !enabled {
			self.hovered = false;
			self.pressed = false;
		}

		self.hover.target(f32::from(self.hovered), now);
		self.press.target(f32::from(self.pressed), now);

		if let (Some(last), Some(next)) = (self.symbol, artwork)
			&& !last.same_symbol(next)
		{
			self.previous = Some(last);
			self.replace = Tween::panel_width(0.).duration(Duration::from_millis(160));
		}

		self.symbol = artwork;

		self.replace.target(1., now);

		if !self.replace.moving(now) {
			self.previous = None;
		}
	}

	fn set_pressed(&mut self, pressed: bool, cx: &mut Context<Self>) {
		if self.pressed != pressed {
			ui_motion::begin_interaction();

			self.pressed = pressed;

			cx.notify();
		}
	}
}

#[derive(IntoElement)]
struct Identity {
	name: SharedString,
	reveal_email: bool,
	expanded: bool,
}
impl RenderOnce for Identity {
	fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
		let state = window.use_keyed_state("menu-identity-text", cx, |_, _| IdentityState {
			current: self.name.clone(),
			outgoing: None,
			arrival: Tween::new(1.),
		});
		let now = cx.background_executor().now();
		let (old, opacity, moving) = state.update(cx, |s, _| {
			s.show(self.name.clone(), self.reveal_email, now);

			(s.outgoing.clone(), s.arrival.sample(now), s.arrival.moving(now))
		});

		if moving {
			ui_motion::request_frame(window, cx);
		}

		let text = |name| {
			menubar_panel::label(name, 12.4).font_weight(FontWeight::SEMIBOLD).min_w_0().truncate()
		};

		gpui::div()
			.id("menu-account-identity")
			.status_hint(if self.expanded {
				"Hide activity and reset cards"
			} else {
				"Show activity and reset cards"
			})
			.relative()
			.min_w_0()
			.overflow_hidden()
			.children(old.map(|old| {
				Layer::underlay(
					"menu-previous-identity",
					true,
					text(old).absolute().inset_0().opacity(1. - opacity),
				)
			}))
			.child(text(self.name).opacity(opacity))
	}
}

struct IdentityState {
	current: SharedString,
	outgoing: Option<SharedString>,
	arrival: Tween,
}
impl IdentityState {
	fn show(&mut self, name: SharedString, reveal_email: bool, now: Instant) {
		if !reveal_email {
			self.outgoing = None;
		}
		if self.current != name {
			ui_motion::begin_interaction();

			let previous = mem::replace(&mut self.current, name);

			self.outgoing = reveal_email.then_some(previous);
			self.arrival = Tween::panel_width(0.).duration(Duration::from_millis(200));
		}

		self.arrival.target(1., now);

		if !self.arrival.moving(now) {
			self.outgoing = None;
		}
	}
}

pub(super) fn identity(name: String, reveal_email: bool, expanded: bool) -> impl IntoElement {
	Identity { name: name.into(), reveal_email, expanded }
}

#[cfg(test)]
mod tests {
	use std::{cell::Cell, rc::Rc};

	use gpui::{AppContext as _, FocusHandle, Render};

	use crate::{
		shell::{
			menubar_panel,
			menubar_panel::controls::{
				Artwork, Context, Duration, IdentityState, InteractiveElement, IntoElement,
				MouseButton, ParentElement, StyleRefinement, Styled, Tween, Window,
			},
		},
		ui_frame,
	};

	struct ControlFixture {
		row: Rc<Cell<usize>>,
		icon: Rc<Cell<usize>>,
		focus: FocusHandle,
	}
	impl Render for ControlFixture {
		fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
			let row = self.row.clone();
			let icon = self.icon.clone();
			let target = menubar_panel::action(
				"child",
				"Account action",
				true,
				Artwork::Swatch(gpui::rgb(0x00ff00)),
				move |_, _| icon.update(|n| n + 1),
			)
			.debug_selector(|| "child".into());

			menubar_panel::click_target(
				gpui::div()
					.id("row")
					.debug_selector(|| "row".into())
					.w(gpui::px(160.))
					.h(gpui::px(38.))
					.flex()
					.items_center()
					.bg(gpui::rgb(0x000088))
					.child(gpui::div().flex_1())
					.child(target),
				"Activity",
				true,
				move |_, _| row.update(|n| n + 1),
			)
			.track_focus(&self.focus)
		}
	}

	#[gpui::test]
	fn disclosure_and_nested_icon_paint_only_the_activated_control(cx: &mut gpui::TestAppContext) {
		let row = Rc::new(Cell::new(0));
		let icon = Rc::new(Cell::new(0));
		let (view, w) = cx.add_window_view(|_, cx| ControlFixture {
			row: row.clone(),
			icon: icon.clone(),
			focus: cx.focus_handle(),
		});
		let settle = |w: &mut gpui::VisualTestContext| {
			w.update(ui_frame::draw_current_frame);
			w.executor().advance_clock(Duration::from_millis(170));
			w.update(ui_frame::draw_frame);
		};
		let ink = |w: &mut gpui::VisualTestContext| {
			w.update(|w, _| {
				let mut glyph = Vec::new();
				let mut surfaces = Vec::new();

				for q in w.painted_quads() {
					let Some(color) = q.background.as_solid() else { continue };

					if color.a <= 0. {
						continue;
					}
					if (color.h - 1. / 3.).abs() < 0.001 && color.s > 0.99 {
						glyph.push(color.a);
					} else {
						surfaces.push((q.bounds, color));
					}
				}

				(surfaces, glyph)
			})
		};

		w.update(ui_frame::draw_current_frame);

		let bounds = w.debug_bounds("row").unwrap();
		let child = w.debug_bounds("child").unwrap().center();
		let (rest, resting_icon) = ink(w);

		assert_eq!(resting_icon, vec![1.]);

		for pointer in [bounds.center(), child] {
			w.simulate_mouse_move(pointer, None, Default::default());

			settle(w);

			assert_eq!(ink(w).0, rest, "hover paints no extra surface");

			w.simulate_mouse_down(pointer, MouseButton::Left, Default::default());

			settle(w);

			let (surfaces, glyph) = ink(w);

			assert_eq!(surfaces, rest, "press must not wash out the row");

			let expected = if pointer == child { 0.7 } else { 1. };

			assert_eq!(glyph.len(), 1);
			assert!(glyph.iter().all(|alpha| (alpha - expected).abs() < 0.001));

			w.simulate_mouse_up(pointer, MouseButton::Left, Default::default());

			settle(w);
		}

		assert_eq!((row.get(), icon.get()), (1, 1));

		let focus = view.read_with(w, |v, _| v.focus.clone());

		w.update(|w, cx| w.focus(&focus, cx));
		w.update(ui_frame::draw_current_frame);
		w.simulate_keystrokes("space");
		w.simulate_event(gpui::KeyUpEvent { keystroke: gpui::Keystroke::parse("space").unwrap() });
		w.update(ui_frame::draw_current_frame);

		assert!(w.update(|w, _| w.last_input_was_keyboard() && focus.is_focused(w)));
		assert_eq!(w.debug_bounds("row"), Some(bounds));
		assert_eq!(ink(w).0, rest, "keyboard focus never fills the row with a highlight");
		assert_eq!((row.get(), icon.get()), (2, 1));
	}

	#[gpui::test]
	fn hover_and_press_feedback_stays_with_its_row(cx: &mut gpui::TestAppContext) {
		struct Row {
			selector: &'static str,
			color: gpui::Rgba,
			renders: Rc<Cell<usize>>,
		}

		impl Render for Row {
			fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
				self.renders.update(|count| count + 1);

				let selector = self.selector;

				gpui::div().child(
					menubar_panel::action(
						"account-action",
						"Account action",
						true,
						Artwork::Swatch(self.color),
						|_, _| {},
					)
					.debug_selector(move || selector.into()),
				)
			}
		}

		struct Menu([gpui::Entity<Row>; 2]);

		impl Render for Menu {
			fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
				gpui::div().flex().flex_col().children(self.0.iter().map(|row| {
					row.clone()
						.cached(StyleRefinement::default().w(gpui::px(160.)).h(gpui::px(24.)))
				}))
			}
		}

		let clicked = Rc::new(Cell::new(0));
		let sibling = Rc::new(Cell::new(0));
		let (_, visual) = cx.add_window_view(|_, cx| {
			Menu([
				cx.new(|_| Row {
					selector: "first-account-action",
					color: gpui::rgb(0x00ff00),
					renders: clicked.clone(),
				}),
				cx.new(|_| Row {
					selector: "second-account-action",
					color: gpui::rgb(0xff0000),
					renders: sibling.clone(),
				}),
			])
		});
		let settle = |visual: &mut gpui::VisualTestContext| {
			visual.update(ui_frame::draw_current_frame);
			visual.executor().advance_clock(Duration::from_millis(170));
			visual.update(ui_frame::draw_frame);
		};

		settle(visual);

		visual.simulate_mouse_move(
			gpui::point(gpui::px(80.), gpui::px(12.)),
			None,
			Default::default(),
		);

		settle(visual);

		let target = visual.debug_bounds("first-account-action").unwrap().center();
		let resting_renders = (clicked.get(), sibling.get());

		visual.simulate_mouse_move(target, None, Default::default());

		settle(visual);

		assert!(clicked.get() > resting_renders.0);
		assert_eq!(sibling.get(), resting_renders.1, "only the hovered row needs to draw");

		visual.simulate_mouse_down(target, MouseButton::Left, Default::default());
		visual.update(ui_frame::draw_current_frame);

		let sibling_after_down = sibling.get();

		visual.executor().advance_clock(Duration::from_millis(90));
		visual.update(ui_frame::draw_frame);

		assert_eq!(
			sibling.get(),
			sibling_after_down,
			"the press animation leaves the other row cached"
		);

		visual.update(|window, _| {
			let swatches: Vec<_> = window
				.painted_quads()
				.into_iter()
				.filter_map(|quad| quad.background.as_solid())
				.filter(|color| color.s > 0.99)
				.collect();

			assert!(swatches.iter().any(|color| (color.h - 1. / 3.).abs() < 0.001 && (color.a - 0.7).abs() < 0.001));
			assert!(swatches.iter().any(|color| color.h.abs() < 0.001 && color.a == 1.));
		});
	}

	#[gpui::test]
	fn a_text_link_paints_hover_and_press_inside_the_same_target(cx: &mut gpui::TestAppContext) {
		struct Fixture;

		impl Render for Fixture {
			fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
				menubar_panel::accessible(
					gpui::div()
						.id("link")
						.debug_selector(|| "menu-test-link".into())
						.w(gpui::px(88.))
						.h(gpui::px(24.))
						.bg(gpui::rgb(0x008800))
						.child("Copy link"),
					"Copy link",
					true,
					|_, _| {},
				)
				.link(gpui::rgb(0x2299ff))
			}
		}

		let (_, visual) = cx.add_window_view(|_, _| Fixture);

		visual.update(ui_frame::draw_current_frame);

		let bounds = visual.debug_bounds("menu-test-link").unwrap();
		let alpha = |window: &Window| {
			window
				.painted_quads()
				.into_iter()
				.filter_map(|q| q.background.as_solid())
				.find(|c| (c.h - 1. / 3.).abs() < 0.001 && c.s > 0.99)
				.unwrap()
				.a
		};

		assert_eq!(visual.update(|w, _| alpha(w)), 1.);

		visual.simulate_mouse_move(bounds.center(), None, Default::default());
		visual.update(ui_frame::draw_current_frame);
		visual.executor().advance_clock(Duration::from_millis(170));
		visual.update(ui_frame::draw_frame);

		assert!(!visual.update(|w, _| w.painted_underlines().is_empty()));

		visual.simulate_mouse_down(bounds.center(), MouseButton::Left, Default::default());
		visual.update(ui_frame::draw_current_frame);
		visual.executor().advance_clock(Duration::from_millis(40));
		visual.update(ui_frame::draw_frame);

		let middle = visual.update(|w, _| alpha(w));

		assert!(middle > 0.70 && middle < 1., "pressed opacity {middle}");

		visual.executor().advance_clock(Duration::from_millis(45));
		visual.update(ui_frame::draw_frame);

		assert!((visual.update(|w, _| alpha(w)) - 0.7).abs() < 0.001);
		assert_eq!(visual.debug_bounds("menu-test-link"), Some(bounds));

		visual.simulate_mouse_up(bounds.center(), MouseButton::Left, Default::default());
		visual.update(ui_frame::draw_current_frame);
		visual.executor().advance_clock(Duration::from_millis(90));
		visual.update(ui_frame::draw_frame);

		assert_eq!(visual.update(|w, _| alpha(w)), 1.);
	}

	#[test]
	fn hiding_an_email_drops_it_even_during_an_unfinished_name_change() {
		let now = std::time::Instant::now();
		let mut state =
			IdentityState { current: "Personal".into(), outgoing: None, arrival: Tween::new(1.) };

		state.show("private@example.invalid".into(), true, now);
		state.show("work@example.invalid".into(), true, now + Duration::from_millis(70));

		assert_eq!(state.outgoing.as_deref(), Some("private@example.invalid"));

		state.show("Personal".into(), false, now + Duration::from_millis(95));

		assert_eq!(state.current.as_ref(), "Personal");
		assert!(state.outgoing.is_none());

		let middle = now + Duration::from_millis(195);

		assert!(state.arrival.sample(middle) > 0. && state.arrival.sample(middle) < 1.);
		assert_eq!(state.arrival.sample(now + Duration::from_millis(295)), 1.);
	}
}
