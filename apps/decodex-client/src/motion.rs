//! Frame-driven layout changes keep a fixed inner content size during a reveal.
use nsh_core::{
	element::{LayoutCurve, LayoutTransition},
	prelude::{
		Bounds, Element, Interactive, IntoElement, Memo, ParentElement, Points, Scroll, Scrollable,
		Signal, Styled, View, auto, computed, effect, element_ref, next_frame, px, signal, spawn,
		stored, view, when,
	},
};

/// Hover previews wait for intent. Explicit clicks and departures take effect immediately.
pub(crate) const HOVER_DELAY: std::time::Duration = std::time::Duration::from_millis(80);

/// NSH interpolates physical mouse wheel steps. Trackpad deltas keep native momentum.
pub(crate) fn scroll() -> Scroll {
	nsh_core::prelude::scroll().smooth_wheel(crate::settings::smooth_wheel)
}

/// The reader owns its position across a trip into a detail view.
pub(crate) fn reading_scroll(position: Signal<Points>) -> Scroll {
	use nsh_core::prelude::{ScrollEvent, point};
	scroll()
		.content_offset(point(px(0.), position.get_untracked()))
		.on_scroll(move |event: &ScrollEvent| position.set(event.offset.y))
}

pub(crate) fn disclosure(
	open: Memo<bool>,
	closing: Option<Memo<f32>>,
	body: impl Fn() -> View + 'static,
) -> View {
	let fraction = extent(move || if open.get() { 1. } else { 0. }, 200.);
	let visible = move || fraction.get().max(closing.map_or(0., |phase| 1. - phase.get()));
	let mounted = computed(move || open.get() || visible() > 0.);
	let region = element_ref();
	let previous = stored(fraction.get_untracked());
	effect(move || {
		let current = fraction.get();
		if current > previous.replace(current) {
			// A scoped reveal tells the list to hold the clicked header, even
			// at the end. The measured clip already interpolates each frame.
			region.animate_layout(LayoutTransition::new(LayoutCurve::Linear, 0.));
		}
	});
	clip(visible, when(mounted, body)).element_ref(&region)
}

// Keep the reveal mask only while it conceals content. Once a row settles,
// a button attached to selected text may extend above the row's first line.
pub(crate) fn reveal_mask(moving: impl Fn() -> bool + 'static) -> View {
	let clipped = computed(moving);
	view().state_inline_style(move || {
		if clipped.get() {
			nsh_core::element::StyleRefinement::default().overflow_hidden().into()
		} else {
			Default::default()
		}
	})
}

pub(crate) fn clip(fraction: impl Fn() -> f32 + Copy + 'static, body: impl IntoElement) -> View {
	let natural = signal(0_f32);
	reveal_mask(move || fraction() < 1.)
		.w_full()
		.min_w_0()
		.flex_none()
		.h(move || if fraction() >= 1. { auto() } else { px(natural.get() * fraction()).into() })
		.opacity(fraction)
		.child(
			view()
				.w_full()
				.min_w_0()
				.flex_none()
				.on_layout(move |bounds: &Bounds<Points>| natural.set(bounds.size.height.0))
				.child(body),
		)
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
			// macOS can stop sending display frames to a covered window. A single
			// deadline also finishes the transition before the next interaction.
			// A reversal disposes this effect, cancelling both waits together.
			use futures_util::future::{Either, select};
			let finish = nsh_core::prelude::timer(std::time::Duration::from_secs_f32(seconds));
			let mut finish = std::pin::pin!(finish);
			while let Either::Left((now, _)) = select(next_frame(), finish.as_mut()).await {
				let elapsed = now.saturating_duration_since(start).as_secs_f32();
				if elapsed >= seconds {
					break;
				}
				current.set(curve(from, to, elapsed / seconds));
			}
			current.set(to);
		});
	});
	current
}

fn interpolate(from: f32, to: f32, t: f32) -> f32 {
	to + (from - to) * (1. - t).powi(3)
}

pub(crate) fn loading(label: &'static str, color: u32) -> View {
	use nsh_core::prelude::{
		AccessibilityRole, Accessible, FluentBuilder, reduce_motion, rgb, rgba,
	};
	view()
		.role(AccessibilityRole::Status)
		.label(label)
		.size(px(13.))
		.rounded_full()
		.border(px(1.6))
		.border_color(rgb(color))
		.border_r_color(rgba(0))
		.when(!reduce_motion(), |spinner| spinner.animate_spin())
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
