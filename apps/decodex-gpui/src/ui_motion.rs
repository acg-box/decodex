//! Interruptible motion shared by native controls and workspace panels.

#[path = "ui_disclosure.rs"] mod disclosure;
#[path = "ui_hover_intent.rs"] mod hover_intent;
#[cfg(all(target_os = "macos", not(test)))]
#[path = "ui_native_popover.rs"]
mod native_popover;
#[path = "ui_overflow_label.rs"] mod overflow_label;
#[path = "ui_rail_label.rs"] mod rail_label;
#[path = "ui_segmented.rs"] mod segmented;
#[path = "ui_text_reveal.rs"] mod text_reveal;
#[path = "ui_tooltip.rs"] mod tooltip;
#[path = "ui_viewport_clip.rs"] mod viewport_clip;

pub(crate) use crate::ui_frame::{
	animations_active, application_active, begin_interaction, begin_interaction_for,
	observe_activation, reduced, request_frame, window_options,
};
pub(crate) use disclosure::{
	disclosure, disclosure_lazy, measuring_disclosure, settings_disclosure,
};
pub(crate) use hover_intent::HoverIntent;
pub(crate) use overflow_label::{HoverOverflowLabel, OverflowLabel};
pub(crate) use rail_label::{RailIdentity, RailLabel};
pub(crate) use segmented::{Choice, Segmented};
pub(crate) use text_reveal::TextReveal;
pub(crate) use tooltip::{HintArea, HoverHint, text_hint, tooltip_at};
pub(crate) use viewport_clip::{Viewport, center_in_reading_area, reveal_vertically};

use std::{
	cell::Cell,
	collections::HashMap,
	f32::consts::TAU,
	time::{Duration, Instant},
};

use gpui::{
	AnyElement, AnyWindowHandle, App, Bounds, Div, Element, ElementId, FocusHandle, Global,
	IntoElement, MouseButton, MouseExitEvent, Pixels, Point, RenderOnce, Rgba, SharedString, Size,
	Stateful, Window, WindowId,
	prelude::{
		FluentBuilder as _, InteractiveElement as _, ParentElement as _,
		StatefulInteractiveElement as _, Styled,
	},
};
use ui_theme::material::Material;

use crate::{
	ui_layout,
	ui_theme::{
		self, CONTROL_MARGIN, ColorScheme, ERROR, INFO, POPOVER_ARRIVAL, POPOVER_GAP,
		POPOVER_OFFSET, POPOVER_PADDING, SUCCESS, SURFACE_OVERLAY_MATERIAL, TEXT, WARNING,
	},
};

type PopoverContent = dyn Fn(&mut Window, &mut App) -> AnyElement;

type ScrollDismiss = dyn Fn(&App) -> bool;

pub(crate) const HOVER_OPEN_DELAY: Duration = Duration::from_millis(80);

pub(crate) trait SmoothControl {
	fn smooth(self) -> Control;
}

/// Keep a panel's leading rail fixed while its details follow the visible width.
/// Text stays at its final positions behind the actual viewport mask.
#[derive(Clone)]
pub(crate) struct PanelReveal {
	pub expanded: bool,
	pub progress: f32,
	pub content_width: f32,
	pub viewport: Viewport,
}
impl PanelReveal {
	pub(crate) fn new(target: bool, visible: f32, rail: f32, full: f32) -> Self {
		let expanded = target || visible > rail;

		Self {
			expanded,
			progress: ((visible - rail) / (full - rail).max(1.)).clamp(0., 1.),
			content_width: if expanded { full } else { rail },
			viewport: Viewport::default(),
		}
	}
}

/// Draw confirmation feedback inside a control without moving its click target.
#[derive(IntoElement)]
pub(crate) struct ConfirmationNudge {
	pub started: Option<Instant>,
	pub child: AnyElement,
}
impl RenderOnce for ConfirmationNudge {
	fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
		let progress = self.started.map(|start| start.elapsed().as_secs_f32() / 0.24);
		let offset = if !reduced()
			&& let Some(progress) = progress.filter(|p| *p < 1.)
		{
			request_frame(window, cx);

			(progress * TAU * 3.).sin() * (1. - progress) * 3.
		} else {
			0.
		};

		gpui::div()
			.flex_none()
			.flex()
			.items_center()
			.justify_center()
			.relative()
			.left(gpui::px(offset))
			.when(self.started.is_some(), |glyph| glyph.text_color(ui_theme::rgb(ERROR)))
			.child(self.child)
	}
}

/// Clip the tab during its reveal. Settled tabs keep their intrinsic width.
#[derive(IntoElement)]
pub(crate) struct TabReveal {
	pub id: ElementId,
	pub visible: bool,
	pub max_width: f32,
	pub child: AnyElement,
	pub closed: Box<dyn FnOnce(&mut App)>,
}
impl RenderOnce for TabReveal {
	fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
		let state = window.use_keyed_state(self.id, cx, |_, _| Tween::new(0.));
		let now = Instant::now();
		let (width, moving) = state.update(cx, |s, _| {
			s.target(if self.visible { self.max_width } else { 0. }, now);

			(s.sample(now), s.moving(now))
		});

		if moving {
			request_frame(window, cx);
		}
		if !self.visible && !moving {
			cx.defer(self.closed);
		}

		gpui::div()
			.max_w(gpui::px(width))
			.h_full()
			.flex()
			.items_center()
			.flex_none()
			.overflow_hidden()
			.child(self.child)
	}
}

#[derive(IntoElement)]
pub(crate) struct Control {
	div: Stateful<Div>,
	enabled: bool,
}
impl Control {
	pub(crate) fn enabled(mut self, enabled: bool) -> Self {
		self.enabled = enabled;

		self
	}
}

impl RenderOnce for Control {
	fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
		if !self.enabled {
			return self.div.into_any_element();
		}

		let id = Element::id(&self.div).expect("animated controls require an id");
		let state = window.use_keyed_state(id, cx, |_, _| Feedback {
			hovered: false,
			pressed: false,
			opacity: Tween::new(0.96),
		});
		let now = Instant::now();
		let feedback = state.read(cx);
		let moving = feedback.opacity.moving(now);
		let opacity = feedback.opacity.sample(now);

		if moving {
			request_frame(window, cx);
		}

		let hover = state.clone();
		let down = state.clone();
		let up = state.clone();
		let outside = state.clone();
		let key_down = state.clone();
		let click = state.clone();

		self.div
			.relative()
			.opacity(opacity)
			.on_hover(move |hovered, _, cx| {
				hover.update(cx, |s, cx| {
					s.hovered = *hovered;

					if !hovered {
						s.pressed = false;
					}

					s.update();
					cx.notify();
				})
			})
			.on_mouse_down(MouseButton::Left, move |_, _, cx| {
				down.update(cx, |s, cx| {
					s.pressed = true;

					s.update();
					cx.notify();
				})
			})
			.on_mouse_up(MouseButton::Left, move |_, _, cx| {
				up.update(cx, |s, cx| {
					s.pressed = false;

					s.update();
					cx.notify();
				})
			})
			.on_mouse_up_out(MouseButton::Left, move |_, _, cx| {
				outside.update(cx, |s, cx| {
					s.pressed = false;

					s.update();
					cx.notify();
				})
			})
			.on_key_down(move |event, _, cx| {
				if ["enter", "space"].contains(&event.keystroke.key.as_str()) {
					key_down.update(cx, |s, cx| {
						s.pressed = true;

						s.update();
						cx.notify();
					});
				}
			})
			.on_click(move |_, _, cx| {
				click.update(cx, |s, cx| {
					s.pressed = false;

					s.update();

					s.opacity.from = 0.90;
					s.opacity.started = Instant::now();

					cx.notify();
				})
			})
			.on_key_up(move |_, _, cx| {
				state.update(cx, |s, cx| {
					s.pressed = false;

					s.update();
					cx.notify();
				})
			})
			.into_any_element()
	}
}

/// A short arrival transition, keyed by route rather than background refreshes.
#[derive(IntoElement)]
pub(crate) struct Arrival {
	route: SharedString,
	from_opacity: f32,
	child: AnyElement,
}
impl Arrival {
	pub(crate) fn starting_opacity(mut self, opacity: f32) -> Self {
		self.from_opacity = opacity;

		self
	}
}

impl RenderOnce for Arrival {
	fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
		let state = window
			.use_keyed_state("page-arrival", cx, |_, _| (self.route.clone(), Tween::new(1.0)));
		let now = Instant::now();
		let (progress, moving) = state.update(cx, |s, _| {
			if s.0 != self.route {
				s.0 = self.route;
				s.1 = Tween::new(0.0);

				s.1.target(1.0, now);
			}

			(s.1.sample(now), s.1.moving(now))
		});

		if moving {
			request_frame(window, cx);
		}

		gpui::div()
			.size_full()
			.min_h_0()
			.relative()
			.flex()
			.flex_col()
			.opacity(self.from_opacity + (1. - self.from_opacity) * progress)
			.child(self.child)
	}
}

#[derive(IntoElement)]
pub(crate) struct Popover {
	id: ElementId,
	dismiss_on_anchor_scroll: Option<std::rc::Rc<ScrollDismiss>>,
	visible: bool,
	child: Option<AnyElement>,
	content: Option<std::rc::Rc<PopoverContent>>,
	dismiss: std::rc::Rc<dyn Fn(&mut App)>,
	trigger: std::rc::Rc<Cell<Option<Bounds<Pixels>>>>,
	placement: PopoverPlacement,
	preview: bool,
	focus: Option<FocusHandle>,
}
impl Popover {
	/// Recheck the owner before dismissing in case a click just pinned the preview.
	pub(crate) fn dismiss_on_anchor_scroll(
		mut self,
		dismiss: impl Fn(&App) -> bool + 'static,
	) -> Self {
		self.dismiss_on_anchor_scroll = Some(std::rc::Rc::new(dismiss));

		self
	}

	pub(crate) fn center_in_window(mut self) -> Self {
		self.placement = PopoverPlacement::Centered;

		self
	}

	pub(crate) fn on_dismiss(mut self, dismiss: impl Fn(&mut App) + 'static) -> Self {
		self.dismiss = std::rc::Rc::new(dismiss);

		self
	}

	pub(crate) fn trigger(mut self, bounds: std::rc::Rc<Cell<Option<Bounds<Pixels>>>>) -> Self {
		self.trigger = bounds;

		self
	}

	/// Give hover previews a fixed content width and the shared control anchor.
	pub(crate) fn hover_preview(mut self, width: f32, dismiss_on_exit: bool) -> Self {
		self.placement = PopoverPlacement::Hover { width: gpui::px(width), dismiss_on_exit };

		self.preview()
	}

	pub(crate) fn preview(mut self) -> Self {
		self.preview = true;

		self
	}

	pub(crate) fn focus(mut self, focus: Option<FocusHandle>) -> Self {
		self.focus = focus;

		self
	}
}

impl RenderOnce for Popover {
	fn render(mut self, window: &mut Window, cx: &mut App) -> impl IntoElement {
		#[cfg(all(target_os = "macos", not(test)))]
		if self.content.is_some() && native_popover::available() {
			return native_popover::render(self, window, cx);
		}

		let child = if let Some(content) = self.content.take() {
			content(window, cx)
		} else {
			self.child.take().expect("popover content")
		};
		let arrival = window
			.use_keyed_state(self.id.clone(), cx, |_, _| Tween::new(0.).duration(POPOVER_ARRIVAL));
		let now = Instant::now();
		let (opacity, moving) = arrival.update(cx, |arrival, _| {
			if !self.visible {
				*arrival = Tween::new(0.).duration(POPOVER_ARRIVAL);

				return (0., false);
			}

			arrival.target(1., now);

			(arrival.sample(now), arrival.moving(now))
		});

		if moving {
			request_frame(window, cx);
		}

		if let PopoverPlacement::Hover { width, dismiss_on_exit } = self.placement {
			let motion = window.use_keyed_state(
				SharedString::from(format!("popover-height-{:?}", self.id)),
				cx,
				|_, _| None,
			);

			if !self.visible {
				motion.update(cx, |motion, _| *motion = None);

				return gpui::div().into_any_element();
			}

			let content = ui_layout::resized(width, child, move |mut size, window, cx| {
				size.height =
					motion.update(cx, |motion, cx| popover_height(motion, size.height, window, cx));

				size
			});
			let trigger = self.trigger.get().unwrap_or_default();
			let surface = gpui::div()
				.w(width)
				.relative()
				.opacity(opacity)
				.debug_selector(|| "popover-surface".into())
				.map(menu_surface)
				.child(content)
				.when(dismiss_on_exit, |surface| {
					surface.child(
						gpui::canvas(
							|_, _, _| (),
							move |panel, _, window, _| {
								observe_preview_pointer(window, move |position, cx| {
									if !inside_hover_preview(trigger, panel, position) {
										(self.dismiss)(cx);
									}
								});
							},
						)
						.absolute()
						.inset_0(),
					)
				});

			return ui_layout::hover_surface(trigger, surface).into_any_element();
		}

		// The complete surface arrives together; its size and text scale stay fixed.
		gpui::div()
			.id(self.id)
			.w_full()
			.when(self.visible, |slot| {
				slot.when(!self.preview, |slot| {
					slot.px(gpui::px(POPOVER_PADDING)).py(gpui::px(POPOVER_GAP))
				})
				.child(
					gpui::div()
						.w_full()
						.relative()
						.top(gpui::px(POPOVER_OFFSET * (1. - opacity)))
						.opacity(opacity)
						.debug_selector(|| "popover-surface".into())
						.map(menu_surface)
						.child(child),
				)
			})
			.into_any_element()
	}
}

/// A persistent floating control reuses the same native material as transient menus.
#[derive(IntoElement)]
pub(crate) struct MaterialSurface {
	id: ElementId,
	inline: bool,
	radius: f64,
	opacity: f32,
	clip: Option<Bounds<Pixels>>,
	modal_focus: Option<FocusHandle>,
	retain_behind_modal: bool,
	reuse_content: Option<SharedString>,
	content: std::rc::Rc<PopoverContent>,
	dismiss: std::rc::Rc<dyn Fn(&mut App)>,
	escape: std::rc::Rc<dyn Fn(&mut App)>,
}
impl MaterialSurface {
	/// Draw a workspace control in its main window's native view hierarchy.
	pub(crate) fn inline(mut self) -> Self {
		self.inline = true;

		self
	}

	/// Reuse unchanged foreground at the same geometry when the control is idle.
	pub(crate) fn reuse_content_when(mut self, idle: bool) -> Self {
		self.reuse_content = idle.then(SharedString::default);

		self
	}

	/// Reuse the foreground while the owner reports the same displayed content.
	pub(crate) fn reuse_content_with_key(mut self, key: Option<SharedString>) -> Self {
		self.reuse_content = key;

		self
	}

	/// Give the attached modal's content keyboard focus on its first presentation.
	pub(crate) fn with_modal_focus(mut self, focus: FocusHandle) -> Self {
		self.modal_focus = Some(focus);

		self
	}

	/// Keep persistent workspace chrome visible while a native modal owns input.
	pub(crate) fn retain_behind_modal(mut self) -> Self {
		self.retain_behind_modal = true;

		self
	}

	/// Fade the material and foreground together without adding a second surface.
	pub(crate) fn opacity(mut self, opacity: f32) -> Self {
		self.opacity = opacity.clamp(0., 1.);

		self
	}

	/// Morph a material inside a stable drawable without rescaling its contents.
	pub(crate) fn clip(mut self, bounds: Bounds<Pixels>) -> Self {
		self.clip = Some(bounds);

		self
	}

	/// Persistent controls can keep outside clicks while allowing an explicit Escape action.
	pub(crate) fn on_escape(mut self, escape: impl Fn(&mut App) + 'static) -> Self {
		self.escape = std::rc::Rc::new(escape);

		self
	}
}

impl RenderOnce for MaterialSurface {
	fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
		#[cfg(all(target_os = "macos", not(test)))]
		{
			if native_popover::available() {
				return native_popover::render_surface(self, window, cx);
			}
			if self.inline || self.modal_focus.is_some() {
				// A material preference can change while this surface is visible.
				hide_material_surface(self.id.clone(), window, cx);
			}
		}

		let _ = (&self.id, self.inline, &self.dismiss, &self.escape, self.retain_behind_modal);
		let fill = if self.modal_focus.is_some() {
			modal_backdrop(ColorScheme::current(), None)
		} else {
			ui_theme::popover_surface()
		};
		let backdrop = gpui::div().absolute().rounded(gpui::px(self.radius as f32)).bg(fill);
		let backdrop = match self.clip {
			Some(bounds) => backdrop
				.left(bounds.origin.x)
				.top(bounds.origin.y)
				.w(bounds.size.width)
				.h(bounds.size.height),
			None => backdrop.inset_0(),
		};

		gpui::div()
			.relative()
			.size_full()
			.opacity(self.opacity)
			.child(backdrop)
			.child((self.content)(window, cx))
			.into_any_element()
	}
}

#[derive(Clone, Copy, PartialEq)]
#[cfg(all(target_os = "macos", not(test)))]
pub(crate) struct MaterialGeometry {
	pub radius: f64,
	pub clip: Option<Bounds<Pixels>>,
	pub opacity: f32,
}

#[derive(Clone)]
pub(crate) struct Tween {
	from: f32,
	to: f32,
	started: Instant,
	duration: Duration,
	easing: fn(f32) -> f32,
}
impl Tween {
	pub(crate) fn duration(mut self, duration: Duration) -> Self {
		self.duration = duration;

		self
	}

	pub(crate) fn new(value: f32) -> Self {
		Self {
			from: value,
			to: value,
			started: Instant::now(),
			duration: Duration::from_millis(200),
			easing: |t| 1. - (1. - t).powi(3),
		}
	}

	/// Start a sidebar at rest instead of traversing several letters on its first frame.
	pub(crate) fn panel_width(value: f32) -> Self {
		Self { easing: gpui::ease_in_out, ..Self::new(value) }
	}

	pub(crate) fn sample(&self, now: Instant) -> f32 {
		if self.from == self.to || now.duration_since(self.started) >= self.duration {
			return self.to;
		}

		self.sample_with_motion(now, reduced())
	}

	fn sample_with_motion(&self, now: Instant, reduced: bool) -> f32 {
		if reduced {
			return self.to;
		}

		let t =
			(now.duration_since(self.started).as_secs_f32() / self.duration.as_secs_f32()).min(1.0);
		let eased = (self.easing)(t);

		self.from + (self.to - self.from) * eased
	}

	pub(crate) fn target(&mut self, value: f32, now: Instant) {
		if self.to == value
			&& (self.from == self.to || now.duration_since(self.started) >= self.duration)
		{
			// A completed transition is static. Do not query AppKit again for
			// every unrelated frame until the target actually changes.
			self.from = value;

			return;
		}
		if (self.from != self.to || self.to != value) && reduced() {
			self.from = value;
			self.to = value;
			self.started = now;
		} else if self.to != value {
			self.from = self.sample(now);
			self.to = value;
			self.started = now;
		}
	}

	pub(crate) fn moving(&self, now: Instant) -> bool {
		self.from != self.to && now.duration_since(self.started) < self.duration && !reduced()
	}
}

/// Reserve room for status only while a tab needs attention or has an active turn.
#[derive(IntoElement)]
pub(crate) struct ConversationTabLabel {
	pub id: String,
	pub state: String,
	pub title: String,
}
impl RenderOnce for ConversationTabLabel {
	fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
		let (style, status) = AgentStatusStyle::presentation(&self.state);

		gpui::div()
			.id(SharedString::from(self.id.clone()))
			.flex_initial()
			.min_w_0()
			.flex()
			.items_center()
			.gap_1()
			.aria_label(format!("{} ({status})", self.title))
			.when(
				matches!(
					style,
					AgentStatusStyle::Running
						| AgentStatusStyle::Attention
						| AgentStatusStyle::Failed
				),
				|row| {
					row.child(
						gpui::div()
							.flex_none()
							.size(gpui::px(5.))
							.rounded_full()
							.bg(agent_state_ink(&self.id, style, window, cx)),
					)
				},
			)
			.child(
				gpui::div()
					.debug_selector({
						let id = self.id;

						move || format!("tab-title-{id}")
					})
					.min_w_0()
					.truncate()
					.child(self.title),
			)
	}
}

#[derive(Default)]
struct AnchorScrollRevisions(HashMap<WindowId, u64>);
impl Global for AnchorScrollRevisions {}

struct Feedback {
	hovered: bool,
	pressed: bool,
	opacity: Tween,
}
impl Feedback {
	fn update(&mut self) {
		self.opacity.target(
			if self.pressed {
				0.90
			} else if self.hovered {
				1.0
			} else {
				0.96
			},
			Instant::now(),
		);
	}
}

impl SmoothControl for Stateful<Div> {
	fn smooth(self) -> Control {
		Control { div: self, enabled: true }
	}
}

#[derive(Clone, Copy, Eq, PartialEq)]
pub(crate) enum AgentStatusStyle {
	Quiet,
	Running,
	Attention,
	Failed,
	Completed,
	UnreadResult,
}
impl AgentStatusStyle {
	pub(crate) fn presentation(state: &str) -> (Self, &str) {
		match state {
			"Running" | "Starting" => (Self::Running, state),
			"running" | "working" | "active" => (Self::Running, "Running"),
			"Needs you" | "Needs attention" | "Blocked" => (Self::Attention, state),
			"waitingOnApproval" => (Self::Attention, "Approval needed"),
			"waitingOnUserInput" => (Self::Attention, "Input needed"),
			"failed" | "Failed" => (Self::Failed, "Failed"),
			"systemError" => (Self::Failed, "System error"),
			"Completed" | "completed" => (Self::Completed, "Completed"),
			"Resolved" => (Self::Completed, state),
			_ => (Self::Quiet, state),
		}
	}

	pub(crate) fn color(self) -> u32 {
		match self {
			Self::Quiet => TEXT,
			Self::Running | Self::UnreadResult => INFO,
			Self::Attention => WARNING,
			Self::Failed => ERROR,
			Self::Completed => SUCCESS,
		}
	}
}

/// Resolve final dimensions before the complete surface arrives.
#[derive(Clone, Copy, Default)]
enum PopoverPlacement {
	#[default]
	Below,
	Centered,
	Hover {
		width: Pixels,
		dismiss_on_exit: bool,
	},
}

pub(crate) fn anchor_scroll_revision(parent: AnyWindowHandle, cx: &App) -> u64 {
	cx.try_global::<AnchorScrollRevisions>()
		.and_then(|windows| windows.0.get(&parent.window_id()).copied())
		.unwrap_or_default()
}

/// Invalidate pending hover work and dismiss temporary previews of moving anchors.
pub(crate) fn dismiss_anchored_hover_previews(parent: AnyWindowHandle, cx: &mut App) {
	if !cx.has_global::<AnchorScrollRevisions>() {
		cx.set_global(AnchorScrollRevisions::default());
		cx.on_window_closed(|cx, id| {
			cx.global_mut::<AnchorScrollRevisions>().0.remove(&id);
		})
		.detach();
	}

	let revision =
		cx.global_mut::<AnchorScrollRevisions>().0.entry(parent.window_id()).or_default();

	*revision = revision.wrapping_add(1);

	#[cfg(all(target_os = "macos", not(test)))]
	native_popover::dismiss_anchored_hover_previews(parent, cx);
}

/// Place every hover surface outside its complete trigger, with one shared gap.
pub(crate) fn hover_origin(
	trigger: Bounds<Pixels>,
	size: Size<Pixels>,
	viewport: Bounds<Pixels>,
) -> Point<Pixels> {
	let gap = gpui::px(POPOVER_GAP);
	let candidates = [
		gpui::point(trigger.left(), trigger.bottom() + gap),
		gpui::point(trigger.left(), trigger.top() - size.height - gap),
		gpui::point(trigger.right() + gap, trigger.top()),
		gpui::point(trigger.left() - size.width - gap, trigger.top()),
	];
	let expanded = trigger.dilate(gap);

	candidates
		.into_iter()
		.map(|origin| {
			surface_origin(origin - viewport.origin, size, viewport.size, false) + viewport.origin
		})
		.find(|origin| Bounds::new(*origin, size).intersect(&expanded).is_empty())
		.unwrap_or_else(|| {
			surface_origin(candidates[0] - viewport.origin, size, viewport.size, false)
				+ viewport.origin
		})
}

/// Native child controls can place hints in the screen area outside their drawable.
pub(crate) fn hover_viewport(window: &Window) -> Bounds<Pixels> {
	#[cfg(all(target_os = "macos", not(test)))]
	if native_popover::available()
		&& let Some(bounds) = crate::ui_theme::native_material_panel::hover_viewport(window)
	{
		return bounds;
	}

	Bounds::new(Default::default(), window.viewport_size())
}

/// Attached surfaces keep their owner's anchor; floating menus keep edge clearance.
pub(crate) fn surface_origin(
	origin: Point<Pixels>,
	extent: Size<Pixels>,
	viewport: Size<Pixels>,
	attached: bool,
) -> Point<Pixels> {
	if attached {
		return origin;
	}

	let margin = CONTROL_MARGIN;

	gpui::point(
		gpui::px(
			f32::from(origin.x)
				.clamp(margin, (f32::from(viewport.width - extent.width) - margin).max(margin)),
		),
		gpui::px(
			f32::from(origin.y)
				.clamp(margin, (f32::from(viewport.height - extent.height) - margin).max(margin)),
		),
	)
}

pub(crate) fn material_surface(
	id: impl Into<ElementId>,
	radius: f64,
	content: impl Fn(&mut Window, &mut App) -> AnyElement + 'static,
	dismiss: impl Fn(&mut App) + 'static,
) -> MaterialSurface {
	let dismiss = std::rc::Rc::new(dismiss);

	MaterialSurface {
		id: id.into(),
		inline: false,
		radius,
		opacity: 1.,
		clip: None,
		modal_focus: None,
		retain_behind_modal: false,
		reuse_content: None,
		content: std::rc::Rc::new(content),
		escape: dismiss.clone(),
		dismiss,
	}
}

/// The main window supplies the semantics for controls with a native foreground.
pub(crate) fn inline_material_available() -> bool {
	#[cfg(all(target_os = "macos", not(test)))]
	return native_popover::available();

	#[cfg(not(all(target_os = "macos", not(test))))]
	false
}

pub(crate) fn hide_material_surface(id: impl Into<ElementId>, window: &Window, cx: &mut App) {
	let parent = window.window_handle();
	let id = id.into();

	cx.defer(move |cx| close_material_surface(id, parent, cx));
}

pub(crate) fn close_material_surface(
	id: impl Into<ElementId>,
	parent: AnyWindowHandle,
	cx: &mut App,
) {
	#[cfg(all(target_os = "macos", not(test)))]
	native_popover::hide_surface(parent, id.into(), cx);

	#[cfg(not(all(target_os = "macos", not(test))))]
	let _ = (parent, id, cx);
}

#[cfg(all(target_os = "macos", not(test)))]
pub(crate) fn claim_popover(
	parent: AnyWindowHandle,
	popup: AnyWindowHandle,
	dismiss: impl Fn(&mut App) + 'static,
	cx: &mut App,
) {
	native_popover::claim(parent, popup, std::rc::Rc::new(dismiss), cx);
}

#[cfg(all(target_os = "macos", not(test)))]
pub(crate) fn dismiss_shared_popover(parent: AnyWindowHandle, cx: &mut App) {
	native_popover::dismiss_host(parent, cx);
}

/// A hover owner's release closes only its own native preview.
pub(crate) fn dismiss_popover(parent: AnyWindowHandle, id: ElementId, cx: &mut App) {
	#[cfg(all(target_os = "macos", not(test)))]
	native_popover::dismiss(parent, id, cx);

	#[cfg(not(all(target_os = "macos", not(test))))]
	let _ = (parent, id, cx);
}

/// Keep state ink and activity motion shared across conversation initials.
pub(crate) fn agent_state_ink(
	id: &str,
	style: AgentStatusStyle,
	window: &mut Window,
	cx: &mut App,
) -> Rgba {
	let color = ColorScheme::current().hex(style.color());
	let mut channels = [0.; 3];

	for (index, channel) in channels.iter_mut().enumerate() {
		*channel = value(
			SharedString::from(format!("rail-color-{}-{index}", id)),
			((color >> (16 - index * 8)) & 255) as f32 / 255.,
			window,
			cx,
		);
	}

	// No completion percentage exists for a model turn. A quiet change in
	// the letter's ink indicates activity without implying measured progress.
	let intensity = if style == AgentStatusStyle::Running && !reduced() {
		let clock = window.use_keyed_state(
			SharedString::from(format!("rail-activity-{id}")),
			cx,
			|_, _| Instant::now(),
		);

		request_frame(window, cx);

		0.82 + 0.18 * (clock.read(cx).elapsed().as_secs_f32() * TAU / 2.4).cos()
	} else {
		1.
	};

	Rgba {
		r: channels[0] * intensity,
		g: channels[1] * intensity,
		b: channels[2] * intensity,
		a: 1.,
	}
}

/// Shared matte menu surface with a quiet outline and compact elevation.
pub(crate) fn menu_surface<T>(surface: T) -> T
where
	T: Styled,
{
	popover_elevation(ui_theme::menu_outline(surface).bg(ui_theme::popover_surface()))
}

pub(crate) fn value(
	id: impl Into<ElementId>,
	target: f32,
	window: &mut Window,
	cx: &mut App,
) -> f32 {
	direct_value(id, target, false, window, cx)
}

/// Track direct input without lag, then ease to the released target.
pub(crate) fn direct_value(
	id: impl Into<ElementId>,
	target: f32,
	direct: bool,
	window: &mut Window,
	cx: &mut App,
) -> f32 {
	let state = window.use_keyed_state(id.into(), cx, |_, _| Tween::new(target));
	let now = Instant::now();
	let (value, moving) = state.update(cx, |s, _| {
		if direct {
			*s = Tween::new(target);
		}

		s.target(target, now);

		(s.sample(now), s.moving(now))
	});

	if moving {
		request_frame(window, cx);
	}

	value
}

/// Resolve geometry before revealing a surface. Ease later changes only while
/// it remains visible, including an interrupted close or placement change.
pub(crate) fn revealed_value(
	id: impl Into<ElementId>,
	target: f32,
	visible: bool,
	window: &mut Window,
	cx: &mut App,
) -> f32 {
	let state = window.use_keyed_state(id.into(), cx, |_, _| (false, Tween::new(target)));
	let now = cx.background_executor().now();
	let (value, moving) = state.update(cx, |(was_visible, tween), _| {
		if !visible || !*was_visible {
			*tween = Tween::new(target);
		} else {
			tween.target(target, now);
		}

		*was_visible = visible;

		(tween.sample(now), tween.moving(now))
	});

	if moving {
		request_frame(window, cx);
	}

	value
}

pub(crate) fn arrival(route: impl Into<SharedString>, child: impl IntoElement) -> Arrival {
	Arrival { route: route.into(), from_opacity: 0.85, child: child.into_any_element() }
}

pub(crate) fn popover(id: impl Into<ElementId>, visible: bool, child: impl IntoElement) -> Popover {
	Popover {
		id: id.into(),
		dismiss_on_anchor_scroll: None,
		visible,
		child: Some(child.into_any_element()),
		content: None,
		dismiss: std::rc::Rc::new(|_| {}),
		trigger: Default::default(),
		placement: PopoverPlacement::Below,
		preview: false,
		focus: None,
	}
}

/// Rebuild foreground in the material-owning window, with one retained host per parent.
pub(crate) fn popover_lazy(
	id: impl Into<ElementId>,
	visible: bool,
	content: impl Fn(&mut Window, &mut App) -> AnyElement + 'static,
) -> Popover {
	Popover {
		id: id.into(),
		dismiss_on_anchor_scroll: None,
		visible,
		child: None,
		content: Some(std::rc::Rc::new(content)),
		dismiss: std::rc::Rc::new(|_| {}),
		trigger: Default::default(),
		placement: PopoverPlacement::Below,
		preview: false,
		focus: None,
	}
}

/// GPUI retains its last in-window position on MouseExited. Clear it before
/// the next hover pass, so a child material window cannot retain a stale hover.
#[cfg(any(test, target_os = "macos"))]
pub(crate) fn observe_pointer_departure(window: &mut Window) {
	window.on_mouse_event(|event: &MouseExitEvent, phase, window, cx| {
		if !phase.capture() {
			return;
		}

		let handle = window.window_handle();
		let event = gpui::MouseMoveEvent {
			position: gpui::point(gpui::px(-1.), gpui::px(-1.)),
			pressed_button: event.pressed_button,
			modifiers: event.modifiers,
		};

		cx.defer(move |cx| {
			let _ = handle.update(cx, |_, window, cx| {
				window.dispatch_event(gpui::PlatformInput::MouseMove(event), cx);
				window.refresh();
			});
		});
	});
}

/// The visible gap is part of the path between a preview and its trigger.
fn inside_hover_preview(
	trigger: Bounds<Pixels>,
	panel: Bounds<Pixels>,
	point: Point<Pixels>,
) -> bool {
	let gap = gpui::px(POPOVER_GAP);

	trigger.contains(&point)
		|| panel.contains(&point)
		|| (trigger.union(&panel).contains(&point)
			&& trigger.dilate(gap).contains(&point)
			&& panel.dilate(gap).contains(&point))
}

fn observe_preview_pointer(
	window: &mut Window,
	moved: impl Fn(Point<Pixels>, &mut App) + Clone + 'static,
) {
	let exited = moved.clone();

	window.on_mouse_event(move |event: &MouseExitEvent, phase, _, cx| {
		if phase.capture() {
			exited(event.position, cx);
		}
	});
	window.on_mouse_event(move |event: &gpui::MouseMoveEvent, phase, window, cx| {
		// Native exits also dispatch a synthetic off-window move to clear GPUI hover state.
		if phase.capture()
			&& Bounds::new(Default::default(), window.viewport_size()).contains(&event.position)
		{
			moved(event.position, cx);
		}
	});
}

#[cfg(any(test, target_os = "macos"))]
fn centered_surface_origin(extent: Size<Pixels>, viewport: Size<Pixels>) -> Point<Pixels> {
	gpui::point((viewport.width - extent.width) / 2., (viewport.height - extent.height) / 2.)
}

/// First presentation uses the measured height; subsequent changes retain one curve.
fn popover_height(
	motion: &mut Option<Tween>,
	target: Pixels,
	window: &mut Window,
	cx: &mut App,
) -> Pixels {
	let now = cx.background_executor().now();
	let motion = motion.get_or_insert_with(|| Tween::new(f32::from(target)));

	motion.target(f32::from(target), now);

	if motion.moving(now) {
		request_frame(window, cx);
	}

	gpui::px(motion.sample(now))
}

/// The modal's reading surface belongs to its palette. AppKit supplies the glass beneath it.
fn modal_backdrop(colors: ColorScheme, material: Option<Material>) -> Rgba {
	match material {
		Some(material @ (Material::LiquidGlass | Material::ClassicGlass)) =>
			colors.material(SURFACE_OVERLAY_MATERIAL, material),
		Some(Material::Thin) | None => colors.rgb(SURFACE_OVERLAY_MATERIAL >> 8),
	}
}

fn popover_elevation<T>(surface: T) -> T
where
	T: Styled,
{
	surface.shadow(vec![gpui::BoxShadow {
		inset: false,
		color: ui_theme::rgba(0x00000020).into(),
		offset: gpui::point(gpui::px(0.), gpui::px(2.)),
		blur_radius: gpui::px(10.),
		spread_radius: gpui::px(-1.),
	}])
}

#[cfg(test)]
mod tests {
	use std::{
		cell::Cell,
		rc::Rc,
		thread,
		time::{Duration, Instant},
	};

	use gpui::{
		Bounds, InteractiveElement as _, IntoElement, ParentElement as _, Render,
		StatefulInteractiveElement as _, Styled as _,
	};

	#[cfg(test)] use crate::ui_motion::PanelReveal;
	use crate::ui_motion::Tween;
	#[cfg(test)]
	use crate::ui_theme::{ColorScheme, ColorTheme, appearance::Theme, material::Material};

	struct Preview {
		height: f32,
		open: bool,
		trigger: Rc<Cell<Option<gpui::Bounds<gpui::Pixels>>>>,
	}
	impl Render for Preview {
		fn render(
			&mut self,
			_: &mut gpui::Window,
			_: &mut gpui::Context<Self>,
		) -> impl IntoElement {
			gpui::div().size_full().child(
				super::popover("centered-preview", self.open, gpui::div().h(gpui::px(self.height)))
					.hover_preview(320., false)
					.trigger(self.trigger.clone()),
			)
		}
	}

	#[test]
	fn centered_popover_uses_measured_content_and_window_size() {
		let viewport = gpui::size(gpui::px(854.), gpui::px(1_050.));

		assert_eq!(
			super::centered_surface_origin(gpui::size(gpui::px(544.), gpui::px(300.)), viewport),
			gpui::point(gpui::px(155.), gpui::px(375.)),
		);
		assert_eq!(
			super::centered_surface_origin(
				gpui::size(gpui::px(432.), gpui::px(110.)),
				gpui::size(gpui::px(480.), gpui::px(360.))
			),
			gpui::point(gpui::px(24.), gpui::px(125.)),
		);
	}

	#[test]
	fn modal_backdrop_uses_the_same_palette_on_glass_thin_and_inline_surfaces() {
		for theme in ColorTheme::ALL {
			for appearance in [Theme::Light, Theme::Dark] {
				let colors = ColorScheme::new(appearance, theme);
				let expected = gpui::rgb(theme.palette(appearance).surface_overlay_material >> 8);

				for material in [Material::LiquidGlass, Material::ClassicGlass] {
					let glass = super::modal_backdrop(colors, Some(material));

					assert_eq!(glass.alpha(1.), expected);
					assert!(glass.a > 0. && glass.a < 1.);
				}

				assert_eq!(super::modal_backdrop(colors, Some(Material::Thin)), expected);
				assert_eq!(super::modal_backdrop(colors, None), expected);
			}
		}
	}

	#[test]
	fn hover_placement_prefers_below_then_flips_and_keeps_the_control_clear() {
		let viewport = Bounds::new(Default::default(), gpui::size(gpui::px(800.), gpui::px(600.)));

		for (trigger, expected_y) in [
			(
				Bounds::new(
					gpui::point(gpui::px(200.), gpui::px(100.)),
					gpui::size(gpui::px(30.), gpui::px(24.)),
				),
				gpui::px(132.),
			),
			(
				Bounds::new(
					gpui::point(gpui::px(200.), gpui::px(550.)),
					gpui::size(gpui::px(30.), gpui::px(24.)),
				),
				gpui::px(462.),
			),
		] {
			let extent = gpui::size(gpui::px(180.), gpui::px(80.));
			let origin = super::hover_origin(trigger, extent, viewport);

			assert_eq!(origin.y, expected_y);
			assert_eq!(origin.x, trigger.left());
			assert!(Bounds::new(origin, extent).intersect(&trigger).is_empty());
		}

		let trigger = Bounds::new(
			gpui::point(gpui::px(770.), gpui::px(100.)),
			gpui::size(gpui::px(24.), gpui::px(24.)),
		);
		let origin =
			super::hover_origin(trigger, gpui::size(gpui::px(180.), gpui::px(80.)), viewport);

		assert_eq!(origin.x, gpui::px(612.));
		assert_eq!(origin.y, gpui::px(132.));
	}

	#[gpui::test]
	fn native_window_exit_releases_the_last_hover_position(cx: &mut gpui::TestAppContext) {
		struct Pointer(bool);

		impl Render for Pointer {
			fn render(
				&mut self,
				_: &mut gpui::Window,
				cx: &mut gpui::Context<Self>,
			) -> impl gpui::IntoElement {
				gpui::div()
					.id("exit-owner")
					.size_full()
					.on_hover(cx.listener(|s, inside, _, _| s.0 = *inside))
					.child(
						gpui::canvas(
							|_, _, _| (),
							|_, _, w, _| super::observe_pointer_departure(w),
						)
						.absolute()
						.inset_0(),
					)
			}
		}

		let (view, visual) = cx.add_window_view(|_, _| Pointer(false));

		visual.update(crate::ui_frame::draw_current_frame);
		visual.simulate_mouse_move(
			gpui::point(gpui::px(20.), gpui::px(20.)),
			None,
			Default::default(),
		);
		visual.update(crate::ui_frame::draw_current_frame);

		assert!(view.read_with(visual, |s, _| s.0));

		visual.update(|window, cx| {
			window.dispatch_event(
				gpui::PlatformInput::MouseExited(gpui::MouseExitEvent {
					position: gpui::point(gpui::px(-1.), gpui::px(-1.)),
					..Default::default()
				}),
				cx,
			);
		});
		visual.run_until_parked();
		visual.update(crate::ui_frame::draw_current_frame);

		assert!(!view.read_with(visual, |s, _| s.0), "MouseExited must clear the retained hover");
	}

	#[gpui::test]
	fn hover_previews_keep_their_anchor_during_resize_and_fit_window_edges(
		cx: &mut gpui::TestAppContext,
	) {
		let trigger = Rc::new(Cell::new(Some(gpui::Bounds::new(
			gpui::point(gpui::px(700.), gpui::px(220.)),
			gpui::size(gpui::px(10.), gpui::px(40.)),
		))));
		let (view, visual) = cx.add_window_view(|_, _| Preview {
			height: 88.,
			open: true,
			trigger: trigger.clone(),
		});

		visual.update(crate::ui_frame::draw_current_frame);

		thread::sleep(crate::ui_theme::POPOVER_ARRIVAL + Duration::from_millis(10));

		visual.update(crate::ui_frame::draw_current_frame);

		let initial = visual.debug_bounds("popover-surface").unwrap();

		assert_eq!(initial.size.height, gpui::px(89.)); // Include the shared outline.
		assert!((initial.top() - gpui::px(268.)).abs() <= gpui::px(0.5));

		view.update(visual, |view, cx| {
			view.height = 142.;

			cx.notify();
		});

		visual.update(crate::ui_frame::draw_current_frame);

		assert_eq!(
			visual.debug_bounds("popover-surface").unwrap(),
			initial,
			"a new height must not jump"
		);

		visual.executor().advance_clock(Duration::from_millis(80));
		visual.update(crate::ui_frame::draw_current_frame);

		let middle = visual.debug_bounds("popover-surface").unwrap();

		assert!(middle.size.height > initial.size.height && middle.size.height < gpui::px(143.));
		assert!(
			(middle.top() - gpui::px(268.)).abs() <= gpui::px(0.5),
			"anchored frame: {middle:?}"
		);

		view.update(visual, |view, cx| {
			view.height = 88.;

			cx.notify();
		});

		visual.update(crate::ui_frame::draw_current_frame);

		assert_eq!(
			visual.debug_bounds("popover-surface").unwrap(),
			middle,
			"reversal must retain its current position"
		);

		visual.executor().advance_clock(Duration::from_millis(220));
		visual.update(crate::ui_frame::draw_current_frame);

		assert_eq!(visual.debug_bounds("popover-surface").unwrap(), initial);

		let viewport = visual.update(|window, _| window.viewport_size());

		for center in [gpui::px(0.), viewport.height] {
			view.update(visual, |view, cx| {
				view.open = false;

				cx.notify();
			});

			visual.update(crate::ui_frame::draw_current_frame);
			trigger.set(Some(gpui::Bounds::new(
				gpui::point(gpui::px(700.), center),
				gpui::size(gpui::px(10.), gpui::px(0.)),
			)));

			view.update(visual, |view, cx| {
				view.open = true;
				view.height = 142.;

				cx.notify();
			});

			visual.update(crate::ui_frame::draw_current_frame);

			thread::sleep(crate::ui_theme::POPOVER_ARRIVAL + Duration::from_millis(10));

			visual.update(crate::ui_frame::draw_current_frame);

			let bounds = visual.debug_bounds("popover-surface").unwrap();

			assert_eq!(bounds.size.height, gpui::px(143.), "reopening uses its final size");
			assert!(bounds.top() >= gpui::px(crate::ui_theme::CONTROL_MARGIN));
			assert!(bounds.bottom() <= viewport.height - gpui::px(crate::ui_theme::CONTROL_MARGIN));
		}
	}

	#[test]
	fn attached_surfaces_keep_the_shared_control_baseline() {
		let origin = gpui::point(gpui::px(120.), gpui::px(6.));
		let extent = gpui::size(gpui::px(72.), gpui::px(28.));
		let viewport = gpui::size(gpui::px(1_200.), gpui::px(800.));

		assert_eq!(super::surface_origin(origin, extent, viewport, true), origin);
		assert_eq!(super::surface_origin(origin, extent, viewport, false).y, gpui::px(8.));

		let canvas_origin = gpui::point(gpui::px(-60.), gpui::px(6.));

		assert_eq!(super::surface_origin(canvas_origin, extent, viewport, true), canvas_origin);
	}

	#[test]
	fn panel_canvas_stays_fixed_during_open_close_and_reversal() {
		for full in [160., 240., 480.] {
			let closed = PanelReveal::new(false, 40., 40., full);
			let opening = PanelReveal::new(true, 40., 40., full);

			assert_eq!(closed.content_width, 40.);
			assert_eq!(opening.content_width, full);
			assert_eq!((closed.progress, opening.progress), (0., 0.));
			assert_eq!(PanelReveal::new(true, full, 40., full).progress, 1.);

			let final_frame = PanelReveal::new(false, 40.5, 40., full);

			assert_eq!(final_frame.content_width, full);

			let middle = (full + 40.) / 2.;
			let closing = PanelReveal::new(false, middle, 40., full);
			let reversing = PanelReveal::new(true, middle, 40., full);

			assert_eq!(closing.content_width, reversing.content_width);
			assert_eq!((closing.progress, reversing.progress), (0.5, 0.5));
		}
	}

	#[gpui::test]
	fn open_disclosures_mount_at_full_height_and_follow_live_content(
		cx: &mut gpui::TestAppContext,
	) {
		struct Section(f32);

		impl Render for Section {
			fn render(
				&mut self,
				_: &mut gpui::Window,
				_: &mut gpui::Context<Self>,
			) -> impl IntoElement {
				gpui::div()
					.w(gpui::px(300.))
					.flex()
					.flex_col()
					.child(super::disclosure(
						"outer",
						true,
						super::disclosure("inner", true, gpui::div().h(gpui::px(self.0))),
					))
					.child(
						gpui::div().id("after").debug_selector(|| "after".into()).h(gpui::px(20.)),
					)
			}
		}

		let (section, visual) = cx.add_window_view(|_, _| Section(160.));

		for height in [160., 240., 96., 0., 160.] {
			section.update(visual, |s, cx| {
				s.0 = height;

				cx.notify();
			});

			visual.update(crate::ui_frame::draw_current_frame);

			assert_eq!(
				visual.debug_bounds("after").unwrap().top(),
				gpui::px(height),
				"mounting and nested size changes must not replay an expansion"
			);

			visual.update(|window, cx| {
				assert_eq!(
					window.simulate_next_frame(cx),
					0,
					"measuring settled content must not start a layout loop"
				)
			});
		}
	}

	#[gpui::test]
	fn page_arrival_keeps_content_in_its_final_position(cx: &mut gpui::TestAppContext) {
		struct Page(bool);

		impl Render for Page {
			fn render(
				&mut self,
				_: &mut gpui::Window,
				_: &mut gpui::Context<Self>,
			) -> impl IntoElement {
				super::arrival(
					self.0.to_string(),
					gpui::div().id("page").debug_selector(|| "page".into()).size_full(),
				)
			}
		}

		let (page, visual) = cx.add_window_view(|_, _| Page(false));

		visual.update(crate::ui_frame::draw_current_frame);

		let bounds = visual.debug_bounds("page").unwrap();

		for route in [true, false, true] {
			page.update(visual, |s, cx| {
				s.0 = route;

				cx.notify();
			});

			visual.update(crate::ui_frame::draw_current_frame);

			assert_eq!(
				visual.debug_bounds("page").unwrap(),
				bounds,
				"page transitions must not move content or its hit targets"
			);
		}
	}

	#[gpui::test]
	fn popover_keeps_its_final_size_during_the_whole_surface_arrival(
		cx: &mut gpui::TestAppContext,
	) {
		struct Menu(bool);

		impl Render for Menu {
			fn render(
				&mut self,
				_: &mut gpui::Window,
				_: &mut gpui::Context<Self>,
			) -> impl IntoElement {
				super::popover("menu", self.0, gpui::div().h(gpui::px(48.)))
			}
		}

		let (menu, visual) = cx.add_window_view(|_, _| Menu(true));
		let mut size = None;

		for open in [true, false, true] {
			menu.update(visual, |menu, cx| {
				menu.0 = open;

				cx.notify();
			});

			visual.update(crate::ui_frame::draw_frame);

			let bounds = visual.debug_bounds("popover-surface");

			assert_eq!(bounds.is_some(), open);

			if let Some(bounds) = bounds {
				assert!(bounds.top() >= gpui::px(crate::ui_theme::POPOVER_GAP));
				assert!(
					bounds.top()
						<= gpui::px(crate::ui_theme::POPOVER_GAP + crate::ui_theme::POPOVER_OFFSET)
				);
				assert_eq!(*size.get_or_insert(bounds.size), bounds.size);
			}

			visual.update(|window, cx| {
				assert_eq!(window.simulate_next_frame(cx) > 0, open);
			});
		}
	}

	#[test]
	fn sidebar_width_starts_gently_in_both_directions() {
		for (from, to) in [(40., 240.), (240., 40.)] {
			let mut tween = Tween::panel_width(from);
			let start = Instant::now();

			tween.target(to, start);

			let first = tween.sample_with_motion(start + Duration::from_millis(16), false);

			assert!((first - from).abs() > 0. && (first - from).abs() < 4.);
			assert_eq!(tween.sample_with_motion(start + tween.duration, false), to);
		}
	}

	#[test]
	fn reduced_motion_finishes_an_in_progress_transition_immediately() {
		let tween = Tween::new(0.0);
		let start = Instant::now();
		let mut tween = tween;

		tween.target(192.0, start);

		let middle = start + Duration::from_millis(80);

		assert!(tween.sample_with_motion(middle, false) < 192.0);
		assert_eq!(tween.sample_with_motion(middle, true), 192.0);

		tween.target(0.0, middle);

		assert_eq!(tween.sample_with_motion(middle, true), 0.0);
	}

	#[test]
	fn reversing_a_transition_preserves_current_position_and_settles() {
		let tween = Tween::new(0.0);
		let start = Instant::now();
		let mut tween = tween;

		tween.target(192.0, start);

		let middle = start + Duration::from_millis(80);
		let position = tween.sample(middle);

		assert!(position > 0.0 && position < 192.0);

		tween.target(0.0, middle);

		assert_eq!(position, tween.sample(middle));

		let end = middle + Duration::from_millis(220);

		assert_eq!(tween.sample(end), 0.0);
		assert!(!tween.moving(end));
	}

	#[test]
	fn completed_targets_settle_and_retarget_without_a_position_jump() {
		let start = Instant::now();
		let mut tween = Tween::new(0.);

		tween.target(1., start);

		let end = start + Duration::from_millis(220);

		tween.target(1., end);

		assert_eq!(tween.from, tween.to);
		assert!(!tween.moving(end));

		tween.target(0., end);

		assert_eq!(tween.sample(end), 1.);

		let middle = end + Duration::from_millis(60);
		let position = tween.sample(middle);

		tween.target(1., middle);

		assert_eq!(tween.sample(middle), position);
		assert!(tween.moving(middle));
	}
}
