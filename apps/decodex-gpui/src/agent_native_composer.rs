//! Inline composition boundary for the Agent editor.

use gpui::{
	self, AnyElement, AnyWindowHandle, App, AppContext as _, Bounds, Context, Div, Entity,
	FocusHandle, Focusable, KeyDownEvent, MouseButton, Pixels, Render, Role, Stateful,
	StatefulInteractiveElement as _, Subscription, WeakEntity, Window, WindowBackgroundAppearance,
	WindowBounds, WindowHandle, WindowKind, WindowOptions,
	prelude::{
		FluentBuilder as _, InteractiveElement as _, IntoElement, ParentElement as _, Styled as _,
	},
};

use crate::{
	frame_trace,
	shell::{
		self, ActivateAgent, ActivateHealth, ActivateSettings, DismissStatus, FindConversation,
		FocusNext, FocusPrevious, GrowPanel, GrowPanels, InterruptReply, NavigateBack,
		NavigateForward, OpenGlobalCommands, OpenSideChat, ResetPanel, ResetPanels, Shell,
		ShrinkPanel, ShrinkPanels, ToggleContentFullscreen, ToggleGraph, ToggleInspector,
		ToggleSidebar,
		agent_surface::{AgentSurface, composer, workspace::ARCHIVED_MESSAGE},
		navigation, shortcuts,
	},
	ui_layout, ui_motion,
	ui_theme::{
		self, BODY_SIZE, COMPOSER_BOTTOM_GAP, COMPOSER_MIN_HEIGHT, COMPOSER_RADIUS,
		COMPOSER_TOP_GAP, CONVERSATION_INSET, CONVERSATION_WIDTH, TEXT, appearance,
		material::Surface,
		native_material_panel::{self, inline, inline::InlineMaterial},
		typography,
	},
};

pub(super) struct NativeComposer {
	pub(super) enabled: bool,
	pub(super) modal_background: bool,
	requested: bool,
	renderer: Option<WindowHandle<ComposerRenderer>>,
	pub(super) bounds: Option<Bounds<Pixels>>,
	visible_region: Option<Bounds<Pixels>>,
	height: f32,
	creating: bool,
	failed: bool,
}
impl NativeComposer {
	fn placement(&self, opacity: f32) -> Option<ComposerPlacement> {
		Some(ComposerPlacement {
			renderer: self.renderer?,
			bounds: self.bounds,
			visible_region: self.visible_region,
			enabled: self.enabled,
			modal_background: self.modal_background,
			opacity,
		})
	}
}

impl Default for NativeComposer {
	fn default() -> Self {
		Self {
			enabled: false,
			modal_background: false,
			requested: false,
			renderer: None,
			bounds: None,
			visible_region: None,
			height: COMPOSER_MIN_HEIGHT,
			creating: false,
			failed: false,
		}
	}
}
struct ComposerPlacement {
	renderer: WindowHandle<ComposerRenderer>,
	bounds: Option<Bounds<Pixels>>,
	visible_region: Option<Bounds<Pixels>>,
	enabled: bool,
	modal_background: bool,
	opacity: f32,
}
impl ComposerPlacement {
	fn apply(self, cx: &mut App) {
		let _ = self.renderer.update(cx, |panel, window, cx| {
			if let Some(surface) = &mut panel.surface {
				surface.set_modal_background(self.modal_background);

				let Some((bounds, uncovered)) =
					self.bounds.zip(self.visible_region).filter(|_| self.enabled)
				else {
					surface.hide();

					return;
				};

				if surface.place(bounds, None, Some(uncovered), self.opacity) {
					window.bounds_changed(cx);
				}
			}
		});
	}
}
struct ComposerRenderer {
	owner: Entity<AgentSurface>,
	parent: AnyWindowHandle,
	surface: Option<InlineMaterial>,
	_observation: Subscription,
	input_focus: Option<FocusHandle>,
}
impl ComposerRenderer {
	fn action_panel(&self) -> Stateful<Div> {
		let parent = self.parent;
		let focus_owner = self.owner.clone();

		gpui::div()
			.w_full()
			.font_family(typography::text_family())
			.capture_key_down(move |event: &KeyDownEvent, _, cx| {
				if !event.is_held
					&& shortcuts::matches(&InterruptReply, &event.keystroke, cx)
					&& parent.downcast::<Shell>().is_some_and(|parent| {
						parent
							.update(cx, |shell, _, cx| shell.dismiss_open_activity(cx))
							.unwrap_or(false)
					}) {
					cx.stop_propagation();
				}
			})
			.on_mouse_down(MouseButton::Left, move |_, _, cx| {
				shell::forward_shell_action(parent, &DismissStatus, cx);
			})
			.text_size(typography::text_size(BODY_SIZE))
			.text_color(ui_theme::rgb(TEXT))
			.id("native-composer-focus-panel")
			.capture_any_mouse_down(move |event, window, cx| {
				if navigation::forward_mouse_navigation(parent, event, window, cx) {
					return;
				}

				ui_motion::dismiss_shared_popover(parent, cx);

				focus_owner.update(cx, |s, cx| {
					s.dismiss_sidebar_preview(cx);

					if let Some((name, _)) =
						s.menu_trigger_bounds.iter().find(|(_, b)| b.contains(&event.position))
					{
						frame_trace::popup_event("pointer_down", Some(*name), true);
					}

					s.workspace.focused_panel = None;

					if composer::selection_menu(s.composer_menu)
						&& !s.menu_trigger_bounds.values().any(|b| b.contains(&event.position))
					{
						s.dismiss_composer_menu(cx);
					}
				});
			})
			.on_action(move |action: &ActivateAgent, _, cx| {
				shell::forward_shell_action(parent, action, cx)
			})
			.on_action(|_: &FocusNext, window, cx| window.focus_next(cx))
			.on_action(|_: &FocusPrevious, window, cx| window.focus_prev(cx))
			.on_action(move |action: &ActivateHealth, _, cx| {
				shell::forward_shell_action(parent, action, cx)
			})
			.on_action(move |action: &ActivateSettings, _, cx| {
				shell::forward_shell_action(parent, action, cx)
			})
			.on_action(move |action: &ToggleSidebar, _, cx| {
				shell::forward_shell_action(parent, action, cx)
			})
			.on_action(move |action: &ToggleInspector, _, cx| {
				shell::forward_shell_action(parent, action, cx)
			})
			.on_action(move |action: &ShrinkPanel, _, cx| {
				shell::forward_shell_action(parent, action, cx)
			})
			.on_action(move |action: &GrowPanel, _, cx| {
				shell::forward_shell_action(parent, action, cx)
			})
			.on_action(move |action: &ResetPanel, _, cx| {
				shell::forward_shell_action(parent, action, cx)
			})
			.on_action(move |action: &ShrinkPanels, _, cx| {
				shell::forward_shell_action(parent, action, cx)
			})
			.on_action(move |action: &GrowPanels, _, cx| {
				shell::forward_shell_action(parent, action, cx)
			})
			.on_action(move |action: &ResetPanels, _, cx| {
				shell::forward_shell_action(parent, action, cx)
			})
			.on_action(move |action: &ToggleGraph, _, cx| {
				shell::forward_shell_action(parent, action, cx)
			})
			.on_action(move |action: &ToggleContentFullscreen, _, cx| {
				shell::forward_shell_action(parent, action, cx)
			})
			.on_action(move |action: &NavigateBack, _, cx| {
				shell::forward_shell_action(parent, action, cx)
			})
			.on_action(move |action: &NavigateForward, _, cx| {
				shell::forward_shell_action(parent, action, cx)
			})
			.on_action({
				let owner = self.owner.clone();

				move |_: &OpenSideChat, window, cx| {
					owner.update(cx, |s, cx| s.open_side_chat_from_keyboard(window, cx));
				}
			})
			.on_action(move |action: &FindConversation, _, cx| {
				shell::forward_shell_action(parent, action, cx)
			})
			.on_action(move |action: &OpenGlobalCommands, _, cx| {
				shell::forward_shell_action(parent, action, cx)
			})
	}
}
impl Render for ComposerRenderer {
	fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
		if let Some(surface) = self.surface.as_mut() {
			surface.refresh_material();
		}

		let owner = self.owner.downgrade();
		let capsule = self.owner.update(cx, |s, cx| {
			s.sync_question_editor(cx);

			let focus = s.conversation_composer().focus_handle(cx);

			if !s.native_controls.composer.modal_background
				&& s.composer_unavailable_reason().is_none()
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
		let width = self
			.owner
			.read(cx)
			.native_controls
			.composer
			.bounds
			.map_or(window.viewport_size().width, |bounds| bounds.size.width);
		let root = self.action_panel().child(capsule);

		// Use the parent's current anchor as the layout authority, just as native
		// menus do. AppKit can resize before the renderer's next viewport callback.
		ui_layout::intrinsic(width, root, move |size, _, cx| {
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
		let Some(renderer) =
			self.native_controls.composer.renderer.filter(|_| {
				self.native_controls.composer.enabled && !self.native_controls.menu.failed
			})
		else {
			return false;
		};

		self.native_controls.menu.notify(cx);

		cx.defer(move |cx| {
			let _ = renderer.update(cx, |panel, _, cx| {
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
		if self.native_controls.composer.modal_background {
			return true;
		}
		if self.composer_unavailable_reason().is_some() {
			return false;
		}

		let Some(renderer) = self
			.native_controls
			.composer
			.renderer
			.filter(|_| self.native_controls.composer.enabled)
		else {
			return false;
		};

		cx.defer(move |cx| {
			let _ = renderer.update(cx, |panel, window, cx| {
				let composer = &panel.owner.read(cx).native_controls.composer;

				if !composer.enabled || composer.modal_background {
					return;
				}

				cx.activate(true);

				let focus = panel.owner.read(cx).conversation_composer().focus_handle(cx);

				window.focus(&focus, cx);

				if let Some(surface) = &panel.surface {
					surface.focus_text();
				}
			});
		});

		true
	}

	pub(crate) fn release_native_message_focus(&self, cx: &mut Context<Self>) {
		let composer = &self.native_controls.composer;

		if let Some(renderer) = composer.renderer.filter(|_| composer.enabled) {
			let _ = renderer.update(cx, |panel, window, cx| {
				if panel.surface.as_ref().is_some_and(InlineMaterial::return_focus_to_parent) {
					window.blur(cx);
				}
			});
		}
	}

	/// The embedded renderer owns its GPUI focus handle.
	pub(crate) fn native_composer_focus_origin(
		&self,
		cx: &mut Context<Self>,
	) -> Option<(AnyWindowHandle, Option<FocusHandle>)> {
		self.native_controls
			.composer
			.renderer
			.filter(|_| self.native_controls.composer.enabled)?
			.update(cx, |_, window, cx| {
				inline::inline_input_has_focus(window)
					.then(|| (window.window_handle(), window.focused(cx)))
			})
			.ok()
			.flatten()
	}

	/// Restore AppKit's responder to the embedded view in the workspace window.
	pub(crate) fn restore_native_composer_focus(
		origin: AnyWindowHandle,
		focus: &FocusHandle,
		cx: &mut App,
	) -> bool {
		origin.downcast::<ComposerRenderer>().is_some_and(|origin| {
			origin
				.update(cx, |panel, window, cx| {
					let composer = &panel.owner.read(cx).native_controls.composer;
					let Some(surface) = panel.surface.as_ref().filter(|_| composer.enabled) else {
						return false;
					};

					surface.set_modal_background(false);
					window.focus(focus, cx);
					surface.focus_text();

					true
				})
				.unwrap_or(false)
		})
	}

	/// Called by the main shell; settings and other windows must not create composers.
	pub(crate) fn prepare_native_composer(
		&mut self,
		allowed: bool,
		modal_background: bool,
		window: &mut Window,
		cx: &mut Context<Self>,
	) {
		// Inspector inventories are cached data, not modal surfaces. They must
		// never replace the composer's material, even after Details closes.
		let requested = self.native_composer_requested(
			allowed || modal_background,
			native_material_panel::available(Surface::InputBar),
		) && !self.native_controls.composer.failed;
		let native = &mut self.native_controls.composer;

		native.requested = requested;

		let enabled = requested && native.renderer.is_some();

		if enabled
			&& !modal_background
			&& (!self.native_controls.composer.enabled
				|| self.native_controls.composer.modal_background)
			&& self.composer_unavailable_reason().is_none()
			&& self.conversation_composer().focus_handle(cx).is_focused(window)
			&& let Some(renderer) = self.native_controls.composer.renderer
		{
			focus_after_installation(renderer, cx);
		}

		let modal_background = requested && modal_background;

		if self.native_controls.composer.enabled != enabled
			|| self.native_controls.composer.modal_background != modal_background
		{
			self.native_controls.composer.enabled = enabled;
			self.native_controls.composer.modal_background = modal_background;

			// Shell owns the decision, but Agent owns the cached composer layout.
			cx.notify();
		}

		self.sync_native_composer(cx);

		if !requested {
			return;
		}
		if self.native_controls.composer.renderer.is_some()
			|| self.native_controls.composer.creating
		{
			return;
		}

		self.native_controls.composer.creating = true;

		let owner = cx.entity();
		let parent = window.window_handle();

		// Creating the renderer draws its root immediately. Wait for this layout to
		// release Agent's borrow; the inline composer remains until installation.
		cx.defer(move |cx| {
			if !owner.read(cx).native_controls.composer.requested {
				owner.update(cx, |s, _| s.native_controls.composer.creating = false);

				return;
			}

			let Ok((renderer, transfer_focus)) = parent.update(cx, |_, window, cx| {
				let agent = owner.read(cx);
				let transfer_focus = !agent.native_controls.composer.modal_background
					&& agent.composer_unavailable_reason().is_none()
					&& agent.conversation_composer().focus_handle(cx).is_focused(window);

				(create_renderer(owner.clone(), window, cx), transfer_focus)
			}) else {
				owner.update(cx, |s, _| s.native_controls.composer.creating = false);

				return;
			};

			owner.update(cx, |s, cx| {
				s.native_controls.composer.creating = false;
				s.native_controls.composer.renderer = renderer;
				s.native_controls.composer.enabled =
					s.native_controls.composer.requested && renderer.is_some();
				s.native_controls.composer.failed = s.native_controls.composer.renderer.is_none();

				if s.native_controls.composer.failed {
					eprintln!(
						"Decodex composer: inline material could not be created; Reload Workspace will retry."
					);
				}

				cx.notify();
			});

			if transfer_focus
				&& owner.read(cx).native_controls.composer.enabled
				&& let Some(renderer) = renderer
			{
				focus_after_installation(renderer, cx);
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
		let focusable = !read_only && !self.native_controls.composer.modal_background;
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
					.role(if focusable { Role::Button } else { Role::Status })
					.aria_label(if archived {
						"Archived conversation options"
					} else if read_only {
						"Message input unavailable"
					} else {
						"Focus message editor"
					})
					.aria_description(blocked.unwrap_or_default())
					.tab_index(if focusable { 0 } else { -1 })
					.when(focusable, |entry| {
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
		if self.native_controls.composer.modal_background {
			return;
		}

		let Some(renderer) = self
			.native_controls
			.composer
			.renderer
			.filter(|_| self.native_controls.composer.enabled)
		else {
			return;
		};

		cx.defer(move |cx| {
			let _ = renderer.update(cx, |panel, window, cx| {
				let composer = &panel.owner.read(cx).native_controls.composer;

				if !composer.enabled || composer.modal_background {
					return;
				}

				let focus = panel.owner.update(cx, |s, cx| s.archive_recovery_focus(cx));

				cx.activate(true);
				window.focus(&focus, cx);

				if let Some(surface) = &panel.surface {
					surface.focus_text();
				}
			});
		});
	}
}

pub(super) fn parent_window(window: &Window, cx: &App) -> Option<AnyWindowHandle> {
	window.root::<ComposerRenderer>().flatten().map(|panel| panel.read(cx).parent)
}

fn apply_latest_placement(owner: WeakEntity<AgentSurface>, cx: &mut App) {
	if let Ok(Some(placement)) = owner.read_with(cx, |s, _| {
		s.native_controls.composer.placement(s.workspace.arrival.progress(0.04))
	}) {
		placement.apply(cx);
	}
}

fn focus_after_installation(renderer: WindowHandle<ComposerRenderer>, cx: &mut App) {
	cx.defer(move |cx| {
		let _ = renderer.update(cx, |panel, window, cx| {
			let composer = &panel.owner.read(cx).native_controls.composer;

			if !composer.enabled || composer.modal_background {
				return;
			}

			let focus = panel.owner.read(cx).conversation_composer().focus_handle(cx);

			window.focus(&focus, cx);

			if let Some(surface) = &panel.surface {
				surface.focus_text();
			}
		});
	});
}

fn create_renderer(
	owner: Entity<AgentSurface>,
	parent_window: &mut Window,
	cx: &mut App,
) -> Option<WindowHandle<ComposerRenderer>> {
	let parent = parent_window.window_handle();
	let renderer = cx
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
						|panel: &mut ComposerRenderer, window, cx| {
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

					ComposerRenderer {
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
	let installed = renderer
		.update(cx, |s, window, _| {
			let Some(surface) = InlineMaterial::install(
				parent_window,
				window,
				Surface::InputBar,
				f64::from(COMPOSER_RADIUS),
			) else {
				return false;
			};

			s.surface = Some(surface);

			true
		})
		.unwrap_or(false);

	if !installed {
		let _ = renderer.update(cx, |_, window, _| window.remove_window());

		return None;
	}

	cx.on_window_closed(move |cx, id| {
		if id == parent.window_id() {
			let _ = renderer.update(cx, |_, window, _| window.remove_window());
		}
	})
	.detach();

	Some(renderer)
}
