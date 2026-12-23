//! Use the same visible route and caption for painting, keyboard access and pointer hits.
use super::{
	Camera, ConnectionLabel, Edge, Graph, Inspection, Kind, Presentation, Route, card::Rect, groups,
};
use std::rc::Rc;

pub(super) struct Link<'a> {
	pub base: &'a Edge,
	pub fact: &'a Edge,
	pub route: &'a Rc<Route>,
	pub active: bool,
	pub local: bool,
	pub alpha: f32,
	pub label: Option<(ConnectionLabel, Rect)>,
}

impl Link<'_> {
	pub fn target(&self, camera: Camera) -> Rect {
		if let Some((_, rect)) = &self.label {
			return *rect;
		}
		// A hierarchy route has no caption until selected. A keyboard user
		// can still focus the line at its midpoint and open its records.
		let (x, y) = self.route.at(0.5);
		Rect {
			x: x * camera.zoom + camera.pan.0 - 9.,
			y: y * camera.zoom + camera.pan.1 - 9.,
			width: 18.,
			height: 18.,
		}
	}

	fn hit_distance(&self, camera: Camera, x: f32, y: f32) -> Option<u8> {
		if self.label.as_ref().is_some_and(|(_, rect)| rect.contains(x, y)) {
			return Some(0);
		}
		let (x, y) = ((x - camera.pan.0) / camera.zoom, (y - camera.pan.1) / camera.zoom);
		// Keep a five-point target for thin lines. Only rank nearby strokes,
		// in half-point steps, against their actual painted curves.
		let hit = |step: u8| {
			let r = f32::from(step) * 0.5 / camera.zoom;
			self.route.ink.iter().any(|c| c.intersects_bounds([x - r, y - r, x + r, y + r]))
		};
		hit(10).then(|| (1..10).find(|&step| hit(step)).unwrap_or(10))
	}
}

pub(super) fn nearest<'a>(links: &[Link<'a>], camera: Camera, x: f32, y: f32) -> Option<&'a Edge> {
	// Captions win over lines. On a tie prefer the last painted stroke.
	links
		.iter()
		.rev()
		.filter_map(|link| Some((link.hit_distance(camera, x, y)?, link.base)))
		.min_by_key(|(distance, _)| *distance)
		.map(|(_, edge)| edge)
}

impl Graph {
	pub(super) fn links(
		&self,
		viewport: Option<(Camera, (f32, f32))>,
		context: &str,
		picked: &Inspection,
		presentation: Presentation,
		connected: bool,
	) -> Vec<Link<'_>> {
		let focus = groups::focus(self, (!context.is_empty()).then_some(context));
		self.bases()
			.into_iter()
			.filter_map(|base| {
				let route = self.paths.get(&base.id).filter(|r| r.is_visible())?;
				let selected = matches!(picked,Inspection::Connection{from,to,..}
				if (&base.from==from && &base.to==to)||(&base.from==to && &base.to==from));
				let local = selected || base.from == context || base.to == context;
				let related = focus.contains(base.id.as_str());
				let running = if connected {
					self.edges.iter().rev().find(|e| e.in_progress && e.same_pair(base)).or_else(
						|| {
							let target = self.nodes.iter().find(|n| n.key == base.to)?;
							base.executing(target, true).then_some(base)
						},
					)
				} else {
					None
				};
				let active = running.is_some();
				// Show the unfinished prerequisite as a quiet dotted line. It has
				// neither a permanent caption nor a running-call animation.
				let pending = presentation == Presentation::Links
					&& matches!(base.kind, Kind::Dependency { pending: true });
				let ownership =
					base.kind.hierarchy() && (presentation == Presentation::Links || related);
				if !local && !active && !pending && !ownership {
					return None;
				}
				let fact = running
					.or(pending.then_some(base))
					.or_else(|| {
						self.edges.iter().rev().find(|e| !e.kind.hierarchy() && e.same_pair(base))
					})
					.unwrap_or(base);
				let alpha = if local {
					0.95
				} else if context.is_empty() {
					0xd0 as f32 / 255.
				} else if related {
					0.58
				} else if ownership {
					0.49
				} else {
					0.19
				};
				let label = if let Some((camera, size)) = viewport
					&& (selected || (!base.kind.hierarchy() && (local || active)))
					&& !self.layout.points()
					&& presentation == Presentation::Links
				{
					let label = self.connection_label(base);
					self.connection_label_bounds(&label, route, camera, size).map(|[x, y, _, _]| {
						let rect = Rect {
							x: x * camera.zoom + camera.pan.0,
							y: y * camera.zoom + camera.pan.1,
							width: label.width,
							height: ConnectionLabel::height(),
						};
						(label, rect)
					})
				} else {
					None
				};
				Some(Link { base, fact, route, active, local, alpha, label })
			})
			.collect()
	}

	fn title_for(&self, key: &str) -> &str {
		self.nodes.iter().find(|n| n.key == key).map_or("Agent", |n| n.title.as_str())
	}

	pub(super) fn describe(&self, edge: &Edge) -> String {
		let count = self.edges.iter().filter(|e| e.same_pair(edge)).count();
		let (a, b) = (self.title_for(&edge.from), self.title_for(&edge.to));
		if count > 1 {
			format!("Relationship records for {a} and {b} ({count})")
		} else if edge.kind.dependency() {
			dependency(a, b)
		} else {
			format!("{} from {a} to {b}", edge.label)
		}
	}

	pub(super) fn inspect(&self, edge: &Edge) -> Inspection {
		inspect(&self.edges, edge, |key| self.title_for(key))
	}
}

// A dependency points from the prerequisite to the dependent task.
fn dependency(prerequisite: &str, dependent: &str) -> String {
	format!("{dependent} depends on {prerequisite}")
}

pub(super) fn inspect<'a>(
	edges: &[Edge],
	edge: &Edge,
	title: impl Fn(&str) -> &'a str,
) -> Inspection {
	let records = edges
		.iter()
		.filter(|e| e.same_pair(edge))
		.map(|e| super::super::Record {
			direction: if e.kind.dependency() {
				dependency(title(&e.from), title(&e.to))
			} else {
				format!("{} → {}", title(&e.from), title(&e.to))
			},
			label: e.label.clone(),
			detail: e.detail.clone(),
			source: e.source.clone(),
		})
		.collect();
	Inspection::Connection { from: edge.from.clone(), to: edge.to.clone(), records }
}
