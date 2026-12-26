//! The Agent dock. Placement is in world points. Camera transforms and typography
//! are applied once to the same geometry used for routing and pointer targets.
mod camera;
mod card;
pub(super) mod data;
mod groups;
mod layout;
mod links;
mod resources;
mod routing;
mod scopes;
mod stream;
mod usage;
mod wording;
pub(crate) use scene::{Inspection, show_thread_in_graph};
mod controls;
pub(super) use controls::button as dock_button;
mod geometry;
mod paint;
mod scene;
use crate::Client;
use camera::Camera;
use card::Layout;
use data::Row;
use layout::{Mode, Presentation};
use nsh_core::prelude::{View, measure_text};
use routing::Route;
use scene::Stage;
use scopes::Scope;
use std::{
	collections::{BTreeMap, BTreeSet},
	iter,
};
use stream::Frame;

fn width(text: &str, size: f32) -> f32 {
	measure_text(&format!("{size}px {}", crate::settings::font_family()), text).0
}
pub(super) fn panel(client: Client) -> View {
	scene::panel(client)
}

const GRID: f32 = 16.;
const FRAME_INSET: f32 = 16.;
// Below this height the graph takes priority over usage bars and their scale.
const MIN_DISTRIBUTION_HEIGHT: f32 = 170.;
#[derive(Clone, PartialEq)]
pub(super) struct Edge {
	pub(super) id: String,
	pub(super) from: String,
	pub(super) to: String,
	pub(super) kind: Kind,
	pub(super) in_progress: bool,
	pub(super) label: String,
	pub(super) detail: String,
	pub(super) source: Option<std::rc::Rc<super::graph::EventSource>>,
}
impl Edge {
	fn executing(&self, target: &Node, connected: bool) -> bool {
		connected
			&& (self.in_progress
				|| (self.kind.hierarchy() && self.to == target.key && target.running()))
	}

	fn same_pair(&self, other: &Self) -> bool {
		(self.from == other.from && self.to == other.to)
			|| (self.from == other.to && self.to == other.from)
	}
}

#[derive(Clone)]
pub(super) struct Node {
	pub(super) key: String,
	title: String,
	assignment: String,
	status: String,
	row: Option<Row>,
	activity: Frame,
	pub(super) size: (f32, f32),
	// Character/HUD attachment in local world coordinates; resources use their full bounds.
	attachment: Option<[f32; 4]>,
	// Visible identity is a routing obstacle, never a connection attachment.
	identity: Option<[f32; 4]>,
	// Only visible speech is an obstacle; empty camera space never blocks a link.
	speech: Option<[f32; 4]>,
	base_height: f32,
	// Available detail controls placement; inspection changes only the visible footprint.
	layout_height: f32,
	// Navigation uses the final placement while the canvas animates x and y.
	navigation: (f32, f32),
	pub(super) x: f32,
	pub(super) y: f32,
}
impl Node {
	fn color(&self) -> u32 {
		let p = crate::settings::palette();
		if self.row.is_none() {
			return Kind::Resource.color(p);
		}
		match self.status.as_str() {
			"Running" | "Starting" => p.blue,
			"Needs you" | "Waiting" | "On hold" => p.status_warning,
			"Failed" | "Stopped" => p.status_error,
			"Marked complete" => p.status_success,
			_ => p.text_muted,
		}
	}

	fn screen_rect(&self, scale: f32, pan: (f32, f32)) -> card::Rect {
		card::Rect {
			x: self.x * scale + pan.0,
			y: self.y * scale + pan.1,
			width: self.width() * scale,
			height: self.height() * scale,
		}
	}

	fn running(&self) -> bool {
		self.row.as_ref().is_some_and(|r| r.status == "Running")
	}

	fn width(&self) -> f32 {
		self.size.0
	}

	fn height(&self) -> f32 {
		self.size.1
	}

	fn port_y(&self) -> f32 {
		let [_, top, _, bottom] = self.connection_bounds();

		(top + bottom) / 2.
	}

	fn connection_bounds(&self) -> [f32; 4] {
		let [left, top, right, bottom] =
			self.attachment.unwrap_or([0., 0., self.width(), self.height()]);

		[self.x + left, self.y + top, self.x + right, self.y + bottom]
	}

	/// Stable project membership includes the actor and identity, never its speech.
	fn actor_bounds(&self) -> [f32; 4] {
		let mut bounds = self.connection_bounds();

		if let Some([left, top, right, bottom]) = self.identity {
			bounds[0] = bounds[0].min(self.x + left);
			bounds[1] = bounds[1].min(self.y + top);
			bounds[2] = bounds[2].max(self.x + right);
			bounds[3] = bounds[3].max(self.y + bottom);
		}

		bounds
	}

	/// Camera framing also includes transient speech without changing project anchors.
	fn visible_bounds(&self) -> [f32; 4] {
		let mut bounds = self.actor_bounds();

		if let Some([left, top, right, bottom]) = self.speech {
			bounds[0] = bounds[0].min(self.x + left);
			bounds[1] = bounds[1].min(self.y + top);
			bounds[2] = bounds[2].max(self.x + right);
			bounds[3] = bounds[3].max(self.y + bottom);
		}

		bounds
	}

	fn connection_center(&self) -> (f32, f32) {
		let [left, top, right, bottom] = self.connection_bounds();

		((left + right) / 2., (top + bottom) / 2.)
	}
}

#[derive(Clone)]
pub(super) struct Graph {
	layout: card::Layout,
	scopes: Vec<Scope>,
	pub(super) nodes: Vec<Node>,
	pub(super) edges: Vec<Edge>,
	paths: BTreeMap<String, std::rc::Rc<Route>>,
}
impl Graph {
	fn reference_shown(&self, key: &str, focus: &str) -> bool {
		key == focus
			|| self.edges.iter().any(|e| e.kind == Kind::Resource && e.from == focus && e.to == key)
	}

	fn bases(&self) -> Vec<&Edge> {
		let mut connections: Vec<&Edge> = Vec::new();
		for edge in &self.edges {
			if let Some(existing) = connections.iter_mut().find(|e| e.same_pair(edge)) {
				if !existing.kind.hierarchy()
					&& (edge.kind.hierarchy()
						|| matches!(edge.kind, Kind::Dependency { pending: true }))
				{
					*existing = edge;
				}
			} else {
				connections.push(edge);
			}
		}
		connections
	}

	fn connections(&self) -> Vec<Edge> {
		self.bases().into_iter().cloned().collect()
	}

	fn connection_label(&self, edge: &Edge) -> ConnectionLabel {
		let count = self.edges.iter().filter(|other| edge.same_pair(other)).count();

		ConnectionLabel::new(if count > 1 { count.to_string() } else { edge.label.clone() })
	}

	/// Check the full screen-sized caption against the graph in world coordinates.
	fn connection_label_bounds(
		&self,
		label: &ConnectionLabel,
		path: &Route,
		camera: Camera,
		(width, height): (f32, f32),
	) -> Option<[f32; 4]> {
		// Fit the full caption inside the live viewport, including the gutter
		// next to the inspector. The overscan used for panning is not visible.
		const GUTTER: f32 = 4.;
		let Camera { zoom, pan: (x, y) } = camera;
		let left = (GUTTER - x) / zoom;
		let top = (GUTTER - y) / zoom;
		let right = (width - GUTTER - x) / zoom;
		let bottom = (height - GUTTER - y) / zoom;
		iter::once(path.label)
			.chain((1..=64).flat_map(|step| {
				let offset = step as f32 / 130.;

				[path.at(0.5 - offset), path.at(0.5 + offset)]
			}))
			.map(|point| label.bounds(point, zoom))
			.filter(|[l, t, r, b]| *l >= left && *t >= top && *r <= right && *b <= bottom)
			.find(|bounds| {
				self.nodes.iter().all(|node| {
					bounds[2] <= node.x
						|| node.x + node.width() <= bounds[0]
						|| bounds[3] <= node.y
						|| node.y + node.height() <= bounds[1]
				})
			})
	}

	fn layout_bounds(&self, keys: &BTreeSet<String>) -> Option<[f32; 4]> {
		let mut bounds: Option<[f32; 4]> = None;
		let mut include = |x: f32, y: f32| {
			let b = bounds.get_or_insert([x, y, x, y]);

			b[0] = b[0].min(x);
			b[1] = b[1].min(y);
			b[2] = b[2].max(x);
			b[3] = b[3].max(y);
		};

		for node in self.nodes.iter().filter(|n| keys.contains(&n.key)) {
			include(node.x, node.y);
			include(node.x + node.width(), node.y + node.height());
		}
		for scope in &self.scopes {
			include(scope.bounds[0], scope.bounds[1]);
			include(scope.bounds[2], scope.bounds[3]);
		}

		bounds
	}
}
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub(super) enum Kind {
	Assigned,
	Spawned,
	Dependency { pending: bool },
	Context,
	Resource,
	Message,
	Control,
	Wait,
	Returned,
}
impl Kind {
	fn dependency(self) -> bool {
		matches!(self, Self::Dependency { .. })
	}

	fn hierarchy(self) -> bool {
		matches!(self, Self::Assigned | Self::Spawned)
	}

	// Keep the route independent of appearance. Resolve its ink when drawing.
	fn color(self, p: &crate::settings::colors::Palette) -> u32 {
		match self {
			Self::Assigned | Self::Spawned | Self::Control => p.text_muted,
			Self::Dependency { .. } | Self::Wait => p.status_warning,
			Self::Context => p.accent,
			Self::Resource | Self::Message => p.blue,
			Self::Returned => p.status_success,
		}
	}
}
pub(super) struct ConnectionLabel {
	pub text: String,
	pub width: f32,
}
impl ConnectionLabel {
	pub const FONT_SIZE: f32 = 10.;

	pub fn height() -> f32 {
		18.
	}

	pub fn new(text: String) -> Self {
		Self { width: (text.chars().count() as f32 * 6. + 10.).max(22.), text }
	}

	fn bounds(&self, anchor: (f32, f32), zoom: f32) -> [f32; 4] {
		let (x, y) = (self.width / (2. * zoom), Self::height() / (2. * zoom));

		[anchor.0 - x, anchor.1 - y, anchor.0 + x, anchor.1 + y]
	}
}

impl Kind {
	pub(super) fn pattern(self) -> Option<(f32, f32)> {
		match self {
			Self::Context | Self::Resource => Some((8., 5.)),
			Self::Dependency { .. } | Self::Wait => Some((2., 5.)),
			_ => None,
		}
	}
}
