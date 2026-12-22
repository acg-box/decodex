//! Account and panel feedback share the original click-to-read help control.
use std::cell::Cell;

use gpui::{Anchor, RenderOnce};

use crate::{
	shell::{
		self, Shell, account_feedback,
		menubar_panel::{
			self, AnyElement, App, Bounds, FluentBuilder, InteractiveElement, IntoElement,
			MenuBarPanel, MenuColors, ParentElement, Pixels, Rc, Role, SharedString,
			StatefulInteractiveElement, Styled, WeakEntity, Window,
			controls::Artwork,
			modal::{Crossfade, Layer},
			rows::Rows,
		},
	},
	ui_feedback::{Feedback, Tone},
	ui_motion::HoverHint as _,
};
use decodex_protocol::{AccountDto, EntityId};

#[derive(Clone, PartialEq)]
pub(super) struct Notice {
	id: SharedString,
	message: String,
	account: Option<EntityId>,
	trigger: Rc<Cell<Bounds<Pixels>>>,
}
impl Notice {
	pub(super) fn current(&self, shell: &Shell, rows: &Rows) -> bool {
		let account = if let Some(id) = &self.account {
			let Some(account) = shell.accounts.accounts.iter().find(|a| &a.account_id == id) else {
				return false;
			};

			Some((account, rows.is_expanded(id)))
		} else {
			None
		};

		feedback(shell, account).is_some_and(|f| f.message == self.message)
	}

	fn popup(
		&self,
		opacity: f32,
		live: bool,
		colors: MenuColors,
		panel: WeakEntity<MenuBarPanel>,
	) -> AnyElement {
		let trigger = self.trigger.get();
		let detail = gpui::div()
			.id("menu-notice-detail")
			.debug_selector(|| "menu-notice-detail".into())
			.opacity(opacity)
			.role(Role::Note)
			.aria_label(self.message.clone())
			.max_w(gpui::px(232.))
			.px(gpui::px(8.))
			.py(gpui::px(6.))
			.rounded(gpui::px(8.))
			.border_1()
			.border_color(colors.primary.opacity(0.12))
			.shadow_md()
			.bg(colors.dialog)
			.text_color(colors.primary)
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
			.child(menubar_panel::label(self.message.clone(), 11.));

		gpui::deferred(
			gpui::anchored()
				.anchor(Anchor::TopRight)
				.attach(trigger, Anchor::BottomRight)
				.offset(gpui::point(gpui::px(0.), gpui::px(1. + 2. * opacity)))
				.snap_to_window_with_margin(gpui::px(14.))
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
		colors: MenuColors,
		panel: WeakEntity<MenuBarPanel>,
		window: &Window,
		cx: &mut App,
	) -> Vec<AnyElement> {
		self.layers
			.frame(notice, false, window, cx)
			.into_iter()
			.map(|(detail, opacity, live)| detail.popup(opacity, live, colors, panel.clone()))
			.collect()
	}
}

#[derive(IntoElement)]
struct NoticeButton {
	id: SharedString,
	account: Option<EntityId>,
	message: String,
	artwork: Artwork,
	panel: WeakEntity<MenuBarPanel>,
}
impl RenderOnce for NoticeButton {
	fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
		let Self { id, account, message, artwork, panel } = self;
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
						account: account.clone(),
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
		.when(!expanded, |b| b.status_hint(hint));

		control.artwork = Some(artwork);

		control
	}
}

pub(super) fn button(
	shell: &Shell,
	target: Option<(&AccountDto, bool)>,
	colors: MenuColors,
	panel: WeakEntity<MenuBarPanel>,
) -> Option<impl IntoElement + use<>> {
	let feedback = feedback(shell, target)?;
	let account = target.map(|(account, _)| account);
	let id = account.map_or_else(
		|| "menu-global-notice".into(),
		|a| SharedString::from(format!("menu-account-notice-{}", a.account_id.as_str())),
	);
	let artwork = match feedback.tone {
		Tone::Error => Artwork::Notice(Tone::Warning, colors.critical),
		Tone::Warning => Artwork::Notice(Tone::Warning, colors.warning),
		tone => Artwork::Notice(tone, colors.accent()),
	};

	Some(NoticeButton {
		id,
		account: account.map(|a| a.account_id.clone()),
		message: feedback.message,
		artwork,
		panel,
	})
}

fn feedback(shell: &Shell, target: Option<(&AccountDto, bool)>) -> Option<Feedback> {
	if let Some((account, expanded)) = target {
		return (shell.account_status_target.as_ref() == Some(&account.account_id))
			.then(|| shell::account_operation_feedback(shell))
			.flatten()
			.or_else(|| shell::deferred_codex_switch_feedback(shell, account))
			.or_else(|| account_feedback::for_account(shell, account))
			.or_else(|| {
				if expanded {
					None
				} else {
					shell.reset_cards.summary_feedback(&account.account_id)
				}
			});
	}

	shell
		.account_status_target
		.as_ref()
		.is_none_or(|id| !shell.accounts.accounts.iter().any(|a| &a.account_id == id))
		.then(|| shell::account_operation_feedback(shell))
		.flatten()
		.filter(|f| f.tone != Tone::Success)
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
	fn an_open_notice_disappears_when_the_account_recovers(cx: &mut gpui::TestAppContext) {
		let (shell, _) = cx.add_window_view(|w, cx| Shell::new(w, cx, ConnectionView::Stopped));
		let (panel, w) = cx.add_window_view(|_, cx| MenuBarPanel::new(shell.downgrade(), cx));

		shell.update(w, |s, cx| {
			s.visual_accounts_and_health();

			s.menu_accounts.visible = true;
			s.account_status_target = Some(s.accounts.accounts[0].account_id.clone());
			s.account_status = Some("Could not switch accounts.".into());

			cx.notify();
		});

		w.update(ui_frame::draw_current_frame);

		let trigger = "menu-account-notice-70000000-0000-4000-8000-000000000001";
		let bounds = w.debug_bounds(trigger).unwrap();

		w.simulate_click(bounds.center(), Default::default());
		w.update(ui_frame::draw_current_frame);

		assert!(panel.read_with(w, |p, _| p.notice.is_some()));

		shell.update(w, |s, cx| {
			s.account_status = None;

			cx.notify();
		});

		w.update(ui_frame::draw_current_frame);
		w.executor().advance_clock(Duration::from_millis(200));
		w.update(ui_frame::draw_frame);

		assert!(panel.read_with(w, |p, _| p.notice.is_none()));
		assert!(w.debug_bounds(trigger).is_none());
		assert!(w.debug_bounds("menu-notice-detail").is_none());
	}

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

		let detail = window.debug_bounds("menu-notice-detail").unwrap();

		assert!(detail.size.width < gpui::px(232.), "a short message uses its natural width");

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
