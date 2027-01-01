use crate::work::relations::{
	BTreeSet, GRID, Graph,
	card::{self, Layout},
};
use decodex_protocol::ProjectDto;
pub(super) const CAPTION_HEIGHT: f32 = 24.;

const TITLE_SIZE: f32 = 12.;
const LABEL_PADDING: f32 = 6.;
const TITLE_CLEARANCE: f32 = 4.;

#[derive(Clone)]
pub(super) struct Scope {
	pub id: String,
	pub title: String,
	pub members: BTreeSet<String>,
	pub bounds: [f32; 4],
}
impl Scope {
	pub(super) fn label(&self) -> String {
		let count = self.members.len();

		format!("Project: {} ({count} {})", self.title, if count == 1 { "agent" } else { "agents" })
	}

	/// The caption has one anchor. Cropping and selection never move it along the rail.
	pub(super) fn caption_rect(&self, layout: Layout, pan: (f32, f32)) -> Option<card::Rect> {
		if layout.points() {
			return None;
		}

		let scale = layout.zoom;
		let width = 2. * LABEL_PADDING + super::width(&self.title, TITLE_SIZE).ceil();
		let [left, _, right, bottom] = self.bounds;
		let height = CAPTION_HEIGHT;

		((right - left) * scale >= width + 2. * LABEL_PADDING).then_some(card::Rect {
			x: left * scale + pan.0 + LABEL_PADDING,
			y: bottom * scale + pan.1 - height / 2.,
			width,
			height,
		})
	}

	/// Routing uses the same caption in world coordinates, independent of viewport cropping.
	pub(super) fn caption_bounds(&self, layout: Layout) -> Option<[f32; 4]> {
		let scale = layout.zoom;
		let rect = self.caption_rect(layout, (0., 0.))?;

		Some([
			rect.x / scale,
			rect.y / scale,
			(rect.x + rect.width) / scale,
			(rect.y + rect.height) / scale,
		])
	}

	pub(super) fn title_gap(&self, rect: card::Rect, scale: f32, pan: (f32, f32)) -> (f32, f32) {
		let left = self.bounds[0] * scale + pan.0;

		(
			rect.x + LABEL_PADDING - TITLE_CLEARANCE - left,
			rect.x + rect.width - LABEL_PADDING + TITLE_CLEARANCE - left,
		)
	}
}
impl Graph {
	pub(super) fn scope_bounds(&mut self, projects: &[ProjectDto]) {
		for node in &self.nodes {
			let Some(row) = &node.row else { continue };
			let Some(project) = &row.workspace else { continue };
			let [left, top, right, bottom] = node.actor_bounds();
			let bounds = [
				left - GRID,
				top - GRID,
				right + GRID,
				bottom
					+ GRID
					+ if self.layout.points() {
						0.
					} else {
						CAPTION_HEIGHT / (2. * self.layout.zoom)
					},
			];

			if let Some(scope) = self.scopes.iter_mut().find(|g| &g.id == project) {
				scope.bounds[0] = scope.bounds[0].min(bounds[0]);
				scope.bounds[1] = scope.bounds[1].min(bounds[1]);
				scope.bounds[2] = scope.bounds[2].max(bounds[2]);
				scope.bounds[3] = scope.bounds[3].max(bounds[3]);

				scope.members.insert(node.key.clone());
			} else {
				let title = projects
					.iter()
					.find(|w| &w.id == project)
					.map(|w| w.name.clone())
					.unwrap_or_else(|| "Project".into());

				self.scopes.push(Scope {
					id: project.clone(),
					title,
					members: BTreeSet::from([node.key.clone()]),
					bounds,
				});
			}
		}
	}
}

#[cfg(test)]
mod tests {
	use crate::work::relations::scopes::{BTreeSet, Layout, Scope};

	#[test]
	fn hidden_project_titles_occupy_no_click_or_route_area() {
		let scope = Scope {
			id: "harbor".into(),
			title: "Harbor".into(),
			members: BTreeSet::new(),
			bounds: [0., 0., 4_800., 640.],
		};
		let layout = Layout::new(0.12);

		assert!(scope.caption_rect(layout, (100., 50.)).is_none());
		assert!(scope.caption_bounds(layout).is_none());
	}
}
