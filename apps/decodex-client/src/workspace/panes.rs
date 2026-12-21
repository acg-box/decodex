//! Allocate space for the conversation first. A pane floats when it cannot fit next to it.
use super::{RAIL, motion, settings};
use nsh_core::{
	Cursor,
	prelude::{
		Accessible, Interactive, KeyEvent, MouseButton, MouseEvent, ParentElement, PressEvent,
		Signal, Styled, View, global, px, rgba, view, window,
	},
};

const GUTTER: f32 = 8.;
const MIN_CHAT: f32 = 360.;

#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) enum Pane {
	Navigation,
	Collaboration,
	Dock,
}

#[derive(Clone, Copy, PartialEq)]
pub(super) struct Panels {
	pub left: f32,
	pub right: f32,
	pub bottom: f32,
	pub show_right: bool,
	pub show_bottom: bool,
	pub dock_expanded: bool,
	pub expanded: bool,
	pub dragging: Option<Pane>,
	pub focused: Option<Pane>,
}

impl Default for Panels {
	fn default() -> Self {
		let saved = settings::preference("DecodexPanelDefaults", None)
			.and_then(|s| s.parse::<u32>().ok())
			.unwrap_or(240 | (240 << 16));
		let width = ((saved & 65535) as f32).clamp(160., 480.);
		Self {
			left: width,
			right: width,
			bottom: ((saved >> 16) as f32).clamp(320., 640.),
			show_right: false,
			show_bottom: false,
			dock_expanded: false,
			expanded: false,
			dragging: None,
			focused: None,
		}
	}
}

impl Panels {
	pub(super) fn narrow(self, width: f32) -> bool {
		width < MIN_CHAT + 3. * GUTTER + self.left
	}

	pub(super) fn right_slot(self, width: f32, expanded: bool) -> f32 {
		let left = if expanded { self.left } else { RAIL };
		if self.show_right && width >= left + 4. * GUTTER + MIN_CHAT + self.right {
			self.right + GUTTER
		} else {
			0.
		}
	}

	pub(super) fn duration(self) -> f32 {
		if self.dragging.is_some() { 0. } else { motion() }
	}

	fn resize(&mut self, x: f32, y: f32, w: f32, _h: f32) {
		match self.dragging {
			Some(Pane::Navigation) => self.left = (x - 4.).clamp(160., 480.),
			Some(Pane::Collaboration) => self.right = (w - x - 4.).clamp(160., 480.),
			Some(Pane::Dock) => self.bottom = (y - 40.).clamp(120., 640.),
			None => {},
		}
	}
}

pub(super) fn focus(pane: Option<Pane>) {
	let panels = global::<Panels>();
	if panels.get_untracked().focused != pane {
		panels.update(|p| p.focused = pane);
	}
}

fn adjust(p: &mut Panels, left: bool, all: bool, delta: f32, defaults: Panels) {
	let applies = |pane| all || p.focused == Some(pane);
	let value =
		|old: f32, reset, min, max| if delta == 0. { reset } else { (old + delta).clamp(min, max) };
	if !p.expanded && left && applies(Pane::Navigation) {
		p.left = value(p.left, defaults.left, 160., 480.);
	}
	if !p.expanded && p.show_right && applies(Pane::Collaboration) {
		p.right = value(p.right, defaults.right, 160., 480.);
	}
	if !p.expanded && p.show_bottom && !p.dock_expanded && applies(Pane::Dock) {
		p.bottom = value(p.bottom, defaults.bottom, 120., 640.);
	}
}

pub(super) fn bind(client: crate::Client) {
	use nsh_core::{
		keymap::When,
		prelude::{KeyOptions, effect, on_key_with},
	};
	let active = move || {
		client.section.get() == crate::Section::Chat && !client.search.get() && client.visible.get()
	};
	effect(move || {
		if !active() {
			return;
		}
		let options = || KeyOptions { when: When::Always, ..Default::default() };
		on_key_with(&settings::shortcut("shift+escape"), options(), move |_| {
			let state = global::<Panels>().get_untracked();
			if state.dock_expanded
				|| (!state.expanded && state.show_bottom && state.focused == Some(Pane::Dock))
			{
				super::expand_dock();
			} else {
				super::toggle_chat_expansion(client);
			}
		});
		for (binding, all, delta) in [
			("ctrl+alt+-", false, -24.),
			("ctrl+alt+=", false, 24.),
			("ctrl+alt+0", false, 0.),
			("ctrl+alt+shift+-", true, -24.),
			("ctrl+alt+shift+=", true, 24.),
			("ctrl+alt+shift+0", true, 0.),
		] {
			let mut key = options();
			key.repeat = delta != 0.;
			on_key_with(&settings::shortcut(binding), key, move |_| {
				let defaults = Panels::default();
				let left = !client.collapsed.get_untracked();
				global::<Panels>().update(|p| adjust(p, left, all, delta, defaults));
			});
		}
	});
}

pub(super) fn track_drag(event: &MouseEvent) {
	let panels = global::<Panels>();
	if panels.get_untracked().dragging.is_none() {
		return;
	}
	let pos = event.page_position;
	let size = window();
	panels.update(|p| {
		if event.pressed_button == Some(MouseButton::Left) {
			p.resize(pos.x.0, pos.y.0, size.width.0, size.height.0)
		} else {
			p.dragging = None
		}
	})
}

pub(super) fn divider(pane: Pane, visible: Signal<f32>) -> View {
	let panels = global::<Panels>();
	let horizontal = pane == Pane::Dock;
	let label = match pane {
		Pane::Navigation => "Resize sidebar",
		Pane::Collaboration => "Resize Collaboration",
		Pane::Dock => "Resize Dock",
	};
	let v = view()
		.absolute()
		.label(label)
		.rounded(px(4.))
		.cursor(if horizontal { Cursor::RowResize } else { Cursor::ColResize })
		.items_center()
		.justify_center()
		.focusable(true)
		.on_key_down(move |event: &KeyEvent| {
			focus(Some(pane));
			let delta = match (horizontal, event.key.as_str()) {
				(false, "ArrowRight") | (true, "ArrowDown") => 16.,
				(false, "ArrowLeft") | (true, "ArrowUp") => -16.,
				_ => return,
			};
			panels.update(|p| match pane {
				Pane::Navigation => p.left = (p.left + delta).clamp(160., 480.),
				Pane::Collaboration => p.right = (p.right - delta).clamp(160., 480.),
				Pane::Dock => p.bottom = (p.bottom + delta).clamp(120., 640.),
			});
		})
		.transition_colors()
		.duration(motion)
		.hover(|v| v.bg(rgba(0x8090aa42)))
		.focus_visible(|v| v.bg(rgba(0x719bdf60)))
		.child(
			view()
				.w(px(if horizontal { 32. } else { 2. }))
				.h(px(if horizontal { 3. } else { 28. }))
				.rounded_full()
				.bg(rgba(0x80889824)),
		)
		.on_press_down(move |e: &PressEvent| {
			focus(Some(pane));
			if e.clicks == 2 {
				let defaults = Panels::default();
				panels.update(|p| match pane {
					Pane::Navigation => p.left = defaults.left,
					Pane::Collaboration => p.right = defaults.right,
					Pane::Dock => p.bottom = defaults.bottom,
				})
			} else {
				panels.update(|p| p.dragging = Some(pane))
			}
		})
		.on_press_up(move || panels.update(|p| p.dragging = None));
	match pane {
		Pane::Navigation => v.top(px(8.)).bottom(px(8.)).w(px(8.)).left(move || px(visible.get())),
		Pane::Collaboration =>
			v.top(px(8.)).bottom(px(8.)).w(px(8.)).right(move || px(visible.get())),
		Pane::Dock => v.left(px(0.)).right(px(0.)).bottom(px(0.)).h(px(8.)),
	}
}

pub(super) fn extent(target: impl Fn() -> f32 + 'static) -> Signal<f32> {
	crate::motion::panel(target, || global::<Panels>().get().duration())
}

// A resize can consume more room than a closing panel can release in one frame.
pub(super) fn reserved(width: f32, left: f32, right: f32) -> (f32, f32) {
	let available = (width - MIN_CHAT).max(2. * GUTTER);
	let left = left.min(available - GUTTER);
	(left, right.min(available - left))
}

pub(super) fn dock_height(window: f32, requested: f32, composer: f32) -> f32 {
	let available = (window - 44. - GUTTER).max(0.);
	let minimum = (composer + 36. + 160.).max(240.);
	requested.clamp(120., 640.).min((available - minimum).max(38.)).min(available)
}

// Keep the reading column centered in the window until a pane reaches its inset.
// An overlay only clips the canvas and never displaces the conversation.
pub(super) fn column_inset(width: f32, left: f32, right: f32) -> f32 {
	let slack = (width - left - right - 880. - 2. * 16.).max(0.);
	(left - right).clamp(-slack, slack)
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn resizing_preserves_the_editor_and_the_reading_area() {
		assert_eq!(reserved(480., 256., 256.), (112., 8.));
		assert_eq!(reserved(760., 256., 256.), (256., 144.));
		assert_eq!(dock_height(1050., 320., 108.), 320.);
		assert_eq!(dock_height(600., 320., 108.), 244.);
		assert_eq!(dock_height(360., 320., 180.), 38.);
	}
	#[test]
	fn conversation_and_input_share_the_window_center_until_a_pane_intersects() {
		assert_eq!(column_inset(1280., 56., 8.), 48.);
		assert_eq!(column_inset(1280., 256., 8.), 104.);
		assert_eq!(column_inset(1280., 56., 256.), -56.);
		assert_eq!(column_inset(854., 56., 8.), 0.);
		assert_eq!(column_inset(1920., 256., 8.), 248.);
	}
	#[test]
	fn navigation_keeps_the_reading_area_and_collaboration_floats_before_it_can_fit() {
		let p = Panels { show_right: true, ..Default::default() };
		assert!(p.narrow(623.));
		assert!(!p.narrow(624.));
		assert_eq!(p.right_slot(871., true), 0.);
		assert_eq!(p.right_slot(872., true), 248.);
		assert_eq!(p.right_slot(672., false), 248.);
	}
	#[test]
	fn drag_does_not_resize_neighbors() {
		let mut p = Panels { dragging: Some(Pane::Navigation), ..Default::default() };
		p.resize(300., 600., 1200., 900.);
		assert_eq!((p.left, p.right, p.bottom), (296., 240., 320.));
		p.dragging = Some(Pane::Dock);
		p.resize(500., 200., 1200., 900.);
		assert_eq!((p.left, p.right, p.bottom), (296., 240., 160.));
	}
}
