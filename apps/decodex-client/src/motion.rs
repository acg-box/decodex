//! Frame-driven layout changes keep a fixed inner content size during a reveal.
use nsh_core::prelude::{Scroll, Scrollable, Signal, computed, effect, next_frame, signal, spawn};

/// NSH interpolates physical mouse wheel steps. Trackpad deltas keep native momentum.
pub(crate) fn scroll() -> Scroll {
	nsh_core::prelude::scroll().smooth_wheel(crate::settings::smooth_wheel)
}

pub(crate) fn extent(target: impl Fn() -> f32 + 'static, ms: f32) -> Signal<f32> {
	dimension(target, move || ms)
}

pub(crate) fn panel(
	target: impl Fn() -> f32 + 'static,
	duration: impl Fn() -> f32 + 'static,
) -> Signal<f32> {
	animate(target, duration, panel_width)
}

pub(crate) fn dimension(
	target: impl Fn() -> f32 + 'static,
	duration: impl Fn() -> f32 + 'static,
) -> Signal<f32> {
	animate(target, duration, interpolate)
}

fn panel_width(from: f32, to: f32, t: f32) -> f32 {
	let progress = if t < 0.5 { 2. * t * t } else { 1. - 2. * (1. - t).powi(2) };
	from + (to - from) * progress
}

// NSH style transitions do not include dimensions or margins. Drive the outer clip and
// the reserved space from the same display frames. Effect cleanup cancels a reversed run.
fn animate(
	target: impl Fn() -> f32 + 'static,
	duration: impl Fn() -> f32 + 'static,
	curve: fn(f32, f32, f32) -> f32,
) -> Signal<f32> {
	let target = computed(target);
	let current = signal(target.get_untracked());
	let duration = computed(duration);
	effect(move || {
		let to = target.get();
		let from = current.get_untracked();
		let seconds = if crate::settings::reduced_motion() { 0. } else { duration.get() / 1000. };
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
				current.set(curve(from, to, elapsed / seconds));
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
	fn panel_starts_and_finishes_at_the_same_speed() {
		assert_eq!(panel_width(40., 240., 0.25), 65.);
		assert_eq!(panel_width(40., 240., 0.5), 140.);
		assert_eq!(panel_width(40., 240., 0.75), 215.);
	}
	#[test]
	fn a_reversal_uses_the_visible_edge() {
		let edge = interpolate(40., 240., 0.5);
		assert_eq!(edge, 215.);
		assert_eq!(interpolate(edge, 40., 0.), edge);
		assert_eq!(interpolate(edge, 40., 1.), 40.);
	}
}
