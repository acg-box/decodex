//! Account and panel feedback share the original click-to-read help control.
use std::cell::Cell;

use gpui::{Anchor, RenderOnce, Rgba};

use crate::{
	shell::menubar_panel::{
		self, AnyElement, App, Bounds, FluentBuilder, InteractiveElement, IntoElement,
		MenuBarPanel, ParentElement, Pixels, Rc, Role, SharedString, StatefulInteractiveElement,
		Styled, WeakEntity, Window,
		controls::Artwork,
		modal::{Crossfade, Layer},
		ui_theme,
	},
	ui_motion::HoverHint as _,
};

pub(super) const NOTICE_ICON: &[u8] = br#"
	<svg xmlns="http://www.w3.org/2000/svg" width="12" height="12" viewBox="0 0 12 12">
		<circle cx="6" cy="6" r="4.85" fill="none" stroke="black" stroke-width="1.15"/>
		<path d="M6 3.35v3.1" fill="none" stroke="black" stroke-width="1.1" stroke-linecap="round"/>
		<circle cx="6" cy="8.25" r=".64"/>
	</svg>"#;

#[derive(Clone, PartialEq)]
pub(super) struct Notice {
	id: SharedString,
	message: String,
	color: Rgba,
	trigger: Rc<Cell<Bounds<Pixels>>>,
}
impl Notice {
	fn popup(&self, opacity: f32, live: bool, panel: WeakEntity<MenuBarPanel>) -> AnyElement {
		let trigger = self.trigger.get();
		let detail = gpui::div()
			.id("menu-notice-detail")
			.debug_selector(|| "menu-notice-detail".into())
			.opacity(opacity)
			.role(Role::Note)
			.aria_label(self.message.clone())
			.w(gpui::px(240.))
			.p(gpui::px(12.))
			.rounded(gpui::px(10.))
			.shadow_lg()
			.bg(ui_theme::popover_surface())
			.text_color(self.color)
			.when(live, |d| d.occlude())
			.when(live, |d| {
				d.on_mouse_down_out(move |e, _, cx| {
					if !trigger.contains(&e.position) {
						let _ = panel.update(cx, |p, cx| {
							p.notice = None;

							cx.notify();
						});
					}
				})
			})
			.child(menubar_panel::label(self.message.clone(), 12.));

		gpui::deferred(
			gpui::anchored()
				.anchor(Anchor::TopRight)
				.position(gpui::point(
					trigger.right(),
					trigger.bottom() + gpui::px(3. - (1. - opacity) * 2.),
				))
				.snap_to_window_with_margin(gpui::px(6.))
				.child(Layer::underlay(self.id.clone(), !live, detail)),
		)
		.with_priority(if live { 4 } else { 3 })
		.into_any_element()
	}
}

#[derive(Default)]
pub(super) struct Presentation {
	layers: Crossfade<Notice>,
}
impl Presentation {
	pub(super) fn frame(
		&mut self,
		notice: Option<&Notice>,
		panel: WeakEntity<MenuBarPanel>,
		window: &Window,
		cx: &mut App,
	) -> Vec<AnyElement> {
		self.layers
			.frame(notice, false, window, cx)
			.into_iter()
			.map(|(detail, opacity, live)| detail.popup(opacity, live, panel.clone()))
			.collect()
	}
}

#[derive(IntoElement)]
struct NoticeButton {
	id: SharedString,
	message: String,
	color: Rgba,
	panel: WeakEntity<MenuBarPanel>,
}
impl RenderOnce for NoticeButton {
	fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
		let Self { id, message, color, panel } = self;
		let expanded = panel
			.upgrade()
			.is_some_and(|owner| owner.read(cx).notice.as_ref().is_some_and(|n| n.id == id));
		let anchor = window
			.use_keyed_state((id.clone(), 0_usize), cx, |_, _| {
				Rc::new(Cell::new(Bounds::default()))
			})
			.read(cx)
			.clone();
		let measure = anchor.clone();
		let title = message.clone();
		let hint = message.clone();
		let selector = id.to_string();
		let button = gpui::div()
			.id(id.clone())
			.debug_selector(move || selector.clone())
			.relative()
			.flex_none()
			.size(gpui::px(20.))
			.rounded(gpui::px(5.))
			.flex()
			.items_center()
			.justify_center()
			.child(
				gpui::canvas(move |b, _, _| measure.set(b), |_, _, _, _| {}).absolute().inset_0(),
			);
		let keyboard = panel.clone();
		let mut control = menubar_panel::accessible(button, title, true, move |_, cx| {
			let _ = panel.update(cx, |p, cx| {
				p.notice = if p.notice.as_ref().is_some_and(|n| n.id == id) {
					None
				} else {
					Some(Notice {
						id: id.clone(),
						message: message.clone(),
						color,
						trigger: anchor.clone(),
					})
				};

				cx.notify();
			});
		})
		.aria_expanded(expanded)
		.when(expanded, |b| {
			b.on_key_down(move |e, _, cx| {
				if e.keystroke.key == "escape" {
					cx.stop_propagation();

					let _ = keyboard.update(cx, |p, cx| {
						p.notice = None;

						cx.notify();
					});
				}
			})
		})
		.when(!expanded, |b| b.hover_hint(hint));

		control.artwork = Some(Artwork::Notice(color));

		control
	}
}

pub(super) fn button(
	id: SharedString,
	message: String,
	color: Rgba,
	panel: WeakEntity<MenuBarPanel>,
) -> impl IntoElement {
	NoticeButton { id, message, color, panel }
}

#[cfg(test)]
mod tests {
	use std::time::Duration;

	use crate::{
		client_lifecycle::ConnectionView,
		shell::menubar_panel::{Shell, notice::MenuBarPanel},
		ui_frame,
	};

	#[gpui::test]
	fn feedback_keeps_its_target_and_fades_out_after_dismissal(cx: &mut gpui::TestAppContext) {
		let (shell, _) = cx.add_window_view(|w, cx| Shell::new(w, cx, ConnectionView::Stopped));
		let (panel, window) = cx.add_window_view(|_, cx| MenuBarPanel::new(shell.downgrade(), cx));

		shell.update(window, |s, cx| {
			s.menu_accounts.visible = true;
			s.account_status = Some("Accounts unavailable.".into());

			cx.notify();
		});

		window.update(ui_frame::draw_current_frame);

		let bounds = window.debug_bounds("menu-global-notice").unwrap();

		window.simulate_mouse_move(bounds.center(), None, Default::default());
		window.simulate_mouse_down(bounds.center(), gpui::MouseButton::Left, Default::default());
		window.executor().advance_clock(Duration::from_millis(90));
		window.update(ui_frame::draw_frame);

		assert_eq!(window.debug_bounds("menu-global-notice"), Some(bounds));

		window.simulate_mouse_up(bounds.center(), gpui::MouseButton::Left, Default::default());
		window.update(ui_frame::draw_current_frame);

		assert!(panel.read_with(window, |p, _| p.notice.is_some()));

		window.executor().advance_clock(Duration::from_millis(170));
		window.update(ui_frame::draw_frame);

		assert!(window.debug_bounds("menu-notice-detail").is_some());

		window.simulate_click(bounds.center(), Default::default());
		window.update(ui_frame::draw_current_frame);

		assert!(panel.read_with(window, |p, _| p.notice.is_none()));

		window.executor().advance_clock(Duration::from_millis(60));
		window.update(ui_frame::draw_frame);

		assert!(window.debug_bounds("menu-notice-detail").is_some());

		window.executor().advance_clock(Duration::from_millis(110));
		window.update(ui_frame::draw_frame);

		assert!(window.debug_bounds("menu-notice-detail").is_none());
	}
}
