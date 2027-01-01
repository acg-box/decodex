//! Card geometry is shared by placement, rendering, routing and hit testing.
use std::array;
pub(super) const WIDTH: f32 = 368.;
pub(super) const INSET_X: f32 = 10.;
pub(super) const INSET_Y: f32 = 8.;
pub(super) const PORTRAIT_WIDTH: f32 = 80.;
pub(super) const PORTRAIT_HEIGHT: f32 = 44.;
pub(super) const MIN_ZOOM: f32 = 0.05;
pub(super) const MAX_ZOOM: f32 = 1.;
pub(super) const FULL_DETAIL_ZOOM: f32 = 0.7;
pub(super) const OVERVIEW_HEIGHT: f32 = 112.;
pub(super) const AVATAR_ZOOM: f32 = 0.40;

const TEXT_SIZE: f32 = 10.5;
const MIN_TEXT_SIZE: f32 = 10.;
const POINT_ZOOM: f32 = 0.30;
const SUMMARY_ZOOM: f32 = 0.45;
const LABEL_ZOOM: f32 = 0.30;

#[derive(Clone, Copy)]
pub(super) struct Layout {
	pub width: f32,
	pub zoom: f32,
	pub moving: bool,
	world_width: f32,
	display_scale: f32,
	text_scale: f32,
	metric: bool,
	presence: f32,
}
impl Layout {
	pub(super) fn new(zoom: f32) -> Self {
		let t = ((zoom - POINT_ZOOM) / (AVATAR_ZOOM - POINT_ZOOM)).clamp(0., 1.);

		Self {
			width: WIDTH * zoom,
			zoom,
			moving: false,
			world_width: WIDTH,
			display_scale: 1.,
			text_scale: 1.,
			metric: false,
			presence: t * t * (3. - 2. * t),
		}
	}

	pub(super) fn with_metric(mut self, visible: bool) -> Self {
		self.metric = visible;

		self
	}

	pub(super) fn with_width(mut self, width: f32) -> Self {
		self.world_width = width;
		self.width = width * self.zoom;

		self
	}

	pub(super) fn world_width(self) -> f32 {
		self.world_width
	}

	pub(super) fn with_presence(mut self, presence: f32, moving: bool) -> Self {
		self.presence = presence;
		self.moving = moving;

		self
	}

	pub(super) fn card_presence(self) -> f32 {
		self.presence
	}

	/// Cross-fade the two status markers. The agent number and navigation
	/// controls stay legible even if the user stops partway through the fade.
	pub(super) fn marker_opacity(self) -> f32 {
		(self.presence * 10.).min(1.)
	}

	/// The large marker must disappear before it covers the face.
	pub(super) fn point_opacity(self) -> f32 {
		1. - self.marker_opacity()
	}

	pub(super) fn content_opacity(self) -> f32 {
		(2. * self.presence).min(1.)
	}

	pub(super) fn with_text_scale(mut self, scale: f32) -> Self {
		self.text_scale = scale;

		self
	}

	pub(super) fn on_display(mut self, scale: f32) -> Self {
		self.display_scale = scale.max(1.);
		self.width = self.pixel(self.width);

		self
	}

	pub(super) fn pixel(self, points: f32) -> f32 {
		(points * self.display_scale).round() / self.display_scale
	}

	/// Shape glyphs at the target display size, on its physical pixel grid.
	fn font(self, size: f32, minimum: f32) -> f32 {
		(size * self.text_scale * self.zoom * self.display_scale)
			.round()
			.max((minimum * self.text_scale * self.display_scale).ceil())
			/ self.display_scale
	}

	pub(super) fn title_size(self) -> f32 {
		self.font(TEXT_SIZE, MIN_TEXT_SIZE)
	}

	pub(super) fn team_icon_size(self) -> f32 {
		self.pixel(self.title_size() + 5.)
	}

	pub(super) fn metric_size(self) -> f32 {
		self.title_size()
	}

	pub(super) fn activity_size(self) -> f32 {
		self.title_size()
	}

	pub(super) fn caption_visible(self) -> bool {
		self.zoom + f32::EPSILON >= AVATAR_ZOOM && !self.points()
	}

	pub(super) fn activity_visible(self) -> bool {
		self.labels() && self.zoom > 0.5 + f32::EPSILON
	}

	pub(super) fn text_width(self) -> f32 {
		(self.details_width() - 2. * self.bubble_padding()).max(1.)
	}

	pub(super) fn details_width(self) -> f32 {
		// Once type reaches its readable floor, retain a useful reading column
		// instead of continuing to narrow the bubble at the camera's rate.
		self.spacing(256.)
			.max(self.pixel(self.activity_size() * 23.))
			.min(self.width - 2. * self.spacing(INSET_X))
			.max(1.)
	}

	pub(super) fn caption_width(self) -> f32 {
		self.spacing(220.).min(self.width - 2. * self.spacing(INSET_X)).max(1.)
	}

	pub(super) fn bubble_padding(self) -> f32 {
		self.spacing(8.).max(6.)
	}

	pub(super) fn speech_offset(self, rows: f32) -> f32 {
		if self.activity_visible() && rows > 0. {
			rows * self.activity_line() - self.spacing(2.)
		} else {
			0.
		}
	}

	/// The short tail stays centered over the character as the bubble resizes.
	pub(super) fn speech_tip(self, _height: f32) -> (f32, f32) {
		(self.details_width() / 2., self.spacing(5.).max(4.))
	}

	pub(super) fn full_detail(self) -> bool {
		self.zoom + 4. * f32::EPSILON >= FULL_DETAIL_ZOOM
	}

	pub(super) fn overview(self) -> bool {
		self.zoom + 4. * f32::EPSILON < SUMMARY_ZOOM
	}

	pub(super) fn labels(self) -> bool {
		self.zoom + 4. * f32::EPSILON >= LABEL_ZOOM
	}

	pub(super) fn points(self) -> bool {
		self.presence == 0.
	}

	pub(super) fn point_size(self) -> f32 {
		(self.zoom * 40.).clamp(3., 7.) / self.zoom
	}

	pub(super) fn node_size(self, height: f32) -> (f32, f32) {
		let width = self.world_width;

		if !self.overview() {
			return (width, height);
		}

		let dot = self.point_size();

		(dot + (width - dot) * self.presence, dot + (height - dot) * self.presence)
	}

	/// Both representations retain one world-space center and one manual position.
	pub(super) fn node_inset(self) -> (f32, f32) {
		let (width, height) = self.node_size(OVERVIEW_HEIGHT);

		((self.world_width - width) / 2., (OVERVIEW_HEIGHT - height) / 2.)
	}

	pub(super) fn header_origin(self, actions: f32) -> (f32, f32) {
		let portrait = self.spacing(PORTRAIT_WIDTH) / self.zoom;
		let left = (self.world_width - portrait) / 2.;
		let top = if self.overview() {
			(OVERVIEW_HEIGHT - self.header_height(actions) / self.zoom) / 2.
		} else {
			INSET_Y + self.speech_offset(actions) / self.zoom
		};
		let inset = if self.overview() { self.node_inset() } else { (0., 0.) };

		(left - inset.0, top - inset.1)
	}

	pub(super) fn identity_bounds(self, actions: f32, title_lines: usize) -> Option<[f32; 4]> {
		if self.points() {
			// Keep the slot number while one line still fits in the overview
			// row. Denser views retain a single point per agent.
			let dot = self.point_size();
			let top = dot + 2. / self.zoom;
			let bottom = top + self.title_line() / self.zoom;

			return (bottom <= OVERVIEW_HEIGHT).then_some([0., top, dot, bottom]);
		}

		self.labels().then(|| {
			let (left, top) = self.header_origin(actions);
			let top = top
				+ (self.spacing(PORTRAIT_HEIGHT) + self.metrics_height() + self.metadata_gap())
					/ self.zoom;

			if self.caption_visible() && title_lines > 0 {
				[
					INSET_X,
					top,
					self.world_width - INSET_X,
					top + title_lines as f32 * self.title_line() / self.zoom,
				]
			} else {
				[
					left,
					top,
					left + self.spacing(PORTRAIT_WIDTH) / self.zoom,
					top + self.title_line() / self.zoom,
				]
			}
		})
	}

	pub(super) fn speech_bounds(self, rows: f32) -> Option<[f32; 4]> {
		(self.activity_visible() && rows > 0.).then(|| {
			let width = self.details_width() / self.zoom;
			let left = (self.world_width - width) / 2.;

			[
				left,
				INSET_Y,
				left + width,
				INSET_Y + (rows * self.activity_line() + self.speech_tip(0.).1) / self.zoom,
			]
		})
	}

	/// Route around the character and its HUD, independently of its speech.
	/// During the point morph the same attachment contracts into the visible dot.
	pub(super) fn character_bounds(self, actions: f32) -> [f32; 4] {
		let z = self.zoom;
		let portrait = self.spacing(PORTRAIT_WIDTH) / z;
		let height =
			(self.spacing(PORTRAIT_HEIGHT) + self.metrics_height() + self.metadata_height()) / z;
		let (left, top) = self.header_origin(actions);
		let (width, node_height) = self.node_size(self.world_height(actions));
		let center = (width / 2., node_height / 2.);
		let r = self.point_size() / 2.;
		let point = [center.0 - r, center.1 - r, center.0 + r, center.1 + r];
		let character = [left - 3., top - 3., left + portrait + 3., top + height + 3.];

		array::from_fn(|i| point[i] + (character[i] - point[i]) * self.presence)
	}

	pub(super) fn zoom_range(self) -> (f32, f32) {
		if self.full_detail() {
			(FULL_DETAIL_ZOOM, MAX_ZOOM)
		} else if self.zoom + 4. * f32::EPSILON < POINT_ZOOM {
			(MIN_ZOOM, POINT_ZOOM - 0.01)
		} else if self.overview() {
			(POINT_ZOOM, SUMMARY_ZOOM - 0.01)
		} else {
			(SUMMARY_ZOOM, FULL_DETAIL_ZOOM - 0.01)
		}
	}

	/// Hidden activity must not determine the height of a readable team.
	pub(super) fn activity_range(self) -> Option<(f32, f32)> {
		let (min, max) = self.zoom_range();

		(max > 0.5).then_some((min.max(0.5 + 2. * f32::EPSILON), max))
	}

	pub(super) fn at_zoom(self, zoom: f32) -> Self {
		Self::new(zoom)
			.with_width(self.world_width)
			.with_metric(self.metric)
			.on_display(self.display_scale)
			.with_text_scale(self.text_scale)
	}

	pub(super) fn metadata_gap(self) -> f32 {
		self.spacing(3.).max(2.)
	}

	pub(super) fn metadata_height(self) -> f32 {
		if self.labels() { self.title_line() + self.metadata_gap() } else { 0. }
	}

	pub(super) fn title_line(self) -> f32 {
		self.pixel(self.title_size() + 2.)
	}

	pub(super) fn metric_line(self) -> f32 {
		((self.metric_size() + 0.5) * self.display_scale).ceil() / self.display_scale
	}

	pub(super) fn activity_line(self) -> f32 {
		((self.activity_size() + 2.) * self.display_scale).ceil() / self.display_scale
	}

	pub(super) fn spacing(self, points: f32) -> f32 {
		self.pixel(points * self.zoom)
	}

	pub(super) fn gap(self) -> f32 {
		self.pixel(0.5).max(0.5)
	}

	// Empty or hidden metrics must not move the name away from the portrait.
	fn metrics_height(self) -> f32 {
		if self.metric && !self.overview() { self.gap() + self.metric_line() } else { 0. }
	}

	pub(super) fn header_height(self, actions: f32) -> f32 {
		let portrait = self.spacing(PORTRAIT_HEIGHT) + self.metrics_height();
		let details = if self.activity_visible() { actions * self.activity_line() } else { 0. };

		self.metadata_height() + portrait + details
	}

	/// The avatar and current activity determine the footprint, without reserving
	/// blank rows for future updates. Values do not resize the agent.
	pub(super) fn world_height(self, actions: f32) -> f32 {
		if self.overview() {
			return OVERVIEW_HEIGHT;
		}

		// Keep one camera footprint per detail tier. Content stays top-aligned;
		// readable font floors must not move the agent under the zoom pointer.
		let (min, max) = self.zoom_range();
		let range = [min, max].into_iter().chain(self.activity_range().map(|(min, _)| min));

		range.fold(0., |height, zoom| {
			let layout = self.at_zoom(zoom);

			height
				.max(((layout.header_height(actions) + 2. * layout.spacing(INSET_Y)) / zoom).ceil())
		})
	}
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Rect {
	pub x: f32,
	pub y: f32,
	pub width: f32,
	pub height: f32,
}
impl Rect {
	pub(super) fn contains(self, x: f32, y: f32) -> bool {
		x >= self.x && x <= self.x + self.width && y >= self.y && y <= self.y + self.height
	}
}

#[cfg(test)]
mod tests {
	use crate::work::relations::card::Layout;

	#[test]
	fn the_compact_name_follows_the_portrait_and_only_real_usage_moves_it() {
		let l = Layout::new(0.44);

		assert!(l.caption_visible());
		assert!(!l.activity_visible());
		assert_eq!(l.with_metric(true).identity_bounds(0., 1), l.identity_bounds(0., 1));

		let l = Layout::new(0.67);
		let y = |l: Layout| l.identity_bounds(0., 1).unwrap()[1] * l.zoom;

		assert!((y(l.with_metric(true)) - y(l) - l.metric_line() - l.gap()).abs() < 0.01);
		assert!(l.with_metric(true).world_height(0.) > l.world_height(0.));
	}

	#[test]
	fn point_labels_follow_the_available_row_height() {
		assert!(Layout::new(0.10).identity_bounds(0., 0).is_none());

		let compact = Layout::new(0.24);

		assert!(compact.points());

		let [_, top, _, bottom] = compact.identity_bounds(0., 0).expect("a readable slot number");

		assert!(top > compact.point_size() && bottom <= super::OVERVIEW_HEIGHT);
		assert!(compact.with_text_scale(3.).identity_bounds(0., 0).is_none());
	}

	#[test]
	fn small_labels_are_legible_during_the_dot_to_avatar_transition() {
		for zoom in [0.26, 0.30, 0.301, 0.31, 0.32, 0.34, 0.36, 0.40] {
			let layout = Layout::new(zoom);
			let [_, top, _, bottom] = layout.identity_bounds(0., 0).expect("agent number");

			assert!(((bottom - top) * zoom - layout.title_line()).abs() < 0.001);
			assert!(layout.title_size() >= 10.);
		}
	}

	#[test]
	fn overview_and_label_share_one_status_marker_through_the_fade() {
		assert_eq!(Layout::new(0.30).point_opacity(), 1.);

		let fading = Layout::new(0.31);

		assert!(fading.point_opacity() > 0. && fading.marker_opacity() > 0.);
		assert_eq!(fading.point_opacity() + fading.marker_opacity(), 1.);

		for zoom in [0.32, 0.33, 0.34, 0.35, 0.37, 0.4, 1.] {
			let layout = Layout::new(zoom);

			assert_eq!(layout.point_opacity(), 0.);
			assert!(layout.content_opacity() > 0.);
		}
	}
}
