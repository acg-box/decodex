//! Allocate space for the conversation first. A pane floats when it cannot fit next to it.
use super::{RAIL, motion, settings};
use nsh_core::{
	Cursor,
	prelude::{
		Accessible, Interactive, MouseButton, MouseEvent, PressEvent, Signal, Styled, View,
		computed, effect, global, next_frame, px, rgba, signal, spawn, view, window,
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
	pub expanded: bool,
	pub dragging: Option<Pane>,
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
			bottom: ((saved >> 16) as f32).clamp(120., 480.),
			show_right: false,
			show_bottom: false,
			expanded: false,
			dragging: None,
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

	fn resize(&mut self, x: f32, y: f32, w: f32, h: f32) {
		match self.dragging {
			Some(Pane::Navigation) => self.left = (x - 12.).clamp(160., 480.),
			Some(Pane::Collaboration) => self.right = (w - x - 12.).clamp(160., 480.),
			Some(Pane::Dock) => self.bottom = (h - y - 12.).clamp(120., 640.),
			None => {},
		}
	}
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

pub(super) fn divider(pane: Pane) -> View {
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
		.hover(|v| v.bg(rgba(0x8090aa42)))
		.on_press_down(move |e: &PressEvent| {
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
		Pane::Navigation =>
			v.top(px(8.)).bottom(px(8.)).w(px(8.)).left(move || px(panels.get().left + 8.)),
		Pane::Collaboration =>
			v.top(px(8.)).bottom(px(8.)).w(px(8.)).right(move || px(panels.get().right + 8.)),
		Pane::Dock => v.left(px(0.)).right(px(0.)).top(px(0.)).h(px(8.)),
	}
}

// NSH style transitions do not include dimensions or margins. Drive the outer clip and
// the reserved space from the same display frames. Effect cleanup cancels a reversed run.
pub(super) fn extent(target: impl Fn() -> f32 + 'static) -> Signal<f32> {
	let target = computed(target);
	let current = signal(target.get_untracked());
	let duration = computed(|| global::<Panels>().get().duration());
	effect(move || {
		let to = target.get();
		let from = current.get_untracked();
		let seconds = duration.get() / 1000.;
		if seconds == 0. || from == to {
			current.set(to);
			return;
		}
		let start = std::time::Instant::now();
		spawn(async move {
			loop {
				let elapsed = next_frame().await.saturating_duration_since(start).as_secs_f32();
				if elapsed >= seconds {
					current.set(to);
					break;
				}
				current.set(interpolate(from, to, elapsed / seconds));
			}
		});
	});
	current
}

fn interpolate(from: f32, to: f32, t: f32) -> f32 {
	to + (from - to) * (1. - t).powi(3)
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn a_reversal_uses_the_visible_edge() {
		let edge = interpolate(40., 240., 0.5);
		assert_eq!(edge, 215.);
		assert_eq!(interpolate(edge, 40., 0.), edge);
		assert_eq!(interpolate(edge, 40., 1.), 40.);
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
		assert_eq!((p.left, p.right, p.bottom), (288., 240., 240.));
		p.dragging = Some(Pane::Dock);
		p.resize(500., 200., 1200., 900.);
		assert_eq!((p.left, p.right, p.bottom), (288., 240., 640.));
	}
}
