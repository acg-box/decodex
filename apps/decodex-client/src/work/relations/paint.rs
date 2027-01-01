//! Keep fixed ink, live actor pixels, and accessible targets in separate layers.
mod animation;
mod connections;

use std::{cell::Cell, f32::consts::TAU};

use nsh_core::{
	canvas::{CanvasTextAlign, CanvasTextBaseline},
	prelude::{
		self, AccessibilityRole, Accessible, AnyElement, Bounds, Element, FluentBuilder,
		Interactive, Painter, ParentElement, PointerEvents, Points, Styled, View, size, view,
	},
};

use crate::{
	motion::HOVER_DELAY,
	overlay::Overlay,
	settings::{self},
	work::{
		muted,
		relations::{
			self, Camera, ConnectionLabel, GRID, Graph, Layout, Node, Stage,
			camera::Target,
			card::{self, PORTRAIT_HEIGHT, Rect},
			geometry::{self},
			groups,
			stream::{LINE, OperationKind},
		},
	},
};

/// NSH can move an existing view during a pan. Draw a margin only along
/// axes that moved, and discard it on a resize or a change of zoom.
#[derive(Clone, Copy, PartialEq)]
struct Sheet {
	camera: Camera,
	viewport: (f32, f32),
	margin: (f32, f32),
}
impl Sheet {
	fn covering(last: Option<Self>, camera: Camera, viewport: (f32, f32)) -> Self {
		const MARGIN: f32 = 128.;

		let mut margin = (0., 0.);

		if let Some(old) = last
			&& old.viewport == viewport
			&& old.camera.zoom == camera.zoom
		{
			let x = (camera.pan.0 - old.camera.pan.0).abs();
			let y = (camera.pan.1 - old.camera.pan.1).abs();

			if x <= old.margin.0 && y <= old.margin.1 {
				return old;
			}
			if x > 0. {
				margin.0 = MARGIN;
			}
			if y > 0. {
				margin.1 = MARGIN;
			}
		}

		Self { camera, viewport, margin }
	}

	fn projection(self) -> Camera {
		let (x, y) = self.camera.pan;

		Camera { pan: (x + self.margin.0, y + self.margin.1), ..self.camera }
	}

	fn size(self) -> (f32, f32) {
		(self.viewport.0 + self.margin.0 * 2., self.viewport.1 + self.margin.1 * 2.)
	}
}

/// Each distinct scene is immutable. NSH keeps an unchanged canvas mounted,
/// and swaps in a complete drawing when the geometry changes. Streaming
/// unrelated drawings into one large canvas makes macOS allocate an async
/// backing store for the entire viewport during short transitions.
pub(super) fn layer(paint: impl Fn() -> Painter + 'static) -> AnyElement {
	let drawing = prelude::computed(move || paint().finish());
	let revision = Cell::new(0_u64);

	prelude::dynamic(move || {
		let display = drawing.get();

		if display.ops.is_empty() {
			return None;
		}

		let next = revision.get() + 1;

		revision.set(next);

		Some(
			prelude::canvas(Painter::from(display))
				.key(next.to_string())
				.absolute()
				.inset_0()
				.pointer_events(PointerEvents::None),
		)
	})
}

pub(super) fn layers(stage: Stage) -> View {
	// Keep hit testing immediate. Leaving the node disposes the pending preview
	// before it allocates a native material on the moving canvas.
	let preview = prelude::signal(None);

	prelude::effect(move || {
		preview.set(None);

		if let Some(key) = stage.hover.get() {
			prelude::set_timeout(HOVER_DELAY, move || preview.set(Some(key)));
		}
	});

	let previous = Cell::new(None);
	let sheet = prelude::computed(move || {
		let next = Sheet::covering(previous.get(), stage.camera.get(), stage.viewport.get());

		previous.set(Some(next));

		next
	});
	let offset = prelude::computed(move || {
		let pan = stage.camera.get().pan;
		let anchor = sheet.get().projection().pan;
		let scale = prelude::pixel_ratio().max(1.);

		[(pan.0 - anchor.0), (pan.1 - anchor.1)].map(|d| (d * scale).round() / scale)
	});
	let (links, actors) = animation::layers(stage, sheet);
	let artwork = view()
		.absolute()
		.top(prelude::px(0.))
		.left(prelude::px(0.))
		.w(move || prelude::px(sheet.get().size().0))
		.h(move || prelude::px(sheet.get().size().1))
		.translate_x(move || prelude::px(offset.get()[0]))
		.translate_y(move || prelude::px(offset.get()[1]))
		.pointer_events(PointerEvents::None)
		.child(layer(move || grid(sheet.get())))
		.child(links)
		.child(actors)
		.child(layer(move || foreground(stage, sheet.get())));

	view()
		.absolute()
		.inset_0()
		.pointer_events(PointerEvents::None)
		.child(artwork)
		.child(targets(stage))
		.child(prelude::dynamic(move || compact_name(stage, preview.get()?)))
}

/// The selected name exposes the two navigation actions on the same baseline.
/// It is a sibling of the drag surface so both buttons remain real controls.
pub(super) fn selection(stage: Stage) -> View {
	view()
		.absolute()
		.left(prelude::px(0.))
		.right(prelude::px(0.))
		.top(prelude::px(38.))
		.h(move || prelude::px(stage.viewport.get().1))
		.overflow_hidden()
		.pointer_events(PointerEvents::BoxNone)
		.child(prelude::dynamic(move || selected_actor(stage)))
}

fn selected_actor(stage: Stage) -> View {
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
	let layout = graph.layout.on_display(prelude::pixel_ratio());
	let center = node.connection_center().0 * cam.zoom + cam.pan.0;
	let y = (node.y + y) * cam.zoom + cam.pan.1;
	let parent = graph
		.edges
		.iter()
		.find(|edge| edge.kind.hierarchy() && edge.to == key)
		.and_then(|edge| graph.nodes.iter().find(|n| n.key == edge.from))
		.and_then(|n| n.row.as_ref());
	let count = team_count(stage, &graph, &key);
	let font = layout.title_size();
	let line = layout.title_line();
	let badge = layout.team_icon_size();
	let label = |s: String, color| {
		prelude::text(s)
			.allow_font_scaling(false)
			.text_size(prelude::px(font))
			.line_height(prelude::px(line))
			.text_color(prelude::rgb(color))
	};
	let controls = 7.
		+ relations::width(&row.number, font)
		+ parent.map_or(0., |p| 8. + font + relations::width(&p.number, font))
		+ count.as_ref().map_or(0., |n| 7. + badge + relations::width(n, font));
	// Shorten a task at the viewport edge before it pushes the selected
	// agent number or either navigation control out of view.
	let room = 2. * (center.min(stage.viewport.get().0 - center) - 4.);
	let task_width = relations::width(&node.assignment, font).min(room - controls - 6.);
	let total = controls + if task_width > 0. { 6. + task_width } else { 0. };
	// At the dot-to-portrait transition routes still meet at the center.
	// Mask them under the expanded name without changing the routes.
	let inset = if layout.caption_visible() { 0. } else { 3. };

	view()
		.absolute()
		.left(prelude::px(center - total / 2. - inset))
		.top(prelude::px(y))
		.when(inset > 0., |v| {
			v.px(prelude::px(inset))
				.rounded(prelude::px(inset))
				.bg(prelude::rgb(settings::palette().canvas))
		})
		.flex_row()
		.items_start()
		.pointer_events(PointerEvents::BoxNone)
		.child(
			view()
				.flex_row()
				.items_center()
				.gap(prelude::px(3.))
				.child(
					view()
						.size(prelude::px(4.))
						.rounded(prelude::px(2.))
						.bg(prelude::rgb(node.color()))
						.opacity(layout.marker_opacity()),
				)
				.child(label(row.number.clone(), settings::palette().blue)),
		)
		.when_some(parent, |v, parent| {
			let id = parent.key.clone();

			v.child(
				selection_action(format!("Reports to {}", parent.number), line)
					.ml(prelude::px(5.))
					.gap(prelude::px(3.))
					.on_press(move || stage.pick(&id, false))
					.child(crate::icon("team-parent", font, muted))
					.child(label(parent.number.clone(), settings::muted())),
			)
		})
		.when_some(count, |v, n| {
			v.child(
				selection_action(format!("Frame team of {} ({n})", node.title), line)
					.ml(prelude::px(5.))
					.gap(prelude::px(2.))
					.on_press(move || stage.fit(Target::Team(&key)))
					.child(crate::icon("team-members", badge, muted))
					.child(label(n, settings::muted())),
			)
		})
		.when(task_width > 0., |v| {
			v.child(
				label(node.assignment.clone(), settings::ink())
					.ml(prelude::px(6.))
					.max_w(prelude::px(task_width))
					.truncate(),
			)
		})
}

fn team_count(stage: Stage, graph: &Graph, key: &str) -> Option<String> {
	let coordinator = stage
		.client
		.snapshot
		.with(|s| s.as_ref().is_some_and(|s| s.agents.iter().any(|a| a.assistant && a.id == key)));

	(!coordinator && graph.edges.iter().any(|edge| edge.kind.hierarchy() && edge.from == key))
		.then(|| groups::descendants(graph, key).len().to_string())
}

fn box_at(x: f32, y: f32, w: f32, h: f32) -> Bounds<Points> {
	Bounds::new(
		prelude::point(prelude::px(x), prelude::px(y)),
		size(prelude::px(w), prelude::px(h)),
	)
}

fn typeface(p: Painter, size: f32) -> Painter {
	p.font(&format!("{size}px {}", settings::font_family()))
		.text_align(CanvasTextAlign::Center)
		.text_baseline(CanvasTextBaseline::Middle)
}

fn grid(sheet: Sheet) -> Painter {
	grid_dots(sheet, prelude::pixel_ratio().max(1.), settings::ink())
}

fn grid_dots(sheet: Sheet, density: f32, color: u32) -> Painter {
	let cam = sheet.projection();
	let (w, h) = sheet.size();
	let snap = |v: f32| (v * density).round() / density;
	let step = GRID * cam.zoom * (8. / (GRID * cam.zoom)).max(1.).log2().ceil().exp2();
	let mut x = cam.pan.0.rem_euclid(step);
	let mut y = cam.pan.1.rem_euclid(step);

	if x >= w || y >= h {
		return Painter::new();
	}

	// A single stroke draws all rows. Snap each successive column before
	// taking its gap so fractional zoom does not accumulate pixel drift.
	let start = snap(x);
	let mut dashes = Vec::new();

	while x < w {
		let left = snap(x);

		x += step;

		dashes.extend([prelude::px(1.), prelude::px(snap(x) - left - 1.)]);
	}

	let mut p = Painter::new()
		.stroke_color(prelude::rgba((color << 8) | 0x18))
		.line_width(1.)
		.line_dash(&dashes)
		.begin_path();

	while y < h {
		let center = snap(y) + 0.5;

		p = p.move_to(start, center).line_to(w, center);
		y += step;
	}

	p.stroke()
}

fn scopes(mut p: Painter, graph: &Graph, cam: Camera, l: Layout, focus: &str) -> Painter {
	let scale = cam.zoom;
	let pan = cam.pan;

	for scope in &graph.scopes {
		let [x0, y0, x1, y1] = scope.bounds;
		let (left, right, top, bottom) =
			(x0 * scale + pan.0, x1 * scale + pan.0, y0 * scale + pan.1, y1 * scale + pan.1);
		let caption = scope.caption_rect(l, pan);
		let active = scope.members.iter().any(|v| v == focus);
		let color = if active { settings::palette().blue } else { settings::muted() };
		let corner = 10_f32.min((right - left) / 4.);

		p = p
			.save()
			.stroke_color(prelude::rgb(color))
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
			p = typeface(p, 12.).fill_color(prelude::rgb(settings::ink())).fill_text(
				&scope.title,
				r.x + r.width / 2.,
				bottom,
			);
		}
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
		.global_alpha(layout.point_opacity())
		.begin_path()
		.fill_color(prelude::rgb(node.color()))
		.arc(center.0, center.1, radius, 0., TAU)
		.fill();

	if focused {
		p = p
			.begin_path()
			.arc(center.0, center.1, radius + 1.5, 0., TAU)
			.line_width(1.)
			.stroke_color(prelude::rgb(settings::palette().blue))
			.stroke();
	}
	if layout.points()
		&& let Some([_, top, _, _]) = node.identity
		&& let Some(row) = &node.row
	{
		let y = (node.y + top) * camera.zoom + camera.pan.1 + layout.title_line() / 2.;

		p = typeface(p, layout.title_size())
			.fill_color(prelude::rgb(if focused { settings::ink() } else { settings::muted() }))
			.fill_text(&row.number, center.0, y);
	}

	p.restore()
}

// Keep the resource connected at its actual bounds. Never crop text to a
// fraction of a line at overview zoom or with a larger system font.
fn resource(p: Painter, rect: Rect, layout: Layout, title: &str, kind: &str) -> Painter {
	let center = (rect.x + rect.width / 2., rect.y + rect.height / 2.);
	let line = layout.title_line();
	let area = box_at(rect.x, rect.y, rect.width, rect.height);
	let p = p.save().begin_path().round_rect(area, prelude::px((rect.height / 2.).min(6.)));

	if rect.height < line + 4. {
		let side = rect.height.clamp(4., 8.);

		return p
			.fill_color(prelude::rgb(settings::palette().blue).alpha(0.18))
			.fill()
			.begin_path()
			.round_rect(
				box_at(center.0 - side / 2., center.1 - side / 2., side, side),
				prelude::px(1.5),
			)
			.fill_color(prelude::rgb(settings::palette().blue))
			.fill()
			.restore();
	}

	let font = layout.title_size();
	let label = |s: &str| geometry::fit_label(s, rect.width - 8., font);
	let p = typeface(
		p.fill_color(prelude::rgba(settings::palette().surface_overlay_material)).fill(),
		font,
	)
	.fill_color(prelude::rgb(settings::ink()));

	if rect.height < 2. * line + 4. {
		return p.fill_text(&label(title), center.0, center.1).restore();
	}

	let offset = (rect.height / 6.).max(line / 2.);

	p.fill_text(&label(title), center.0, center.1 - offset)
		.fill_color(prelude::rgb(settings::muted()))
		.fill_text(&label(kind), center.0, center.1 + offset)
		.restore()
}

fn foreground(stage: Stage, sheet: Sheet) -> Painter {
	let cam = sheet.projection();
	let mut p = Painter::new();
	let graph = stage.picture.get().0;
	let picked = stage.picked.get();
	let focus = stage.hover.get().unwrap_or_else(|| picked.key().to_owned());
	let density = prelude::pixel_ratio().max(1.);
	let l = graph.layout.on_display(density);
	let (w, h) = sheet.size();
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
				p = resource(p, rect, l, &node.title, &node.status);
			}

			continue;
		};
		let selected = node.key == picked.key();
		let hovered = node.key == focus;
		let [a, _, c, _] = node.connection_bounds();
		let center = (a + c) * scale / 2. + pan.0;
		let (_, origin_y) = l.header_origin(node.activity.height / LINE);
		let top = rect.y + origin_y * scale;

		if l.point_opacity() > 0. {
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
				.stroke_color(prelude::rgb(settings::palette().blue))
				.line_width(if selected { 3.5 } else { 2. })
				.stroke()
				.restore();
		}
		if !l.overview()
			&& let Some(label) = stage.options.get().metric.and_then(|m| m.label(&row.brief))
		{
			let y = top + l.spacing(PORTRAIT_HEIGHT) + l.gap() + l.metric_line() / 2.;

			p = typeface(p, l.metric_size())
				.fill_color(prelude::rgb(settings::muted()))
				.fill_text(&label, center, y);
		}
		if picked.actor_key() != Some(node.key.as_str())
			&& let Some([_, y, _, _]) = node.identity
		{
			let y = rect.y + y * scale + l.title_line() / 2.;
			let body = relations::width(&node.assignment, l.title_size());
			let number = relations::width(&row.number, l.title_size());
			let text_width = number + 7. + if body > 0. { 6. + body } else { 0. };
			let start = center - text_width / 2.;

			p = typeface(p.save(), l.title_size())
				.global_alpha(l.marker_opacity())
				.begin_path()
				.fill_color(prelude::rgb(node.color()))
				.arc(start + 2., y, 2., 0., TAU)
				.fill()
				.global_alpha(1.)
				.text_align(CanvasTextAlign::Left)
				.fill_color(prelude::rgb(settings::muted()))
				.fill_text(&row.number, start + 7., y);

			if !node.assignment.is_empty() {
				p = p.fill_color(prelude::rgb(settings::ink())).fill_text(
					&node.assignment,
					start + number + 13.,
					y,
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
			OperationKind::Result => continue,
			OperationKind::Question => settings::palette().amber,
			OperationKind::Message | OperationKind::Action => settings::ink(),
		};

		p = p.save().global_alpha(line.opacity);
		p = p
			.fill_color(prelude::rgba(settings::palette().surface_raised_material))
			.begin_path()
			.round_rect(box_at(x, y, w, h), prelude::px(8.))
			.fill()
			.begin_path()
			.move_to(center - tip, y + h)
			.line_to(center, y + h + tip)
			.line_to(center + tip, y + h)
			.fill();
		p = typeface(p.begin_path().rect(box_at(x, y, w, h)).clip(), l.activity_size());

		let baseline = y + pad + l.activity_line() / 2.;

		p = p.fill_color(prelude::rgb(tone));

		for (i, part) in
			geometry::lines(&line.text, l.text_width(), l.activity_size()).iter().enumerate()
		{
			p = p.fill_text(part, center, baseline + l.activity_line() * i as f32);
		}

		p = p.restore();
	}

	p
}

// At overview scale, reveal one readable name without changing any node
// footprint or intercepting pan, click or drag on the canvas.
fn compact_name(stage: Stage, key: String) -> Option<View> {
	let graph = stage.picture.get().0;
	let node = graph.nodes.iter().find(|n| n.key == key)?;

	if node.row.is_some() && graph.layout.activity_visible() {
		return None;
	}

	let camera = stage.camera.get();

	if node.row.is_none() {
		let layout = graph.layout.on_display(prelude::pixel_ratio());
		let rect = node.screen_rect(camera.zoom, camera.pan);

		if rect.height >= 2. * layout.title_line() + 4.
			&& [&node.title, &node.status]
				.iter()
				.all(|label| relations::width(label, layout.title_size()) <= rect.width - 8.)
		{
			return None;
		}
	}

	let (name, detail) = if node.row.is_some() {
		(format!("{} ({})", node.title, node.status), None)
	} else {
		(node.title.clone(), Some(node.status.clone()))
	};
	let height = if detail.is_some() { 42. } else { 26. };
	let (w, h) = stage.viewport.get();

	if w < 80. || h < height + 10. {
		return None;
	}

	let content = relations::width(&name, 11.5)
		.max(detail.as_ref().map_or(0., |s| relations::width(s, 11.5)));
	let width = (content + 20.).clamp(70., 320.).min(w - 8.);
	let [l, t, r, b] = node.actor_bounds();
	let x = (l + r) * 0.5 * camera.zoom + camera.pan.0;
	let y = t * camera.zoom + camera.pan.1;
	let top = if y >= height + 10. { y - height - 6. } else { b * camera.zoom + camera.pan.1 + 6. };
	let line = |label: String, color| {
		prelude::text(label)
			.allow_font_scaling(false)
			.text_color(prelude::rgb(color))
			.text_size(prelude::px(11.5))
			.line_height(prelude::px(16.))
			.truncate()
	};

	Some(
		Overlay::Menu
			.view()
			.absolute()
			.pointer_events(PointerEvents::None)
			.left(prelude::px((x - width * 0.5).clamp(4., w - width - 4.)))
			.top(prelude::px(top.clamp(4., h - height - 4.)))
			.w(prelude::px(width))
			.h(prelude::px(height))
			.px(prelude::px(8.))
			.justify_center()
			.child(line(name, settings::ink()))
			.children(detail.map(|label| line(label, settings::muted()))),
	)
}

// These are native accessibility targets for the pixels on the canvas. The
// canvas underneath retains mouse capture across drag, pan and double click.
fn targets(stage: Stage) -> View {
	view().absolute().inset_0().pointer_events(PointerEvents::None).child(prelude::dynamic(
		move || {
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
					.left(prelude::px(left))
					.top(prelude::px(top))
					.w(prelude::px(w))
					.h(prelude::px(h))
					.role(AccessibilityRole::Button)
					.label(label)
					.focusable(true)
					.rounded(prelude::px(4.))
					.focus_visible(|s| s.bg(prelude::rgba(0x6991de40)))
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

				let name = node.row.as_ref().map_or_else(
					|| node.title.clone(),
					|r| format!("{} {} ({})", r.number, node.title, node.status),
				);
				let key = node.key.clone();
				let mut control = target(x, y, (r - l) * zoom, (b - t) * zoom, name);

				if node.row.is_none() {
					control = control.accessibility_description(node.status.clone());
				} else if let Some(last) = node.activity.lines.last() {
					control = control
						.test_id(&format!("relation-activity-{}", last.id))
						.accessibility_description(last.text.clone());
				}

				result = result.child(control.on_press(move || stage.pick(&key, false)));
			}
			for link in graph.links(
				Some((camera, (width, height))),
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
						// Draw the label on its own target so a moving viewport can
						// reposition it without repainting the paths or the actors.
						.when_some(link.label, |v, (label, _)| {
							let colors = settings::palette();

							v.items_center()
								.justify_center()
								.rounded(prelude::px(3.))
								.bg(prelude::rgb(colors.surface_overlay_material >> 8))
								.child(
									prelude::text(label.text)
										.allow_font_scaling(false)
										.text_size(prelude::px(ConnectionLabel::FONT_SIZE))
										.line_height(prelude::px(r.height))
										.text_color(prelude::rgb(link.fact.kind.color(colors))),
								)
						})
						.on_press(move || stage.inspect(&edge)),
				);
			}
			for scope in &graph.scopes {
				let Some(r) = scope.caption_rect(graph.layout, pan) else {
					continue;
				};
				let project = scope.id.clone();

				result = result.child(
					target(r.x, r.y, r.width, r.height, scope.label())
						.on_press(move || stage.fit(Target::Project(&project))),
				);
			}

			result
		},
	))
}

fn selection_action(label: String, line: f32) -> View {
	view()
		.role(AccessibilityRole::Button)
		.label(label)
		.flex_row()
		.items_center()
		.h(prelude::px(line))
		.cursor_pointer()
		.focusable(true)
		.rounded(prelude::px(3.))
		.hover(|v| v.bg(prelude::rgba(0x799af944)))
		.focus_visible(|v| v.bg(prelude::rgba(0x799af944)))
		.flex_none()
}

#[cfg(test)]
mod tests {
	use nsh_core::{
		ApproxTextEngine, Core,
		canvas::{CanvasOp, Num, PathOp},
		element::Root,
		prelude::{self, Component, IntoElement, NoEvent, Painter, Scope, view},
	};

	use crate::work::{
		relations,
		relations::paint::{self, Camera, GRID, Layout, Sheet, card::Rect},
	};

	struct LabelsFixture;
	impl Component for LabelsFixture {
		type Event = NoEvent;
		type Props = ();

		fn view(_: (), _: Scope<NoEvent>) -> impl IntoElement {
			for (zoom, scale, count) in
				[(0.12, 1., 0), (0.45, 1., 1), (0.60, 1., 2), (0.60, 1.5, 1), (1., 1., 2)]
			{
				let layout = Layout::new(zoom).with_text_scale(scale).on_display(2.);
				let rect = Rect { x: 0., y: 0., width: 184. * zoom, height: 48. * zoom };
				let ops =
					super::resource(Painter::new(), rect, layout, "Station readings", "table")
						.finish()
						.ops;
				let lines: Vec<_> = ops
					.iter()
					.filter_map(|op| match op {
						CanvasOp::FillText { text, y: Num::Const(y), .. } => Some((text, *y)),
						_ => None,
					})
					.collect();

				assert_eq!(lines.len(), count);

				for (text, y) in &lines {
					assert!(relations::width(text, layout.title_size()) <= rect.width);
					assert!(*y >= layout.title_line() / 2.);
					assert!(*y <= rect.height - layout.title_line() / 2.);
				}

				if let [(_, a), (_, b)] = &lines[..] {
					assert!(b - a + 0.001 >= layout.title_line());
				}
			}

			view()
		}
	}

	#[test]
	fn resource_labels_use_whole_lines_at_every_zoom() {
		let mut core =
			Core::new(ApproxTextEngine, prelude::size(prelude::px(480.), prelude::px(320.)));

		core.mount_root(&Root::new::<LabelsFixture>(|| ()));
		core.commit().expect("draw resource labels");
	}

	#[test]
	fn the_grid_uses_one_stroke_and_preserves_physical_dot_positions() {
		for density in [1., 2.] {
			let camera = Camera { pan: (-19.2, 7.4), zoom: 0.9 };
			let sheet = Sheet::covering(None, camera, (980., 610.));
			let drawing = paint::grid_dots(sheet, density, 0).finish();

			assert_eq!(drawing.ops.iter().filter(|op| op.paints()).count(), 1);

			let dashes = drawing
				.ops
				.iter()
				.find_map(|op| match op {
					CanvasOp::LineDash(dashes) => Some(dashes),
					_ => None,
				})
				.expect("dotted stroke");
			let mut rows = drawing.ops.iter().filter_map(|op| match op {
				CanvasOp::Path(PathOp::MoveTo(Num::Const(x), Num::Const(y))) =>
					Some((*x, *y - 0.5)),
				_ => None,
			});
			let step = GRID * camera.zoom;
			let snap = |v: f32| (v * density).round() / density;
			let mut y = camera.pan.1.rem_euclid(step);

			while y < sheet.viewport.1 {
				let mut x = camera.pan.0.rem_euclid(step);
				let (mut left, top) = rows.next().expect("row");

				assert_eq!(top, snap(y));

				let (pairs, remainder) = dashes.as_chunks::<2>();

				assert!(remainder.is_empty());

				for [dot, gap] in pairs {
					assert_eq!(left, snap(x));
					assert_eq!(dot.0, 1.);

					left += dot.0 + gap.0;
					x += step;
				}

				assert!(x >= sheet.viewport.0 && x - step < sheet.viewport.0);

				y += step;
			}

			assert!(rows.next().is_none());

			let tiny = Sheet::covering(None, camera, (4., 4.));

			assert!(paint::grid_dots(tiny, density, 0).finish().ops.is_empty());
		}
	}

	#[test]
	fn a_pan_reuses_covered_pixels_until_the_view_leaves_the_sheet() {
		let viewport = (960., 560.);
		let camera = |x| Camera { pan: (x, 0.), ..Camera::default() };
		let initial = Sheet::covering(None, camera(0.), viewport);

		assert_eq!(initial.size(), viewport);

		let drag = Sheet::covering(Some(initial), camera(12.), viewport);

		assert_eq!(drag.size().1, viewport.1);
		assert!(drag.size().0 > viewport.0);

		for x in [-50., 0., 12., 100.] {
			let next = Sheet::covering(Some(drag), camera(x), viewport);

			assert!(next == drag);

			let left = x - next.projection().pan.0;

			assert!(left <= 0. && left + next.size().0 >= viewport.0);
		}

		let moved = Sheet::covering(Some(drag), camera(340.), viewport);

		assert_eq!(moved.camera, camera(340.));

		let zoom = Camera { zoom: 0.75, ..moved.camera };

		assert_eq!(Sheet::covering(Some(moved), zoom, viewport).size(), viewport);

		let larger = (1_220., 770.);

		assert_eq!(Sheet::covering(Some(moved), moved.camera, larger).size(), larger);
	}
}
