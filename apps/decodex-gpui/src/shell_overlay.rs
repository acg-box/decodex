//! Shared presentation and focus ownership for the main workspace's modal surfaces.
use super::{
	ActivateSettings, CloseWindow, Context, Destination, DismissStatus, FocusNext, FocusPrevious,
	NavigateBack, NavigateForward, Shell,
	agent_surface::{AgentSurface, Catalog},
	ui_motion, ui_theme,
};
use gpui::{
	AnyElement, KeyDownEvent, Modifiers, MouseButton, Pixels, Role, Window, div,
	prelude::{InteractiveElement, IntoElement, ParentElement, StatefulInteractiveElement, Styled},
	px,
};

const MATERIAL: &str = "workspace-overlay-material";

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum WorkspaceOverlay {
	Settings,
	Report,
	Catalog(Catalog),
}

impl WorkspaceOverlay {
	fn title(self) -> &'static str {
		match self {
			Self::Settings => "Settings",
			Self::Report => "Document",
			Self::Catalog(Catalog::Archived) => "Archived",
			Self::Catalog(Catalog::Automations) => "Automations",
			Self::Catalog(Catalog::Codex) => "Codex conversations",
		}
	}
}

impl Shell {
	pub(super) fn show_overlay(&mut self, overlay: WorkspaceOverlay, cx: &mut Context<Self>) {
		if self.overlay == Some(overlay) {
			return;
		}
		self.agent.update(cx, |agent, _| agent.cancel_automation_jump());
		if let Some(WorkspaceOverlay::Catalog(previous)) = self.overlay {
			if previous == Catalog::Automations {
				self.agent.update(cx, AgentSurface::close_automation_catalog);
			} else if !matches!(overlay, WorkspaceOverlay::Catalog(_))
				|| overlay == WorkspaceOverlay::Catalog(Catalog::Automations)
			{
				self.agent.update(cx, AgentSurface::close_catalog);
			}
		}
		if self.overlay == Some(WorkspaceOverlay::Report) {
			self.agent.update(cx, AgentSurface::close_report);
		}
		if self.overlay == Some(WorkspaceOverlay::Settings) {
			self.leave_settings_section(cx);
		}
		if self.overlay.is_none() {
			self.overlay_capture_focus = true;
		}
		#[cfg(all(target_os = "macos", not(test)))]
		self.agent.update(cx, |agent, cx| agent.dismiss_native_menu(cx));
		self.status_open = false;
		self.overlay = Some(overlay);
		cx.notify();
	}

	pub(super) fn close_overlay(&mut self, cx: &mut Context<Self>) {
		let Some(previous) = self.overlay.take() else { return };
		match previous {
			WorkspaceOverlay::Settings => self.leave_settings_section(cx),
			WorkspaceOverlay::Report => self.agent.update(cx, AgentSurface::close_report),
			WorkspaceOverlay::Catalog(Catalog::Automations) =>
				self.agent.update(cx, AgentSurface::close_automation_catalog),
			WorkspaceOverlay::Catalog(_) => self.agent.update(cx, AgentSurface::close_catalog),
		}
		self.overlay_capture_focus = false;
		let parent = self.overlay_parent;
		let return_to = self.overlay_return_focus.take();
		let root_focus = self.root_focus.clone();
		let shell = cx.weak_entity();
		cx.defer(move |cx| {
			if !shell.read_with(cx, |shell, _| shell.overlay.is_none()).unwrap_or(false) {
				return;
			}
			ui_motion::close_material_surface(MATERIAL, parent, cx);
			if !crate::ui_frame::application_active() {
				return;
			}
			#[cfg(all(target_os = "macos", not(test)))]
			if let Some((origin, focus)) = &return_to
				&& AgentSurface::restore_native_composer_focus(*origin, focus, cx)
			{
				return;
			}
			let focus = return_to
				.filter(|(origin, _)| *origin == parent)
				.map_or(root_focus, |(_, focus)| focus);
			let _ = parent.update(cx, |_, window, cx| {
				window.focus(&focus, cx);
				window.activate_window();
			});
		});
		cx.notify();
	}

	pub(super) fn escape_overlay(&mut self, cx: &mut Context<Self>) {
		if self.overlay == Some(WorkspaceOverlay::Catalog(Catalog::Codex))
			&& self.agent.update(cx, |agent, cx| {
				agent.cancel_adoption_choice(cx) || agent.dismiss_catalog_batch(cx)
			}) {
			return;
		}
		if self.overlay == Some(WorkspaceOverlay::Catalog(Catalog::Archived))
			&& self.agent.update(cx, |agent, cx| agent.dismiss_catalog_selection(cx))
		{
			return;
		}
		self.close_overlay(cx);
	}

	pub(super) fn capture_overlay_focus(&mut self, window: &mut Window, cx: &mut Context<Self>) {
		if !std::mem::take(&mut self.overlay_capture_focus) {
			return;
		}
		let origin = window.focused(cx).map(|focus| (window.window_handle(), focus));
		#[cfg(all(target_os = "macos", not(test)))]
		let origin = self
			.agent
			.update(cx, |agent, cx| agent.native_composer_focus_origin(cx))
			.and_then(|(window, focus)| focus.map(|focus| (window, focus)))
			.or(origin);
		self.overlay_return_focus = origin;
		#[cfg(all(target_os = "macos", not(test)))]
		if crate::ui_theme::native_material_panel::available(
			crate::ui_theme::material::Surface::Popover,
		) {
			return;
		}
		window.focus(&self.overlay_focus, cx);
	}

	pub(super) fn render_overlay(
		&self,
		window: &Window,
		cx: &mut Context<Self>,
	) -> Option<AnyElement> {
		let overlay = self.overlay?;
		// The native material panel and search field can take focus within the app.
		// Only leaving the application dismisses the catalog here.
		if matches!(overlay, WorkspaceOverlay::Catalog(_)) && !crate::ui_frame::application_active()
		{
			let owner = cx.weak_entity();
			cx.defer(move |cx| {
				let _ = owner.update(cx, |shell, cx| {
					if shell.overlay == Some(overlay) && !crate::ui_frame::application_active() {
						shell.close_overlay(cx);
					}
				});
			});
			return None;
		}
		let size = window.viewport_size();
		let (width, height) = match overlay {
			WorkspaceOverlay::Catalog(_) =>
				(1000., (f32::from(size.height) * 0.62).clamp(352., 480.)),
			WorkspaceOverlay::Settings | WorkspaceOverlay::Report => (1000., 720.),
		};
		let width = (size.width - px(48.)).min(px(width)).max(px(1.));
		let height = (size.height - px(72.)).min(px(height)).max(px(1.));
		let content_size = gpui::size(width, height);
		let owner = cx.weak_entity();
		let escape = owner.clone();
		let surface = ui_motion::material_surface(
			MATERIAL,
			18.,
			move |window, cx| {
				owner
					.update(cx, |shell, cx| {
						shell.overlay_content(overlay, content_size, window, cx)
					})
					.unwrap_or_else(|_| div().into_any_element())
			},
			|_| {},
		)
		.with_modal_focus(self.overlay_focus.clone())
		// The dialog observes Shell and AgentSurface changes through its content closure.
		.reuse_content_with_key(
			(overlay == WorkspaceOverlay::Catalog(Catalog::Automations))
				.then(|| "automations-catalog".into()),
		)
		.on_escape(move |cx| {
			let _ = escape.update(cx, |shell, cx| shell.escape_overlay(cx));
		});
		Some(
			div()
				.absolute()
				.inset_0()
				.flex()
				.items_center()
				.justify_center()
				.child(
					div()
						.id("workspace-overlay-backdrop")
						.absolute()
						.inset_0()
						.occlude()
						.bg(ui_theme::workspace_overlay_scrim())
						.on_mouse_down(
							MouseButton::Left,
							cx.listener(|shell, _, _, cx| {
								cx.stop_propagation();
								shell.close_overlay(cx);
							}),
						),
				)
				.child(div().w(width).h(height).occlude().child(surface))
				.into_any_element(),
		)
	}

	/// Tab traversal is window-wide in GPUI. Inline dialogs share that window
	/// with the workspace, so wrap at the dialog's own first and last tab stops.
	fn focus_overlay_tab(&self, forward: bool, window: &mut Window, cx: &mut Context<Self>) {
		let mut first_outside = None;
		loop {
			if forward {
				window.focus_next(cx);
			} else {
				window.focus_prev(cx);
			}
			let focused = window.focused(cx);
			if self.overlay_focus.contains_focused(window, cx) {
				return;
			}
			if focused == first_outside {
				window.focus(&self.overlay_focus, cx);
				return;
			}
			if first_outside.is_none() {
				first_outside = focused;
			}
		}
	}

	fn overlay_content(
		&mut self,
		overlay: WorkspaceOverlay,
		size: gpui::Size<Pixels>,
		window: &mut Window,
		cx: &mut Context<Self>,
	) -> AnyElement {
		// A control can disappear when a narrow catalog changes from its list to the detail view.
		// Keep keyboard input in the dialog when that removes its focused element.
		cx.defer_in(window, move |shell, window, cx| {
			if shell.overlay == Some(overlay) && !shell.overlay_focus.contains_focused(window, cx) {
				window.focus(&shell.overlay_focus, cx);
			}
		});
		let content = match overlay {
			WorkspaceOverlay::Settings => self.render_settings_content(window, cx),
			WorkspaceOverlay::Report => self.agent.update(cx, |agent, cx| agent.render_report(cx)),
			WorkspaceOverlay::Catalog(catalog) =>
				self.agent.update(cx, |agent, cx| agent.render_catalog(catalog, size.width, cx)),
		};
		div()
			.id("workspace-overlay-panel")
			.debug_selector(|| "workspace-overlay-panel".into())
			.role(Role::Dialog)
			.aria_label(overlay.title())
			.aria_description("Press Escape to dismiss.")
			.key_context("WorkspaceOverlay")
			.track_focus(&self.overlay_focus)
			.tab_group()
			.relative()
			.w_full()
			.h(size.height)
			.flex()
			.flex_col()
			.overflow_hidden()
			.rounded(px(18.))
			.text_color(ui_theme::rgb(ui_theme::TEXT))
			.child(super::navigation::mouse_navigation(cx.weak_entity(), Self::navigate_history))
			.on_action(cx.listener(|shell, _: &CloseWindow, _, cx| {
				shell.close_overlay(cx);
				cx.stop_propagation();
			}))
			.on_action(cx.listener(|shell, _: &DismissStatus, _, cx| {
				shell.escape_overlay(cx);
				cx.stop_propagation();
			}))
			.on_key_down(cx.listener(|shell, event: &KeyDownEvent, _, cx| {
				if event.keystroke.key == "escape"
					&& event.keystroke.modifiers == Modifiers::default()
				{
					shell.escape_overlay(cx);
					cx.stop_propagation();
				}
			}))
			.on_action(cx.listener(|shell, _: &FocusNext, window, cx| {
				shell.focus_overlay_tab(true, window, cx);
				cx.stop_propagation();
			}))
			.on_action(cx.listener(|shell, _: &FocusPrevious, window, cx| {
				shell.focus_overlay_tab(false, window, cx);
				cx.stop_propagation();
			}))
			.on_action(cx.listener(|shell, _: &ActivateSettings, _, cx| {
				shell.open_settings(Destination::Settings, cx);
				cx.stop_propagation();
			}))
			.on_action(cx.listener(|shell, _: &NavigateBack, window, cx| {
				shell.navigate_history(false, window, cx);
				cx.stop_propagation();
			}))
			.on_action(cx.listener(|shell, _: &NavigateForward, window, cx| {
				shell.navigate_history(true, window, cx);
				cx.stop_propagation();
			}))
			.child(div().flex_1().min_h_0().min_w_0().flex().child(content))
			.into_any_element()
	}
}
