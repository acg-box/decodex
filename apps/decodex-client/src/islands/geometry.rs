//! One centered surface. Chat activity has priority over optional diagnostics.
use std::time::Instant;

use nsh_core::prelude::{self, Memo, Signal};

use crate::{islands::performance, settings};

pub(super) const HEIGHT: f32 = 28.;
pub(super) const PAD: f32 = 9.;
pub(super) const SYMBOL: f32 = 14.;
pub(super) const ICON_GAP: f32 = 4.;
pub(super) const LABEL_X: f32 = PAD + SYMBOL + ICON_GAP;

const GROUP_GAP: f32 = 9.;
const RATE_GAP: f32 = 7.;
const DURATION: f32 = 0.240;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct Layout {
	chat: f32,
	live: f32,
	rate: f32,
	fps: f32,
	pub fps_digits: f32,
	pub expanded: f32,
	pub single_column: bool,
	pub stack_live: bool,
	pub extra_rate: bool,
	pub extra_fps: bool,
	height: f32,
	room: f32,
}
impl Layout {
	pub(super) fn measure(
		chat: Option<&crate::islands::Readout>,
		diagnostics: Option<&performance::Readout>,
		room: f32,
		max_height: f32,
	) -> Self {
		let font = |weight| {
			format!("{weight} {}px {}", 11. * prelude::font_scale(), settings::font_family())
		};
		let medium = font(500);
		let regular = font(400);
		let width = |s: &str| prelude::measure_text(&medium, s).0.ceil();
		let normal = |s: &str| prelude::measure_text(&regular, s).0.ceil();
		let measurement = |s: &str| {
			let (number, gap, unit) = super::parts(s);

			width(number) + gap + normal(unit)
		};
		// Reserve the plural and three digits only while each measurement is visible.
		let live = measurement("8 live chats").max(chat.map_or(0., |d| measurement(&d.value)));
		let rate = chat
			.and_then(|d| d.rate.as_deref())
			.map_or(0., |v| measurement("888 tok/s").max(measurement(v)));
		let fps_digits =
			width("888").max(diagnostics.map_or(0., |d| width(super::parts(&d.summary).0)));
		let fps = diagnostics.map_or(0., |_| fps_digits + 3. + normal("FPS"));
		let label = chat.map_or(0., |d| width(&d.label));
		let chat_width = chat.map_or(0., |_| if rate > 0. { live } else { width("Idle") });
		let mut column = 0_f32;
		let groups = [chat.map(|d| &d.fields), diagnostics.map(|p| &p.rows)];

		for group in groups.into_iter().flatten() {
			for (name, value) in group {
				column = column.max(normal(name)).max(width(value));
			}
		}

		let status = normal("Generating (59m 59s)");
		let active = chat
			.into_iter()
			.flat_map(|d| &d.live)
			.map(|(name, task)| width(name) + 8. + normal(task).max(status))
			.fold(0., f32::max);
		let mut layout = Self {
			chat: chat_width,
			live,
			rate,
			fps,
			fps_digits,
			room: room.max(0.),
			..Self::default()
		};
		let rows = 2. * column + 16.;
		// Bound long chat titles. They truncate before the activity and time.
		let detail = rows.max(label).max(active.min(304.)) + 26.;
		let full = layout.header_width(rate > 0., fps > 0.);

		layout.expanded = layout.room.min(detail.max(full).max(176.).ceil());
		layout.single_column = layout.expanded < rows + 24.;
		// Give the name its own line before the status can squeeze it to one glyph.
		layout.stack_live =
			layout.expanded < 24. + active.min(width("A0  Assistant") + 8. + status);

		let (_, speed, monitor) = layout.fit();

		layout.extra_rate = rate > 0. && !speed;
		layout.extra_fps = fps > 0. && !monitor;

		let columns = if layout.single_column { 1 } else { 2 };
		let count: usize = groups.into_iter().flatten().map(|g| g.len().div_ceil(columns)).sum();
		let mut height = HEIGHT + 4. + 36. * count as f32;

		if let Some(d) = chat {
			height += 22.;

			if !d.live.is_empty() {
				let row = if layout.stack_live { 36. } else { 22. };

				height += 8. + row * d.live.len().min(4) as f32;
			}
		}

		if diagnostics.is_some() {
			height += 32.;
		}
		if layout.extra_rate {
			height += 22.;
		}

		layout.height = height.min(max_height).max(HEIGHT);

		layout
	}

	pub(super) fn rate_left(self) -> f32 {
		LABEL_X + self.live + RATE_GAP
	}

	fn header_width(self, speed: bool, monitor: bool) -> f32 {
		let mut width = 2. * PAD;

		if self.chat > 0. {
			width += SYMBOL + ICON_GAP + self.chat;

			if speed {
				width += RATE_GAP + self.rate;
			}
			if monitor {
				width += GROUP_GAP;
			}
		}
		if monitor {
			width += SYMBOL + ICON_GAP + self.fps;
		}

		width.ceil().max(60.)
	}

	fn fit(self) -> (f32, bool, bool) {
		let speed = self.rate > 0. && self.header_width(true, false) <= self.room;
		let fps = self.fps > 0. && self.header_width(speed, true) <= self.room;

		(self.header_width(speed, fps).min(self.room), speed, fps)
	}

	pub(super) fn target(self, open: bool) -> Frame {
		let (width, speed, fps) = self.fit();

		Frame {
			width: if open { self.expanded } else { width },
			height: if open { self.height } else { HEIGHT },
			fraction: f32::from(open),
			live: f32::from(self.rate > 0.),
			rate: f32::from(speed),
			fps: f32::from(fps),
		}
	}
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct Frame {
	pub width: f32,
	pub height: f32,
	pub fraction: f32,
	pub live: f32,
	pub rate: f32,
	pub fps: f32,
}
impl Frame {
	fn between(self, to: Self, t: f32, scale: f32) -> Self {
		let smooth = |v: f32| {
			let x = v.clamp(0., 1.);

			x * x * (3. - 2. * x)
		};
		// Fade departing fields before resizing. Reveal new ones after their
		// space is available. Reversals resume at the visible opacity and size.
		let leaving = self.rate > to.rate || self.fps > to.fps || self.live > to.live;
		let entering = self.rate < to.rate || self.fps < to.fps || self.live < to.live;
		let ease = if leaving {
			smooth((t - 0.18) / 0.82)
		} else if entering {
			smooth(t / 0.82)
		} else {
			1. - (1. - t.clamp(0., 1.)).powi(3)
		};
		let mix = |a: f32, b: f32| a + (b - a) * ease;
		let fade = |a: f32, b: f32| {
			a + (b - a) * if a > b { smooth(t / 0.4) } else { smooth((t - 0.6) / 0.4) }
		};
		let pixel = |v: f32| (v * scale).round() / scale;

		Self {
			width: pixel(mix(self.width, to.width)),
			height: pixel(mix(self.height, to.height)),
			fraction: mix(self.fraction, to.fraction),
			live: fade(self.live, to.live),
			rate: fade(self.rate, to.rate),
			fps: fade(self.fps, to.fps),
		}
	}
}
// An effect owns each transition. Reversing cancels the old task and samples the visible frame.
pub(super) fn animate(target: Memo<Frame>) -> Signal<Frame> {
	let frame = prelude::signal(target.get_untracked());

	prelude::effect(move || {
		let to = target.get();
		let from = frame.get_untracked();
		let scale = prelude::pixel_ratio().max(1.);

		if from == to || from.width == 0. || settings::reduced_motion() {
			frame.set(to);

			return;
		}

		let start = Instant::now();

		prelude::spawn(async move {
			loop {
				let now = prelude::next_frame().await;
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
	use nsh_core::{
		ApproxTextEngine, Core,
		element::Root,
		prelude::{self, IntoElement, component},
	};

	use crate::islands::geometry::{Frame, HEIGHT, Layout};

	fn activity(room: f32) -> Layout {
		Layout {
			room,
			chat: 60.,
			live: 60.,
			rate: 54.,
			fps: 45.,
			height: 280.,
			expanded: 240_f32.min(room),
			..Layout::default()
		}
	}

	#[test]
	fn one_capsule_keeps_chat_then_speed_then_frame_rate_as_space_allows() {
		let wide = activity(410.);
		let full = wide.target(false);

		assert_eq!(full.width, 229.);
		assert_eq!((full.live, full.rate, full.fps), (1., 1., 1.));

		let running = activity(200.).target(false);

		assert_eq!(running.width, 157.);
		assert_eq!((running.rate, running.fps), (1., 0.));

		let narrow = activity(142.).target(false);

		assert_eq!((narrow.width, narrow.rate, narrow.fps), (96., 0., 0.));
		assert_eq!(activity(142.).target(true).width, 142.);
		assert!(activity(142.).target(true).height > HEIGHT);

		let idle = Layout { chat: 20., rate: 0., fps: 0., ..wide }.target(false);

		assert_eq!(idle.width, 60.);
		assert_eq!(idle.live, 0.);

		let resting = Layout { chat: 20., rate: 0., ..wide }.target(false);

		assert_eq!((resting.width, resting.fps), (128., 1.));

		let minimum = Layout { room: 129., chat: 21., rate: 0., ..wide }.target(false);

		assert_eq!((minimum.width, minimum.fps), (129., 1.));

		let diagnostic_only = Layout { chat: 0., rate: 0., ..wide }.target(false);

		assert_eq!((diagnostic_only.width, diagnostic_only.fps), (81., 1.));
	}

	#[test]
	fn a_narrow_preview_stacks_the_name_and_status_and_scrolls_within_the_window() {
		#[component]
		fn Preview() -> impl IntoElement {
			let chat = crate::islands::Readout {
				value: "1 live chat".into(),
				rate: Some("53 tok/s".into()),
				live: vec![("A0  Assistant".into(), "Generating (12.4s)".into())],
				fields: vec![("Cached input", "33.9K".into()), ("Output", "670".into())],
				..Default::default()
			};
			let perf = super::performance::Readout {
				summary: "120 FPS".into(),
				rows: vec![("System GPU", "35%".into()), ("UI CPU", "15%".into())],
				..Default::default()
			};
			let measure = |room| Layout::measure(Some(&chat), Some(&perf), room, 170.);
			let narrow = measure(129.);

			assert!(narrow.stack_live && narrow.single_column);
			assert!(narrow.extra_rate && narrow.extra_fps);
			assert_eq!(narrow.target(true).height, 170.);

			let wide = measure(480.);

			assert!(!wide.stack_live && !wide.single_column);
			assert!(!wide.extra_rate && !wide.extra_fps);

			prelude::view()
		}

		let mut core =
			Core::new(ApproxTextEngine, prelude::size(prelude::px(480.), prelude::px(360.)));

		core.mount_root(&Root::of::<Preview>());
		core.commit().unwrap();
	}

	#[test]
	fn activity_changes_preserve_the_frame_rate_and_reverse_from_the_visible_frame() {
		let layout = activity(320.);
		let idle = Layout { chat: 20., rate: 0., ..layout }.target(false);
		let active = layout.target(false);
		let fading = active.between(idle, 0.25, 2.);

		assert!((0.1..0.9).contains(&fading.rate));
		assert_eq!(fading.fps, 1.);
		assert!(fading.width > active.width - 4.);
		assert_eq!(active.between(idle, 0.5, 2.).rate, 0.);
		assert_eq!(idle.between(active, 0.5, 2.).rate, 0.);
		assert_eq!(fading.between(active, 0., 2.), fading);
		assert_eq!(active.between(idle, 1., 2.), idle);
		assert_eq!(idle.between(active, 1., 2.), active);
	}

	#[test]
	fn reversal_starts_at_the_displayed_size_without_overshoot() {
		let closed = Frame { width: 72., height: HEIGHT, ..Frame::default() };
		let open = Frame { width: 168., height: 104., fraction: 1., ..Frame::default() };
		let half = closed.between(open, 0.5, 2.);

		assert_eq!(half.fraction, 0.875);
		assert_eq!(half.between(closed, 0., 2.), half);
		assert_eq!(half.between(closed, 1.03, 2.), closed);
		assert_eq!((closed.between(open, 0.3, 2.).height * 2.).fract(), 0.);
	}
}
