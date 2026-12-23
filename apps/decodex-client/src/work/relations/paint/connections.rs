//! Keep moving call indicators separate from the paths and their captions.
use super::{
	super::{ConnectionLabel, Route, card::Rect, links::Link},
	Sheet, Stage, box_at, layer, typeface,
};
use crate::settings::{self, palette};
use nsh_core::{
	canvas::Drawing,
	prelude::{
		Element, Memo, Painter, ParentElement, PointerEvents, Signal, Styled, View, canvas,
		dynamic, point, px, rgb, rgba, view,
	},
};
use std::{rc::Rc, time::Instant};

#[derive(PartialEq)]
pub(super) struct Ink {
	paths: Drawing,
	flows: Vec<Rc<Route>>,
	captions: Drawing,
}

impl Ink {
	pub(super) fn moving(&self) -> bool {
		!self.flows.is_empty()
	}
}

pub(super) fn draw(stage: Stage, sheet: Sheet) -> Ink {
	let mut flows = Vec::new();
	let mut captions = Painter::new();
	let mut p = Painter::new();
	let graph = stage.picture.get().0;
	let c = sheet.projection();
	let picked = stage.picked.get();
	let context = stage.hover.get().unwrap_or_else(|| picked.key().to_owned());
	let pos = |(x, y): (f32, f32)| (x * c.zoom + c.pan.0, y * c.zoom + c.pan.1);
	let pt = |q| {
		let (x, y) = pos(q);
		point(px(x), px(y))
	};
	let colors = palette();
	for link in graph.links(
		c,
		&context,
		&picked,
		stage.options.get().presentation,
		stage.client.connected.get(),
	) {
		let Link { base: edge, fact, route, active, local, alpha: a, label } = link;
		let reverse = (fact.from != edge.from).then(|| Rc::new(route.reversed()));
		let path = reverse.as_ref().unwrap_or(route);
		let color = if local {
			colors.blue
		} else if active {
			fact.kind.color(colors)
		} else {
			edge.kind.color(colors)
		};
		p = p
			.save()
			.global_alpha(a)
			.stroke_color(rgb(color))
			.line_width(if local || !edge.kind.hierarchy() { 1.6 } else { 1.1 });
		if let Some((on, off)) = fact.kind.pattern() {
			p = p.line_dash(&[px(on), px(off)]);
		}
		p = p.begin_path();
		for curve in &path.ink {
			let (x, y) = pos(curve.start);
			p = p.move_to(x, y).bezier_curve_to(pt(curve.first), pt(curve.second), pt(curve.end));
		}
		p = p.stroke().restore();
		if path.ink_arrow
			&& let Some(last) = path.curves.last()
		{
			let (x, y) = pos(last.end);
			let angle = (last.end.1 - last.second.1).atan2(last.end.0 - last.second.0);
			let r = (7. * c.zoom).max(4.);
			p = p
				.save()
				.translate(x, y)
				.rotate(angle)
				.global_alpha(a)
				.fill_color(rgb(color))
				.begin_path()
				.move_to(0., 0.)
				.line_to(-r, -r * 0.42)
				.line_to(-r, r * 0.42)
				.close_path()
				.fill()
				.restore();
		}
		if active && fact.in_progress && !settings::reduced_motion() {
			flows.push(Rc::clone(path));
		}
		if let Some((label, r)) = label {
			let (x, y) = (r.x + r.width / 2., r.y + r.height / 2.);
			captions = typeface(captions, ConnectionLabel::FONT_SIZE * c.zoom)
				.begin_path()
				.round_rect(box_at(r.x, r.y, r.width, r.height), px(3. * c.zoom))
				.fill_color(rgba(palette().surface_overlay_material))
				.fill()
				.fill_color(rgb(fact.kind.color(colors)))
				.fill_text(&label.text, x, y);
		}
	}
	Ink { paths: p.finish(), flows, captions: captions.finish() }
}

fn flow_window(total: f32, phase: f32) -> Option<(f32, f32, f32)> {
	const TRAIL: f32 = 56.;

	let distance = phase * (total + TRAIL);
	let tail = (distance - TRAIL).clamp(0., total);
	let head = distance.min(total);
	let visible = head - tail;

	if visible <= 0. {
		return None;
	}

	let t = (visible / (TRAIL / 2.)).min(1.);

	Some((tail, head, t * t * (3. - 2. * t)))
}

pub(super) fn layers(ink: Memo<Ink>, sheet: Memo<Sheet>, clock: Signal<Instant>) -> View {
	let start = Instant::now();
	view()
		.absolute()
		.inset_0()
		.pointer_events(PointerEvents::None)
		.child(layer(move || ink.with(|ink| ink.paths.clone().into())))
		.child(dynamic(move || {
			ink.with(|ink| {
				if !ink.moving() {
					return Vec::new();
				}
				let elapsed = clock.get().saturating_duration_since(start);
				let phase = (elapsed.as_secs_f32() / 2.75).fract();
				let sheet = sheet.get();
				let color = palette().blue;
				ink.flows
					.iter()
					.enumerate()
					.filter_map(|(index, path)| {
						let (bounds, p) = trail(path, sheet, phase, color)?;
						Some(
							canvas(p)
								.key(format!("{index}/{}", elapsed.as_nanos()))
								.absolute()
								.left(px(bounds.x))
								.top(px(bounds.y))
								.w(px(bounds.width))
								.h(px(bounds.height))
								.pointer_events(PointerEvents::None),
						)
					})
					.collect::<Vec<_>>()
			})
		}))
		.child(layer(move || ink.with(|ink| ink.captions.clone().into())))
}

// A call travels 56 points at a time. Its raster only needs those samples
// and a stroke margin, regardless of the length of the route.
fn trail(path: &Route, sheet: Sheet, phase: f32, color: u32) -> Option<(Rect, Painter)> {
	let c = sheet.projection();
	let total = path.samples.last()?.1 * c.zoom;
	let (tail, head, alpha) = flow_window(total, phase)?;
	let samples: [(f32, f32); 17] = std::array::from_fn(|i| {
		let (x, y) = path.at((tail + (head - tail) * (i as f32 / 16.)) / total);
		(x * c.zoom + c.pan.0, y * c.zoom + c.pan.1)
	});
	let (mut x0, mut y0) = samples[0];
	let (mut x1, mut y1) = samples[0];
	for &(x, y) in &samples[1..] {
		x0 = x0.min(x);
		x1 = x1.max(x);
		y0 = y0.min(y);
		y1 = y1.max(y);
	}
	let (w, h) = sheet.size();
	if x0 > w + 2. || y0 > h + 2. || x1 < -2. || y1 < -2. {
		return None;
	}
	let (left, top) = (x0.floor() - 2., y0.floor() - 2.);
	let mut p = Painter::new()
		.stroke_color(rgb(color))
		.global_alpha(alpha)
		.line_width(1.75)
		.begin_path()
		.move_to(samples[0].0 - left, samples[0].1 - top);
	for &(x, y) in &samples[1..] {
		p = p.line_to(x - left, y - top);
	}
	let rect = Rect { x: left, y: top, width: x1.ceil() + 2. - left, height: y1.ceil() + 2. - top };
	Some((rect, p.stroke()))
}

#[cfg(test)]
mod tests {
	use super::{Route, Sheet, flow_window, trail};
	use crate::work::relations::Camera;

	#[test]
	fn a_call_fades_at_both_ends_and_keeps_its_length_at_full_strength() {
		assert_eq!(flow_window(224., 0.), None);
		assert_eq!(flow_window(224., 0.05), Some((0., 14., 0.5)));
		assert_eq!(flow_window(224., 0.5), Some((84., 140., 1.)));
		assert_eq!(flow_window(224., 0.95), Some((210., 224., 0.5)));
		assert_eq!(flow_window(224., 1.), None);
		assert_eq!(flow_window(0., 0.25), None);
	}

	#[test]
	fn the_trail_follows_the_call_direction_and_only_covers_the_visible_stroke() {
		let route = Route::curve((0., 48.), (200., 48.), (400., 48.), (600., 48.));
		let mut sheet = Sheet::covering(None, Camera::default(), (640., 180.));
		let (forward, _) = trail(&route, sheet, 0.25, 0).unwrap();
		let (back, _) = trail(&route.reversed(), sheet, 0.25, 0).unwrap();
		assert!(forward.contains(136., 48.) && back.contains(464., 48.));
		// The curve evaluation can land on either side of an integer.
		// Allow two points of padding and one outward rounding per edge.
		assert!(forward.width <= 56. + 6. && forward.height <= 6., "{forward:?}");
		sheet.camera.pan = (-200., 0.);
		assert!(trail(&route, sheet, 0.25, 0).is_none());
		let (visible, _) = trail(&route, sheet, 0.5, 0).unwrap();
		assert!(visible.contains(100., 48.));
	}
}
