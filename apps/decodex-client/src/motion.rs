//! Frame-driven layout changes keep a fixed inner content size during a reveal.
use std::{pin, time::Instant};

use futures_util::future::{self, Either};
use nsh_core::{
	element::{LayoutCurve, LayoutTransition, StyleRefinement},
	prelude::{
		self, AccessibilityRole, Accessible as _, Bounds, Easing, Element as _, FluentBuilder as _,
		Interactive as _, IntoElement, Memo, ParentElement as _, Points, Scroll, ScrollEvent,
		Scrollable as _, Signal, Styled as _, Text, View,
	},
};

use crate::settings;

/// Hover previews wait for intent. Explicit clicks and departures take effect immediately.
pub(crate) const HOVER_DELAY: std::time::Duration = std::time::Duration::from_millis(80);

pub(crate) fn reading(
	value: impl Fn() -> String + Copy + 'static,
	line: f32,
	render: impl Fn(String) -> Text + Copy + 'static,
) -> View {
	let current = prelude::computed(value);
	let previous = prelude::stored(None::<String>);

	prelude::view().accessibility_elements_hidden(true).overflow_hidden().child(prelude::dynamic(
		move || {
			let label = current.get();
			let mut row = prelude::view().flex_row().items_center().flex_none();
			let prior = previous.replace(Some(label.clone()));
			let old = prior.as_deref().filter(|_| !settings::reduced_motion()).unwrap_or(&label);
			let descending = (label.len(), label.as_str()) < (old.len(), old);
			let travel = line * prelude::font_scale() * if descending { -1. } else { 1. };
			// One native track moves the outgoing and incoming glyphs in lockstep.
			let offset = (old != label).then(|| {
				let y = prelude::animated_value(travel);

				y.timing(0., 260., Easing::EaseInOut);

				y
			});
			let roll = |from: Option<&str>, to: &str, offset| {
				let mut pair = prelude::view().relative().flex_none().bind_translate_y(&offset);

				if let Some(from) = from {
					pair = pair.child(
						render(from.into())
							.absolute()
							.right(prelude::px(0.))
							.top(prelude::px(-travel)),
					);
				}

				pair.child(render(to.into()))
			};

			if let Some(y) = offset
				&& (label == "—" || old == "—")
			{
				return row.child(roll(Some(old), &label, y));
			}

			// Give every digit the same neighbours at rest and in motion. Splitting
			// only the moving run changes CoreText kerning by a physical pixel.
			let mut changes = changed_digits(old, &label).into_iter().peekable();
			let mut start = 0;

			for (at, ch) in label.char_indices().filter(|(_, c)| c.is_ascii_digit()) {
				if at > start {
					// CoreText omits trailing whitespace when sizing a separate run.
					let literal = &label[start..at];
					let gap = if literal.ends_with(' ') { 3. * prelude::font_scale() } else { 0. };

					row = row.child(render(literal.trim_end().into()).mr(prelude::px(gap)));
				}

				start = at + 1;

				if let Some(y) = offset
					&& let Some((_, from)) = changes.next_if(|&(i, _)| i == at)
				{
					let from = from.map(|digit| digit.to_string());

					row = row.child(roll(from.as_deref(), &label[at..start], y));
				} else {
					row = row.child(render(ch.to_string()));
				}
			}

			if start < label.len() {
				row = row.child(render(label[start..].into()));
			}

			row
		},
	))
}

/// NSH interpolates physical mouse wheel steps. Trackpad deltas keep native momentum.
pub(crate) fn scroll() -> Scroll {
	prelude::scroll().smooth_wheel(crate::settings::smooth_wheel)
}

/// The reader owns its position across a trip into a detail view.
pub(crate) fn reading_scroll(position: Signal<Points>) -> Scroll {
	scroll()
		.content_offset(prelude::point(prelude::px(0.), position.get_untracked()))
		.on_scroll(move |event: &ScrollEvent| position.set(event.offset.y))
}

pub(crate) fn disclosure(
	open: Memo<bool>,
	closing: Option<Memo<f32>>,
	body: impl Fn() -> View + 'static,
) -> View {
	let fraction = extent(move || if open.get() { 1. } else { 0. }, 200.);
	let visible = move || fraction.get().max(closing.map_or(0., |phase| 1. - phase.get()));
	let mounted = prelude::computed(move || open.get() || visible() > 0.);
	let region = prelude::element_ref();
	let previous = prelude::stored(fraction.get_untracked());

	prelude::effect(move || {
		let current = fraction.get();

		if current > previous.replace(current) {
			// A scoped reveal tells the list to hold the clicked header, even
			// at the end. The measured clip already interpolates each frame.
			region.animate_layout(LayoutTransition::new(LayoutCurve::Linear, 0.));
		}
	});

	clip(visible, prelude::when(mounted, body)).element_ref(&region)
}

// Keep the reveal mask only while it conceals content. Once a row settles,
// a button attached to selected text may extend above the row's first line.
pub(crate) fn reveal_mask(moving: impl Fn() -> bool + 'static) -> View {
	let clipped = prelude::computed(moving);

	prelude::view().state_inline_style(move || {
		if clipped.get() {
			StyleRefinement::default().overflow_hidden().into()
		} else {
			Default::default()
		}
	})
}

pub(crate) fn clip(fraction: impl Fn() -> f32 + Copy + 'static, body: impl IntoElement) -> View {
	let natural = prelude::signal(0_f32);

	reveal_mask(move || fraction() < 1.)
		.w_full()
		.min_w_0()
		.flex_none()
		.h(move || {
			if fraction() >= 1. {
				prelude::auto()
			} else {
				prelude::px(natural.get() * fraction()).into()
			}
		})
		.opacity(fraction)
		.child(
			prelude::view()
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

pub(crate) fn loading(label: &'static str, color: u32) -> View {
	prelude::view()
		.role(AccessibilityRole::Status)
		.label(label)
		.size(prelude::px(13.))
		.rounded_full()
		.border(prelude::px(1.6))
		.border_color(prelude::rgb(color))
		.border_r_color(prelude::rgba(0))
		.when(!prelude::reduce_motion(), |spinner| spinner.animate_spin())
}

// Align by place value. Literal text, the decimal separator and equal digits
// never travel with their neighbours. The parent exposes the complete AX label.
fn changed_digits(before: &str, after: &str) -> Vec<(usize, Option<char>)> {
	let mut prior = before.chars().rev().filter(char::is_ascii_digit);
	let mut changes = Vec::new();

	for (at, ch) in after.char_indices().rev().filter(|(_, c)| c.is_ascii_digit()) {
		let from = prior.next();

		if Some(ch) != from {
			changes.push((at, from));
		}
	}

	changes.reverse();

	changes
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
	let target = prelude::computed(target);
	let current = prelude::signal(target.get_untracked());
	let duration = prelude::computed(duration);

	prelude::effect(move || {
		let to = target.get();
		let from = current.get_untracked();
		let seconds = if settings::reduced_motion() { 0. } else { duration.get() / 1_000. };

		if seconds == 0. || from == to {
			current.set(to);

			return;
		}

		let start = Instant::now();

		prelude::spawn(async move {
			// macOS can stop sending display frames to a covered window. A single
			// deadline also finishes the transition before the next interaction.
			// A reversal disposes this effect, cancelling both waits together.

			let finish = prelude::timer(std::time::Duration::from_secs_f32(seconds));
			let mut finish = pin::pin!(finish);

			while let Either::Left((now, _)) =
				future::select(prelude::next_frame(), finish.as_mut()).await
			{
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

#[cfg(test)]
mod tests {
	use nsh_core::{
		ApproxTextEngine, Core, MountItem,
		element::{Environment, Root},
		prelude::{
			self, AccessibilityRole, Accessible as _, EventKind, EventPayload, Interactive as _,
			IntoElement, ParentElement as _, component, text,
		},
	};

	use crate::motion::{self};

	#[test]
	fn rolling_values_keep_the_common_digits_and_all_units_still() {
		assert_eq!(super::changed_digits("50 tok/s", "53 tok/s"), [(1, Some('0'))]);
		assert_eq!(super::changed_digits("99", "100"), [(0, None), (1, Some('9')), (2, Some('9'))]);
		assert_eq!(super::changed_digits("39.0K/258.4K", "39.1K/258.4K"), [(3, Some('0'))]);
		assert_eq!(super::changed_digits("≈$0.97+", "≈$0.98+"), [(7, Some('7'))]);
		assert!(super::changed_digits("0 live", "0 live").is_empty());
	}

	#[test]
	fn native_numeric_transitions_pair_successive_readings_and_honor_reduced_motion() {
		#[component]
		fn Meter() -> impl IntoElement {
			let count = prelude::signal(0);

			prelude::view()
				.label("Meter")
				.role(AccessibilityRole::Button)
				.on_press(move || count.update(|n| *n += 1))
				.child(super::reading(move || count.get().to_string(), 16., text))
		}

		for reduced in [false, true] {
			let mut core =
				Core::new(ApproxTextEngine, prelude::size(prelude::px(128.), prelude::px(48.)));

			core.set_environment(Environment { reduce_motion: reduced, ..Default::default() });
			core.mount_root(&Root::of::<Meter>());

			let button = core
				.commit()
				.unwrap()
				.items
				.iter()
				.find_map(|item| match item {
					MountItem::ViewProps { id, props }
						if props.accessibility.label.as_deref() == Some("Meter") =>
						Some(*id),
					_ => None,
				})
				.unwrap();

			for _ in 0..2 {
				assert!(core.component_event(button, EventKind::Press, &EventPayload::None));

				let next = core.commit().unwrap();

				assert_eq!(
					next.items.iter().any(|item| matches!(
						item, MountItem::AnimationBindings { bindings, .. } if !bindings.is_empty()
					)),
					!reduced
				);
			}
		}
	}

	#[test]
	fn panel_starts_and_finishes_at_the_same_speed() {
		assert_eq!(motion::panel_width(40., 240., 0.25), 65.);
		assert_eq!(motion::panel_width(40., 240., 0.5), 140.);
		assert_eq!(motion::panel_width(40., 240., 0.75), 215.);
	}

	#[test]
	fn a_reversal_uses_the_visible_edge() {
		let edge = motion::interpolate(40., 240., 0.5);

		assert_eq!(edge, 215.);
		assert_eq!(motion::interpolate(edge, 40., 0.), edge);
		assert_eq!(motion::interpolate(edge, 40., 1.), 40.);
	}
}
