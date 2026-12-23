//! A map of the whole graph only when its contents exceed the view.
use super::{BTreeMap, BTreeSet, Graph, Mode, Node, Presentation, Stage, card};
use crate::settings;
use nsh_core::prelude::{
	AccessibilityRole, Accessible, Interactive, IntoElement, Painter, ParentElement, PointerEvents,
	ResponderEvent, Styled, TouchClaim, View, canvas, computed, dynamic, px, rgb, rgba, stored,
	text, view, when,
};

const WIDTH: f32 = 184.;
const HEIGHT: f32 = 132.;
const INSET: f32 = 12.;
const MIN_AGENTS: usize = 24;

#[derive(Clone, Copy, PartialEq)]
struct Projection {
	bounds: [f32; 4],
	scale: f32,
	offset: (f32, f32),
}
impl Projection {
	fn new(bounds: [f32; 4], agents: usize, zoom: f32, viewport: (f32, f32)) -> Option<Self> {
		let (width, height) = (bounds[2] - bounds[0], bounds[3] - bounds[1]);

		if agents < MIN_AGENTS
			|| viewport.0 < WIDTH + 2. * INSET
			|| viewport.1 < HEIGHT + 2. * INSET
			|| (width * zoom <= viewport.0 - 24. && height * zoom <= viewport.1 - 24.)
		{
			return None;
		}

		let scale = ((WIDTH - 28.) / width.max(1.)).min((HEIGHT - 28.) / height.max(1.));

		Some(Self {
			bounds,
			scale,
			offset: ((WIDTH - width * scale) / 2., (HEIGHT - height * scale) / 2.),
		})
	}

	fn point(self, world: (f32, f32)) -> (f32, f32) {
		(
			self.offset.0 + (world.0 - self.bounds[0]) * self.scale,
			self.offset.1 + (world.1 - self.bounds[1]) * self.scale,
		)
	}

	fn world(self, point: (f32, f32)) -> (f32, f32) {
		(
			(point.0 - self.offset.0) / self.scale + self.bounds[0],
			(point.1 - self.offset.1) / self.scale + self.bounds[1],
		)
	}
}

fn minimap_bounds(agents: &[&Node]) -> [f32; 4] {
	let mut bounds = [f32::INFINITY, f32::INFINITY, f32::NEG_INFINITY, f32::NEG_INFINITY];

	for node in agents {
		let (x, y) = node.navigation;

		bounds[0] = bounds[0].min(x);
		bounds[1] = bounds[1].min(y);
		bounds[2] = bounds[2].max(x + node.width());
		bounds[3] = bounds[3].max(y + node.layout_height);
	}

	bounds
}

fn overlaps(a: &card::Rect, b: &card::Rect) -> bool {
	a.x < b.x + b.width + 2.
		&& b.x < a.x + a.width + 2.
		&& a.y < b.y + b.height + 2.
		&& b.y < a.y + a.height + 2.
}

fn positions(graph: &Graph, project: Projection) -> BTreeMap<String, (f32, f32)> {
	graph
		.nodes
		.iter()
		.filter(|n| n.row.is_some())
		.map(|n| {
			(
				n.key.clone(),
				project.point((
					n.navigation.0 + n.width() / 2.,
					n.navigation.1 + n.layout_height / 2.,
				)),
			)
		})
		.collect()
}
fn draw(stage: Stage, project: Projection) -> Painter {
	let graph = stage.picture.get().0;
	let points = positions(&graph, project);
	let colors = settings::palette();
	let mut p = Painter::new();
	if stage.options.get().presentation == Presentation::Links {
		p = p.begin_path().line_width(0.75).stroke_color(rgba((colors.text_muted << 8) | 0x4a));
		for link in graph.edges.iter().filter(|e| e.kind.hierarchy()) {
			if let (Some(&(x, y)), Some(&(a, b))) = (points.get(&link.from), points.get(&link.to)) {
				p = p.move_to(x, y).line_to(a, b);
			}
		}
		p = p.stroke();
	}
	let camera = stage.camera.get();
	let (x, y) = project.point((-camera.pan.0 / camera.zoom, -camera.pan.1 / camera.zoom));
	let viewport = stage.viewport.get();
	let (w, h) =
		(viewport.0 / camera.zoom * project.scale, viewport.1 / camera.zoom * project.scale);
	let area = nsh_core::prelude::Bounds::new(
		nsh_core::prelude::point(px(x), px(y)),
		nsh_core::prelude::size(px(w), px(h)),
	);
	p = p
		.fill_color(rgba((colors.blue << 8) | 0x0a))
		.fill_rect(x, y, w, h)
		.begin_path()
		.round_rect(area, px(3.))
		.stroke_color(rgba((colors.blue << 8) | 0xb0))
		.line_width(1.)
		.stroke();
	for n in &graph.nodes {
		if let Some(&(x, y)) = points.get(&n.key) {
			p = p
				.begin_path()
				.arc(x, y, 1.75, 0., std::f32::consts::TAU)
				.fill_color(rgb(n.color()))
				.fill();
		}
	}
	p
}
fn targets(stage: Stage, project: Projection) -> View {
	let graph = stage.picture.get().0;
	let points = positions(&graph, project);
	let mode = stage.options.get().mode;
	let mut map = view().absolute().inset_0().pointer_events(PointerEvents::BoxNone);
	let incoming: BTreeSet<_> = graph
		.edges
		.iter()
		.filter(|edge| edge.kind.hierarchy())
		.map(|edge| edge.to.as_str())
		.collect();
	let roots: BTreeSet<_> = graph
		.nodes
		.iter()
		.filter(|node| node.row.is_some())
		.filter(|node| !incoming.contains(node.key.as_str()))
		.map(|node| node.key.as_str())
		.collect();
	let parents: BTreeSet<_> = graph
		.edges
		.iter()
		.filter(|edge| edge.kind.hierarchy())
		.map(|edge| edge.from.as_str())
		.collect();
	let first_layer: BTreeSet<_> = graph
		.edges
		.iter()
		.filter(|edge| edge.kind.hierarchy() && roots.contains(edge.from.as_str()))
		.map(|edge| edge.to.as_str())
		.collect();
	let mut labels = Vec::new();

	for node in graph.nodes.iter().filter(|node| node.row.is_some()).filter(|node| {
		roots.contains(node.key.as_str())
			|| (first_layer.contains(node.key.as_str()) && parents.contains(node.key.as_str()))
	}) {
		let row = node.row.as_ref().expect("agent row");
		let number = row.number.clone();
		let label = if node.title == "Main" { "Main".to_owned() } else { number.clone() };
		let point = points[&node.key];
		let root = roots.contains(node.key.as_str());
		let width = (label.len() as f32 * 6. + 8.).max(24.);
		let mut bounds = card::Rect {
			x: if root && mode != Mode::Tree {
				point.0 - width - 12.
			} else {
				point.0 - width / 2.
			},
			y: if root && mode == Mode::Tree {
				point.1 - 25.
			} else if root {
				point.1 - 8.
			} else {
				point.1 + 5.
			},
			width,
			height: 16.,
		};

		bounds.x = bounds.x.clamp(4., WIDTH - bounds.width - 4.);
		bounds.y = bounds.y.clamp(4., HEIGHT - bounds.height - 4.);

		if labels.iter().any(|other| overlaps(&bounds, other)) {
			continue;
		}

		labels.push(bounds);

		let key = node.key.clone();
		let center =
			(node.navigation.0 + node.width() / 2., node.navigation.1 + node.height() / 2.);
		map = map.child(
			view()
				.absolute()
				.left(px(bounds.x))
				.top(px(bounds.y))
				.w(px(bounds.width))
				.h(px(bounds.height))
				.role(AccessibilityRole::Button)
				.label(format!("Go to {number}, {}", node.title))
				.focusable(true)
				.cursor_pointer()
				.items_center()
				.justify_center()
				.rounded(px(3.))
				.hover(|v| v.bg(rgba((settings::ink() << 8) | 0x12)))
				.focus_visible(|v| v.bg(rgba((settings::palette().blue << 8) | 0x40)))
				.on_press(move || stage.pan_to(center))
				.child(
					text(label)
						.font_family(settings::code_font_family)
						.allow_font_scaling(false)
						.text_size(move || px(9. * settings::code_font_size() / 12.5))
						.text_color(move || {
							rgb(if stage.picked.get().key() == key {
								settings::palette().blue
							} else {
								settings::ink()
							})
						}),
				),
		);
	}
	map
}
pub(super) fn panel(stage: Stage) -> impl IntoElement {
	let project = computed(move || {
		let graph = stage.picture.get().0;
		let agents = graph.nodes.iter().filter(|n| n.row.is_some()).collect::<Vec<_>>();
		Projection::new(
			minimap_bounds(&agents),
			agents.len(),
			stage.camera.get().zoom,
			stage.viewport.get(),
		)
	});
	when(
		move || project.with(Option::is_some),
		move || {
			let drag = stored(None::<((f32, f32), f32)>);
			let pan = move |e: &ResponderEvent| {
				let Some(((x, y), scale)) = drag.get() else { return };
				let dx = e.page.x.0 - e.gesture.origin.x.0;
				let dy = e.page.y.0 - e.gesture.origin.y.0;
				if dx.hypot(dy) >= 3. {
					stage.pan_to((x + dx / scale, y + dy / scale));
				}
			};
			view()
				.absolute()
				.left(px(INSET))
				.top(px(38. + INSET))
				.w(px(WIDTH))
				.h(px(HEIGHT))
				.rounded(px(7.))
				.border(px(1.))
				.border_color(|| rgba((settings::ink() << 8) | 0x24))
				.bg(|| rgb(settings::palette().surface_hover))
				.overflow_hidden()
				.label("Graph overview. Click an area or drag the view rectangle to move.")
				.test_id("relations-minimap")
				.child(
					canvas(move || project.get().map_or_else(Painter::new, |p| draw(stage, p)))
						.absolute()
						.inset_0()
						.pointer_events(PointerEvents::None),
				)
				// Keep the map and its shortcut buttons as siblings. A label has
				// its own local origin and must not also start a map drag.
				.child(
					view()
						.absolute()
						.inset_0()
						.claim_touches(TouchClaim::on_start())
						.keep_touches(true)
						.on_responder_grant(move |e: &ResponderEvent| {
							let Some(p) = project.get_untracked() else { return };
							let pos = p.world((e.location.x.0, e.location.y.0));
							let (w, h) = stage.viewport.get_untracked();
							let c = stage.camera.get_untracked();
							let center = ((w / 2. - c.pan.0) / c.zoom, (h / 2. - c.pan.1) / c.zoom);
							let inside = (center.0 - pos.0).abs() < w / c.zoom / 2.
								&& (center.1 - pos.1).abs() < h / c.zoom / 2.;
							let start = if inside {
								center
							} else {
								stage.pan_to(pos);
								pos
							};
							drag.replace(Some((start, p.scale)));
						})
						.on_responder_move(pan)
						.on_responder_release(move |e: &ResponderEvent| {
							pan(e);
							drag.replace(None);
						})
						.on_responder_terminate(move |_: &ResponderEvent| {
							drag.replace(None);
						}),
				)
				.child(dynamic(move || project.get().map_or_else(view, |p| targets(stage, p))))
		},
	)
}

#[cfg(test)]
mod tests {
	use super::Projection;

	#[test]
	fn overview_requires_many_agents_and_content_larger_than_the_view() {
		let bounds = [0., 0., 3_000., 1_600.];

		assert!(Projection::new(bounds, 23, 1., (1_000., 700.)).is_none());
		assert!(Projection::new(bounds, 24, 1., (1_000., 700.)).is_some());
		assert!(Projection::new(bounds, 103, 0.25, (1_000., 700.)).is_none());
		assert!(Projection::new(bounds, 103, 1., (0., 0.)).is_none());
		assert!(Projection::new(bounds, 36, 1., (900., 72.)).is_none());
	}

	#[test]
	fn overview_round_trip_preserves_world_positions_in_any_layout() {
		for bounds in [[-2_000., -1_200., 2_000., 1_200.], [32., 48., 800., 5_000.]] {
			let projection = Projection::new(bounds, 103, 1., (815., 683.)).unwrap();

			for point in [(bounds[0], bounds[1]), (0., 0.), (bounds[2], bounds[3])] {
				let recovered = projection.world(projection.point(point));

				assert!((recovered.0 - point.0).abs() < 0.001);
				assert!((recovered.1 - point.1).abs() < 0.001);
			}
		}
	}
}
