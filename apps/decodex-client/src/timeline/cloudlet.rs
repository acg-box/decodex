//! Approved pixel companion, on its original 40 by 32 grid. Only this canvas ticks.
use std::{
	sync::LazyLock,
	time::{Duration, Instant},
};

use nsh_core::prelude::{
	IntoElement, Painter, ParentElement, Styled, canvas, dynamic, next_frame, pixel_ratio, px, rgb,
	rgba, set_interval, set_timeout, signal, spawn, text,
};
use unicode_segmentation::UnicodeSegmentation;

#[derive(Clone, Copy)]
enum Layer {
	Cloud,
	Eye,
	Left,
	Right,
	Particle(usize),
}

struct Pixel {
	rect: [f32; 4],
	tone: usize,
	layer: Layer,
}

static ART: LazyLock<Vec<Pixel>> = LazyLock::new(|| {
	let catalog: serde_json::Value =
		serde_json::from_str(include_str!("../../../../assets/mascots/cloudlets/catalog.json"))
			.expect("Cloudlets catalog");
	let body = &catalog["bodies"]["original"];
	let rows: Vec<[f32; 2]> = serde_json::from_value(body["rows"].clone()).expect("body rows");
	let first = body["firstRow"].as_u64().expect("first body row") as f32;
	let mut art = Vec::new();
	let rectangles = |part: &str| -> Vec<[f32; 4]> {
		serde_json::from_value(body[part].clone()).expect("body details")
	};
	let accents = [rectangles("highlight"), rectangles("shade")];
	for (row, [x, w]) in rows.into_iter().enumerate() {
		let y = first + row as f32;
		art.push(Pixel { rect: [x, y, w, 1.], tone: 0, layer: Layer::Cloud });
		for (i, rects) in accents.iter().enumerate() {
			for &[left, top, width, height] in rects {
				let start = left.max(x);
				let end = (left + width).min(x + w);
				if top <= y && y < top + height && end > start {
					art.push(Pixel {
						rect: [start, y, end - start, 1.],
						tone: i + 1,
						layer: Layer::Cloud,
					});
				}
			}
		}
	}
	for (layer, anchor, part) in [
		(Layer::Eye, "face", &catalog["expressions"]["square"]),
		(Layer::Left, "leftHand", &catalog["handStyles"]["floating"]),
		(Layer::Right, "rightHand", &catalog["handStyles"]["floating"]),
	] {
		let [ox, oy]: [f32; 2] =
			serde_json::from_value(body["anchors"][anchor].clone()).expect("anchor");
		let rects: Vec<(f32, f32, f32, f32, String)> =
			serde_json::from_value(part["rects"].clone()).expect("floating hands and eyes");
		for (x, y, w, h, fill) in rects {
			let tone = match fill.as_str() {
				"light" => 1,
				"shade" => 2,
				"ink" => 3,
				_ => 0,
			};
			art.push(Pixel { rect: [ox + x, oy + y, w, h], tone, layer });
		}
	}
	for (i, rect) in rectangles("particles").into_iter().enumerate() {
		art.push(Pixel { rect, tone: 1, layer: Layer::Particle(i) });
	}
	art
});

fn draw(seconds: f32, still: bool) -> Painter {
	let dark = crate::dark();
	let colors = if dark {
		[0x9bdbfa, 0xe0f6ff, 0x4caee6, 0x172332]
	} else {
		[0x79b0cf, 0xc1dfef, 0x4386af, 0x172332]
	};
	let density = pixel_ratio().max(1.);
	let snap = |v: f32| (v * 18. / 32. * density).round() / density;
	let phase = ((seconds + 0.35) / 1.4).fract();
	let bob = if !still && ((0.18..0.32).contains(&phase) || (0.68..0.82).contains(&phase)) {
		-1.
	} else {
		0.
	};
	let blink = seconds % 5.8;
	let mut brush = Painter::new();
	for pixel in ART.iter() {
		let [x, mut y, w, mut h] = pixel.rect;
		let mut color = colors[pixel.tone];
		let mut alpha = 1_f32;
		let (dx, dy) = match pixel.layer {
			Layer::Cloud => (0., bob),
			Layer::Eye => {
				if (2.05..2.20).contains(&blink) || (2.33..2.42).contains(&blink) {
					y = 17.3;
					h = 0.7;
				}
				(0., bob)
			},
			Layer::Left | Layer::Right if !still => {
				let right = matches!(pixel.layer, Layer::Right);
				let t = ((seconds + if right { 0.35 } else { 0. }) / 0.7).fract();
				let waving = (0.42..0.86).contains(&t);
				let side = if right { 1. } else { -1. };
				let dy = if !right && (0.42..0.64).contains(&t) {
					-2.
				} else if (0.24..0.86).contains(&t) {
					-1.
				} else {
					0.
				};
				(if waving { side } else { 0. }, dy)
			},
			Layer::Particle(i) => {
				if !dark {
					color = colors[2];
				}
				let t = (seconds / 2.8 + i as f32 / 4.).fract();
				let drift =
					[0.25, 0.4, 0.55, 0.7, 0.85].iter().filter(|&&start| t >= start).count() as f32;
				alpha = if still { 0.65 } else { (t / 0.12).min((0.94 - t) / 0.39).clamp(0., 1.) };
				(
					if i == 3 { drift - 6. } else { drift },
					match i {
						2 => -3.,
						3 => 1.,
						_ => -2.,
					} - drift,
				)
			},
			_ => (0., 0.),
		};
		brush = brush.fill_color(rgba((color << 8) | (255. * alpha) as u32)).fill_rect(
			px(snap(x) + snap(dx)),
			px(snap(y) + snap(dy)),
			px(snap(x + w) - snap(x)),
			px(snap(y + h) - snap(y)),
		);
	}
	brush
}

pub(super) fn indicator() -> impl IntoElement {
	dynamic(|| {
		let still = crate::settings::reduced_motion();
		let seconds = signal(0_f32);
		if !still {
			let start = Instant::now();
			set_interval(Duration::from_millis(50), move || {
				seconds.set(start.elapsed().as_secs_f32())
			});
		}
		canvas(move || draw(seconds.get(), still)).w(px(22.5)).h(px(18.)).flex_none()
	})
}

/// Keep one shaped line while the highlight moves across its glyphs. No
/// display frames are requested during the quiet part of the 3.2 s cycle.
pub(super) fn label(status: &'static str) -> impl IntoElement {
	dynamic(move || {
		let line = text("")
			.text_size(px(12.))
			.line_height(px(18.))
			.text_color(move || rgb(super::muted()));
		if crate::settings::reduced_motion()
			|| !matches!(status, "Working" | "Checking the response…")
		{
			return line.child(status);
		}
		let sweep = signal(-1_f32);
		let animate = move || {
			let started = Instant::now();
			spawn(async move {
				loop {
					let t =
						next_frame().await.saturating_duration_since(started).as_secs_f32() / 1.15;
					if t >= 1. {
						sweep.set(-1.);
						break;
					}
					sweep.set(t * 1.5 - 0.25);
				}
			});
		};
		set_timeout(Duration::from_millis(700), move || {
			animate();
			set_interval(Duration::from_millis(3200), animate);
		});
		let count = status.graphemes(true).count() as f32;
		line.children(status.graphemes(true).enumerate().map(move |(index, letter)| {
			let center = (index as f32 + 0.5) / count;
			text(letter).text_color(move || {
				let light = (1. - (center - sweep.get()).abs() / 0.26).clamp(0., 1.);
				rgb(super::muted()).blend(rgb(super::ink()).alpha(light * 0.9))
			})
		}))
	})
}
