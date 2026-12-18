//! Constrain the status panel to the screen that contains its menu bar item.
use objc2_foundation::{NSPoint, NSRect, NSSize};

pub(crate) const SCREEN_MARGIN: f64 = 8.;

const MENU_BAR_GAP: f64 = 4.;

pub(crate) fn anchored_frame(anchor: NSRect, screen: NSRect, requested: NSSize) -> NSRect {
	let min = screen.min();
	let max = screen.max();
	let width = requested.width.ceil().min((screen.size.width - 2. * SCREEN_MARGIN).max(1.));
	let height = requested.height.ceil().min((screen.size.height - 2. * SCREEN_MARGIN).max(1.));
	let left = min.x + SCREEN_MARGIN;
	let bottom = min.y + SCREEN_MARGIN;

	NSRect::new(
		NSPoint::new(
			(anchor.mid().x - width / 2.).clamp(left, left.max(max.x - SCREEN_MARGIN - width)),
			(anchor.min().y - MENU_BAR_GAP - height)
				.clamp(bottom, bottom.max(max.y - SCREEN_MARGIN - height)),
		),
		NSSize::new(width, height),
	)
}

#[cfg(test)]
mod tests {
	use crate::status_item_geometry::{self, NSPoint, NSRect, NSSize};

	#[test]
	fn placement_uses_the_status_items_screen_and_keeps_oversized_content_inside_it() {
		let screen = NSRect::new(NSPoint::new(-1_280., 80.), NSSize::new(1_280., 700.));
		let anchor = NSRect::new(NSPoint::new(-40., 780.), NSSize::new(24., 24.));
		let frame = status_item_geometry::anchored_frame(anchor, screen, NSSize::new(288., 101.));

		assert_eq!(frame.origin, NSPoint::new(-296., 671.));

		let tall = status_item_geometry::anchored_frame(anchor, screen, NSSize::new(288., 1_200.));

		assert_eq!(tall.size.height, 684.);
		assert_eq!(tall.origin.y, 88.);
	}
}
