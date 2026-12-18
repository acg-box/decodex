//! Material presentation for transient windows and inline workspace controls.
use std::{collections::HashMap, panic::Location, rc::Rc};

use gpui::{
	AnyElement, AnyWindowHandle, App, AppContext as _, Bounds, Context, Element, ElementId,
	FocusHandle, Global, GlobalElementId, InspectorElementId, IntoElement, KeyDownEvent, LayoutId,
	MouseDownEvent, MouseExitEvent, Pixels, Point, Render, SharedString, Size, Window,
	WindowBackgroundAppearance, WindowBounds, WindowHandle, WindowId, WindowOptions,
	prelude::{FluentBuilder as _, InteractiveElement as _, ParentElement as _, Styled as _},
};

use crate::{
	ui_frame, ui_layout,
	ui_motion::{
		MaterialGeometry, MaterialSurface, Popover, PopoverContent, PopoverPlacement,
		ScrollDismiss, Tween,
	},
	ui_theme::{
		self, COMPACT_BODY_LINE_HEIGHT, COMPACT_BODY_SIZE, ColorScheme, POPOVER_GAP,
		POPOVER_PADDING, POPOVER_RADIUS, TEXT,
		material::Surface,
		native_material_panel::{self, MaterialPanel, inline::InlineMaterial},
		typography,
	},
};

#[derive(Default)]
struct Hosts {
	children: HashMap<WindowId, WindowHandle<Panel>>,
	modals: HashMap<WindowId, Modal>,
	hints: HashMap<WindowId, WindowHandle<Panel>>,
	accessories: HashMap<(WindowId, ElementId), WindowHandle<Panel>>,
	active: HashMap<WindowId, ActivePopup>,
}
impl Global for Hosts {}

#[derive(Eq, PartialEq)]
struct Modal {
	id: ElementId,
	number: Option<isize>,
}

struct ActivePopup {
	id: WindowId,
	dismiss: Rc<dyn Fn(&mut App)>,
}

struct Content {
	id: ElementId,
	inline: bool,
	dismiss_on_anchor_scroll: Option<Rc<ScrollDismiss>>,
	render: Rc<PopoverContent>,
	dismiss: Rc<dyn Fn(&mut App)>,
	escape: Rc<dyn Fn(&mut App)>,
	trigger: Option<Bounds<Pixels>>,
	origin: Point<Pixels>,
	viewport: Size<Pixels>,
	hover_viewport: Option<Bounds<Pixels>>,
	width: Pixels,
	viewport_clip: Option<Bounds<Pixels>>,
	placement: PopoverPlacement,
	preview: bool,
	attached: bool,
	passive: bool,
	retain_behind_modal: bool,
	geometry: MaterialGeometry,
	focus: Option<FocusHandle>,
	reuse_content: Option<SharedString>,
}
impl Content {
	fn bounds(&self, height: Pixels) -> Bounds<Pixels> {
		let size = gpui::size(self.width, height);
		let origin = if matches!(self.placement, PopoverPlacement::Centered) {
			super::centered_surface_origin(size, self.viewport)
		} else if let Some(viewport) = self.hover_viewport {
			self.trigger.map_or(self.origin, |trigger| super::hover_origin(trigger, size, viewport))
		} else {
			super::surface_origin(self.origin, size, self.viewport, self.attached)
		};

		Bounds::new(origin, size)
	}

	fn is_modal(&self) -> bool {
		self.attached && self.focus.is_some()
	}
}

struct Panel {
	parent: AnyWindowHandle,
	surface: Option<PanelSurface>,
	content: Option<Content>,
	focus: FocusHandle,
	focus_pending: bool,
	height: Pixels,
	resize: Option<Tween>,
}
impl Panel {
	fn check_hover(&mut self, position: Point<Pixels>, cx: &mut App) {
		if let Some(content) = &self.content
			&& matches!(content.placement, PopoverPlacement::Hover { dismiss_on_exit: true, .. })
			&& let Some(trigger) = content.trigger
			&& !super::inside_hover_preview(trigger, content.bounds(self.height), position)
		{
			self.close(cx);
		}
	}

	fn close(&mut self, cx: &mut App) {
		self.resize = None;

		if let Some(content) = self.content.take() {
			(content.dismiss)(cx);
		}

		match &mut self.surface {
			Some(PanelSurface::Window(surface)) => surface.set_open(false),
			Some(PanelSurface::Inline(surface)) => surface.hide(),
			None => {},
		}
	}

	fn place(&mut self, window: &mut Window, cx: &mut App) {
		let Some(content) = &self.content else { return };
		let bounds = content.bounds(self.height);

		match &mut self.surface {
			Some(PanelSurface::Inline(surface)) => {
				surface.set_radius(content.geometry.radius);

				if surface.place(
					bounds,
					content.geometry.clip,
					content.viewport_clip,
					content.geometry.opacity,
				) {
					window.bounds_changed(cx);
				}
			},
			Some(PanelSurface::Window(surface)) => {
				surface.set_radius(content.geometry.radius);

				if surface.place(bounds) {
					window.bounds_changed(cx);
				}
				if content.attached {
					let contour = Bounds::new(Point::default(), bounds.size);

					surface.occlude_attached_content(contour, content.viewport_clip);
				}
			},
			None => {},
		}
	}

	fn update_measured_surface(
		&mut self,
		height: Pixels,
		opacity: f32,
		focus: &FocusHandle,
		window: &mut Window,
		cx: &mut Context<Self>,
	) {
		if let Some(content) = self.content.as_ref().filter(|content| !content.attached) {
			let height = height.max(gpui::px(1.));

			self.height = if matches!(content.placement, PopoverPlacement::Hover { .. }) {
				super::popover_height(&mut self.resize, height, window, cx)
			} else {
				height
			};

			self.place(window, cx);
		}

		let modal = self.content.as_ref().is_some_and(Content::is_modal);

		if let Some(PanelSurface::Window(surface)) = &mut self.surface {
			surface.refresh_material_with_menu_tint(!modal);
		}

		let focus = focus.clone();

		cx.defer_in(window, move |panel, window, cx| {
			if panel.content.is_none() {
				return;
			}

			if let Some(PanelSurface::Window(surface)) = &mut panel.surface {
				surface.set_open_at_opacity(true, opacity);

				if panel.focus_pending {
					panel.focus_pending = false;

					surface.focus_text();
					window.focus(&focus, cx);
					window.activate_window();
				}
			}
		});
	}
}

impl Render for Panel {
	fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
		if !ui_frame::application_active()
			&& self.content.as_ref().is_some_and(|c| !c.attached || c.passive)
		{
			self.close(cx);
		}

		let Some(content) = &self.content else { return gpui::div().into_any_element() };
		let width = content.width;
		let inline = content.inline;
		let opacity = content.geometry.opacity;
		let focus = content.focus.clone().unwrap_or_else(|| self.focus.clone());
		let foreground = (content.render)(window, cx);
		let track_exit =
			matches!(content.placement, PopoverPlacement::Hover { dismiss_on_exit: true, .. });
		let owner = cx.entity().downgrade();
		let measured = cx.entity().downgrade();
		let root = gpui::div()
			.relative()
			.w_full()
			.when(content.is_modal(), |root| {
				root.h(self.height).bg(super::modal_backdrop(
					ColorScheme::current(),
					Some(Surface::Popover.material()),
				))
			})
			.when(!content.attached, ui_theme::menu_outline)
			.font_family(typography::text_family())
			.text_size(typography::text_size(COMPACT_BODY_SIZE))
			.line_height(typography::text_size(COMPACT_BODY_LINE_HEIGHT))
			.text_color(ui_theme::rgb(TEXT))
			.track_focus(&self.focus)
			.on_key_down(cx.listener(|panel, event: &KeyDownEvent, window, cx| {
				if panel.content.as_ref().is_some_and(|content| content.retain_behind_modal)
					&& cx.global::<Hosts>().modals.contains_key(&panel.parent.window_id())
				{
					return;
				}

				let modal = panel.content.as_ref().is_some_and(Content::is_modal);

				match event.keystroke.key.as_str() {
					"escape" => {
						if let Some(content) = panel.content.as_ref().filter(|c| c.attached) {
							(content.escape)(cx);
						} else {
							panel.close(cx);
						}

						if !modal {
							let parent = panel.parent;

							cx.defer(move |cx| {
								let _ = parent.update(cx, |_, window, _| window.activate_window());
							});
						}
					},
					"down" if !modal => window.focus_next(cx),
					"up" if !modal => window.focus_prev(cx),
					_ => return,
				}

				cx.stop_propagation();
			}))
			.child(foreground)
			.child(
				gpui::canvas(
					|_, _, _| (),
					move |_, _, window, _| {
						super::observe_pointer_departure(window);

						if track_exit {
							window.on_mouse_event(move |event: &MouseExitEvent, phase, _, cx| {
								if phase.capture() {
									let _ = owner.update(cx, |panel, cx| {
										if let Some(content) = &panel.content {
											let position = content.bounds(panel.height).origin
												+ event.position;

											panel.check_hover(position, cx);
										}
									});
								}
							});
						}
					},
				)
				.absolute()
				.inset_0(),
			);

		if inline {
			// The workspace gives these renderers their complete canvas and clip.
			return root.into_any_element();
		}

		ui_layout::intrinsic(width, root, move |size, window, cx| {
			let _ = measured.update(cx, |panel, cx| {
				panel.update_measured_surface(size.height, opacity, &focus, window, cx);
			});
		})
		.into_any_element()
	}
}

struct HintAnchor {
	id: ElementId,
	measure: AnyElement,
	content: Rc<PopoverContent>,
}
impl Element for HintAnchor {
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
		(self.measure.request_layout(window, cx), ())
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
		let parent = window.window_handle();
		let request = Content {
			id: self.id.clone(),
			inline: false,
			dismiss_on_anchor_scroll: None,
			render: self.content.clone(),
			dismiss: Rc::new(|_| {}),
			escape: Rc::new(|_| {}),
			trigger: Some(bounds),
			origin: bounds.origin,
			viewport: window.viewport_size(),
			hover_viewport: None,
			width: bounds.size.width,
			viewport_clip: None,
			placement: PopoverPlacement::Below,
			preview: true,
			attached: true,
			passive: true,
			retain_behind_modal: false,
			geometry: MaterialGeometry {
				radius: f64::from(POPOVER_RADIUS),
				clip: None,
				opacity: 1.,
			},
			focus: None,
			reuse_content: None,
		};

		cx.defer(move |cx| present(parent, request, cx));
	}

	fn paint(
		&mut self,
		_: Option<&GlobalElementId>,
		_: Option<&InspectorElementId>,
		_: Bounds<Pixels>,
		_: &mut (),
		_: &mut (),
		window: &mut Window,
		_: &mut App,
	) {
		super::observe_pointer_departure(window);
	}
}

enum PanelSurface {
	Window(MaterialPanel),
	Inline(InlineMaterial),
}
impl PanelSurface {
	fn set_modal_background(&mut self, blocked: bool, modal_number: Option<isize>) {
		match self {
			Self::Window(surface) => surface.set_modal_background(blocked, modal_number),
			Self::Inline(surface) => surface.set_modal_background(blocked),
		}
	}
}

pub(super) fn available() -> bool {
	surface_available(Surface::Popover)
}

pub(super) fn surface_available(surface: Surface) -> bool {
	native_material_panel::available(surface)
}

pub(super) fn render(mut popover: Popover, window: &mut Window, cx: &mut App) -> AnyElement {
	let parent = window.window_handle();

	initialize(cx);

	if !popover.visible {
		let id = popover.id;

		cx.defer(move |cx| dismiss(parent, id, cx));

		return gpui::div().into_any_element();
	}

	let viewport = window.viewport_size();
	let placement = popover.placement;
	let hover_viewport = (popover.preview && !matches!(placement, PopoverPlacement::Centered))
		.then(|| super::hover_viewport(window));
	let anchor_scroll = popover
		.dismiss_on_anchor_scroll
		.as_ref()
		.map(|_| super::anchor_scroll_revision(parent, cx));
	let content = popover.content.take().expect("native popover content");

	gpui::canvas(
		move |bounds, _, cx| {
			let inset = if popover.preview { 0. } else { POPOVER_PADDING };
			let request = Content {
				id: popover.id,
				inline: false,
				dismiss_on_anchor_scroll: popover.dismiss_on_anchor_scroll,
				render: content,
				escape: popover.dismiss.clone(),
				dismiss: popover.dismiss,
				trigger: popover.trigger.get(),
				origin: bounds.origin
					+ gpui::point(
						gpui::px(inset),
						gpui::px(if matches!(placement, PopoverPlacement::Below) {
							POPOVER_GAP
						} else {
							0.
						}),
					),
				viewport,
				hover_viewport,
				width: match placement {
					PopoverPlacement::Hover { width, .. } => width,
					_ => bounds.size.width - gpui::px(inset * 2.),
				},
				viewport_clip: None,
				placement,
				preview: popover.preview,
				attached: false,
				passive: false,
				retain_behind_modal: false,
				geometry: MaterialGeometry {
					radius: f64::from(POPOVER_RADIUS),
					clip: None,
					opacity: 1.,
				},
				focus: popover.focus,
				reuse_content: None,
			};

			cx.defer(move |cx| {
				if anchor_scroll
					.is_none_or(|revision| revision == super::anchor_scroll_revision(parent, cx))
				{
					present(parent, request, cx);
				}
			});
		},
		move |_, _, window, _| {
			super::observe_pointer_departure(window);

			if matches!(placement, PopoverPlacement::Hover { dismiss_on_exit: true, .. }) {
				super::observe_preview_pointer(window, move |position, cx| {
					if let Some(child) =
						cx.global::<Hosts>().children.get(&parent.window_id()).copied()
					{
						let _ = child.update(cx, |panel, _, cx| panel.check_hover(position, cx));
					}
				});
			}

			window.on_mouse_event(move |event: &MouseDownEvent, phase, _, cx| {
				if !phase.capture() {
					return;
				}

				if let Some(child) = cx.global::<Hosts>().children.get(&parent.window_id()).copied()
				{
					let _ = child.update(cx, |panel, _, cx| {
						if panel.content.as_ref().is_some_and(|c| {
							!c.trigger.is_some_and(|trigger| trigger.contains(&event.position))
						}) {
							panel.close(cx);
						}
					});
				}
			});
		},
	)
	.w_full()
	.h(gpui::px(1.))
	.into_any_element()
}

pub(super) fn render_surface(
	surface: MaterialSurface,
	window: &mut Window,
	cx: &mut App,
) -> AnyElement {
	initialize(cx);

	let parent = window.window_handle();
	let viewport = window.viewport_size();
	let outside_id = surface.id.clone();

	gpui::canvas(
		move |bounds, window, cx| {
			// Native views bypass GPUI's paint mask. Carry the
			// current viewport into their material and hit region as well.
			let visible = bounds.intersect(&window.content_mask().bounds);
			let viewport_clip = (visible != bounds)
				.then(|| Bounds::new(visible.origin - bounds.origin, visible.size));
			let request = Content {
				id: surface.id,
				inline: surface.inline,
				dismiss_on_anchor_scroll: None,
				render: surface.content,
				dismiss: surface.dismiss,
				escape: surface.escape,
				trigger: Some(bounds),
				origin: bounds.origin,
				viewport,
				hover_viewport: None,
				width: bounds.size.width,
				viewport_clip,
				placement: PopoverPlacement::Below,
				preview: true,
				attached: true,
				passive: false,
				retain_behind_modal: surface.retain_behind_modal,
				geometry: MaterialGeometry {
					radius: surface.radius,
					clip: surface.clip,
					opacity: surface.opacity,
				},
				focus: surface.modal_focus,
				reuse_content: surface.reuse_content,
			};

			cx.defer(move |cx| present(parent, request, cx));
		},
		move |_, _, window, _| {
			let key = (parent.window_id(), outside_id);

			window.on_mouse_event(move |_: &MouseDownEvent, phase, _, cx| {
				if phase.capture()
					&& let Some(child) = cx.global::<Hosts>().accessories.get(&key).copied()
				{
					let _ = child.update(cx, |panel, _, cx| {
						if let Some(content) = &panel.content {
							(content.dismiss)(cx);
						}
					});
				}
			});
		},
	)
	.size_full()
	.into_any_element()
}

pub(super) fn hide_surface(parent: AnyWindowHandle, id: ElementId, cx: &mut App) {
	let key = (parent.window_id(), id);

	if !cx.has_global::<Hosts>() {
		return;
	}

	if let Some(child) = cx.global::<Hosts>().accessories.get(&key).copied() {
		let modal = child.update(cx, |panel, window, cx| {
			let modal = panel.content.as_ref().is_some_and(Content::is_modal);

			if modal && let Some(PanelSurface::Window(surface)) = &panel.surface {
				surface.restore_modal_parent_focus();
			}

			panel.close(cx);

			if modal {
				// Closing the modal host also releases any nested menus and accessories.
				window.remove_window();
			}

			modal
		});

		if modal.unwrap_or(false) {
			let hosts = cx.global_mut::<Hosts>();

			hosts.accessories.remove(&key);

			if hosts.modals.get(&key.0).is_some_and(|modal| modal.id == key.1) {
				hosts.modals.remove(&key.0);

				let siblings: Vec<_> = hosts
					.accessories
					.iter()
					.filter(|((owner, _), _)| *owner == key.0)
					.map(|(_, child)| *child)
					.collect();

				for child in siblings {
					let _ = child.update(cx, |panel, _, _| {
						if panel.content.as_ref().is_some_and(|content| content.retain_behind_modal)
							&& let Some(surface) = &mut panel.surface
						{
							surface.set_modal_background(false, None);
						}
					});
				}
			}
		}
	}
}

/// Measure in GPUI's tooltip slot, then compose the foreground once in its material host.
pub(super) fn render_hint(
	id: ElementId,
	content: Rc<PopoverContent>,
	window: &mut Window,
	cx: &mut App,
) -> AnyElement {
	initialize(cx);

	HintAnchor { id, measure: content(window, cx), content }.into_any_element()
}

pub(super) fn hide_hint(parent: AnyWindowHandle, id: ElementId, cx: &mut App) {
	if cx.has_global::<Hosts>()
		&& let Some(child) = cx.global::<Hosts>().hints.get(&parent.window_id()).copied()
	{
		let _ = child.update(cx, |panel, _, cx| {
			if panel.content.as_ref().is_some_and(|content| content.id == id) {
				panel.close(cx);
			}
		});
	}
}

/// Opening a popup dismisses the previous popup for the same parent.
pub(super) fn claim(
	parent: AnyWindowHandle,
	popup: AnyWindowHandle,
	dismiss: Rc<dyn Fn(&mut App)>,
	cx: &mut App,
) {
	initialize(cx);

	if let Some(hint) = cx.global::<Hosts>().hints.get(&parent.window_id()).copied() {
		let _ = hint.update(cx, |panel, _, cx| panel.close(cx));
	}

	if cx
		.global::<Hosts>()
		.active
		.get(&parent.window_id())
		.is_some_and(|active| active.id == popup.window_id())
	{
		return;
	}

	if let Some(active) = cx.global_mut::<Hosts>().active.remove(&parent.window_id()) {
		(active.dismiss)(cx);
	}

	cx.global_mut::<Hosts>()
		.active
		.insert(parent.window_id(), ActivePopup { id: popup.window_id(), dismiss });
}

pub(super) fn dismiss_host(parent: AnyWindowHandle, cx: &mut App) {
	if !cx.has_global::<Hosts>() {
		return;
	}

	if let Some(child) = cx.global::<Hosts>().children.get(&parent.window_id()).copied() {
		let _ = child.update(cx, |panel, _, cx| panel.close(cx));
	}
}

pub(super) fn dismiss_anchored_hover_previews(parent: AnyWindowHandle, cx: &mut App) {
	let Some(child) =
		cx.try_global::<Hosts>().and_then(|hosts| hosts.children.get(&parent.window_id())).copied()
	else {
		return;
	};

	// Wheel events usually arrive with no preview open. Keep a retained host
	// out of the window update path until its current content needs dismissal.
	if child.read(cx).is_ok_and(|panel| {
		panel
			.content
			.as_ref()
			.and_then(|content| content.dismiss_on_anchor_scroll.as_ref())
			.is_some_and(|dismiss| dismiss(cx))
	}) {
		let _ = child.update(cx, |panel, _, cx| panel.close(cx));
	}
}

pub(super) fn dismiss(parent: AnyWindowHandle, id: ElementId, cx: &mut App) {
	if let Some(child) =
		cx.try_global::<Hosts>().and_then(|hosts| hosts.children.get(&parent.window_id())).copied()
		&& child
			.read(cx)
			.is_ok_and(|panel| panel.content.as_ref().is_some_and(|content| content.id == id))
	{
		let _ = child.update(cx, |panel, _, cx| panel.close(cx));
	}
}

/// A native dialog owns its parent's overlay plane until dismissal. Its own child
/// menus and hints have a different parent, so they keep their usual behavior.
fn enter_modal(parent: WindowId, modal: Modal, cx: &mut App) {
	let hosts = cx.global_mut::<Hosts>();

	if hosts.modals.get(&parent) == Some(&modal) {
		return;
	}

	let popup = hosts.active.remove(&parent);
	let siblings: Vec<_> = hosts
		.accessories
		.iter()
		.filter(|((owner, key), _)| *owner == parent && key != &modal.id)
		.map(|(_, child)| *child)
		.chain(hosts.hints.get(&parent).copied())
		.collect();
	let number = modal.number;

	hosts.modals.insert(parent, modal);

	if let Some(popup) = popup {
		(popup.dismiss)(cx);
	}

	for child in siblings {
		let _ = child.update(cx, |panel, _, cx| {
			if let Some(content) =
				panel.content.as_ref().filter(|content| content.retain_behind_modal)
			{
				if let Some(surface) = &mut panel.surface {
					surface.set_modal_background(true, number);
				}

				// Collapse the accessory's transient detail while keeping its material visible.
				(content.dismiss)(cx);
			} else {
				panel.close(cx);
			}
		});
	}
}

fn present(parent: AnyWindowHandle, request: Content, cx: &mut App) {
	let owner = parent.window_id();
	let modal = cx.global::<Hosts>().modals.get(&owner);

	if !request.is_modal() && !request.retain_behind_modal && modal.is_some() {
		return;
	}

	let behind_modal = request.retain_behind_modal && modal.is_some();
	let modal_number = modal.and_then(|modal| modal.number);
	let modal_entered = modal.is_some_and(|modal| modal.id == request.id);
	let Some(child) = panel_window(parent, &request, cx) else { return };
	let modal_id = request.is_modal().then(|| request.id.clone());

	if request.passive {
		cx.global_mut::<Hosts>().hints.insert(parent.window_id(), child);
	} else if request.attached {
		cx.global_mut::<Hosts>().accessories.insert((owner, request.id.clone()), child);
	} else {
		cx.global_mut::<Hosts>().children.insert(parent.window_id(), child);

		claim(
			parent,
			child.into(),
			Rc::new(move |cx| {
				let _ = child.update(cx, |panel, _, cx| panel.close(cx));
			}),
			cx,
		);
	}

	let prepared = child.update(cx, |panel, window, cx| {
		let visible = match &mut panel.surface {
			Some(PanelSurface::Inline(surface)) => {
				surface.refresh_material();

				surface.is_visible()
			},
			_ => window.is_visible(),
		};

		if let Some(surface) = &mut panel.surface {
			surface.set_modal_background(behind_modal, modal_number);
		}

		if (modal_id.is_none() || modal_entered)
			&& request.reuse_content.is_some()
			&& visible
			&& panel.content.as_ref().is_some_and(|current| {
				current.id == request.id
					&& current.reuse_content == request.reuse_content
					&& current.trigger == request.trigger
					&& current.viewport == request.viewport
					&& current.viewport_clip == request.viewport_clip
					&& current.geometry == request.geometry
			}) {
			return None;
		}

		let changed = panel.content.as_ref().is_none_or(|old| old.id != request.id);

		if changed {
			panel.close(cx);

			panel.focus_pending =
				request.is_modal() || (!request.preview && !request.attached && !request.passive);
		}
		if request.attached
			&& let Some(bounds) = request.trigger
		{
			// Attached surfaces use their parent's complete layout. Avoid resizing
			// Metal with the new width and the previous frame's height first.
			panel.height = bounds.size.height.max(gpui::px(1.));
		}

		panel.content = Some(Content {
			inline: matches!(panel.surface, Some(PanelSurface::Inline(_))),
			..request
		});

		// Transient content is measured before placement in Panel::render. Reusing
		// the previous height here makes a short/long preview resize twice.
		if panel.content.as_ref().is_some_and(|content| content.attached) {
			panel.place(window, cx);
		}

		let number = if let Some(PanelSurface::Window(surface)) = &mut panel.surface {
			surface.set_passive(panel.content.as_ref().is_some_and(|content| content.passive));

			if modal_id.is_some() {
				surface.prepare_modal_open()
			} else {
				surface.prepare_open();

				None
			}
		} else {
			None
		};

		cx.notify();

		Some(number)
	});

	if let (Some(id), Ok(Some(number))) = (modal_id, prepared) {
		enter_modal(owner, Modal { id, number }, cx);
	}
}

fn panel_window(
	parent: AnyWindowHandle,
	request: &Content,
	cx: &mut App,
) -> Option<WindowHandle<Panel>> {
	let key = (parent.window_id(), request.id.clone());
	let existing = if request.passive {
		cx.global::<Hosts>().hints.get(&parent.window_id()).copied()
	} else if request.attached {
		cx.global::<Hosts>().accessories.get(&key).copied()
	} else {
		cx.global::<Hosts>().children.get(&parent.window_id()).copied()
	};

	existing.or_else(|| {
		let modal_size = request.trigger.filter(|_| request.is_modal()).map(|bounds| bounds.size);

		parent
			.update(cx, |_, window, cx| {
				create(parent, window, request.inline, request.geometry.radius, modal_size, cx)
			})
			.ok()
			.flatten()
	})
}

fn initialize(cx: &mut App) {
	if cx.has_global::<Hosts>() {
		return;
	}

	cx.set_global(Hosts::default());

	cx.on_window_closed(|cx, id| {
		cx.global_mut::<Hosts>().active.remove(&id);
		cx.global_mut::<Hosts>().modals.remove(&id);

		let keys: Vec<_> = cx
			.global::<Hosts>()
			.accessories
			.keys()
			.filter(|(parent, _)| *parent == id)
			.cloned()
			.collect();

		for key in keys {
			if let Some(child) = cx.global_mut::<Hosts>().accessories.remove(&key) {
				let _ = child.update(cx, |panel, window, cx| {
					panel.close(cx);
					window.remove_window();
				});
			}
		}

		if let Some(child) = cx.global_mut::<Hosts>().children.remove(&id) {
			let _ = child.update(cx, |panel, window, cx| {
				panel.close(cx);
				window.remove_window();
			});
		}
		if let Some(child) = cx.global_mut::<Hosts>().hints.remove(&id) {
			let _ = child.update(cx, |panel, window, cx| {
				panel.close(cx);
				window.remove_window();
			});
		}
	})
	.detach();
}

fn create(
	parent: AnyWindowHandle,
	window: &mut Window,
	inline: bool,
	radius: f64,
	modal_size: Option<Size<Pixels>>,
	cx: &mut App,
) -> Option<WindowHandle<Panel>> {
	let size = modal_size.unwrap_or_else(|| gpui::size(gpui::px(260.), gpui::px(120.)));
	let display_id = modal_size.and_then(|_| window.display(cx).map(|display| display.id()));
	let child = cx
		.open_window(
			WindowOptions {
				titlebar: None,
				show: false,
				focus: false,
				window_bounds: Some(WindowBounds::Windowed(Bounds::new(
					gpui::point(gpui::px(0.), gpui::px(0.)),
					size,
				))),
				display_id,
				window_background: WindowBackgroundAppearance::Transparent,
				..ui_frame::window_options()
			},
			|window, cx| {
				cx.new(|cx| {
					ui_frame::observe_activation(window, cx);

					cx.observe_window_activation(window, |panel: &mut Panel, window, cx| {
						if window.is_window_active()
							&& panel.content.as_ref().is_some_and(Content::is_modal)
							&& let Some(PanelSurface::Window(surface)) = &panel.surface
						{
							surface.order_modal_above_siblings();
						} else if !window.is_window_active()
							&& !ui_frame::application_active()
							&& panel
								.content
								.as_ref()
								.is_some_and(|content| !content.attached || content.passive)
						{
							panel.close(cx);
						}
					})
					.detach();

					Panel {
						parent,
						surface: None,
						content: None,
						focus: cx.focus_handle(),
						focus_pending: false,
						height: size.height,
						resize: None,
					}
				})
			},
		)
		.ok()?;
	let installed = child
		.update(cx, |panel, child_window, _| {
			panel.surface = inline
				.then(|| {
					InlineMaterial::install(window, child_window, Surface::Popover, radius)
						.map(PanelSurface::Inline)
				})
				.flatten()
				.or_else(|| {
					if modal_size.is_some() {
						MaterialPanel::install_modal(window, child_window, radius)
					} else {
						MaterialPanel::install_popover(window, child_window)
					}
					.map(PanelSurface::Window)
				});

			panel.surface.is_some()
		})
		.unwrap_or(false);

	if !installed {
		let _ = child.update(cx, |_, window, _| window.remove_window());

		return None;
	}

	Some(child)
}
