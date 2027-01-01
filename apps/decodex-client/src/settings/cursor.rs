//! The native editor owns insertion geometry, text selection, composition and scrolling.
mod motion {
	//! One insertion cursor, with the four-corner spring used by Zed's cursor_animation.
	// Reference: zed-industries/zed e462f873c622f6265736bf8468e7a017f4ba99de.
	// Spring physics and corner timing adapted from vscode-neovide-cursor (MIT).
	// Copyright (c) 2025 LengineerC. See assets/licenses/vscode-neovide-cursor.txt.
	use std::{
		array,
		time::{Duration, Instant},
	};

	use nsh_core::prelude::{Bounds, Point, Points, point, px};

	use crate::settings::cursor::Shape;

	const TRAIL_FACTORS: [f32; 4] = [1., 0.9, 0.5, 0.3];

	#[derive(Clone, Copy, PartialEq)]
	pub(super) struct Viewport {
		pub width: Points,
		pub scale: f32,
		pub shape: Shape,
	}

	#[derive(Default)]
	pub(super) struct Motion(Option<Flight>);
	impl Motion {
		pub fn reset(&mut self) {
			self.0 = None;
		}

		pub fn sample(
			&mut self,
			logical: usize,
			target: Bounds<Points>,
			viewport: Viewport,
			now: Instant,
		) -> Option<[Point<Points>; 4]> {
			let destinations = corners(target);
			let snap = self.0.as_ref().is_none_or(|state| {
				state.viewport != viewport
					|| (state.logical == logical && state.target != target)
					|| (state.moving
						&& now.duration_since(state.frame_at) > Duration::from_millis(250))
			});

			if snap {
				self.0 = Some(Flight {
					corners: destinations.map(|position| Corner { position, ..Default::default() }),
					target,
					logical,
					viewport,
					frame_at: now,
					moving: false,
				});

				return None;
			}

			let state = self.0.as_mut()?;
			let elapsed = if state.moving {
				now.duration_since(state.frame_at).as_secs_f32().min(1. / 30.)
			} else {
				0.
			};

			if state.logical != logical && state.target != target {
				let delta = target.origin - state.target.origin;
				let jump = point(delta.x / target.size.width, delta.y / target.size.height);
				let short = jump.x.abs() <= 8. && jump.y.abs() < 0.001;

				if viewport.shape == Shape::Bar {
					// Move the thin caret as one shape. Trailing corners would make it
					// several characters wide between keystrokes.
					for corner in &mut state.corners {
						corner.seconds = if short { 0.03 } else { 0.125 };
					}
				} else {
					let base = if short { 0.05 } else { 0.125 };
					let mut order: [(usize, f32); 4] = array::from_fn(|i| {
						(i, alignment(destinations[i] - state.corners[i].position, i))
					});

					order.sort_by(|a, b| a.1.total_cmp(&b.1));

					for (rank, (i, _)) in order.into_iter().enumerate() {
						let corner = &mut state.corners[i];

						corner.seconds = if alignment(jump, i) > 0.5 {
							0.02
						} else {
							base * TRAIL_FACTORS[rank]
						};

						if corner.seconds > 0.075 {
							corner.velocity = Point::default();
						}
					}
				}

				state.moving = true;
			}

			state.target = target;
			state.logical = logical;
			state.frame_at = now;

			if !state.moving {
				return None;
			}

			state.moving = false;

			for (corner, destination) in state.corners.iter_mut().zip(destinations) {
				if elapsed >= corner.seconds {
					corner.position = destination;
					corner.velocity = Point::default();
				} else if elapsed > 0. {
					// Closed-form critically damped spring; independent of the display rate.
					let omega = 4. / corner.seconds;
					let error = destination - corner.position;
					let combined = error * omega + corner.velocity;
					let decay = (-omega * elapsed).exp();

					corner.position = destination - (error + combined * elapsed) * decay;
					corner.velocity = (corner.velocity - combined * (omega * elapsed)) * decay;
				}

				let error = destination - corner.position;

				state.moving |= error.x.abs().max(error.y.abs()) > 0.25;
			}

			if !state.moving {
				for (corner, position) in state.corners.iter_mut().zip(destinations) {
					corner.position = position;
					corner.velocity = Point::default();
				}

				return None;
			}

			Some(state.corners.map(|c| point(px(c.position.x), px(c.position.y))))
		}
	}

	#[derive(Clone, Copy, Default)]
	struct Corner {
		position: Point<f32>,
		velocity: Point<f32>,
		seconds: f32,
	}

	struct Flight {
		corners: [Corner; 4],
		target: Bounds<Points>,
		logical: usize,
		viewport: Viewport,
		frame_at: Instant,
		moving: bool,
	}

	pub(super) fn corners(bounds: Bounds<Points>) -> [Point<f32>; 4] {
		[
			point(bounds.left().into(), bounds.top().into()),
			point(bounds.right().into(), bounds.top().into()),
			point(bounds.right().into(), bounds.bottom().into()),
			point(bounds.left().into(), bounds.bottom().into()),
		]
	}

	fn alignment(delta: Point<f32>, index: usize) -> f32 {
		let direction = [point(-1., -1.), point(1., -1.), point(1., 1.), point(-1., 1.)][index];
		let length = delta.x.hypot(delta.y);

		if length < 0.001 {
			0.
		} else {
			(delta.x * direction.x + delta.y * direction.y) / (length * 2_f32.sqrt())
		}
	}

	#[cfg(test)]
	mod tests {
		use nsh_core::prelude;

		use crate::settings::cursor::motion::{
			self, Bounds, Duration, Instant, Motion, Points, Shape, Viewport,
		};

		fn bounds(x: f32, y: f32) -> Bounds<Points> {
			Bounds::new(
				motion::point(motion::px(x), motion::px(y)),
				prelude::size(motion::px(1.5), motion::px(17.)),
			)
		}

		fn viewport() -> Viewport {
			Viewport { width: motion::px(600.), scale: 2., shape: Shape::Bar }
		}

		#[test]
		fn block_leading_edge_arrives_first_and_motion_settles_at_both_refresh_rates() {
			for hz in [60., 165.] {
				let start = Instant::now();
				let mut motion = Motion::default();
				let viewport = Viewport { shape: Shape::Block, ..viewport() };

				assert!(motion.sample(0, bounds(0., 0.), viewport, start).is_none());

				motion.sample(40, bounds(400., 0.), viewport, start);

				let first = motion
					.sample(
						40,
						bounds(400., 0.),
						viewport,
						start + Duration::from_secs_f32(1. / hz),
					)
					.unwrap();

				assert!(
					first[1].x - first[0].x > motion::px(1.5),
					"the leading edge must lead the trail"
				);

				for frame in 2..100 {
					motion.sample(
						40,
						bounds(400., 0.),
						viewport,
						start + Duration::from_secs_f32(frame as f32 / hz),
					);
				}

				let state = motion.0.as_ref().unwrap();

				assert!(!state.moving);
				assert_eq!(state.corners.map(|c| c.position), super::corners(bounds(400., 0.)));
			}
		}

		#[test]
		fn bar_keeps_its_shape_while_gliding_on_the_same_line_and_across_rows() {
			let mut motion = Motion::default();
			let start = Instant::now();
			let first = bounds(0., 0.);

			motion.sample(0, first, viewport(), start);

			for (logical, from, target) in
				[(1, first, bounds(6., 0.)), (2, bounds(6., 0.), bounds(3., 20.))]
			{
				let at = start + Duration::from_millis(160 * (logical as u64 - 1));

				motion.sample(logical, target, viewport(), at);

				let first_frame = motion
					.sample(logical, target, viewport(), at + Duration::from_millis(6))
					.unwrap();

				assert_ne!(first_frame[0], from.origin);
				assert_ne!(first_frame[0], target.origin);

				for frame in 1..24 {
					let sample = motion.sample(
						logical,
						target,
						viewport(),
						at + Duration::from_millis(6 * frame),
					);

					if let Some(points) = sample {
						assert!(points[0].x == points[3].x && points[0].y == points[1].y);
						assert!(
							(points[1].x - points[0].x - target.size.width).abs()
								< motion::px(0.001)
						);
					}
				}
			}
		}

		#[test]
		fn rapid_typing_preserves_position_and_momentum_on_retarget() {
			let start = Instant::now();
			let mut motion = Motion::default();

			motion.sample(0, bounds(0., 0.), viewport(), start);
			motion.sample(1, bounds(6., 0.), viewport(), start);

			let next = start + Duration::from_millis(6);

			motion.sample(1, bounds(6., 0.), viewport(), next);

			let before = motion.0.as_ref().unwrap().corners;

			motion.sample(2, bounds(12., 0.), viewport(), next);

			let after = motion.0.as_ref().unwrap().corners;

			for (before, after) in before.into_iter().zip(after) {
				assert_eq!(before.position, after.position);
				assert_eq!(before.velocity, after.velocity);
			}
		}

		#[test]
		fn scroll_resize_reflow_and_resuming_after_a_pause_snap() {
			let start = Instant::now();
			let mut resized = viewport();

			resized.width = motion::px(480.);

			for (view, logical, elapsed) in [
				(Viewport { scale: 1., ..viewport() }, 2, Duration::from_millis(10)),
				(resized, 2, Duration::from_millis(10)),
				(viewport(), 1, Duration::from_millis(10)),
				(viewport(), 2, Duration::from_millis(300)),
			] {
				let mut motion = Motion::default();

				motion.sample(0, bounds(0., 0.), viewport(), start);
				motion.sample(1, bounds(120., 0.), viewport(), start);

				assert!(motion.sample(logical, bounds(80., 19.), view, start + elapsed).is_none());
				assert_eq!(
					motion.0.as_ref().unwrap().corners.map(|c| c.position),
					super::corners(bounds(80., 19.))
				);
			}
		}
	}
}

use std::time::{Duration, Instant};

use nsh_core::{
	platform::Lifecycle,
	prelude::{
		self, Bounds, CaretEvent, Hsla, Input, Interactive as _, IntoElement, Painter,
		ParentElement as _, Point, PointerEvents, Points, Selection, Signal, Styled as _, View,
	},
};

use crate::settings;

const KEY: &str = "DecodexInsertionCursor";

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Shape {
	Bar,
	Block,
	Underline,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct StyleChoice {
	shape: Shape,
	blinking: bool,
	animated: bool,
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
		settings::preference(KEY, Some(&self.encode().to_string()));
		prelude::global::<Self>().set(self);
	}
}

impl Default for StyleChoice {
	fn default() -> Self {
		Self::decode(settings::preference(KEY, None).and_then(|v| v.parse().ok()).unwrap_or(4))
	}
}

pub(super) fn controls() -> View {
	settings::group(
		"Message cursor",
		prelude::dynamic(|| {
			let saved = prelude::global::<StyleChoice>().get();
			let shapes =
				[(Shape::Bar, "Bar"), (Shape::Block, "Block"), (Shape::Underline, "Underline")];

			settings::divided(vec![
				settings::row(
					"Cursor style",
					"",
					settings::actions().children(shapes.map(|(shape, label)| {
						settings::choice_button(
							label,
							format!("Cursor style ({label})"),
							saved.shape == shape,
							move || StyleChoice { shape, ..saved }.save(),
						)
					})),
				)
				.into_element(),
				settings::toggle("Blinking cursor", "", saved.blinking, true, move |blinking| {
					StyleChoice { blinking, ..saved }.save()
				})
				.into_element(),
				settings::toggle(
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

pub(crate) fn composer_input(
	focused: Signal<bool>,
	remember: impl Fn(Selection) + 'static,
	input: Input,
) -> View {
	let caret = prelude::signal((0, Bounds::<Points>::default()));
	let width = prelude::signal(prelude::px(0.));
	let collapsed = prelude::signal(true);
	let logical = prelude::stored(0);
	let active = prelude::computed(move || {
		focused.get()
			&& collapsed.get()
			&& caret.get().1.size.height.0 > 0.
			&& prelude::lifecycle() == Lifecycle::Active
			&& !prelude::screen_reader()
	});
	let input = input
		.caret_color(move || {
			if active.get() {
				Hsla::from(prelude::rgba(0))
			} else {
				Hsla::from(prelude::rgb(settings::ink()))
			}
		})
		.on_layout(move |bounds: &Bounds<Points>| width.set(bounds.size.width))
		.on_focus(move || focused.set(true))
		.on_blur(move || focused.set(false))
		.on_selection_change(move |s: &Selection| {
			remember(*s);

			logical.replace(s.end as usize);
			collapsed.set(s.start == s.end);
		})
		// TextKit emits selection before the caret. Read both as one position so advancing
		// the selection cannot restart the spring against last frame's text bounds.
		.on_caret_move(move |event: &CaretEvent| caret.set((logical.get(), event.bounds)));

	prelude::view()
		.relative()
		.w_full()
		.overflow_hidden()
		.child(input)
		.child(prelude::when(move || active.get(), move || cursor(caret, width)))
}

fn cursor(caret: Signal<(usize, Bounds<Points>)>, width: Signal<Points>) -> impl IntoElement {
	let style = prelude::global::<StyleChoice>();
	let motion = prelude::stored(motion::Motion::default());
	let path = prelude::signal([Point::<Points>::default(); 4]);
	let opacity = prelude::signal(1_f32);

	prelude::effect(move || {
		let (logical, cell) = caret.get();
		let style = style.get();
		let viewport = motion::Viewport {
			width: width.get(),
			scale: prelude::pixel_ratio(),
			shape: style.shape,
		};
		let target = cursor_bounds(cell, style.shape, viewport.scale);
		let still = motion::corners(target).map(|p| p.map(prelude::px));

		if settings::reduced_motion() || !style.animated || style.shape == Shape::Underline {
			motion.with(motion::Motion::reset);
			path.set(still);

			return;
		}

		let sample = move |at| motion.with(|state| state.sample(logical, target, viewport, at));

		if let Some(corners) = sample(Instant::now()) {
			path.set(corners);

			prelude::spawn(async move {
				while let Some(corners) = sample(prelude::next_frame().await) {
					path.set(corners);
				}

				path.set(still);
			});
		} else {
			path.set(still);
		}
	});
	prelude::effect(move || {
		let _ = caret.get();

		opacity.set(1.);

		if style.get().blinking && !settings::reduced_motion() {
			prelude::spawn(blink(opacity));
		}
	});

	prelude::canvas(move || {
		let [a, b, c, d] = path.get();
		let shape = style.get().shape;
		let painter = Painter::new().begin_path();

		if shape == Shape::Block {
			painter
				.fill_color(prelude::rgba((settings::ink() << 8) | 0x52))
				.move_to(a.x, a.y)
				.line_to(b.x, b.y)
				.line_to(c.x, c.y)
				.line_to(d.x, d.y)
				.close_path()
				.fill()
		} else {
			painter
				.fill_color(prelude::rgb(settings::ink()))
				.round_rect(
					Bounds::from_corners(a, c),
					prelude::px(if shape == Shape::Bar { 1. } else { 0. }),
				)
				.fill()
		}
	})
	.absolute()
	.inset_0()
	.pointer_events(PointerEvents::None)
	.opacity(opacity)
}

fn cursor_bounds(cell: Bounds<Points>, shape: Shape, scale: f32) -> Bounds<Points> {
	let width = prelude::px((cell.size.height.0 * 0.5).max(4.));
	let target = match shape {
		Shape::Bar => {
			let height = cell.size.height.min(prelude::px(12.5 * prelude::font_scale()));

			Bounds::new(
				prelude::point(cell.left(), cell.top() + (cell.size.height - height) / 2.),
				prelude::size(prelude::px(2.), height),
			)
		},
		Shape::Block => Bounds::new(cell.origin, prelude::size(width, cell.size.height)),
		Shape::Underline => Bounds::new(
			prelude::point(cell.left(), cell.bottom() - prelude::px(2.)),
			prelude::size(width, prelude::px(2.)),
		),
	};

	target.map(|v| prelude::px((v.0 * scale).round() / scale))
}

async fn blink(opacity: Signal<f32>) {
	let mut next = Instant::now();
	let mut visible = true;

	loop {
		next += Duration::from_millis(530);

		prelude::timer(next.saturating_duration_since(Instant::now())).await;

		let start = Instant::now();

		next = start;
		visible = !visible;

		loop {
			let elapsed = prelude::next_frame().await.saturating_duration_since(start);
			let t = (elapsed.as_secs_f32() / 0.1).min(1.);
			let eased = t * t * (3. - 2. * t);

			opacity.set(if visible { eased } else { 1. - eased });

			if t >= 1. {
				break;
			}
		}
	}
}
#[cfg(test)]
mod tests {
	use crate::settings::cursor::StyleChoice;

	#[test]
	fn cursor_uses_the_original_shape_and_inverted_motion_flag() {
		for value in [0, 1, 2, 4, 5, 6, 8, 9, 10, 12, 13, 14] {
			assert_eq!(StyleChoice::decode(value).encode(), value);
		}
	}
}
