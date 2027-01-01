use crate::work::relations::{
	FRAME_INSET, Graph,
	card::{self, AVATAR_ZOOM, Layout, MAX_ZOOM, MIN_ZOOM},
	groups,
	scopes::CAPTION_HEIGHT,
};
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Camera {
	pub zoom: f32,
	pub pan: (f32, f32),
}
impl Camera {
	pub fn center(&mut self, anchor: (f32, f32), size: (f32, f32)) {
		self.pan = (size.0 / 2. - anchor.0 * self.zoom, size.1 / 2. - anchor.1 * self.zoom);
	}

	/// Pan just enough to keep the selected portrait and its name in view.
	/// A manual zoom must survive selection and inspector resizing.
	pub fn reveal(&mut self, [left, top, right, bottom]: [f32; 4], (w, h): (f32, f32)) {
		let adjust = |pan: f32, start: f32, end: f32, size: f32| {
			let inset = FRAME_INSET.min(size / 8.);
			let min = inset - start * self.zoom;
			let max = size - inset - end * self.zoom;

			if min > max { (min + max) / 2. } else { pan.clamp(min, max) }
		};

		self.pan = (adjust(self.pan.0, left, right, w), adjust(self.pan.1, top, bottom, h));
	}

	pub fn zoom_around(&mut self, next: f32, center: (f32, f32)) {
		let old = self.zoom;
		let next = next.clamp(MIN_ZOOM, MAX_ZOOM);

		self.pan = (
			center.0 - (center.0 - self.pan.0) * next / old,
			center.1 - (center.1 - self.pan.1) * next / old,
		);
		self.zoom = next;
	}

	pub fn frame(
		&mut self,
		(w, h): (f32, f32),
		target: Target<'_>,
		max_zoom: f32,
		mut build: impl FnMut(Layout) -> Graph,
	) {
		if w < 1. || h < 1. {
			return;
		}

		// A resized Dock with a two-line legend can be shorter than 48 points.
		// Scale the inset there and keep the origin in the current viewport.
		let inset_y = FRAME_INSET.min(h / 8.);

		for zoom in [1., 0.6, AVATAR_ZOOM, MIN_ZOOM] {
			let layout = Layout::new(zoom.min(max_zoom));
			// Fit the point representation against its own footprint. Reserving
			// full cards at 5% makes a short Dock shrink its contents twice.
			let graph = build(layout);
			let Some([min_x, min_y, max_x, max_y]) = frame_bounds(&graph, target) else { return };
			let caption = if !layout.points()
				&& !graph.scopes.is_empty()
				&& !matches!(target, Target::Team(_))
			{
				CAPTION_HEIGHT / 2.
			} else {
				0.
			};
			let usable_height = (h - 2. * inset_y - caption).max(1.);
			let width = (max_x - min_x).max(1.);
			let height = (max_y - min_y).max(1.);
			let fitted = ((w - 2. * FRAME_INSET) / width).min(usable_height / height);
			let (min, max) = layout.zoom_range();

			if fitted < min && !layout.points() {
				continue;
			}

			let scale = fitted.clamp(min, max.min(max_zoom));

			self.zoom = scale;
			self.pan = (
				(w - width * scale) / 2. - min_x * scale,
				inset_y + (usable_height - height * scale) / 2. - min_y * scale,
			);

			break;
		}
	}
}

impl Default for Camera {
	fn default() -> Self {
		Self { zoom: 1., pan: (0., 0.) }
	}
}
#[derive(Clone, Copy)]
pub(super) enum Target<'a> {
	All,
	Team(&'a str),
	Project(&'a str),
}

fn frame_bounds(graph: &Graph, target: Target<'_>) -> Option<[f32; 4]> {
	if let Target::Project(project) = target {
		let scope = graph.scopes.iter().find(|scope| scope.id == project)?;
		let mut bounds = scope.bounds;

		for node in graph.nodes.iter().filter(|node| scope.members.contains(&node.key)) {
			let [left, top, right, bottom] = node.visible_bounds();

			bounds[0] = bounds[0].min(left);
			bounds[1] = bounds[1].min(top);
			bounds[2] = bounds[2].max(right);
			bounds[3] = bounds[3].max(bottom);
		}

		Some(bounds)
	} else if let Target::Team(key) = target {
		let members = groups::descendants(graph, key);
		let rect = graph
			.nodes
			.iter()
			.filter(|node| members.contains(node.key.as_str()))
			.map(|node| node.screen_rect(1., (0., 0.)))
			.reduce(union)?;

		Some([rect.x, rect.y, rect.x + rect.width, rect.y + rect.height])
	} else {
		let keys = graph
			.nodes
			.iter()
			.filter(|node| node.row.is_some())
			.map(|node| node.key.clone())
			.collect();

		graph.layout_bounds(&keys)
	}
}

fn union(a: card::Rect, b: card::Rect) -> card::Rect {
	let (x, y) = (a.x.min(b.x), a.y.min(b.y));

	card::Rect {
		x,
		y,
		width: (a.x + a.width).max(b.x + b.width) - x,
		height: (a.y + a.height).max(b.y + b.height) - y,
	}
}

#[cfg(test)]
mod tests {
	use crate::work::relations::camera::Camera;

	#[test]
	fn expansion_keeps_the_anchor_in_view_without_changing_scale() {
		let mut camera = Camera { zoom: 0.44, pan: (103., -117.) };
		let target = (524., 200.);

		for size in [(995., 840.), (621., 190.)] {
			camera.center(target, size);

			assert_eq!(camera.zoom, 0.44);
			assert!((camera.pan.0 + target.0 * camera.zoom - size.0 / 2.).abs() < 0.01);
			assert!((camera.pan.1 + target.1 * camera.zoom - size.1 / 2.).abs() < 0.01);
		}
	}

	#[test]
	fn an_inspector_or_a_keyboard_pick_reveals_the_selection_without_resetting_zoom() {
		let mut camera = Camera { zoom: 0.5, pan: (-150., -75.) };
		let viewport = (400., 180.);

		camera.reveal([200., 160., 460., 240.], viewport);

		assert_eq!(camera.pan, (-84., -64.));

		camera.reveal([100., 50., 2_200., 800.], viewport);

		assert_eq!(camera.pan, (-375., -122.5));

		camera.reveal([1_000., 340., 1_260., 390.], viewport);

		assert_eq!(camera.pan, (-375., -122.5));
		assert_eq!(camera.zoom, 0.5);
	}

	#[test]
	fn wheel_zoom_keeps_the_cursor_over_the_same_world_point() {
		let mut camera = Camera { zoom: 0.75, pan: (20., -30.) };
		let point = (500., 237.);
		let world =
			((point.0 - camera.pan.0) / camera.zoom, (point.1 - camera.pan.1) / camera.zoom);

		camera.zoom_around(0.2, point);

		assert!((camera.pan.0 + world.0 * camera.zoom - point.0).abs() < 0.01);
		assert!((camera.pan.1 + world.1 * camera.zoom - point.1).abs() < 0.01);
	}
}
