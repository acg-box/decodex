//! Reveal intrinsic content without feeding last frame's height back into layout.
use std::{cell::Cell, panic::Location, rc::Rc, time::Instant};

use gpui::{
	AnyElement, App, AvailableSpace, Bounds, ContentMask, Display, Element, ElementId, Entity,
	GlobalElementId, InspectorElementId, IntoElement, LayoutId, Length, Pixels, RenderOnce, Size,
	Style, Window,
	prelude::{ParentElement as _, Styled as _},
};

use crate::ui_motion::{self, Tween};

thread_local! {
	static MEASURING_DISCLOSURE: Cell<bool> = const { Cell::new(false) };
}

#[derive(IntoElement)]
pub(crate) struct Disclosure {
	id: ElementId,
	visible: bool,
	opening_extent: Option<Size<Pixels>>,
	remaining_height: Option<Rc<Cell<Option<Pixels>>>>,
	child: Box<dyn FnOnce(&mut App) -> AnyElement>,
}
impl Disclosure {
	/// Continue from the viewport occupied by the outgoing presentation.
	pub(crate) fn open_from(mut self, extent: Option<Size<Pixels>>) -> Self {
		self.opening_extent = extent;

		self
	}

	/// Publish the unallocated height in this layout while the disclosure moves.
	pub(crate) fn track_remaining_height(
		mut self,
		height: Option<Rc<Cell<Option<Pixels>>>>,
	) -> Self {
		self.remaining_height = height;

		self
	}
}

impl RenderOnce for Disclosure {
	fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
		let state = window.use_keyed_state(self.id, cx, |_, _| State {
			width: Rc::default(),
			progress: Tween::new(if self.visible { 1. } else { 0. }),
		});
		let now = cx.background_executor().now();
		let opening = self.opening_extent.filter(|_| self.visible && !super::reduced());
		let (progress, moving, prepare, width) = state.update(cx, |s, _| {
			let prepare = self.remaining_height.is_some()
				&& self.visible
				&& opening.is_none()
				&& s.progress.sample(now) == 0.
				&& !s.progress.moving(now)
				&& !super::reduced();

			if !prepare {
				s.progress.target(if self.visible { 1. } else { 0. }, now);
			}

			(s.progress.sample(now), prepare || s.progress.moving(now), prepare, s.width.clone())
		});

		if moving || opening.is_some() {
			ui_motion::request_frame(window, cx);
		}

		Reveal {
			width,
			progress,
			moving: moving || opening.is_some(),
			start_after_measure: prepare.then(|| state.clone()),
			opening: opening.map(|extent| Opening { extent, state, now }),
			remaining_height: self.remaining_height,
			collapsed: !self.visible && !moving,
			child: (self.visible || moving).then(|| {
				let child = if prepare {
					measure_disclosure(|| (self.child)(cx))
				} else {
					(self.child)(cx)
				};

				// One flow box includes child margins in both measured and settled layout.
				gpui::div()
					.w_full()
					.min_w_0()
					.flex_none()
					.flex()
					.flex_col()
					.child(child)
					.into_any_element()
			}),
		}
	}
}

struct State {
	width: Rc<Cell<Pixels>>,
	progress: Tween,
}

struct Reveal {
	width: Rc<Cell<Pixels>>,
	progress: f32,
	moving: bool,
	start_after_measure: Option<Entity<State>>,
	opening: Option<Opening>,
	remaining_height: Option<Rc<Cell<Option<Pixels>>>>,
	collapsed: bool,
	child: Option<AnyElement>,
}
impl Element for Reveal {
	type PrepaintState = ();
	type RequestLayoutState = ();

	fn id(&self) -> Option<ElementId> {
		None
	}

	fn source_location(&self) -> Option<&'static Location<'static>> {
		None
	}

	fn request_layout(
		&mut self,
		_: Option<&GlobalElementId>,
		_: Option<&InspectorElementId>,
		window: &mut Window,
		cx: &mut App,
	) -> (LayoutId, ()) {
		let mut style = Style {
			display: if self.collapsed { Display::None } else { Display::Block },
			size: gpui::size(gpui::relative(1.).into(), Length::Auto),
			flex_shrink: 0.,
			..Default::default()
		};
		let mut child_layout = None;
		let mut remaining = gpui::px(0.);

		if let Some(child) = &mut self.child {
			if self.opening.is_none() && self.progress == 1. {
				// First entry and settled details participate in normal layout.
				child_layout = Some(child.request_layout(window, cx));
			} else if self.opening.is_some() || self.progress > 0. {
				// The measured slot width stays fixed as content is clipped. A
				// handoff can use the width from the outgoing presentation.
				let width =
					self.opening.as_ref().map_or(self.width.get(), |opening| opening.extent.width);
				let size = child.layout_as_root(
					gpui::size(width.into(), AvailableSpace::MinContent),
					window,
					cx,
				);
				let height = match &self.opening {
					Some(opening) if size.height > gpui::px(0.) => {
						opening.state.update(cx, |state, _| {
							state.progress = Tween::new(
								f32::from(opening.extent.height) / f32::from(size.height),
							);

							state.progress.target(1., opening.now);
						});

						opening.extent.height
					},
					Some(_) => gpui::px(0.),
					None => size.height * self.progress,
				};

				remaining = (size.height - height).max(gpui::px(0.));
				style.size.height = height.into();
			} else {
				style.size.height = gpui::px(0.).into();
			}
		} else {
			style.size.height = gpui::px(0.).into();
		}
		if let Some(height) = &self.remaining_height {
			height.set(self.moving.then_some(remaining));
		}

		(window.request_layout(style, child_layout, cx), ())
	}

	fn prepaint(
		&mut self,
		_: Option<&GlobalElementId>,
		_: Option<&InspectorElementId>,
		bounds: Bounds<Pixels>,
		_: &mut (),
		window: &mut Window,
		cx: &mut App,
	) {
		if !self.collapsed {
			self.width.set(bounds.size.width);
		}

		if let Some(child) = &mut self.child {
			window.with_content_mask(Some(ContentMask { bounds }), |window| {
				if self.opening.is_none() && self.progress == 1. {
					child.prepaint(window, cx);
				} else {
					if self.opening.is_none() && self.progress == 0. {
						let mut layout = || {
							child.layout_as_root(
								gpui::size(bounds.size.width.into(), AvailableSpace::MinContent),
								window,
								cx,
							)
						};

						if self.start_after_measure.is_some() {
							measure_disclosure(layout);
						} else {
							layout();
						}
					}

					child.prepaint_at(bounds.origin, window, cx);
				}
			});
		}
	}

	fn paint(
		&mut self,
		_: Option<&GlobalElementId>,
		_: Option<&InspectorElementId>,
		bounds: Bounds<Pixels>,
		_: &mut (),
		_: &mut (),
		window: &mut Window,
		cx: &mut App,
	) {
		if let Some(child) = &mut self.child {
			window
				.with_content_mask(Some(ContentMask { bounds }), |window| child.paint(window, cx));
		}
		if let Some(state) = self.start_after_measure.take() {
			// The collapsed frame establishes the full height. Start the visible
			// transition after that work, when measured rows can be reused.
			let now = cx.background_executor().now();

			state.update(cx, |s, _| s.progress.target(1., now));
		}
	}
}

struct Opening {
	extent: Size<Pixels>,
	state: Entity<State>,
	now: Instant,
}

/// The first, fully clipped layout needs geometry but will not show controls.
pub(crate) fn measuring_disclosure() -> bool {
	MEASURING_DISCLOSURE.get()
}

pub(crate) fn disclosure(
	id: impl Into<ElementId>,
	visible: bool,
	child: impl IntoElement,
) -> Disclosure {
	let child = child.into_any_element();

	disclosure_lazy(id, visible, move |_| child)
}

/// Do not construct Markdown and tool details for fully collapsed processes.
pub(crate) fn disclosure_lazy(
	id: impl Into<ElementId>,
	visible: bool,
	child: impl FnOnce(&mut App) -> AnyElement + 'static,
) -> Disclosure {
	Disclosure {
		id: id.into(),
		visible,
		opening_extent: None,
		remaining_height: None,
		child: Box::new(child),
	}
}

/// Settings share intrinsic disclosure motion and keep their existing row layout.
pub(crate) fn settings_disclosure(
	id: impl Into<ElementId>,
	expanded: bool,
	content: impl FnOnce() -> AnyElement,
) -> Disclosure {
	disclosure(id, expanded, content())
}

fn measure_disclosure<T>(measure: impl FnOnce() -> T) -> T {
	struct Restore(bool);

	impl Drop for Restore {
		fn drop(&mut self) {
			MEASURING_DISCLOSURE.set(self.0);
		}
	}

	let _restore = Restore(MEASURING_DISCLOSURE.replace(true));

	measure()
}

#[cfg(test)]
mod tests {
	use std::{cell::Cell, rc::Rc, time::Duration};

	use gpui::{
		Bounds, Context, IntoElement, Pixels, Render, Window,
		prelude::{InteractiveElement as _, ParentElement as _, Styled as _},
	};

	struct Section {
		visible: bool,
		height: f32,
		built: Rc<Cell<usize>>,
		mask: Rc<Cell<Bounds<Pixels>>>,
	}
	impl Render for Section {
		fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
			let height = self.height;
			let built = self.built.clone();
			let mask = self.mask.clone();

			gpui::div()
				.w(gpui::px(300.))
				.flex()
				.flex_col()
				.child(super::disclosure_lazy("details", self.visible, move |_| {
					built.set(built.get() + 1);

					gpui::div()
						.id("body")
						.debug_selector(|| "body".into())
						.w_full()
						.mt(gpui::px(8.))
						.h(gpui::px(height))
						.child(
							gpui::canvas(
								|_, _, _| (),
								move |_, _, window, _| mask.set(window.content_mask().bounds),
							)
							.size_full(),
						)
						.into_any_element()
				}))
				.child(gpui::div().id("after").debug_selector(|| "after".into()).h(gpui::px(20.)))
		}
	}

	#[gpui::test]
	fn disclosure_measures_live_content_and_clips_each_interruptible_frame(
		cx: &mut gpui::TestAppContext,
	) {
		let built = Rc::new(Cell::new(0));
		let mask = Rc::new(Cell::new(Bounds::default()));
		let (section, visual) = cx.add_window_view(|_, _| Section {
			visible: false,
			height: 160.,
			built: built.clone(),
			mask: mask.clone(),
		});

		visual.update(crate::ui_frame::draw_current_frame);

		assert_eq!(built.get(), 0, "closed details do not construct their content");

		section.update(visual, |s, cx| {
			s.visible = true;

			cx.notify();
		});

		visual.update(crate::ui_frame::draw_current_frame);

		assert_eq!(visual.debug_bounds("after").unwrap().top(), gpui::px(0.));
		assert_eq!(visual.debug_bounds("body").unwrap().size.width, gpui::px(300.));
		assert_eq!(mask.get().size.height, gpui::px(0.), "opening content starts fully clipped");

		visual.executor().advance_clock(Duration::from_millis(50));
		visual.update(crate::ui_frame::draw_frame);

		let opening = visual.debug_bounds("after").unwrap().top();

		assert!((opening - gpui::px(97.125)).abs() <= gpui::px(1.));
		assert_eq!(visual.debug_bounds("body").unwrap().size.height, gpui::px(160.));
		assert_eq!(mask.get().bottom(), opening, "content is clipped above its next sibling");

		section.update(visual, |s, cx| {
			s.height = 240.;

			cx.notify();
		});

		visual.update(crate::ui_frame::draw_current_frame);

		let resized = visual.debug_bounds("after").unwrap().top();

		assert!((resized - gpui::px(143.375)).abs() <= gpui::px(1.));
		assert_eq!(mask.get().bottom(), resized, "new content height applies in this frame");

		section.update(visual, |s, cx| {
			s.visible = false;

			cx.notify();
		});

		visual.update(crate::ui_frame::draw_current_frame);

		assert_eq!(visual.debug_bounds("after").unwrap().top(), resized);

		visual.executor().advance_clock(Duration::from_millis(50));
		visual.update(crate::ui_frame::draw_frame);

		let closing = visual.debug_bounds("after").unwrap().top();

		assert!(closing > gpui::px(0.) && closing < resized);

		section.update(visual, |s, cx| {
			s.visible = true;

			cx.notify();
		});

		visual.update(crate::ui_frame::draw_current_frame);

		assert_eq!(visual.debug_bounds("after").unwrap().top(), closing);

		visual.executor().advance_clock(Duration::from_millis(200));
		visual.update(crate::ui_frame::draw_frame);

		assert_eq!(visual.debug_bounds("after").unwrap().top(), gpui::px(248.));

		visual.update(|window, cx| assert_eq!(window.simulate_next_frame(cx), 0));

		section.update(visual, |s, cx| {
			s.visible = false;

			cx.notify();
		});

		visual.update(crate::ui_frame::draw_current_frame);
		visual.executor().advance_clock(Duration::from_millis(200));
		visual.update(crate::ui_frame::draw_frame);

		assert_eq!(visual.debug_bounds("after").unwrap().top(), gpui::px(0.));
		assert!(visual.debug_bounds("body").is_none());

		let closed = built.get();

		visual.update(crate::ui_frame::draw_current_frame);

		assert_eq!(built.get(), closed);

		visual.update(|window, cx| assert_eq!(window.simulate_next_frame(cx), 0));
	}
}
