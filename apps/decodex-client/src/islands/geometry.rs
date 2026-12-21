//! The two inner edges stay fixed. A single island remains centered.
use std::time::Instant;

use nsh_core::prelude::{
	Memo, Signal, effect, measure_text, next_frame, pixel_ratio, signal, spawn,
};

use super::{Kind, Readout};

pub(super) const HEIGHT: f32 = 28.;
const GAP: f32 = 6.;
const DURATION: f32 = 0.240;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct Layout {
	pub value: f32,
	pub label: f32,
	pub minimal: f32,
	pub compact: f32,
	pub expanded: f32,
	pub columns: [f32; 2],
	height: f32,
}

fn snap(width: f32) -> f32 {
	(width.max(72.) / 8.).ceil() * 8.
}

impl Layout {
	pub(super) fn measure(data: &Readout, kind: Kind) -> Self {
		let font = format!("500 11px {}", crate::settings::font_family());
		let width = |s: &str| measure_text(&font, s).0.ceil();
		let value = width(&data.value);
		let label = width(&data.label);
		let minimal = snap(42. + value);
		let compact = snap(52. + value + label);
		let mut columns = [0_f32; 2];
		for (i, (name, count)) in data.fields.iter().enumerate() {
			columns[i % 2] = columns[i % 2].max(width(name)).max(width(count));
		}
		let active =
			data.live.iter().map(|(name, task)| width(name) + 8. + width(task)).fold(0., f32::max);
		let details = (columns[0] + 16. + columns[1]).max(active);
		let expanded = snap(compact.max(details + 26.));
		let rows = data.fields.len().div_ceil(2) as f32;
		let extra = if kind == Kind::Debug {
			32.
		} else if data.live.is_empty() {
			0.
		} else {
			8. + 22. * data.live.len().min(4) as f32
		};
		let height = HEIGHT + 12. + 36. * rows - 8. + extra;
		Self { value, label, minimal, compact, expanded, columns, height }
	}

	pub(super) fn target(self, slot: f32, open: bool) -> Frame {
		if open && slot >= self.expanded {
			return Frame { width: self.expanded, height: self.height, fraction: 1. };
		}
		let width = if slot < self.minimal {
			slot.min(HEIGHT)
		} else if open && slot >= self.compact {
			self.compact
		} else {
			self.minimal
		};
		Frame { width, height: HEIGHT, fraction: 0. }
	}
}

pub(super) fn slot(room: f32, paired: bool, minima: [f32; 2]) -> f32 {
	if !paired {
		return room;
	}
	let available = ((room - GAP) / 2.).max(0.);
	if available < minima[0].max(minima[1]) { available.min(HEIGHT) } else { available }
}

pub(super) fn left(kind: Kind, room: f32, paired: bool, width: f32) -> f32 {
	match (paired, kind) {
		(false, _) => (room - width) / 2.,
		(true, Kind::Work) => (room - GAP) / 2. - width,
		(true, Kind::Debug) => (room + GAP) / 2.,
	}
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Frame {
	pub width: f32,
	pub height: f32,
	pub fraction: f32,
}

impl Frame {
	fn between(self, to: Self, t: f32, scale: f32) -> Self {
		let ease = 1. - (1. - t.clamp(0., 1.)).powi(3);
		let mix = |a: f32, b: f32| a + (b - a) * ease;
		let pixel = |value: f32| (value * scale).round() / scale;
		Self {
			width: pixel(mix(self.width, to.width)),
			height: pixel(mix(self.height, to.height)),
			fraction: mix(self.fraction, to.fraction),
		}
	}
}

// An effect owns each transition. Reversing cancels the old task and samples the visible frame.
pub(super) fn animate(target: Memo<Frame>) -> Signal<Frame> {
	let frame = signal(target.get_untracked());
	effect(move || {
		let to = target.get();
		let from = frame.get_untracked();
		let scale = pixel_ratio().max(1.);
		if from == to || from.width == 0. || crate::settings::reduced_motion() {
			frame.set(to);
			return;
		}
		let start = Instant::now();
		spawn(async move {
			loop {
				let now = next_frame().await;
				let time = now.saturating_duration_since(start).as_secs_f32() / DURATION;
				frame.set(from.between(to, time, scale));
				if time >= 1. {
					break;
				}
			}
		});
	});
	frame
}

#[cfg(test)]
mod tests {
	use super::{Frame, HEIGHT, Kind, Layout, left, slot, snap};
	#[test]
	fn expansion_respects_the_slot_and_keeps_inner_edges_fixed() {
		let layout = Layout {
			minimal: snap(67.),
			compact: snap(111.),
			expanded: snap(165.),
			height: 104.,
			..Default::default()
		};
		let paired = |room| layout.target(slot(room, true, [72., 88.]), true);
		assert_eq!(paired(134.).width, HEIGHT);
		assert_eq!(paired(166.).width, HEIGHT);
		assert_eq!(paired(222.).width, 72.);
		assert_eq!(paired(270.).width, 112.);
		assert_eq!(paired(270.).height, HEIGHT);
		assert_eq!(layout.target(270., true).height, 104.);
		let open = paired(400.);
		assert_eq!(open.width, 168.);
		assert_eq!(left(Kind::Work, 400., true, open.width) + open.width, 197.);
		assert_eq!(left(Kind::Debug, 400., true, 72.), 203.);
		assert_eq!(left(Kind::Debug, 400., false, 168.), 116.);
	}

	#[test]
	fn reversal_starts_at_the_displayed_size_without_overshoot() {
		let closed = Frame { width: 72., height: HEIGHT, fraction: 0. };
		let open = Frame { width: 168., height: 104., fraction: 1. };
		let half = closed.between(open, 0.5, 2.);
		assert_eq!(half.fraction, 0.875);
		assert_eq!(half.between(closed, 0., 2.), half);
		assert_eq!(half.between(closed, 1.03, 2.), closed);
		assert_eq!((closed.between(open, 0.3, 2.).height * 2.).fract(), 0.);
	}
}
