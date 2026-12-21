//! The native editor owns insertion geometry, text selection, composition and scrolling.
use super::{
	accent, accent_fill, actions, choice_button, divided, group, preference, reduced_motion, row,
	toggle,
};
use nsh_core::{
	platform::Lifecycle,
	prelude::{
		Bounds, CaretEvent, Hsla, Input, Interactive, IntoElement, ParentElement, PointerEvents,
		Points, Selection, Styled, View, computed, dynamic, effect, global, lifecycle, px, rgb,
		rgba, screen_reader, set_interval, signal, view, when,
	},
};
use std::time::Duration;

const KEY: &str = "DecodexInsertionCursor";
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Shape {
	Bar,
	Block,
	Underline,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct StyleChoice {
	shape: Shape,
	blinking: bool,
	animated: bool,
}
impl Default for StyleChoice {
	fn default() -> Self {
		Self::decode(preference(KEY, None).and_then(|v| v.parse().ok()).unwrap_or(4))
	}
}
impl StyleChoice {
	fn decode(value: u8) -> Self {
		Self {
			shape: match value & 3 {
				1 => Shape::Block,
				2 => Shape::Underline,
				_ => Shape::Bar,
			},
			blinking: value & 4 != 0,
			animated: value & 8 == 0,
		}
	}

	fn encode(self) -> u8 {
		self.shape as u8 | u8::from(self.blinking) << 2 | u8::from(!self.animated) << 3
	}

	fn save(self) {
		preference(KEY, Some(&self.encode().to_string()));
		global::<Self>().set(self);
	}
}

pub(super) fn controls() -> View {
	group(
		"Message cursor",
		dynamic(|| {
			let saved = global::<StyleChoice>().get();
			let shapes =
				[(Shape::Bar, "Bar"), (Shape::Block, "Block"), (Shape::Underline, "Underline")];
			divided(vec![
				row(
					"Cursor style",
					"",
					actions().children(shapes.map(|(shape, label)| {
						choice_button(
							label,
							format!("Cursor style ({label})"),
							saved.shape == shape,
							move || StyleChoice { shape, ..saved }.save(),
						)
					})),
				)
				.into_element(),
				toggle("Blinking cursor", "", saved.blinking, true, move |blinking| {
					StyleChoice { blinking, ..saved }.save()
				})
				.into_element(),
				toggle(
					"Smooth cursor movement",
					"Reduce motion disables this effect.",
					saved.animated,
					true,
					move |animated| StyleChoice { animated, ..saved }.save(),
				)
				.into_element(),
			])
		}),
	)
}

pub(crate) fn composer_input(input: Input) -> View {
	let style = global::<StyleChoice>();
	let caret = signal(Bounds::<Points>::default());
	let focused = signal(false);
	let collapsed = signal(true);
	let visible = signal(true);
	let active = computed(move || {
		focused.get()
			&& collapsed.get()
			&& caret.get().size.height.0 > 0.
			&& lifecycle() == Lifecycle::Active
			&& !screen_reader()
	});
	effect(move || {
		// Restart blinking when the input moves. The timer is disposed on blur or selection.
		visible.set(true);
		if active.get() && style.get().blinking && !reduced_motion() {
			let _ = caret.get();
			set_interval(Duration::from_millis(530), move || visible.update(|v| *v = !*v));
		}
	});
	let input = input
		.caret_color(
			move || if active.get() { Hsla::from(rgba(0)) } else { Hsla::from(rgb(accent())) },
		)
		.on_focus(move || focused.set(true))
		.on_blur(move || focused.set(false))
		.on_selection_change(move |s: &Selection| collapsed.set(s.start == s.end))
		.on_caret_move(move |e: &CaretEvent| caret.set(e.bounds));
	view().relative().w_full().overflow_hidden().child(input).child(when(
		move || active.get(),
		move || {
			let width = move || {
				let bounds = caret.get();
				if style.get().shape == Shape::Bar {
					bounds.size.width.max(px(1.5))
				} else {
					px((bounds.size.height.0 * 0.5).max(4.))
				}
			};
			let height = move || {
				if style.get().shape == Shape::Underline { px(2.) } else { caret.get().size.height }
			};
			view()
				.pointer_events(PointerEvents::None)
				.absolute()
				.rounded(px(1.))
				.left(move || caret.get().origin.x)
				.top(move || caret.get().bottom() - height())
				.w(width)
				.h(height)
				.bg(move || {
					rgba(accent_fill(if style.get().shape == Shape::Block { 0x77 } else { 255 }))
				})
				.transition_all()
				.duration(
					move || if style.get().animated && !reduced_motion() { 70_f32 } else { 0. },
				)
				.ease_out()
				.opacity(move || if visible.get() { 1_f32 } else { 0. })
		},
	))
}

#[cfg(test)]
mod tests {
	use super::StyleChoice;
	#[test]
	fn cursor_uses_the_original_shape_and_inverted_motion_flag() {
		for value in [0, 1, 2, 4, 5, 6, 8, 9, 10, 12, 13, 14] {
			assert_eq!(StyleChoice::decode(value).encode(), value);
		}
	}
}
