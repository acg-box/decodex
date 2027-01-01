//! A 28-point rail anchors the first grapheme throughout the sidebar reveal.
//! Clip the retained body at its measured height so nested folders can reverse in flight.
use std::f32::consts::TAU;

use nsh_core::{
	ClipInset,
	platform::InputModality,
	prelude::{
		self, AccessibilityRole, Accessible as _, Animation, Bounds, Easing, Element,
		FluentBuilder as _, FontWeight, Interactive as _, IntoElement, Keyframe, KeyframeTiming,
		Memo, MouseEvent, ParentElement as _, Points, Signal, Styled as _, Text, Timing, View,
	},
};

use crate::{
	motion,
	sidebar::{self, EDGE, Group, LABEL_INSET, ROW, Sidebar, model, settings},
};

const MOTION_MS: f32 = 200.;

#[derive(Clone, Copy)]
pub(super) struct Disclosure {
	pub open: Memo<bool>,
	pub present: Memo<bool>,
	pub progress: Signal<f32>,
	height: Signal<f32>,
}
impl Disclosure {
	pub fn new(expanded: impl Fn() -> bool + 'static) -> Self {
		let open = prelude::computed(expanded);
		let progress = motion::extent(move || if open.get() { 1. } else { 0. }, MOTION_MS);
		let present = prelude::computed(move || open.get() || progress.get() > 0.);

		Self { open, present, progress, height: prelude::signal(0.) }
	}

	pub fn clip(self, content: impl IntoElement) -> View {
		prelude::view()
			.w_full()
			.flex_none()
			.overflow_hidden()
			.h(move || {
				let fraction = self.progress.get();

				if fraction >= 1. {
					prelude::auto()
				} else {
					prelude::px(self.height.get() * fraction).into()
				}
			})
			.child(
				prelude::view()
					.w_full()
					.flex_none()
					.on_layout(move |bounds: &Bounds<Points>| self.height.set(bounds.size.height.0))
					.child(content),
			)
	}
}

#[derive(Clone, Copy)]
pub(super) struct RowActions {
	compact: Signal<bool>,
	hover: Signal<bool>,
	focus: Signal<bool>,
	pub menu: Signal<bool>,
	pub progress: Signal<f32>,
}
impl RowActions {
	pub fn new(compact: Signal<bool>) -> Self {
		let hover = prelude::signal(false);
		let focus = prelude::signal(false);
		let menu = prelude::signal(false);
		let progress = motion::extent(
			move || if hover.get() || focus.get() || menu.get() { 1. } else { 0. },
			MOTION_MS,
		);

		Self { compact, hover, focus, menu, progress }
	}

	pub fn track(self, row: View) -> View {
		row.on_mouse_enter(move |_: &MouseEvent| self.hover.set(true))
			.on_mouse_leave(move |_: &MouseEvent| self.hover.set(false))
			.on_focus(move || {
				self.focus.set(prelude::input_modality() != Some(InputModality::Pointer))
			})
			.on_blur(move || self.focus.set(false))
	}

	pub fn strip(self, buttons: u8, content: View) -> View {
		let width = 24. * f32::from(buttons);

		prelude::view()
			.flex_none()
			.overflow_hidden()
			.h(prelude::px(24.))
			.w(move || prelude::px(width * self.progress.get()))
			.style_when(self.compact, |s| s.invisible())
			.opacity(move || self.progress.get())
			.focus_within(|s| s.w(prelude::px(width)).opacity(1.))
			.child(content.w(prelude::px(width)).h(prelude::px(24.)))
	}
}

impl Sidebar {
	// Keep the full text layout during reveal. The rail clips only the suffix.
	pub(super) fn text_clip(self, start: f32) -> ClipInset {
		let progress = self.reveal.get();

		if progress >= 1. {
			return ClipInset::new();
		}

		let visible = (self.canvas_width.get() - 2. * EDGE - start).max(0.) * progress;
		let mut clip = ClipInset::new().right(prelude::percentage(1.));

		clip.offsets.right = prelude::px(-visible);

		clip
	}

	pub(super) fn title(
		self,
		group: Group,
		title: &str,
		status: Option<&str>,
		actions: Option<RowActions>,
		title_slot: Option<u32>,
	) -> View {
		let title = title.trim().replace(['\n', '\r'], " ");
		let initial = title_slot.map_or_else(|| model::initial(&title), |n| format!("A{n}"));
		let suffix = title.strip_prefix(&initial).unwrap_or_default();
		let folder = status.is_none();
		let color = status.map_or_else(|| Group::Projects.info().2, initial_ink);
		// The initial stays in the rail when it collapses. Measure it and the suffix in the same
		// face.
		let weight = FontWeight::NORMAL;
		let font = settings::font_family();
		let face = weight.0;
		let size = 12.5 * prelude::font_scale();
		let width = prelude::measure_text(&format!("{face} {size}px {font}"), &initial).0;
		let initial = prelude::text(initial)
			.font_family(settings::font_family)
			.text_size(prelude::px(12.5))
			.line_height(prelude::px(19.))
			.whitespace_nowrap()
			.text_color(prelude::rgb(color))
			.font_weight(weight)
			.flex_none();
		let initial = if matches!(status, Some("Running" | "Starting")) {
			pulse(initial, 2_400., 0., 0.18)
		} else {
			initial
		};
		let reveal = self.reveal;
		let centered = ((ROW - width) / 2.).max(0.);
		let inset = title_inset(group, folder);
		// Move the painted title with the panel, without laying it out on each frame.
		let offset = move || prelude::px((centered - inset) * (1. - reveal.get()));
		let root = prelude::view()
			.flex_1()
			.min_w_0()
			.h_full()
			.flex_row()
			.items_center()
			.when(folder, |v| {
				v.child(
					prelude::view()
						.absolute()
						.left(prelude::px(2.))
						.top(|| prelude::px((settings::control_size(ROW) - 24.) / 2.))
						.size(prelude::px(24.))
						.rounded(prelude::px(5.))
						.bg(prelude::rgb(color))
						.opacity(move || 0.12_f32 * (1. - reveal.get())),
				)
			})
			.child(
				prelude::view()
					.flex_none()
					.w(prelude::px(width.max(1.)))
					.items_center()
					.justify_center()
					.ml(prelude::px(inset))
					.translate_x(offset)
					.child(initial),
			);

		if suffix.is_empty() {
			return root;
		}

		let tail = sidebar::label(suffix, settings::palette().text_body);
		let scroll =
			self.preferences.get()[group as usize].auto_scroll && !settings::reduced_motion();
		let mut clip = prelude::view()
			.flex_1()
			.min_w_0()
			.overflow_hidden()
			.translate_x(offset)
			.clip_path(move || self.text_clip(inset + width));

		if scroll && let Some(actions) = actions {
			let width = prelude::measure_text(&format!("{face} {size}px {font}"), suffix).0.ceil();

			clip = scrolling_suffix(clip, tail, width, actions, reveal);
		} else {
			clip = clip.child(tail);
		}

		root.child(clip)
	}
}

pub(super) fn initial_ink(status: &str) -> u32 {
	match status {
		"Running" | "Starting" | "Result ready" | "Unread" => settings::palette().status_info,
		"Permission needed" | "Answer needed" | "Answer requested" | "Request pending"
		| "Needs attention" | "Needs you" | "Blocked" => settings::palette().status_warning,
		"Failed" => settings::palette().status_error,
		_ => settings::palette().text_body,
	}
}

pub(super) fn mark(status: &'static str, reveal: Memo<f32>) -> Option<View> {
	let color = initial_ink(status);
	let indicator = match status {
		"Result ready" | "Unread" =>
			prelude::view().size(prelude::px(6.)).rounded_full().bg(prelude::rgb(color)),
		"Running" | "Starting" => prelude::view()
			.flex_row()
			.items_center()
			.gap(prelude::px(1.5))
			.children((0..3).map(|index| {
				pulse(
					prelude::view().size(prelude::px(2.5)).rounded_full().bg(prelude::rgb(color)),
					1_200.,
					index as f32 / 3.,
					0.34,
				)
			})),
		"Needs attention" | "Blocked" | "Failed" => prelude::view()
			.size(prelude::px(6.))
			.border_1()
			.rounded_full()
			.border_color(prelude::rgb(color)),
		_ => return None,
	};

	Some(
		prelude::view()
			.size(prelude::px(14.))
			.ml(prelude::px(4.))
			.flex_none()
			.items_center()
			.justify_center()
			.role(AccessibilityRole::Status)
			.label(status)
			.opacity(move || reveal.get())
			.child(indicator),
	)
}

pub(super) fn title_inset(group: Group, folder: bool) -> f32 {
	if group == Group::Projects && !folder { ROW } else { LABEL_INSET }
}

fn pulse_value(phase: f32, shift: f32, depth: f32) -> f32 {
	1. - depth + depth * ((phase - shift) * TAU).cos()
}

// The dots are 400 ms apart. Native keyframes let them animate without rebuilding the list.
fn pulse<T>(glyph: T, period: f32, shift: f32, depth: f32) -> T
where
	T: Element,
{
	if settings::reduced_motion() {
		return glyph;
	}

	let opacity = prelude::animated_value(pulse_value(0., shift, depth));
	let frames = (0..=24).map(|step| {
		let phase = step as f32 / 24.;

		Keyframe::at(phase, pulse_value(phase, shift, depth))
	});
	let run = Animation::keyframes(
		&opacity,
		frames,
		KeyframeTiming::new(period).easing(Easing::Linear).infinite(),
	);

	run.start();

	prelude::cleanup(move || run.stop());

	glyph.bind_opacity(&opacity)
}

fn scrolling_suffix(
	clip: View,
	tail: Text,
	width: f32,
	actions: RowActions,
	reveal: Memo<f32>,
) -> View {
	let visible = prelude::signal(width);
	let offset = prelude::animated_value(0.);
	let active = prelude::computed(move || reveal.get() >= 1. && actions.progress.get() == 0.);

	prelude::effect(move || {
		if !active.get() {
			offset.timing(0., MOTION_MS, Easing::EaseOut);

			return;
		}

		let distance = width - visible.get();

		offset.set(0.);

		if distance <= 1. {
			return;
		}

		let travel = Timing::new((distance * 1_000. / 28.).max(700.), Easing::EaseInOut);
		let repeat = Animation::sequence([
			Animation::timing(&offset, -distance, travel),
			Animation::delay(1_200.),
			Animation::timing(&offset, 0., travel),
			Animation::delay(1_200.),
		])
		.looped(None);
		let run = Animation::sequence([Animation::delay(500.), repeat]);

		run.start();

		prelude::cleanup(move || run.stop());
	});

	clip.on_layout(move |bounds: &Bounds<Points>| visible.set(bounds.size.width.0))
		.child(tail.w(prelude::px(width)).bind_translate_x(&offset))
}

#[cfg(test)]
mod tests {
	use crate::sidebar::rail;

	#[test]
	fn running_dots_take_turns_without_blinking_out() {
		for i in 0..3 {
			let phase = i as f32 / 3.;

			for dot in 0..3 {
				let value = rail::pulse_value(phase, dot as f32 / 3., 0.34);

				assert!((value - if i == dot { 1. } else { 0.49 }).abs() < 0.001);
			}
		}

		assert!((rail::pulse_value(0.5, 0., 0.18) - 0.64).abs() < 0.001);
	}
}
