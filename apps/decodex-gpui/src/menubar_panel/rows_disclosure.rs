//! Put intrinsic content in the same layout pass as the clipped, animated slot.
use std::{
	rc::Rc,
	time::{Duration, Instant},
};

use gpui::{AnyElement, App, ElementId, IntoElement, RenderOnce, Window, div, prelude::*, px};

use super::{DisclosureExtent, DisclosureFrame};
use crate::ui_motion::{self, Tween};

const CARD_DURATION: Duration = Duration::from_millis(160);
const DURATION: Duration = Duration::from_millis(200);

pub(super) fn disclosure(
	id: impl Into<ElementId>,
	expanded: bool,
	extent: Option<Rc<DisclosureFrame>>,
	content: impl FnOnce(&mut App) -> AnyElement + 'static,
) -> Section {
	Section {
		id: id.into(),
		expanded,
		extent,
		content: Box::new(content),
		activated: None,
		duration: DURATION,
	}
}

#[derive(IntoElement)]
pub(super) struct Section {
	activated: Option<Instant>,
	duration: Duration,
	id: ElementId,
	expanded: bool,
	extent: Option<Rc<DisclosureFrame>>,
	content: Box<dyn FnOnce(&mut App) -> AnyElement>,
}

impl Section {
	pub(super) fn account_motion(mut self, activated: Option<Instant>) -> Self {
		self.duration = CARD_DURATION;
		self.activated = activated;
		self
	}
}
struct Height {
	natural: Option<f32>,
	initial_open: bool,
	tween: Tween,
}

impl RenderOnce for Section {
	fn render(self, w: &mut Window, cx: &mut App) -> impl IntoElement {
		let expanded = self.expanded;
		let duration = self.duration;

		let state = w.use_keyed_state(self.id, cx, |_, _| Height {
			natural: None,
			initial_open: expanded,
			tween: Tween::new(0.).duration(duration),
		});
		let presentation = self.extent.as_ref().and_then(|frame| frame.presentation.as_ref());
		let synchronized = presentation.is_some();
		let now = presentation
			.and_then(|p| p.time.get())
			.unwrap_or_else(|| cx.background_executor().now());
		let activated = self.activated.unwrap_or(now).min(now);
		let (visible, initial_open, moving) = state.update(cx, |s, _| {
			if !expanded {
				s.initial_open = false;
			}
			let target = if expanded { s.natural.unwrap_or_default() } else { 0. };
			s.tween.target(target, activated);
			(s.tween.sample(now), s.initial_open, s.tween.moving(now))
		});
		let slot = div().relative().flex_none().w_full().min_h_0().overflow_hidden();
		if !expanded && !moving {
			return slot.h(px(0.));
		}
		// Both the visible slot and the native allocation use the same device pixel boundary.
		let displayed = w.pixel_snap(px(visible));
		let child = div()
			.w_full()
			.flex_none()
			.flex()
			.flex_col()
			.when(!initial_open, |child| child.absolute().top_0().left_0())
			.child((self.content)(cx));
		slot.when(!initial_open, |slot| slot.h(displayed)).child(child).on_children_prepainted(
			move |children, w, cx| {
				let Some(natural) = children.first().map(|b| f32::from(b.size.height)) else {
					return;
				};
				let (moving, next_height) = state.update(cx, |s, _| {
					if s.initial_open {
						// A previously expanded account opens at its natural size.
						s.tween = Tween::new(natural).duration(duration);
						s.initial_open = false;
					} else if expanded && s.natural != Some(natural) {
						ui_motion::begin_interaction_for(duration);
						// Measuring the first open must not restart the clock after the click.
						let start = if s.natural.is_none() { activated } else { now };
						s.tween.target(natural, start);
					}
					s.natural = Some(natural);
					(s.tween.moving(now), s.tween.sample(now))
				});
				let needs_layout = !initial_open && !moving && next_height != visible;
				if needs_layout && !synchronized {
					// Reduced motion can settle to a newly measured height during prepaint.
					w.request_animation_frame();
				} else if moving && !synchronized {
					ui_motion::request_frame(w, cx);
				}
				if let Some(extent) = &self.extent {
					extent.extent.update(|current| DisclosureExtent {
						active: current.active || moving || needs_layout,
						remaining: current.remaining
							+ if expanded && !initial_open {
								(natural - f32::from(displayed)).max(0.)
							} else {
								0.
							},
					});
				}
			},
		)
	}
}

#[cfg(test)]
mod tests {
	use super::*;
	use crate::ui_frame::{draw_current_frame, draw_frame};
	use gpui::{Context, Render};
	use std::cell::Cell;

	#[gpui::test]
	fn first_frame_reserves_the_live_endpoint_and_late_profile_data_retargets_it(
		cx: &mut gpui::TestAppContext,
	) {
		struct Fixture {
			open: bool,
			activated: Option<Instant>,
			height: f32,
			extent: Rc<DisclosureFrame>,
			painted: Rc<Cell<f32>>,
		}
		impl Render for Fixture {
			fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
				self.extent.extent.set(Default::default());
				let natural = self.height;
				let painted = self.painted.clone();
				div()
					.w(px(216.))
					.flex()
					.flex_col()
					.child(
						disclosure(
							"test-account",
							self.open,
							Some(self.extent.clone()),
							move |_| div().w_full().h(px(natural)).into_any_element(),
						)
						.account_motion(self.activated.take()),
					)
					.on_children_prepainted(move |children, _, _| {
						painted.set(children[0].size.height.into())
					})
			}
		}
		let extent = Rc::new(DisclosureFrame::default());
		let painted = Rc::new(Cell::new(0.));
		let (view, w) = cx.add_window_view(|_, _| Fixture {
			open: false,
			activated: None,
			height: 24.,
			extent: extent.clone(),
			painted: painted.clone(),
		});
		w.update(draw_current_frame);
		view.update(w, |v, cx| {
			v.open = true;
			cx.notify();
		});
		w.update(draw_current_frame);
		assert_eq!(painted.get(), 0.);
		assert!(extent.extent.get().active);
		assert_eq!(extent.extent.get().remaining, 24.);
		w.executor().advance_clock(Duration::from_millis(50));
		w.update(draw_frame);
		let loading = painted.get();
		assert!(
			(15. ..=17.).contains(&loading),
			"50 ms after activation the first line is already visible: {loading}"
		);
		view.update(w, |v, cx| {
			v.height = 140.;
			cx.notify();
		});
		w.update(draw_current_frame);
		assert_eq!(painted.get(), loading);
		assert!((extent.extent.get().remaining + loading - 140.).abs() < 1.);
		w.executor().advance_clock(Duration::from_millis(50));
		w.update(draw_frame);
		let arriving = painted.get();
		assert!(arriving > loading && arriving < 140.);
		view.update(w, |v, cx| {
			v.open = false;
			cx.notify();
		});
		w.update(draw_current_frame);
		assert_eq!(painted.get(), arriving);
		assert!(extent.extent.get().active);
		assert_eq!(extent.extent.get().remaining, 0.);
		w.executor().advance_clock(Duration::from_millis(60));
		w.update(draw_frame);
		let closing = painted.get();
		assert!(closing < arriving);
		view.update(w, |v, cx| {
			v.open = true;
			cx.notify();
		});
		w.update(draw_current_frame);
		assert_eq!(painted.get(), closing);
		assert!((extent.extent.get().remaining + closing - 140.).abs() < 1.);
		w.executor().advance_clock(CARD_DURATION);
		w.update(draw_frame);
		assert_eq!(painted.get(), 140.);
		assert!(!extent.extent.get().active);
		// A delayed draw samples time already spent since the user's click.
		let clicked = w.update(|_, cx| cx.background_executor().now());
		w.executor().advance_clock(Duration::from_millis(16));
		view.update(w, |v, cx| {
			v.open = false;
			v.activated = Some(clicked);
			cx.notify();
		});
		w.update(draw_current_frame);
		assert!((100. ..110.).contains(&painted.get()));
	}
}
