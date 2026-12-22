//! Keep fixed ink, live actor pixels, and accessible targets in separate layers.
use super::{
	Camera, ConnectionLabel, GRID, Layout, Node, Stage,
	camera::Target,
	card,
	geometry::lines,
	groups,
	stream::{LINE, OperationKind},
	width,
};
use crate::{
	cloudlet::State,
	settings::{self, ink, muted, palette},
};
use nsh_core::{
	canvas::{CanvasTextAlign, CanvasTextBaseline},
	prelude::{
		AccessibilityRole, Accessible, Bounds, Interactive, Painter, ParentElement, PointerEvents,
		Points, Signal, Styled, View, canvas, dynamic, pixel_ratio, point, px, rgb, rgba, size,
		view,
	},
};
use std::{f32::consts::TAU, time::Instant};

fn box_at(x: f32, y: f32, w: f32, h: f32) -> Bounds<Points> {
	Bounds::new(point(px(x), px(y)), size(px(w), px(h)))
}
fn typeface(p: Painter, size: f32) -> Painter {
	p.font(&format!("{size}px {}", settings::font_family()))
		.text_align(CanvasTextAlign::Center)
		.text_baseline(CanvasTextBaseline::Middle)
}
fn grid(stage: Stage) -> Painter {
	let cam = stage.camera.get();
	let (w, h) = stage.viewport.get();
	let d = pixel_ratio().max(1.);
	let step = GRID * cam.zoom * (8. / (GRID * cam.zoom)).max(1.).log2().ceil().exp2();
	let mut p =
		Painter::new().fill_color(rgba(if crate::dark() { 0xffffff18 } else { 0x252c3918 }));
	let mut x = cam.pan.0.rem_euclid(step);
	while x < w {
		let mut y = cam.pan.1.rem_euclid(step);
		while y < h {
			p = p.fill_rect((x * d).round() / d, (y * d).round() / d, 1., 1.);
			y += step;
		}
		x += step;
	}
	p
}

fn scopes(mut p: Painter, graph: &super::Graph, cam: Camera, l: Layout, focus: &str) -> Painter {
	let scale = cam.zoom;
	let pan = cam.pan;
	for scope in &graph.scopes {
		let [x0, y0, x1, y1] = scope.bounds;
		let (left, right, top, bottom) =
			(x0 * scale + pan.0, x1 * scale + pan.0, y0 * scale + pan.1, y1 * scale + pan.1);
		let caption = scope.caption_rect(scale, pan, scope.caption_width()).filter(|_| !l.points());
		let active = scope.members.iter().any(|v| v == focus);
		let color = if active { palette().blue } else { muted() };
		let corner = 10_f32.min((right - left) / 4.);
		p = p
			.save()
			.stroke_color(rgb(color))
			.line_width(1.)
			.global_alpha(if active { 0.8 } else { 0.5 })
			.begin_path()
			.move_to(left, bottom - corner)
			.line_to(left, bottom);
		if let Some(r) = caption {
			let (a, b) = scope.title_gap(r, scale, pan);
			p = p.line_to(left + a, bottom).move_to(left + b, bottom);
		}
		p = p.line_to(right, bottom).line_to(right, bottom - corner);
		if active {
			p = p
				.move_to(left, top + corner)
				.line_to(left, top)
				.line_to(left + corner, top)
				.move_to(right - corner, top)
				.line_to(right, top)
				.line_to(right, top + corner);
		}
		p = p.stroke().restore();
		if let Some(r) = caption {
			p = typeface(p, 12.).fill_color(rgb(ink())).fill_text(
				&scope.title,
				r.x + r.width / 2.,
				bottom,
			);
		}
	}
	p
}

fn counters(mut p: Painter, hud: &super::data::Brief, l: Layout, center: f32, top: f32) -> Painter {
	let width = hud.hud_width(l);
	let y = top + l.spacing(card::PORTRAIT_HEIGHT) + l.gap();
	let left = center - width / 2.;
	let line = l.metric_line();
	let values = [hud.tokens.map(|n| n as f64), hud.time().map(|t| t as f64), hud.rate()];
	let colors = [palette().blue, palette().amber, palette().green];
	let limits = [2_000_000., 1_800_000., 100.];
	p = typeface(p, l.metric_size());
	for (i, label) in hud.labels().iter().enumerate() {
		let y = y + i as f32 * line;
		p = p.fill_color(rgba((colors[i] << 8) | 15)).fill_rect(left, y, width, line - l.gap());
		if let Some(v) = values[i] {
			let amount = l.pixel((width - 1.) * (v / limits[i]).clamp(0., 1.) as f32);
			p = p.fill_color(rgba((colors[i] << 8) | 66)).fill_rect(
				left + 0.5,
				y + 0.5,
				amount,
				line - l.gap() - 1.,
			);
		}
		p = p.fill_color(rgb(ink())).fill_text(label, center, y + line / 2.);
	}
	p
}

fn overview_point(
	mut p: Painter,
	node: &Node,
	camera: Camera,
	layout: Layout,
	focused: bool,
) -> Painter {
	let (x, y) = node.connection_center();
	let center = (x * camera.zoom + camera.pan.0, y * camera.zoom + camera.pan.1);
	let radius = layout.point_size() * camera.zoom / 2.;
	p = p
		.save()
		.global_alpha(1. - layout.card_presence())
		.begin_path()
		.fill_color(rgb(node.color))
		.arc(center.0, center.1, radius, 0., TAU)
		.fill();
	if focused {
		p = p
			.begin_path()
			.arc(center.0, center.1, radius + 1.5, 0., TAU)
			.line_width(1.)
			.stroke_color(rgb(palette().blue))
			.stroke();
	}
	if layout.points()
		&& let Some([_, top, _, _]) = node.identity
		&& let Some(row) = &node.row
	{
		let y = (node.y + top) * camera.zoom + camera.pan.1 + layout.title_line() / 2.;
		p = typeface(p, layout.title_size())
			.fill_color(rgb(if focused { ink() } else { muted() }))
			.fill_text(&row.number, center.0, y);
	}
	p.restore()
}

fn foreground(stage: Stage) -> Painter {
	let cam = stage.camera.get();
	let mut p = Painter::new();
	let graph = stage.picture.get().0;
	let picked = stage.picked.get();
	let focus = stage.hover.get().unwrap_or_else(|| picked.key().to_owned());
	let density = pixel_ratio().max(1.);
	let l = graph.layout.on_display(density);
	let (w, h) = stage.viewport.get();
	let scale = cam.zoom;
	let pan = cam.pan;
	p = scopes(p, &graph, cam, l, &focus);
	for node in &graph.nodes {
		let rect = node.screen_rect(scale, pan);
		if rect.x + rect.width < 0. || rect.x > w || rect.y > h || rect.y + rect.height < 0. {
			continue;
		}
		let Some(row) = &node.row else {
			if graph.reference_shown(&node.key, &focus) {
				let area = box_at(rect.x, rect.y, rect.width, rect.height);
				p = typeface(
					p.save()
						.begin_path()
						.round_rect(area, px(6.))
						.fill_color(rgba(palette().surface_overlay_material))
						.fill()
						.begin_path()
						.rect(area)
						.clip(),
					l.title_size(),
				)
				.fill_color(rgb(ink()))
				.fill_text(&node.title, rect.x + rect.width / 2., rect.y + rect.height / 3.)
				.fill_color(rgb(muted()))
				.fill_text(&node.status, rect.x + rect.width / 2., rect.y + rect.height * 0.70)
				.restore();
			}
			continue;
		};
		let selected = node.key == picked.key();
		let hovered = node.key == focus;
		let [a, _, c, _] = node.connection_bounds();
		let center = (a + c) * scale / 2. + pan.0;
		let (_, origin_y) = l.header_origin(node.activity.height / LINE);
		let top = rect.y + origin_y * scale;
		if l.card_presence() < 1. {
			p = overview_point(p, node, cam, l, selected || hovered);
			if l.points() {
				continue;
			}
		}
		if selected || hovered {
			p = p
				.save()
				.translate(center, top + l.spacing(42.))
				.scale(1., 0.115)
				.begin_path()
				.arc(0., 0., l.spacing(22.), 0., TAU)
				.stroke_color(rgb(palette().blue))
				.line_width(if selected { 3.5 } else { 2. })
				.stroke()
				.restore();
		}
		if !l.overview() {
			p = counters(p, &row.brief, l, center, top);
		}
		if picked.actor_key() != Some(node.key.as_str())
			&& let Some([_, y, _, _]) = node.identity
		{
			let y = rect.y + y * scale + l.title_line() / 2.;
			let captions = if l.activity_visible() {
				lines(&node.assignment, l.caption_width(), l.activity_size())
			} else {
				vec![]
			};
			let body = captions.iter().map(|s| width(s, l.activity_size())).fold(0., f32::max);
			let number = width(&row.number, l.title_size());
			let text_width = number + 7. + if body > 0. { 6. + body } else { 0. };
			let start = center - text_width / 2.;
			p = typeface(p.save(), l.title_size())
				.global_alpha(l.label_opacity())
				.begin_path()
				.fill_color(rgb(node.color))
				.arc(start + 2., y, 2., 0., TAU)
				.fill()
				.text_align(CanvasTextAlign::Left)
				.fill_color(rgb(muted()))
				.fill_text(&row.number, start + 7., y);
			for (i, line) in captions.iter().enumerate() {
				p = p.fill_color(rgb(ink())).fill_text(
					line,
					start + number + 13.,
					y + l.title_line() * i as f32,
				);
			}
			p = p.restore();
		}
		p = speech(p, node, cam, l);
	}
	p
}

fn speech(mut p: Painter, node: &Node, cam: Camera, l: Layout) -> Painter {
	let Some([left, top, right, _]) = node.speech else { return p };
	let center = (node.x + (left + right) / 2.) * cam.zoom + cam.pan.0;
	let y = (node.y + top) * cam.zoom + cam.pan.1;
	let w = (right - left) * cam.zoom;
	let x = center - w / 2.;
	let h = node.activity.height / LINE * l.activity_line();
	if h <= 1. || w <= 1. {
		return p;
	}
	let pad = l.bubble_padding();
	let (_, tip) = l.speech_tip(h);
	for line in &node.activity.lines {
		if line.opacity <= 0. {
			continue;
		}
		let y = y + line.y * l.activity_line() / LINE;
		let tone = match line.kind {
			OperationKind::Result => palette().green,
			OperationKind::Question => palette().amber,
			_ => muted(),
		};
		let mark = match line.kind {
			OperationKind::Result => "✓",
			OperationKind::Question => "?",
			OperationKind::Message => "↳",
			OperationKind::Action => "›_",
		};
		p = p.save().global_alpha(line.opacity);
		if line.kind != OperationKind::Result {
			p = p
				.fill_color(rgba(palette().surface_raised_material))
				.begin_path()
				.round_rect(box_at(x, y, w, h), px(8.))
				.fill()
				.begin_path()
				.move_to(center - tip, y + h)
				.line_to(center, y + h + tip)
				.line_to(center + tip, y + h)
				.fill();
		}
		p = typeface(p.begin_path().rect(box_at(x, y, w, h)).clip(), l.activity_size());
		let baseline = y + pad + l.activity_line() / 2.;
		p = p
			.fill_color(rgb(tone))
			.fill_text(mark, x + pad + l.title_size() / 2., baseline)
			.text_align(CanvasTextAlign::Left)
			.fill_color(rgb(ink()));
		for (i, part) in lines(&line.text, l.text_width(), l.activity_size()).iter().enumerate() {
			p = p.fill_text(
				part,
				x + pad + l.title_size() + 5.,
				baseline + l.activity_line() * i as f32,
			);
		}
		p = p.restore();
	}
	p
}

fn links(stage: Stage, clock: Signal<Instant>, start: Instant) -> Painter {
	let mut p = Painter::new();
	let graph = stage.picture.get().0;
	let c = stage.camera.get();
	let picked = stage.picked.get();
	let context = stage.hover.get().unwrap_or_else(|| picked.key().to_owned());
	let pos = |(x, y): (f32, f32)| (x * c.zoom + c.pan.0, y * c.zoom + c.pan.1);
	let pt = |q| {
		let (x, y) = pos(q);
		point(px(x), px(y))
	};
	for link in graph.links(
		c,
		&context,
		&picked,
		stage.options.get().presentation,
		stage.client.connected.get(),
	) {
		let super::links::Link { base: edge, fact, route, active, local, alpha: a, label } = link;
		let reverse = (fact.from != edge.from).then(|| route.reversed());
		let path = reverse.as_ref().unwrap_or(route);
		let color = if local {
			palette().blue
		} else if active {
			fact.color
		} else {
			edge.color
		};
		p = p.save().global_alpha(a).stroke_color(rgb(color)).line_width(if local {
			1.6
		} else {
			1.
		});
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
			let elapsed = clock.get().saturating_duration_since(start).as_secs_f32();
			let total = path.samples.last().map_or(0., |s| s.1) * c.zoom;
			if let Some((tail, head, alpha)) = flow_window(total, (elapsed / 2.75).fract()) {
				p = p
					.save()
					.stroke_color(rgb(palette().blue))
					.global_alpha(alpha)
					.line_width(1.75)
					.begin_path();
				for i in 0..=16 {
					let (x, y) = pos(path.at((tail + (head - tail) * (i as f32 / 16.)) / total));
					p = if i == 0 { p.move_to(x, y) } else { p.line_to(x, y) };
				}
				p = p.stroke().restore();
			}
		}
		if let Some((label, r)) = label {
			let (x, y) = (r.x + r.width / 2., r.y + r.height / 2.);
			p = typeface(p, ConnectionLabel::FONT_SIZE * c.zoom)
				.begin_path()
				.round_rect(box_at(r.x, r.y, r.width, r.height), px(3. * c.zoom))
				.fill_color(rgba(palette().surface_overlay_material))
				.fill()
				.fill_color(rgb(fact.color))
				.fill_text(&label.text, x, y);
		}
	}
	p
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

fn actors(stage: Stage, time: Signal<Instant>) -> Painter {
	let graph = stage.picture.get().0;
	let c = stage.camera.get();
	let (w, h) = stage.viewport.get();
	let mut p = Painter::new();
	let density = pixel_ratio().max(1.);
	let layout = graph.layout.on_display(density);
	if layout.points() {
		return p;
	}
	let reduced = settings::reduced_motion();
	let travel = stage.travel.with(|t| t.as_ref().map(|m| m.start));
	stage.actors.with(|actors| {
		for node in &graph.nodes {
			let Some(sprite) = actors.get(&node.key) else { continue };
			let (a, b) = layout.header_origin(node.activity.height / LINE);
			let x = (node.x + a) * c.zoom + c.pan.0;
			let y = (node.y + b) * c.zoom + c.pan.1;
			let width = layout.spacing(card::PORTRAIT_WIDTH);
			if x + width < 0. || x > w || y > h || y + width < 0. {
				continue;
			}
			let now = time.get();
			let pose = if let Some(at) = travel {
				(State::Hopping, now.saturating_duration_since(at).as_secs_f32())
			} else {
				sprite.actor.sample(now, reduced)
			};
			sprite.drawing.draw(
				&mut p,
				[x, y],
				width * 0.8,
				pose,
				layout.content_opacity(),
				density,
			);
		}
	});
	p
}
pub(super) fn layers(stage: Stage, clock: Signal<Instant>) -> View {
	let start = Instant::now();
	let layer = |paint: Box<dyn Fn() -> Painter>| {
		canvas(paint).absolute().inset_0().pointer_events(PointerEvents::None)
	};
	view()
		.absolute()
		.inset_0()
		.pointer_events(PointerEvents::None)
		.child(layer(Box::new(move || grid(stage))))
		.child(layer(Box::new(move || links(stage, clock, start))))
		.child(layer(Box::new(move || actors(stage, clock))))
		.child(layer(Box::new(move || foreground(stage))))
		.child(targets(stage))
		.child(dynamic(move || compact_name(stage)))
}

// At overview scale, reveal one readable name without changing any node
// footprint or intercepting pan, click or drag on the canvas.
fn compact_name(stage: Stage) -> Option<View> {
	let key = stage.hover.get()?;
	let graph = stage.picture.get().0;
	if graph.layout.activity_visible() {
		return None;
	}
	let node = graph.nodes.iter().find(|n| n.key == key)?;
	let row = node.row.as_ref()?;
	let camera = stage.camera.get();
	let (w, h) = stage.viewport.get();
	if w < 80. || h < 36. {
		return None;
	}
	let label = format!("{} ({})", row.title, row.status);
	let width = (width(&label, 11.5) + 20.).clamp(70., 320.).min(w - 8.);
	let [l, t, r, b] = node.actor_bounds();
	let x = (l + r) * 0.5 * camera.zoom + camera.pan.0;
	let y = t * camera.zoom + camera.pan.1;
	let top = if y >= 36. { y - 32. } else { b * camera.zoom + camera.pan.1 + 6. };
	Some(
		view()
			.absolute()
			.pointer_events(PointerEvents::None)
			.left(px((x - width * 0.5).clamp(4., w - width - 4.)))
			.top(px(top.clamp(4., h - 30.)))
			.w(px(width))
			.h(px(26.))
			.px(px(8.))
			.rounded(px(7.))
			.justify_center()
			.bg(rgba(palette().surface_overlay_material))
			.border_1()
			.border_color(rgba(muted() << 8 | 0x40))
			.child(
				nsh_core::prelude::text(label)
					.allow_font_scaling(false)
					.text_color(rgb(ink()))
					.text_size(px(11.5))
					.line_height(px(16.))
					.truncate(),
			),
	)
}

// These are native accessibility targets for the pixels on the canvas. The
// canvas underneath retains mouse capture across drag, pan and double click.
fn targets(stage: Stage) -> View {
	view().absolute().inset_0().pointer_events(PointerEvents::None).child(dynamic(move || {
		let graph = stage.picture.get().0;
		let camera = stage.camera.get();
		let (width, height) = stage.viewport.get();
		let (zoom, pan) = (camera.zoom, camera.pan);
		let picked = stage.picked.get();
		let focus = stage.hover.get().unwrap_or_else(|| picked.key().to_owned());
		let mut result = view().absolute().inset_0().pointer_events(PointerEvents::None);
		let target = |left: f32, top: f32, w: f32, h: f32, label: String| {
			view()
				.absolute()
				.left(px(left))
				.top(px(top))
				.w(px(w))
				.h(px(h))
				.role(AccessibilityRole::Button)
				.label(label)
				.focusable(true)
				.rounded(px(4.))
				.focus_visible(|s| s.bg(rgba(0x6991de40)))
		};
		for node in &graph.nodes {
			if node.row.is_none() && !graph.reference_shown(&node.key, &focus) {
				continue;
			}
			let [l, t, r, b] = node.actor_bounds();
			let (x, y) = (l * zoom + pan.0, t * zoom + pan.1);
			if x > width || y > height || r * zoom + pan.0 < 0. || b * zoom + pan.1 < 0. {
				continue;
			}
			let name = node
				.row
				.as_ref()
				.map_or_else(|| node.title.clone(), |r| format!("{} {}", r.number, node.title));
			let key = node.key.clone();
			let mut control =
				target(x, y, (r - l) * zoom, (b - t) * zoom, format!("{name} ({})", node.status));
			if let Some(last) = node.activity.lines.last() {
				control = control
					.test_id(&format!("relation-activity-{}", last.id))
					.accessibility_description(last.text.clone());
			}
			result = result.child(control.on_press(move || stage.pick(&key, false)));
		}
		for link in graph.links(
			camera,
			&focus,
			&picked,
			stage.options.get().presentation,
			stage.client.connected.get(),
		) {
			let r = link.target(camera);
			if r.x > width || r.y > height || r.x + r.width < 0. || r.y + r.height < 0. {
				continue;
			}
			let edge = link.base.clone();
			result = result.child(
				target(r.x, r.y, r.width, r.height, graph.describe(&edge))
					.on_press(move || stage.inspect(&edge)),
			);
		}
		if !graph.layout.points() {
			for scope in &graph.scopes {
				let Some(r) = scope.caption_rect(zoom, pan, scope.caption_width()) else {
					continue;
				};
				let project = scope.id.clone();
				result = result.child(
					target(r.x, r.y, r.width, r.height, scope.label())
						.on_press(move || stage.fit(Target::Project(&project))),
				);
			}
		}
		result
	}))
}

/// The selected name exposes the two navigation actions on the same baseline.
/// It is a sibling of the drag surface so both buttons remain real controls.
pub(super) fn selection(stage: Stage) -> View {
	use nsh_core::prelude::{FluentBuilder, text};
	view()
		.absolute()
		.left(px(0.))
		.right(px(0.))
		.top(px(38.))
		.h(move || px(stage.viewport.get().1))
		.overflow_hidden()
		.pointer_events(PointerEvents::BoxNone)
		.child(dynamic(move || {
			let Some(key) = stage.picked.get().actor_key().map(str::to_owned) else {
				return view();
			};
			let graph = stage.picture.get().0;
			if graph.layout.points() {
				return view();
			}
			let Some(node) = graph.nodes.iter().find(|n| n.key == key) else {
				return view();
			};
			let Some(row) = node.row.as_ref() else {
				return view();
			};
			let Some([_, y, _, _]) = node.identity else {
				return view();
			};
			let cam = stage.camera.get();
			let layout = graph.layout.on_display(pixel_ratio());
			let center = node.connection_center().0 * cam.zoom + cam.pan.0;
			let y = (node.y + y) * cam.zoom + cam.pan.1;
			let parent = graph
				.edges
				.iter()
				.find(|edge| edge.kind.hierarchy() && edge.to == key)
				.and_then(|edge| graph.nodes.iter().find(|n| n.key == edge.from))
				.and_then(|n| n.row.as_ref());
			let coordinator = stage.client.snapshot.with(|s| {
				s.as_ref().is_some_and(|s| s.agents.iter().any(|a| a.assistant && a.id == key))
			});
			let count = (!coordinator
				&& graph.edges.iter().any(|edge| edge.kind.hierarchy() && edge.from == key))
			.then(|| groups::descendants(&graph, &key).len().to_string());
			let font = layout.title_size();
			let line = layout.title_line();
			let badge = layout.team_icon_size();
			let goal = if layout.activity_visible() {
				lines(&node.assignment, layout.caption_width(), font)
			} else {
				vec![]
			};
			let task_width = goal.iter().map(|s| width(s, font)).fold(0., f32::max);
			let label = |s: String, color| {
				text(s)
					.allow_font_scaling(false)
					.text_size(px(font))
					.line_height(px(line))
					.text_color(rgb(color))
			};
			let total = 7.
				+ width(&row.number, font)
				+ parent.map_or(0., |p| 10. + font + width(&p.number, font))
				+ count.as_ref().map_or(0., |n| 7. + badge + width(n, font))
				+ if task_width > 0. { 6. + task_width } else { 0. };
			let action = |label: String| {
				view()
					.role(AccessibilityRole::Button)
					.label(label)
					.flex_row()
					.items_center()
					.h(px(line))
					.cursor_pointer()
					.focusable(true)
					.rounded(px(3.))
					.hover(|v| v.bg(rgba(0x799af944)))
					.focus_visible(|v| v.bg(rgba(0x799af944)))
					.flex_none()
			};
			view()
				.absolute()
				.left(px(center - total / 2.))
				.top(px(y))
				.flex_row()
				.items_start()
				.pointer_events(PointerEvents::BoxNone)
				.opacity(layout.label_opacity())
				.child(
					view()
						.flex_row()
						.items_center()
						.gap(px(3.))
						.child(view().size(px(4.)).rounded(px(2.)).bg(rgb(node.color)))
						.child(label(row.number.clone(), palette().blue)),
				)
				.when_some(parent, |v, parent| {
					let id = parent.key.clone();
					v.child(
						action(format!("Reports to {}", parent.number))
							.ml(px(5.))
							.gap(px(3.))
							.on_press(move || stage.pick(&id, false))
							.child(crate::icon("team-parent", font, muted))
							.child(label(parent.number.clone(), muted())),
					)
				})
				.when_some(count, |v, n| {
					v.child(
						action(format!("Frame team of {} ({n})", node.title))
							.ml(px(5.))
							.gap(px(2.))
							.on_press(move || stage.fit(Target::Team(&key)))
							.child(crate::icon("team-members", badge, muted))
							.child(label(n, muted())),
					)
				})
				.child(view().ml(px(6.)).children(goal.into_iter().map(|s| label(s, ink()))))
		}))
}
