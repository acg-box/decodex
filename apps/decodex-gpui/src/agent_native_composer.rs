//! Native composition boundary for the existing Agent composer.
use std::{cell::Cell, rc::Rc};

use gpui::{
	self, AnyElement, AnyWindowHandle, App, AppContext as _, Bounds, Context, Entity, FocusHandle,
	Focusable, KeyDownEvent, MouseButton, Pixels, Render, Role, StatefulInteractiveElement as _,
	Subscription, WeakEntity, Window, WindowBackgroundAppearance, WindowBounds, WindowHandle,
	WindowKind, WindowOptions,
	prelude::{
		FluentBuilder as _, InteractiveElement as _, IntoElement, ParentElement as _, Styled as _,
	},
};

use crate::{
	shell::{
		ActivateAgent, ActivateHealth, ActivateSettings, DismissStatus, FindConversation,
		FocusNext, FocusPrevious, GrowPanel, GrowPanels, NavigateBack, NavigateForward,
		OpenGlobalCommands, ResetPanel, ResetPanels, ShrinkPanel, ShrinkPanels,
		ToggleContentFullscreen, ToggleGraph, ToggleInspector, ToggleSidebar,
		agent_surface::{AgentSurface, composer, voice::Media, workspace::ARCHIVED_MESSAGE},
		forward_shell_action as forward,
	},
	ui_motion,
	ui_theme::{
		self, BODY_SIZE, COMPOSER_BOTTOM_GAP, COMPOSER_MIN_HEIGHT, COMPOSER_RADIUS,
		COMPOSER_TOP_GAP, CONVERSATION_INSET, CONVERSATION_WIDTH, FONT_FAMILY, TEXT, appearance,
		material::Surface,
		native_material_panel::{self, MaterialPanel},
	},
};

pub(super) struct NativeComposer {
	pub(super) enabled: bool,
	requested: bool,
	child: Option<WindowHandle<ComposerPanel>>,
	pub(super) bounds: Option<Bounds<Pixels>>,
	visible_region: Option<Bounds<Pixels>>,
	height: f32,
	creating: bool,
	failed: bool,
}
impl Default for NativeComposer {
	fn default() -> Self {
		Self {
			enabled: false,
			requested: false,
			child: None,
			bounds: None,
			visible_region: None,
			height: COMPOSER_MIN_HEIGHT,
			creating: false,
			failed: false,
		}
	}
}

struct ComposerPlacement {
	child: WindowHandle<ComposerPanel>,
	bounds: Option<Bounds<Pixels>>,
	visible_region: Option<Bounds<Pixels>>,
	enabled: bool,
	opacity: f32,
}
impl NativeComposer {
	fn placement(&self, opacity: f32) -> Option<ComposerPlacement> {
		Some(ComposerPlacement {
			child: self.child?,
			bounds: self.bounds,
			visible_region: self.visible_region,
			enabled: self.enabled,
			opacity,
		})
	}
}
impl ComposerPlacement {
	fn apply(self, cx: &mut App) {
		let _ = self.child.update(cx, |panel, window, cx| {
			if let Some(surface) = &mut panel.surface {
				let Some(bounds) =
					self.bounds.filter(|_| self.enabled && surface.parent_has_screen_area())
				else {
					surface.set_opacity(0.);
					surface.set_visible(false);
					return;
				};
				if surface.place(bounds) {
					window.bounds_changed(cx);
				}
				if let Some(region) =
					self.visible_region.filter(|region| region.left() > gpui::px(0.))
				{
					surface.occlude_content(region);
				} else {
					surface.clear_content_occlusion();
				}
				surface.set_opacity(self.opacity);
				surface.set_visible(self.opacity > 0.001);
			}
		});
	}
}

fn apply_latest_placement(owner: WeakEntity<AgentSurface>, cx: &mut App) {
	if let Ok(Some(placement)) = owner.read_with(cx, |s, _| {
		s.native_controls.composer.placement(s.workspace.arrival.progress(0.04))
	}) {
		placement.apply(cx);
	}
}

struct ComposerPanel {
	owner: Entity<AgentSurface>,
	parent: AnyWindowHandle,
	surface: Option<MaterialPanel>,
	_observation: Subscription,
	input_focus: Option<FocusHandle>,
}
impl Render for ComposerPanel {
	fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
		if let Some(surface) = self.surface.as_mut() {
			surface.refresh_material();
		}

		let owner = self.owner.downgrade();
		let capsule = self.owner.update(cx, |s, cx| {
			s.sync_question_editor(cx);

			let focus = s.conversation_composer().focus_handle(cx);

			if s.composer_unavailable_reason().is_none()
				&& self
					.input_focus
					.as_ref()
					.is_some_and(|old| old != &focus && old.is_focused(window))
			{
				window.focus(&focus, cx);
			}

			self.input_focus = Some(focus);

			s.render_composer_capsule(true, window, cx)
		});
		let parent = self.parent;
		let focus_owner = self.owner.clone();
		let width = self
			.owner
			.read(cx)
			.native_controls
			.composer
			.bounds
			.map_or(window.viewport_size().width, |bounds| bounds.size.width);

		let root = gpui::div()
			.w_full()
			.font_family(FONT_FAMILY)
			.on_mouse_down(MouseButton::Left, move |_, _, cx| {
				forward(parent, &DismissStatus, cx);
			})
			.text_size(gpui::px(BODY_SIZE))
			.text_color(ui_theme::rgb(TEXT))
			.id("native-composer-focus-panel")
			.capture_any_mouse_down(move |event, window, cx| {
				if crate::shell::navigation::forward_mouse_navigation(parent, event, window, cx) {
					return;
				}

				ui_motion::dismiss_shared_popover(parent, cx);
				focus_owner.update(cx, |s, cx| {
					s.dismiss_sidebar_preview(cx);
					if let Some((name, _)) =
						s.menu_trigger_bounds.iter().find(|(_, b)| b.contains(&event.position))
					{
						crate::frame_trace::popup_event("pointer_down", Some(*name), true);
					}
					s.workspace.focused_panel = None;

					if composer::selection_menu(s.composer_menu)
						&& !s.menu_trigger_bounds.values().any(|b| b.contains(&event.position))
					{
						s.dismiss_composer_menu(cx);
					}
				});
			})
			.on_action(move |action: &ActivateAgent, _, cx| forward(parent, action, cx))
			.on_action(|_: &FocusNext, window, cx| window.focus_next(cx))
			.on_action(|_: &FocusPrevious, window, cx| window.focus_prev(cx))
			.on_action(move |action: &ActivateHealth, _, cx| forward(parent, action, cx))
			.on_action(move |action: &ActivateSettings, _, cx| forward(parent, action, cx))
			.on_action(move |action: &ToggleSidebar, _, cx| forward(parent, action, cx))
			.on_action(move |action: &ToggleInspector, _, cx| forward(parent, action, cx))
			.on_action(move |action: &ShrinkPanel, _, cx| forward(parent, action, cx))
			.on_action(move |action: &GrowPanel, _, cx| forward(parent, action, cx))
			.on_action(move |action: &ResetPanel, _, cx| forward(parent, action, cx))
			.on_action(move |action: &ShrinkPanels, _, cx| forward(parent, action, cx))
			.on_action(move |action: &GrowPanels, _, cx| forward(parent, action, cx))
			.on_action(move |action: &ResetPanels, _, cx| forward(parent, action, cx))
			.on_action(move |action: &ToggleGraph, _, cx| forward(parent, action, cx))
			.on_action(move |action: &ToggleContentFullscreen, _, cx| forward(parent, action, cx))
			.on_action(move |action: &NavigateBack, _, cx| forward(parent, action, cx))
			.on_action(move |action: &NavigateForward, _, cx| forward(parent, action, cx))
			.on_action({
				let owner = self.owner.clone();
				move |_: &crate::shell::OpenSideChat, window, cx| {
					owner.update(cx, |s, cx| s.open_side_chat_from_keyboard(window, cx));
				}
			})
			.on_action(move |action: &FindConversation, _, cx| forward(parent, action, cx))
			.on_action(move |action: &OpenGlobalCommands, _, cx| forward(parent, action, cx))
			.child(capsule);

		// Use the parent's current anchor as the layout authority, just as native
		// menus do. AppKit can resize before the child's next viewport callback.
		crate::ui_layout::intrinsic(width, root, move |size, _, cx| {
			let height = f32::from(size.height).max(COMPOSER_MIN_HEIGHT);
			let _ = owner.update(cx, |s, cx| {
				if (s.native_controls.composer.height - height).abs() > 0.5 {
					if s.native_controls.composer.enabled
						&& s.native_controls.composer.bounds.is_some()
					{
						s.workspace.composer_overlay_height = (s.workspace.composer_overlay_height
							+ height
							- s.native_controls.composer.height)
							.max(0.);
					}
					s.native_controls.composer.height = height;
					cx.notify();
				}
			});
		})
	}
}

impl AgentSurface {
	pub(super) fn notify_native_composer_controls(&self, cx: &mut Context<Self>) -> bool {
		let Some(child) =
			self.native_controls.composer.child.filter(|_| {
				self.native_controls.composer.enabled && !self.native_controls.menu.failed
			})
		else {
			return false;
		};
		self.native_controls.menu.notify(cx);
		cx.defer(move |cx| {
			let _ = child.update(cx, |panel, _, cx| {
				cx.notify();
				let owner = panel.owner.clone();
				let _ = panel.parent.update(cx, |_, window, cx| {
					owner.update(cx, |surface, cx| surface.prepare_native_menu(window, cx));
				});
			});
		});
		true
	}

	pub(super) fn retry_native_composer(&mut self) {
		// An explicit reload can recover a failed initial native-window creation.
		// Keep an existing panel and its focus intact.
		self.native_controls.composer.failed = false;
	}

	pub(super) fn focus_native_message(&self, cx: &mut Context<Self>) -> bool {
		if self.composer_unavailable_reason().is_some() {
			return false;
		}

		let Some(child) =
			self.native_controls.composer.child.filter(|_| self.native_controls.composer.enabled)
		else {
			return false;
		};

		cx.defer(move |cx| {
			let _ = child.update(cx, |panel, window, cx| {
				// This is an explicit focus action. Making a child key alone does
				// not activate a hidden or background application on macOS.
				cx.activate(true);

				let focus = panel.owner.read(cx).conversation_composer().focus_handle(cx);

				window.focus(&focus, cx);

				if let Some(surface) = &panel.surface {
					surface.focus_text();
				}

				window.activate_window();
			});
		});

		true
	}

	pub(crate) fn active_native_composer_focus(
		&self,
		cx: &mut Context<Self>,
	) -> Option<FocusHandle> {
		self.native_composer_focus_origin(cx).and_then(|(_, focus)| focus)
	}

	/// A focus handle inside the native composer belongs to its child window.
	pub(super) fn native_composer_focus_origin(
		&self,
		cx: &mut Context<Self>,
	) -> Option<(AnyWindowHandle, Option<FocusHandle>)> {
		self.native_controls
			.composer
			.child
			.filter(|_| self.native_controls.composer.enabled)?
			.update(cx, |_, window, cx| {
				window.is_window_active().then(|| (window.window_handle(), window.focused(cx)))
			})
			.ok()
			.flatten()
	}

	/// Called by the main shell; settings and other windows must not create composers.
	pub(crate) fn prepare_native_composer(
		&mut self,
		allowed: bool,
		window: &mut Window,
		cx: &mut Context<Self>,
	) {
		// Inspector inventories are cached data, not modal surfaces. They must
		// never replace the composer's material, even after Details closes.
		let requested = self.native_composer_requested(
			allowed,
			native_material_panel::available(Surface::InputBar),
		) && !self.native_controls.composer.failed;
		let native = &mut self.native_controls.composer;
		native.requested = requested;
		let enabled = requested && native.child.is_some();

		if enabled
			&& !self.native_controls.composer.enabled
			&& self.composer_unavailable_reason().is_none()
			&& self.conversation_composer().focus_handle(cx).is_focused(window)
			&& let Some(child) = self.native_controls.composer.child
		{
			focus_after_installation(child, cx);
		}
		if self.native_controls.composer.enabled != enabled {
			self.native_controls.composer.enabled = enabled;

			// Shell owns the decision, but Agent owns the cached composer layout.
			cx.notify();
		}

		self.sync_native_composer(cx);

		if !requested {
			return;
		}
		if self.native_controls.composer.child.is_some() || self.native_controls.composer.creating {
			return;
		}

		self.native_controls.composer.creating = true;

		let owner = cx.entity();
		let parent = window.window_handle();

		// Opening the panel draws its root immediately. Wait for this layout to
		// release Agent's borrow; the inline composer remains until installation.
		cx.defer(move |cx| {
			if !owner.read(cx).native_controls.composer.requested {
				owner.update(cx, |s, _| s.native_controls.composer.creating = false);
				return;
			}
			let Ok((child, transfer_focus)) = parent.update(cx, |_, window, cx| {
				let agent = owner.read(cx);
				let transfer_focus = agent.composer_unavailable_reason().is_none()
					&& agent.conversation_composer().focus_handle(cx).is_focused(window);
				(create_panel(owner.clone(), window, cx), transfer_focus)
			}) else {
				owner.update(cx, |s, _| s.native_controls.composer.creating = false);
				return;
			};

			owner.update(cx, |s, cx| {
				s.native_controls.composer.creating = false;
				s.native_controls.composer.child = child;
				s.native_controls.composer.enabled =
					s.native_controls.composer.requested && child.is_some();
				s.native_controls.composer.failed = s.native_controls.composer.child.is_none();

				if s.native_controls.composer.failed {
					eprintln!(
						"Decodex composer: native input bar material could not be created; Reload Workspace will retry."
					);
				}

				cx.notify();
			});
			if transfer_focus
				&& owner.read(cx).native_controls.composer.enabled
				&& let Some(child) = child
			{
				focus_after_installation(child, cx);
			}
		});
	}

	/// Reconcile from the latest state after layout. Cached Agent views may skip
	/// prepaint when only the shell (for example notifications) changes.
	fn sync_native_composer(&self, cx: &mut Context<Self>) {
		let owner = cx.entity().downgrade();

		cx.defer(move |cx| apply_latest_placement(owner, cx));
	}

	pub(super) fn render_native_composer_anchor(&self, cx: &mut Context<Self>) -> AnyElement {
		let blocked = self.composer_unavailable_reason();
		let archived = blocked == Some(ARCHIVED_MESSAGE);
		let read_only = blocked.is_some() && !archived;
		let owner = cx.entity().downgrade();
		let anchor = gpui::canvas(
			move |bounds, window, cx| {
				let placement = owner.update(cx, |s, _| {
					s.native_controls.composer.bounds = Some(bounds);
					s.native_controls.composer.visible_region =
						Some(s.workspace_composer_visible_region(bounds, window));
					s.native_controls.composer.placement(s.workspace.arrival.progress(0.04))
				});
				// Apply this frame's mask before its paint. A deferred application
				// can expose an entire native control for one frame at the moving edge.
				if let Ok(Some(placement)) = placement {
					placement.apply(cx);
				}
			},
			|_, _, _, _| {},
		);

		gpui::div()
			.w_full()
			.px(gpui::px(CONVERSATION_INSET))
			.pt(gpui::px(COMPOSER_TOP_GAP))
			.pb(gpui::px(COMPOSER_BOTTOM_GAP))
			.flex()
			.flex_col()
			.items_center()
			.child(
				gpui::div()
					.id("native-composer-accessibility-entry")
					.role(if read_only { Role::Status } else { Role::Button })
					.aria_label(if archived {
						"Archived conversation options"
					} else if read_only {
						"Message input unavailable"
					} else {
						"Focus message editor"
					})
					.aria_description(blocked.unwrap_or_default())
					.tab_index(if read_only { -1 } else { 0 })
					.when(!read_only, |entry| {
						entry
							.on_click(cx.listener(move |s, _, window, cx| {
								if archived {
									s.focus_native_archive_action(cx);
								} else {
									s.focus_message(window, cx);
								}
							}))
							.on_key_down(cx.listener(move |s, event: &KeyDownEvent, window, cx| {
								if !event.is_held
									&& ["enter", "space"].contains(&event.keystroke.key.as_str())
								{
									if archived {
										s.focus_native_archive_action(cx);
									} else {
										s.focus_message(window, cx);
									}

									cx.stop_propagation();
								}
							}))
					})
					.relative()
					.w_full()
					.max_w(gpui::px(CONVERSATION_WIDTH))
					.h(gpui::px(self.native_controls.composer.height))
					.child(anchor.absolute().size_full())
					.child(self.render_composer_popover(cx)),
			)
			.into_any_element()
	}

	fn focus_native_archive_action(&self, cx: &mut Context<Self>) {
		let Some(child) =
			self.native_controls.composer.child.filter(|_| self.native_controls.composer.enabled)
		else {
			return;
		};

		cx.defer(move |cx| {
			let _ = child.update(cx, |panel, window, cx| {
				let focus = panel.owner.update(cx, |s, cx| s.archive_recovery_focus(cx));

				cx.activate(true);
				window.activate_window();
				window.focus(&focus, cx);
			});
		});
	}
}

fn focus_after_installation(child: WindowHandle<ComposerPanel>, cx: &mut App) {
	cx.defer(move |cx| {
		let _ = child.update(cx, |panel, window, cx| {
			let focus = panel.owner.read(cx).conversation_composer().focus_handle(cx);
			window.focus(&focus, cx);
			if let Some(surface) = &panel.surface {
				surface.focus_text();
			}
			window.activate_window();
		});
	});
}

pub(super) fn parent_window(window: &Window, cx: &App) -> Option<AnyWindowHandle> {
	window.root::<ComposerPanel>().flatten().map(|panel| panel.read(cx).parent)
}

pub(super) fn restore_composer_responder(window: &Window, cx: &App) {
	if let Some(panel) = window.root::<ComposerPanel>().flatten()
		&& let Some(surface) = &panel.read(cx).surface
	{
		surface.focus_text();
	}
}

fn create_panel(
	owner: Entity<AgentSurface>,
	parent_window: &mut Window,
	cx: &mut App,
) -> Option<WindowHandle<ComposerPanel>> {
	let parent = parent_window.window_handle();
	let child = cx
		.open_window(
			WindowOptions {
				kind: WindowKind::Normal,
				titlebar: None,
				window_bounds: Some(WindowBounds::Windowed(Bounds::new(
					gpui::point(gpui::px(0.), gpui::px(0.)),
					gpui::size(gpui::px(600.), gpui::px(COMPOSER_MIN_HEIGHT)),
				))),
				window_background: WindowBackgroundAppearance::Transparent,
				show: false,
				focus: false,
				..ui_motion::window_options()
			},
			move |window, cx| {
				cx.new(|cx| {
					ui_motion::observe_activation(window, cx);
					appearance::observe(window, cx);

					cx.observe_window_activation(
						window,
						|panel: &mut ComposerPanel, window, cx| {
							if !window.is_window_active() && !ui_motion::application_active() {
								panel.owner.update(cx, |s, cx| {
									if composer::selection_menu(s.composer_menu) {
										s.dismiss_composer_menu(cx);
									}
								});
							}
						},
					)
					.detach();

					let observation = cx.observe(&owner, |_, _, cx| cx.notify());

					ComposerPanel {
						owner,
						parent,
						surface: None,
						_observation: observation,
						input_focus: None,
					}
				})
			},
		)
		.ok()?;
	let installed = child
		.update(cx, |s, window, cx| {
			let Some(mut surface) =
				MaterialPanel::install_input_bar(parent_window, window, f64::from(COMPOSER_RADIUS))
			else {
				return false;
			};
			let app = cx.to_async();
			let owner = s.owner.downgrade();
			let pending = Rc::new(Cell::new(false));

			surface.observe_geometry(move || {
				if pending.replace(true) {
					return;
				}
				let pending = pending.clone();
				let owner = owner.clone();
				let mut app_for_update = app.clone();

				// AppKit can report a move during the frame update that caused it.
				// Reconcile once after that update releases the GPUI app borrow.
				app.foreground_executor()
					.spawn(async move {
						pending.set(false);
						let _ = parent.update(&mut app_for_update, |_, _, cx| {
							apply_latest_placement(owner, cx);
						});
					})
					.detach();
			});
			s.surface = Some(surface);
			true
		})
		.unwrap_or(false);

	if !installed {
		let _ = child.update(cx, |_, window, _| window.remove_window());

		return None;
	}

	parent_window.on_next_frame(|window, _| Media::prepare_input(window, ""));

	cx.on_window_closed(move |cx, id| {
		if id == parent.window_id() {
			let _ = child.update(cx, |_, window, _| window.remove_window());
		}
	})
	.detach();

	Some(child)
}
