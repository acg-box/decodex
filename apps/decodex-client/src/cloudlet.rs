//! Shared Cloudlets artwork. Keep the authored 40 × 32 grid and round translations
//! in device pixels so a moving piece keeps exactly the same silhouette.
mod motion;
mod portrait;

pub(crate) use self::{motion::State, portrait::graph_portrait};

use std::{
	collections::BTreeMap,
	f32::consts::TAU,
	mem,
	sync::LazyLock,
	time::{Duration, Instant},
};

use nsh_core::prelude::{
	self, AccessibilityRole, Accessible, IntoElement, Memo, Painter, ParentElement, Signal, Styled,
	View,
};
use serde::Deserialize;
use unicode_segmentation::UnicodeSegmentation;

use crate::settings::{
	self,
	colors::{self, Palette},
};

pub(crate) const MASCOT_FAMILIES: [&str; 12] = [
	"mint",
	"lilac",
	"sky",
	"peach",
	"butter",
	"cream",
	"rose",
	"periwinkle",
	"ice",
	"sage",
	"coral",
	"midnight",
];

static CATALOG: LazyLock<Catalog> = LazyLock::new(|| {
	serde_json::from_str(include_str!(concat!(
		env!("CARGO_MANIFEST_DIR"),
		"/../../assets/mascots/cloudlets/catalog.json"
	)))
	.expect("checked-in Cloudlets catalog")
});

/// Body, face and accessory ink belong to the same character palette.
pub(crate) struct MascotColors {
	pub base: u32,
	pub shade: u32,
	pub light: u32,
	pub ink: u32,
}
impl MascotColors {
	pub(crate) fn accessory(&self, authored: u32) -> u32 {
		colors::mix(authored, self.base, 18)
	}
}

#[derive(Clone, Copy, Eq, PartialEq)]
pub(crate) struct ColorScheme {
	light: bool,
	palette: &'static Palette,
}
impl ColorScheme {
	pub(crate) fn current() -> Self {
		Self { light: !crate::dark(), palette: settings::palette() }
	}

	fn is_light(self) -> bool {
		self.light
	}

	fn palette(self) -> &'static Palette {
		self.palette
	}

	/// Loading companions retain their approved brand palette in both appearances.
	pub(crate) fn loading_mascot_colors(self, receiver: bool) -> MascotColors {
		let [base, light, shade, ink] = match (self.is_light(), receiver) {
			(true, false) => [0x79b0cf, 0xc1dfef, 0x4386af, 0x172332],
			(false, false) => [0x9bdbfa, 0xe0f6ff, 0x4caee6, 0x172332],
			(true, true) => [0x8b95d6, 0xd8def8, 0x636fad, 0x171c31],
			(false, true) => [0xaeb5fc, 0xe0e3ff, 0x7f88e7, 0x171c31],
		};

		MascotColors { base, light, shade, ink }
	}

	pub(crate) fn mascot_colors(self, family: &str) -> MascotColors {
		let index = MASCOT_FAMILIES
			.iter()
			.position(|name| *name == family)
			.expect("catalog mascot family has a theme color");
		let palette = self.palette();
		let base = palette.mascot_bases[index];
		let (dark, light) =
			if self.is_light() { (palette.text, 0xffffff) } else { (palette.canvas, palette.text) };
		let luminance = |color: u32| -> f32 {
			[16, 8, 0]
				.into_iter()
				.zip([0.2126, 0.7152, 0.0722])
				.map(|(shift, weight)| {
					let value = ((color >> shift) & 255) as f32 / 255.;

					weight
						* if value <= 0.04045 {
							value / 12.92
						} else {
							((value + 0.055) / 1.055).powf(2.4)
						}
				})
				.sum()
		};
		let brightness = luminance(base) + 0.05;
		let ink = if brightness / (luminance(dark) + 0.05) >= (luminance(light) + 0.05) / brightness
		{
			dark
		} else {
			light
		};

		MascotColors {
			base,
			shade: colors::mix(base, dark, 22),
			light: colors::mix(base, light, 38),
			ink,
		}
	}
}

pub(crate) struct Drawing {
	cloud: Vec<Pixel>,
	eyes: Vec<Pixel>,
	left: Vec<Pixel>,
	right: Vec<Pixel>,
	particles: Vec<Pixel>,
	held_right: bool,
}
impl Drawing {
	pub(crate) fn new(seed: &str, theme: ColorScheme) -> Self {
		Self::from_traits(Traits::for_seed(seed), theme, false)
	}

	fn activity(action: State, theme: ColorScheme, receiver: bool) -> Self {
		let (prop, held_right) = match action {
			State::Reading => ("blue-book", false),
			State::Writing => ("pencil", true),
			State::Inspecting => ("magnifier", false),
			State::Waiting if !receiver => ("hourglass", true),
			_ => ("none", true),
		};

		Self::from_traits(
			Traits {
				palette: if receiver { "periwinkle" } else { "ice" }.into(),
				expression: "square".into(),
				accessory: "none".into(),
				prop: prop.into(),
				held_right,
			},
			theme,
			true,
		)
	}

	fn from_traits(traits: Traits, theme: ColorScheme, optical: bool) -> Self {
		let body = &CATALOG.bodies["original"];
		let palette = if optical {
			theme.loading_mascot_colors(traits.palette == "periwinkle")
		} else {
			theme.mascot_colors(&traits.palette)
		};
		let color = |fill: &str| match fill {
			"base" => palette.base,
			"shade" => palette.shade,
			"light" => palette.light,
			"ink" => palette.ink,
			_ => {
				let authored =
					u32::from_str_radix(fill.trim_start_matches('#'), 16).expect("catalog color");
				let color = if optical && theme.is_light() {
					match authored {
						0xedbb4c | 0xedb947 => 0x9c6c1f,
						0xed88a5 => 0xaf5575,
						0xd6deec => 0x657c8a,
						0xf0d1a2 => 0x9c6e38,
						0xfff1cc if traits.prop == "hourglass" => 0x697f92,
						_ => authored,
					}
				} else {
					authored
				};

				palette.accessory(color)
			},
		};
		let pixels = |part: &Part, origin: [f32; 2]| -> Vec<Pixel> {
			part.rects
				.iter()
				.map(|(x, y, w, h, fill)| Pixel {
					rect: [origin[0] + x, origin[1] + y, *w, *h],
					color: color(fill),
					angle: 0.,
				})
				.collect()
		};
		let mut cloud: Vec<_> = body
			.rows
			.iter()
			.enumerate()
			.map(|(row, [x, width])| Pixel {
				rect: [*x, (body.first_row + row) as f32, *width, 1.],
				color: color("base"),
				angle: 0.,
			})
			.collect();

		// Clip the shade and highlight to the same silhouette as the source SVG.
		for (rects, fill) in [(&body.shade, "shade"), (&body.highlight, "light")] {
			for [x, y, width, height] in rects {
				for (row, [body_x, body_width]) in body.rows.iter().enumerate() {
					let row_y = (body.first_row + row) as f32;
					let left = x.max(*body_x);
					let top = y.max(row_y);
					let right = (x + width).min(body_x + body_width);
					let bottom = (y + height).min(row_y + 1.);

					if right > left && bottom > top {
						cloud.push(Pixel {
							rect: [left, top, right - left, bottom - top],
							color: color(fill),
							angle: 0.,
						});
					}
				}
			}
		}

		let eyes = pixels(&CATALOG.expressions[&traits.expression], body.anchors["face"]);
		let accessory = &CATALOG.accessories[&traits.accessory];

		cloud.extend(pixels(
			accessory,
			body.anchors[accessory.anchor.as_deref().unwrap_or("accessory")],
		));
		Self {
			cloud,
			eyes,
			left: Self::hand(body, &traits, "leftHand", !traits.held_right, optical, &pixels),
			right: Self::hand(body, &traits, "rightHand", traits.held_right, optical, &pixels),
			particles: body
				.particles
				.iter()
				.map(|rect| Pixel {
					rect: *rect,
					color: color(if optical && theme.is_light() { "shade" } else { "light" }),
					angle: 0.,
				})
				.collect(),
			held_right: traits.held_right,
		}
	}

	fn hand(
		body: &Body,
		traits: &Traits,
		side: &str,
		held: bool,
		optical: bool,
		pixels: &impl Fn(&Part, [f32; 2]) -> Vec<Pixel>,
	) -> Vec<Pixel> {
		let origin = body.anchors[side];
		let mut hand = pixels(&CATALOG.hand_styles["floating"], origin);

		if !held {
			return hand;
		}

		let pencil = optical && traits.prop == "pencil";
		let scale =
			if optical && matches!(traits.prop.as_str(), "pencil" | "blue-book" | "magnifier") {
				1.15
			} else {
				1.
			};
		let angle = if pencil { TAU / 30. } else { 0. };
		let mut prop = pixels(&CATALOG.props[&traits.prop], [0., 0.]);

		for pixel in &mut prop {
			let [x, y, w, h] = pixel.rect;
			let (cx, cy) = ((x + w / 2.) * scale, (y + h / 2.) * scale);

			pixel.rect = [
				origin[0] + cx * angle.cos() - cy * angle.sin() - w * scale / 2.,
				origin[1] + if pencil { -0.5 } else { -1. } + cx * angle.sin() + cy * angle.cos()
					- h * scale / 2.,
				w * scale,
				h * scale,
			];
			pixel.angle = angle;
		}

		if pencil {
			prop.extend(hand);

			prop
		} else {
			hand.extend(prop);

			hand
		}
	}
}

impl Drawing {
	pub(crate) fn draw(
		&self,
		painter: &mut Painter,
		origin: [f32; 2],
		edge: f32,
		frame: (State, f32),
		alpha: f32,
		density: f32,
	) {
		let (state, seconds) = frame;
		let pose = state.pose(seconds, self.held_right);
		let grid = Grid::new(edge, density);
		let [x, y] = origin.map(|v| grid.snap(v));
		let mut paint = |pixel: &Pixel, offset: [f32; 2], size: f32, opacity: f32| {
			let [dx, dy] = grid.offset(offset);

			grid.paint(painter, pixel, [x + dx, y + dy], size, opacity * alpha);
		};

		for (index, pixel) in self.particles.iter().enumerate() {
			let particle = state.particle(seconds, index);

			paint(pixel, particle.offset, particle.size, particle.opacity);
		}
		for (pixels, offset) in
			[(&self.cloud, pose.cloud), (&self.left, pose.left), (&self.right, pose.right)]
		{
			for pixel in pixels {
				paint(pixel, offset, 1., 1.);
			}
		}

		let eye_offset = pose.eye_offset();

		for eye in &self.eyes {
			paint(&eye.eye(pose.blink), eye_offset, 1., 1.);
		}
	}
}

/// Each graph actor owns its clock. A snapshot can update text without resetting the pose.
#[derive(Clone, Copy, PartialEq)]
pub(crate) struct Actor {
	state: State,
	changed: Instant,
	arrival: bool,
	phase: f32,
}
impl Actor {
	pub(crate) fn new(seed: &str, status: &str, now: Instant) -> Self {
		Self {
			state: State::for_status(status),
			changed: now,
			arrival: false,
			phase: (hash(seed) % 5_800) as f32 / 1_000.,
		}
	}

	pub(crate) fn update(&mut self, status: &str, now: Instant) {
		let state = State::for_status(status);

		if self.state == State::Done && state == State::Idle {
			if now.duration_since(self.changed).as_secs_f32() >= 2.2 {
				self.state = State::Idle;
			}
		} else if state != self.state {
			self.arrival = state == State::Working;

			let completed = self.state == State::Working
				&& matches!(status, "Idle" | "Marked complete" | "Reply received");

			self.state = if completed { State::Done } else { state };
			self.changed = now;
		}
	}

	pub(crate) fn sample(self, now: Instant, reduced: bool) -> (State, f32) {
		if reduced {
			return (State::Idle, 0.);
		}

		let seconds = now.saturating_duration_since(self.changed).as_secs_f32();

		if self.arrival && self.state == State::Working && seconds < 0.9 {
			return (State::Hopping, seconds);
		}
		if self.state == State::Done && seconds < 2.2 {
			return (State::Done, seconds);
		}
		if self.state == State::Still {
			return (State::Still, 0.);
		}

		(if self.state == State::Done { State::Idle } else { self.state }, seconds + self.phase)
	}
}

/// Preserve a ready surface across refreshes. Delay feedback on a cold read so
/// a fast snapshot never paints a transient loader or fades a settled view.
#[derive(Clone, Copy)]
pub(crate) struct Arrival {
	pending: Memo<bool>,
	shown: Signal<bool>,
	workspace: bool,
}
impl Arrival {
	pub(crate) fn new(workspace: bool, waiting: impl Fn() -> bool + 'static) -> Self {
		let pending = prelude::computed(waiting);
		let shown = prelude::signal(false);

		prelude::effect(move || {
			if pending.get() {
				prelude::spawn(async move {
					prelude::timer(Duration::from_millis(if workspace { 120 } else { 250 })).await;

					if pending.get_untracked() {
						shown.set(true);
					}
				});
			}
		});

		Self { pending, shown, workspace }
	}

	pub(crate) fn reveal(self, body: View) -> View {
		body.opacity(move || if self.pending.get() { 0. } else { 1_f32 })
			.transition_opacity()
			.duration(move || {
				if self.shown.get() && !self.pending.get() && !settings::reduced_motion() {
					160_f32
				} else {
					0.
				}
			})
	}

	pub(crate) fn feedback(self) -> impl IntoElement {
		let workspace = self.workspace;

		prelude::when(
			move || self.pending.get(),
			move || {
				let (label, edge) = if workspace {
					("Opening workspace", 48.)
				} else {
					("Loading conversation", 32.)
				};
				let started = Instant::now();
				let row = prelude::view()
					.role(AccessibilityRole::Status)
					.label(label)
					.min_h(prelude::px(24.))
					.items_center()
					.flex_none()
					.gap(prelude::px(8.));
				let row = if workspace {
					row.child(indicator(State::Opening, State::Opening, started, edge))
				} else {
					row.flex_row().child(inline_indicator(
						State::Opening,
						State::Opening,
						started,
						edge,
					))
				};

				prelude::view()
					.absolute()
					.inset_0()
					.items_center()
					.justify_center()
					.opacity(move || if self.shown.get() { 1_f32 } else { 0. })
					.transition_opacity()
					.duration(|| if settings::reduced_motion() { 0. } else { 120_f32 })
					.child(row.child(sweep(label, started, true, 11.)))
			},
		)
	}
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Catalog {
	bodies: BTreeMap<String, Body>,
	palettes: BTreeMap<String, BTreeMap<String, String>>,
	expressions: BTreeMap<String, Part>,
	accessories: BTreeMap<String, Part>,
	props: BTreeMap<String, Part>,
	hand_styles: BTreeMap<String, Part>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Body {
	first_row: usize,
	rows: Vec<[f32; 2]>,
	shade: Vec<[f32; 4]>,
	highlight: Vec<[f32; 4]>,
	particles: Vec<[f32; 4]>,
	anchors: BTreeMap<String, [f32; 2]>,
}

#[derive(Deserialize)]
struct Part {
	rects: Vec<(f32, f32, f32, f32, String)>,
	anchor: Option<String>,
}

#[derive(Debug, Eq, PartialEq)]
struct Traits {
	palette: String,
	expression: String,
	accessory: String,
	prop: String,
	held_right: bool,
}
impl Traits {
	fn for_seed(seed: &str) -> Self {
		Self {
			palette: pick(seed, "palette", &CATALOG.palettes),
			expression: pick(seed, "expression", &CATALOG.expressions),
			accessory: pick(seed, "accessory", &CATALOG.accessories),
			prop: pick(seed, "prop", &CATALOG.props),
			held_right: hash(&format!("{seed}:held-side")) % 2 == 1,
		}
	}
}

#[derive(Clone, Copy)]
struct Pixel {
	rect: [f32; 4],
	color: u32,
	angle: f32,
}
impl Pixel {
	fn eye(self, blink: bool) -> Self {
		let [x, _, w, _] = self.rect;

		if blink { Self { rect: [x, 17.3, w, 0.45], ..self } } else { self }
	}
}

#[derive(Clone, Copy, PartialEq)]
struct Grid {
	unit: f32,
	density: f32,
}
impl Grid {
	fn new(edge: f32, density: f32) -> Self {
		Self { unit: edge / 32., density }
	}

	fn snap(self, value: f32) -> f32 {
		(value * self.density).round() / self.density
	}

	// Move an entire piece by one physical-pixel translation. Rounding after
	// adding a subpixel pose would deform the outline as it moves.
	fn offset(self, by: [f32; 2]) -> [f32; 2] {
		by.map(|v| self.snap(v * self.unit))
	}

	fn rect(self, pixel: &Pixel, origin: [f32; 2], size: f32) -> [f32; 4] {
		let [x, y, w, h] = pixel.rect;
		let edge = |v: f32| {
			let position = v * self.unit;

			if pixel.angle == 0. { self.snap(position) } else { position }
		};
		let left = origin[0] + edge(x + w * (1. - size) / 2.);
		let top = origin[1] + edge(y + h * (1. - size) / 2.);
		let right = origin[0] + edge(x + w * (1. + size) / 2.);
		let bottom = origin[1] + edge(y + h * (1. + size) / 2.);

		[left, top, right - left, bottom - top]
	}

	fn paint(self, brush: &mut Painter, pixel: &Pixel, origin: [f32; 2], size: f32, opacity: f32) {
		let [left, top, w, h] = self.rect(pixel, origin, size);
		let a = alpha(opacity);

		if a == 0 || w <= 0. || h <= 0. {
			return;
		}

		let p = mem::take(brush).fill_color(prelude::rgba((pixel.color << 8) | a));

		*brush = if pixel.angle == 0. {
			p.fill_rect(prelude::px(left), prelude::px(top), prelude::px(w), prelude::px(h))
		} else {
			p.save()
				.translate(prelude::px(left + w / 2.), prelude::px(top + h / 2.))
				.rotate(pixel.angle)
				.fill_rect(
					prelude::px(-w / 2.),
					prelude::px(-h / 2.),
					prelude::px(w),
					prelude::px(h),
				)
				.restore()
		};
	}
}

/// The body sits high within the sprite to leave room for the gesture. Align
/// it with the text once, keeping the full canvas and its movement intact.
pub(crate) fn inline_indicator(action: State, pose: State, started: Instant, edge: f32) -> View {
	prelude::view()
		.relative()
		.top(prelude::px(2.))
		.flex_none()
		.child(indicator(action, pose, started, edge))
}

pub(crate) fn label(
	status: &'static str,
	started: Instant,
	sweep_enabled: bool,
) -> impl IntoElement {
	sweep(status, started, sweep_enabled, 12.)
}

pub(crate) fn portrait(seed: String, edge: f32) -> impl IntoElement {
	prelude::dynamic(move || {
		let drawing = Drawing::new(&seed, ColorScheme::current());
		let started = Instant::now();
		let actor = Actor::new(&seed, "Idle", started);
		let time = prelude::signal(started);
		let reduced = settings::reduced_motion();

		if !reduced {
			prelude::spawn(async move {
				loop {
					prelude::timer(Duration::from_millis(42)).await;

					time.set(prelude::next_frame().await);
				}
			});
		}

		prelude::canvas(move || {
			let mut p = Painter::new();

			drawing.draw(
				&mut p,
				[0., 0.],
				edge,
				actor.sample(time.get(), reduced),
				1.,
				prelude::pixel_ratio(),
			);

			p
		})
		.w(prelude::px(edge * 1.25))
		.h(prelude::px(edge))
		.flex_none()
	})
}

fn alpha(opacity: f32) -> u32 {
	(opacity * 255.).round().clamp(0., 255.) as u32
}

fn hash(value: &str) -> u32 {
	value.bytes().fold(0x811c_9dc5, |hash, byte| (hash ^ u32::from(byte)).wrapping_mul(0x0100_0193))
}

fn pick<T>(seed: &str, category: &str, choices: &BTreeMap<String, T>) -> String {
	choices
		.keys()
		.max_by_key(|id| hash(&format!("{seed}:{category}:{id}")))
		.expect("catalog choices")
		.clone()
}

/// Share the actor and label clock through live updates and the reply footer handoff.
fn indicator(action: State, pose: State, started: Instant, edge: f32) -> impl IntoElement {
	prelude::dynamic(move || {
		let theme = ColorScheme::current();
		let main = Drawing::activity(action, theme, false);
		let peer =
			(action == State::Handoff).then(|| Drawing::activity(State::Waiting, theme, true));
		let width = edge * if peer.is_some() { 3.6 } else { 1.25 };
		let reduced = settings::reduced_motion();
		let elapsed = prelude::signal(started.elapsed().as_secs_f32());

		if !reduced && pose != State::Still {
			prelude::spawn(async move {
				loop {
					let now = prelude::next_frame().await;
					let t = now.saturating_duration_since(started).as_secs_f32();

					#[cfg(feature = "desktop-benchmark")]
					crate::workspace::benchmark::refresh::Probe::Working.frame(now);
					elapsed.set(t);

					if pose == State::Done && t >= 2.2 {
						break;
					}
				}
			});
		}

		prelude::canvas(move || {
			let mut brush = Painter::new();
			let density = prelude::pixel_ratio().max(1.);
			let seconds = elapsed.get();

			#[cfg(feature = "desktop-benchmark")]
			crate::workspace::benchmark::refresh::Probe::Working.updated();

			let frame = |state| {
				if reduced {
					(State::Idle, 0.)
				} else if state == State::Done && seconds >= 2.2 {
					(State::Still, 0.)
				} else {
					(state, seconds)
				}
			};

			if let Some(peer) = peer.as_ref() {
				if !reduced {
					let phase = (seconds / 2.4).rem_euclid(1.);
					let opacity = (phase / 0.15).min(1.) * ((1. - phase) / 0.15).min(1.);
					let color = theme.loading_mascot_colors(false).light;

					brush = brush
						.fill_color(prelude::rgba((color << 8) | (opacity * 255.).round() as u32))
						.fill_rect(
							prelude::px(edge * (1.17 + phase * 1.3)),
							prelude::px(edge * 0.55),
							prelude::px(edge / 8.),
							prelude::px(edge / 8.),
						);
				}

				peer.draw(
					&mut brush,
					[width - edge * 1.25, 0.],
					edge,
					frame(State::Waiting),
					1.,
					density,
				);
			}

			main.draw(&mut brush, [0., 0.], edge, frame(pose), 1., density);

			brush
		})
		.w(prelude::px(width))
		.h(prelude::px(edge))
		.flex_none()
	})
}

fn sweep(
	status: &'static str,
	started: Instant,
	sweep_enabled: bool,
	size: f32,
) -> impl IntoElement {
	prelude::dynamic(move || {
		let line = prelude::text("")
			.text_size(prelude::px(size))
			.line_height(prelude::px(18.))
			.text_color(move || prelude::rgb(settings::muted()));

		if settings::reduced_motion() || !sweep_enabled {
			return line.child(status);
		}

		let sweep = prelude::signal(-1_f32);

		prelude::spawn(async move {
			loop {
				let time =
					prelude::next_frame().await.saturating_duration_since(started).as_secs_f32();
				let phase = (time - 0.7).rem_euclid(3.2);

				sweep.set(if phase <= 1.15 { phase / 1.15 * 1.5 - 0.25 } else { -1. });
			}
		});

		let face = format!("{size}px {}", settings::font_family());
		let width = prelude::measure_text(&face, status).0.max(1.);

		line.children(status.grapheme_indices(true).map(move |(start, letter)| {
			let x = |i| prelude::measure_text(&face, &status[..i]).0;
			let center = (x(start) + x(start + letter.len())) / (width * 2.);

			prelude::text(letter).text_color(move || {
				let light = (1. - (center - sweep.get()).abs() / 0.26).clamp(0., 1.);

				prelude::rgb(settings::muted())
					.blend(prelude::rgb(settings::ink()).alpha(light * 0.9))
			})
		}))
	})
}

#[cfg(test)]
mod actor_tests {
	use std::time::{Duration, Instant};

	use crate::cloudlet::{Actor, State};

	#[test]
	fn dock_motion_survives_refresh_and_celebrates_a_returned_reply_once() {
		let start = Instant::now();
		let at = |ms| start + Duration::from_millis(ms);

		for finished in ["Reply received", "Marked complete", "Idle"] {
			let mut actor = Actor::new("guide", "Waiting", start);

			actor.update("Running", at(20));
			actor.update("Running", at(820));

			assert_eq!(actor.sample(at(830), false).0, State::Hopping);
			assert_eq!(actor.sample(at(950), false).0, State::Working);
			assert_eq!(actor.sample(at(950), true), (State::Idle, 0.));

			actor.update(finished, at(1_200));
			actor.update(finished, at(2_100));

			assert_eq!(actor.sample(at(2_200), false).0, State::Done);
			assert_eq!(actor.sample(at(3_500), false).0, State::Idle);

			actor.update("Status unavailable", at(3_700));

			assert_eq!(actor.sample(at(3_700), false).0, State::Attention);
		}
	}
}
