//! The status item and this panel share the desktop application's GPUI event loop.
#[path = "menubar_panel/account.rs"] mod account;
#[path = "menubar_panel/controls.rs"] mod controls;
#[path = "menubar_panel/metrics.rs"] mod metrics;
#[path = "menubar_panel/modal.rs"] mod modal;
#[path = "menubar_panel/notice.rs"] mod notice;
#[path = "menubar_panel/overview.rs"] mod overview;
#[path = "menubar_panel/rows.rs"] mod rows;
#[path = "menubar_panel/rows_disclosure.rs"] mod rows_disclosure;
#[path = "menubar_panel/usage_chart.rs"] mod usage_chart;

pub(super) use rows::menu_value;

use std::{
	array,
	cell::{Cell, RefCell},
	env, fs,
	rc::Rc,
	sync::LazyLock,
};

use base64::{Engine as _, engine::general_purpose::STANDARD};
use gpui::{
	AnyElement, App, Bounds, Context, Div, FocusHandle, FontWeight, KeyDownEvent, Pixels, Render,
	Role, ScrollHandle, SharedString, Size, Stateful, Subscription, WeakEntity, Window,
	prelude::{
		FluentBuilder, InteractiveElement, IntoElement, ParentElement, StatefulInteractiveElement,
		Styled,
	},
};
#[cfg(all(target_os = "macos", not(test)))]
use objc2_app_kit::{NSAppearanceCustomization as _, NSView};
#[cfg(all(target_os = "macos", not(test)))] use objc2_app_kit::{NSColor, NSColorSpace};
#[cfg(all(target_os = "macos", not(test)))]
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use ui_theme::appearance::Theme;

use crate::{
	accounts::AccountsLoadState,
	client_lifecycle::ConnectionView,
	shell::{Destination, FocusNext, FocusPrevious, Shell, workspace_symbols},
	ui_loading,
	ui_motion::{self, HoverHint as _},
	ui_theme::{
		self, ColorTheme, ERROR, TEXT, TEXT_MUTED, WARNING,
		material::{GlassScope, GlassStyle, Material, Surface},
		typography,
	},
};
use account::QuotaDates;
use decodex_protocol::{AccountDto, AccountLoginMethod, EntityId};
use modal::{DialogFrame, Stages};
use notice::Notice;
use overview::Cache;
use rows::{ListLayout, Rows};

type LayoutCallback = Rc<dyn Fn(&Window, &MenuLayout)>;

type DismissCallback = Rc<dyn Fn(&mut App)>;

const WIDTH: f32 = 288.;
const CONTENT_INSET: f32 = 10.;
const SCREEN_MARGIN: f32 = 44.;
#[cfg(any(target_os = "macos", test))]
const FIRST_MENU_OPEN_WAIT: std::time::Duration = std::time::Duration::from_millis(350);

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum EmptyAccounts {
	Loading,
	Empty,
	Unavailable,
}

#[derive(Clone, PartialEq)]
enum Login {
	Choose(Option<Rc<AccountDto>>),
	Active,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct MenuCard {
	pub(crate) bounds: Bounds<Pixels>,
	pub(crate) clip: Bounds<Pixels>,
	pub(crate) radius: f32,
	pub(crate) modal: bool,
	pub(crate) opacity: f32,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct MenuLayout {
	pub(crate) size: Size<Pixels>,
	pub(crate) disclosure_height: Option<Pixels>,
	pub(crate) cards: Vec<MenuCard>,
	pub(crate) material: Material,
	pub(crate) glass_style: GlassStyle,
}
impl MenuLayout {
	/// Accommodate both ends of a disclosure in one native window and Metal drawable.
	pub(crate) fn window_size(&self, previous: Option<Size<Pixels>>) -> Size<Pixels> {
		let mut size = self.size;

		if let Some(target) = self.disclosure_height {
			size.height = size.height.max(target).max(previous.unwrap_or(size).height);
		}

		size
	}
}

pub(crate) struct MenuBarPanel {
	shell: WeakEntity<Shell>,
	_observer: Option<Subscription>,
	layout: Option<LayoutCallback>,
	dismiss: Option<DismissCallback>,
	available_height: f32,
	colors: MenuColors,
	quota_dates: QuotaDates,
	overview: Cache,
	overview_at_open: Option<bool>,
	appearance: Option<Subscription>,
	scroll: ScrollHandle,
	rows: Rows,
	login: Option<Login>,
	dialog_motion: modal::Presentation,
	notice_motion: notice::Presentation,
	notice: Option<Notice>,
	root_focus: Option<FocusHandle>,
	login_focus: [FocusHandle; 3],
}
impl MenuBarPanel {
	pub(crate) fn new(shell: WeakEntity<Shell>, cx: &mut Context<Self>) -> Self {
		let observer = shell.upgrade().map(|shell| {
			cx.observe(&shell, |panel: &mut Self, shell, cx| {
				let shell = shell.read(cx);

				if shell.menu_accounts.visible {
					if panel
						.notice
						.as_ref()
						.is_some_and(|notice| !notice.current(shell, &panel.rows))
					{
						panel.notice = None;
					}

					panel.rows.invalidate();
					cx.notify();
				}
			})
		});

		Self {
			shell,
			_observer: observer,
			layout: None,
			dismiss: None,
			available_height: 720.,
			colors: MenuColors::fallback(),
			quota_dates: Default::default(),
			overview: Default::default(),
			overview_at_open: None,
			appearance: None,
			scroll: ScrollHandle::new(),
			rows: Default::default(),
			login: None,
			dialog_motion: Default::default(),
			notice_motion: Default::default(),
			notice: None,
			root_focus: None,
			login_focus: array::from_fn(|_| cx.focus_handle()),
		}
	}

	pub(crate) fn with_layout(mut self, callback: LayoutCallback) -> Self {
		self.layout = Some(callback);

		self
	}

	pub(crate) fn with_dismiss(mut self, callback: DismissCallback) -> Self {
		self.dismiss = Some(callback);

		self
	}

	pub(crate) fn did_close(&mut self) {
		self.overview_at_open = None;

		self.rows.reset();
		self.reset_modal();

		self.root_focus = None;
	}

	fn toggle_account(&mut self, account: &EntityId, cx: &mut Context<Self>) {
		self.notice = None;

		if self.rows.is_expanded(account) {
			let _ = self.shell.update(cx, |s, sx| {
				if s.reset_cards.cancel_confirmation_for(account) {
					sx.notify();
				}
			});
		}

		self.rows.toggle(account, cx.background_executor().now());
		cx.notify();
	}

	// Tab can move focus off the card or notice before the user presses Escape.
	fn escape_feedback(&mut self, e: &KeyDownEvent, _: &mut Window, cx: &mut Context<Self>) {
		if e.keystroke.key != "escape" || e.keystroke.modifiers.modified() || e.is_held {
			return;
		}
		if self.notice.take().is_some() {
			cx.stop_propagation();
			cx.notify();

			return;
		}

		let _ = self.shell.update(cx, |shell, cx| {
			if shell.reset_cards.cancel_confirmation() {
				cx.stop_propagation();
				cx.notify();
			}
		});
	}

	pub(crate) fn set_available_height(&mut self, height: f32, cx: &mut Context<Self>) {
		self.quota_dates = Default::default();
		self.appearance = None;

		self.rows.invalidate();

		let height = (height - SCREEN_MARGIN).max(0.);

		if self.available_height != height {
			self.available_height = height;

			cx.notify();
		}
	}

	fn reset_modal(&mut self) {
		self.login = None;
		self.dialog_motion = Default::default();
		self.notice = None;
		self.notice_motion = Default::default();
	}

	fn choose_login(&mut self, account: Option<AccountDto>, cx: &mut Context<Self>) {
		self.notice = None;
		self.login = Some(Login::Choose(account.map(Rc::new)));

		cx.notify();
	}

	fn dismiss_dialog(&mut self, cx: &mut Context<Self>) {
		let busy = self.shell.upgrade().is_some_and(|s| s.read(cx).account_login_task.is_some());

		if busy {
			let _ = self.shell.update(cx, |s, sx| s.cancel_account_login(sx));
		} else {
			self.login = None;
		}

		cx.notify();
	}

	fn header(&mut self, shell: &Shell, panel_entity: WeakEntity<Self>, cache: bool) -> Div {
		let visible = shell.menu_email_visible();
		let privacy = if visible { "Hide email addresses" } else { "Show email addresses" };
		let shell_ref = self.shell.clone();
		let privacy_button = action(
			"menu-email",
			privacy,
			true,
			icon(
				if visible {
					workspace_symbols::Symbol::Eye
				} else {
					workspace_symbols::Symbol::EyeSlash
				},
				19.,
			),
			move |_, cx| {
				let _ = shell_ref.update(cx, |s, sx| s.toggle_menu_email(sx));
			},
		)
		.debug_selector(|| "menu-email".into());
		let panel = panel_entity.clone();
		let add = action(
			"menu-add",
			"Add account",
			shell.account_login.is_some() && shell.account_login_task.is_none(),
			icon(workspace_symbols::Symbol::Plus, 14.5),
			move |_, cx| {
				let _ = panel.update(cx, |panel, cx| panel.choose_login(None, cx));
			},
		)
		.debug_selector(|| "menu-add".into());
		let header = column().debug_selector(|| "menu-overview-header".into());
		let header = header.px(gpui::px(CONTENT_INSET)).py(gpui::px(8.)).child(
			gpui::div()
				.min_h(gpui::px(24.))
				.flex()
				.items_center()
				.gap(gpui::px(6.))
				.child(
					gpui::svg()
						.data(logo().as_bytes())
						.size(gpui::px(17.))
						.text_color(self.colors.accent()),
				)
				.child(
					gpui::div()
						.flex_1()
						.font_weight(FontWeight::SEMIBOLD)
						.text_size(typography::text_size(14.2))
						.child("Decodex"),
				)
				.children(notice::button(shell, None, self.colors, panel_entity))
				.child(
					ui_theme::inline_action_group()
						.text_color(self.colors.accent())
						.child(privacy_button)
						.child(add),
				),
		);
		let summary = self.overview.summary(shell, self.colors, cache);

		// If startup data is late, show it on the next opening without moving the
		// account rows under the pointer in an already open menu.
		if shell.menu_accounts.visible && !*self.overview_at_open.get_or_insert(summary.is_some()) {
			return header;
		}

		header.children(summary.map(|summary| column().pt(gpui::px(6.)).child(summary)))
	}

	fn empty(&self, shell: &Shell) -> Div {
		let state = empty_accounts(shell.accounts.load, shell.connection);
		let colors = self.colors;
		let content = column()
			.debug_selector(|| "menu-account-state".into())
			.items_center()
			.px(gpui::px(CONTENT_INSET))
			.py(gpui::px(8.))
			.text_center();

		if state == EmptyAccounts::Loading {
			return content.child(ui_loading::loading("Loading accounts…"));
		}

		let body = |title: &'static str| {
			content.child(
				label(title, 12.)
					.debug_selector(|| "menu-account-state-title".into())
					.text_color(colors.primary.opacity(0.78)),
			)
		};

		if state == EmptyAccounts::Empty {
			return body("No accounts yet");
		}
		if matches!(shell.connection, ConnectionView::Online { .. }) {
			let shell_ref = self.shell.clone();

			body("Couldn’t load accounts").child(empty_action(
				"menu-retry",
				"Reload accounts",
				colors,
				move |_, cx| {
					let _ = shell_ref.update(cx, |s, sx| {
						s.accounts_controller.refresh();
						s.synchronize_accounts();
						sx.notify();
					});
				},
			))
		} else {
			let dismiss = self.dismiss.clone();

			body("Accounts unavailable").child(empty_action(
				"menu-diagnostics",
				"Open Diagnostics",
				colors,
				move |_, cx| {
					let dismiss = dismiss.clone();

					cx.defer(move |cx| {
						if let Some(main) =
							cx.windows().into_iter().find_map(|w| w.downcast::<Shell>())
						{
							if let Some(dismiss) = dismiss {
								dismiss(cx);
							}

							let _ = main.update(cx, |s, window, sx| {
								s.open_settings(Destination::Health, sx);
								window.activate_window();
							});
						}
					});
				},
			))
		}
	}

	fn login_methods(
		&self,
		account: Option<Rc<AccountDto>>,
		live: bool,
		panel_entity: WeakEntity<Self>,
	) -> Div {
		let mut buttons = gpui::div().flex().gap(gpui::px(6.));

		for (id, title, method) in [
			("menu-login-browser", "Browser", AccountLoginMethod::BrowserRedirect),
			("menu-login-code", "Device code", AccountLoginMethod::DeviceCode),
		] {
			let panel = panel_entity.clone();
			let target = account.clone();
			let button = gpui::div()
				.id(id)
				.when(live, |b| {
					b.track_focus(
						&self.login_focus
							[if method == AccountLoginMethod::BrowserRedirect { 1 } else { 2 }],
					)
				})
				.flex_1()
				.rounded(gpui::px(5.))
				.py(gpui::px(4.))
				.text_center()
				.text_size(typography::text_size(11.))
				.when(method == AccountLoginMethod::BrowserRedirect, |b| {
					b.bg(self.colors.accent())
						.text_color(self.colors.detail_colors().on_usage_chart_ink())
				})
				.when(method == AccountLoginMethod::DeviceCode, |b| {
					b.bg(self.colors.secondary.opacity(0.16))
				})
				.child(title);

			buttons = buttons.child(
				accessible(button, title, live, move |_, cx| {
					let _ = panel.update(cx, |p, cx| {
						let _ = p.shell.update(cx, |s, sx| {
							if let Some(a) = &target {
								if s.account_login_task.is_none() {
									s.account_login_target = Some(a.account_id.clone());
								}

								s.start_account_login(
									super::account_login_start(
										method,
										Some((
											a.account_id.clone(),
											a.account_revision,
											super::account_login_recovery_operation_id(a),
										)),
									),
									sx,
								);
							} else {
								s.start_account_enrollment(method, sx);
							}
						});

						p.login = Some(Login::Active);

						cx.notify();
					});
				})
				.when(!live, |b| b.opacity(1.)),
			);
		}

		buttons
	}

	fn login_links(&self, live: bool) -> Div {
		let mut buttons = ui_theme::inline_action_group().w_full();

		for (id, title, copy) in [
			("menu-copy-login", "Copy link", true),
			("menu-open-login", "Open sign-in page", false),
		] {
			let target = self.shell.clone();

			buttons = buttons.child(
				accessible(
					gpui::div()
						.id(id)
						.when(live, |b| b.track_focus(&self.login_focus[if copy { 1 } else { 2 }]))
						.flex_1()
						.py(gpui::px(3.))
						.text_center()
						.text_size(typography::text_size(11.))
						.text_color(self.colors.accent())
						.child(title),
					title,
					live,
					move |_, cx| {
						let _ = target.update(cx, |s, sx| {
							if copy {
								s.copy_account_login_value(sx)
							} else {
								s.open_account_login_url(sx)
							}
						});
					},
				)
				.when(!live, |b| b.opacity(1.))
				.link(self.colors.accent()),
			);
		}

		buttons
	}

	fn login_overlay(
		&self,
		frame: DialogFrame,
		actions: usize,
		panel: WeakEntity<Self>,
		cards: &Rc<RefCell<Vec<MenuCard>>>,
	) -> modal::Layer {
		let (visible, layers) = frame;
		let focus = self.login_focus[..actions].to_vec();
		let keyboard = panel.clone();
		let width = gpui::px(244. * (0.98 + 0.02 * visible));
		let stages = Stages {
			width,
			layers: layers
				.into_iter()
				.enumerate()
				.map(|(i, (view, opacity, live))| {
					let content = self
						.login_dialog(view, live, panel.clone())
						.w_full()
						.relative()
						.left(gpui::px((1. - opacity) * 1.65))
						.opacity(opacity)
						.when(!live, |d| d.child(gpui::div().absolute().inset_0().occlude()));
					let layer = modal::Layer::underlay(
						if live {
							"menu-dialog-actions".into()
						} else {
							gpui::ElementId::from(("menu-outgoing-stage", i))
						},
						!live,
						content,
					);

					(opacity, layer.into_any_element())
				})
				.collect(),
		};
		let mut overlay = gpui::div()
			.id("menu-sign-in-dialog")
			.on_key_down(move |e: &KeyDownEvent, w, cx| match e.keystroke.key.as_str() {
				"escape" => {
					cx.stop_propagation();

					if !e.is_held && !focus.is_empty() {
						let _ = keyboard.update(cx, |p, cx| p.dismiss_dialog(cx));
					}
				},
				"tab" => {
					cx.stop_propagation();

					if !focus.is_empty() {
						let index = focus.iter().position(|f| f.is_focused(w)).unwrap_or(0);
						let next = if e.keystroke.modifiers.shift {
							(index + focus.len() - 1) % focus.len()
						} else {
							(index + 1) % focus.len()
						};

						w.focus(&focus[next], cx);
					}
				},
				_ => {},
			})
			.col_start(1)
			.row_start(1)
			.p(gpui::px(6.))
			.flex()
			.items_center()
			.justify_center()
			.occlude()
			.child(gpui::div().w(width).opacity(visible).child(card_with_opacity(
				cards,
				16.,
				true,
				visible,
				gpui::div().rounded(gpui::px(16.)).bg(self.colors.dialog).child(stages),
			)));

		if let Some(trap) = &self.dialog_motion.trap {
			overlay = overlay.track_focus(trap).tab_stop(false);
		}

		modal::Layer::dialog(overlay)
	}

	fn panel_focus(&mut self, window: &mut Window, cx: &mut Context<Self>) -> FocusHandle {
		// Key events with no focused GPUI element stop at the window dispatch
		// root. Give each opening a starting point outside the tab order.
		let root_focus = self
			.root_focus
			.get_or_insert_with(|| {
				let focus = cx.focus_handle().tab_stop(false);

				window.focus(&focus, cx);

				focus
			})
			.clone();

		if window.focused(cx).is_none() {
			window.focus(&root_focus, cx);
		}

		root_focus
	}

	fn login_dialog(&self, view: modal::View, live: bool, panel_entity: WeakEntity<Self>) -> Div {
		let title = if view.identity.is_some() { "Sign in again" } else { "Add account" };
		let stop = panel_entity.clone();
		let close = action(
			"menu-dismiss-login",
			if view.busy { "Cancel sign-in" } else { "Close sign-in" },
			live,
			icon(workspace_symbols::Symbol::Close, 11.),
			move |_, cx| {
				let _ = stop.update(cx, |p, cx| p.dismiss_dialog(cx));
			},
		)
		.when(live, |b| b.track_focus(&self.login_focus[0]))
		.when(!live, |b| b.opacity(1.));
		let mut body = column().p(gpui::px(12.)).gap(gpui::px(8.)).child(
			gpui::div()
				.flex()
				.items_center()
				.gap(gpui::px(4.))
				.child(label(title, 12.5).font_weight(FontWeight::SEMIBOLD))
				.children(
					view.identity.map(|name| self.colors.muted(name, 9.5).min_w_0().truncate()),
				)
				.child(gpui::div().flex_1())
				.child(if view.installing || view.cancelling {
					ui_loading::progress(if view.installing {
						"Installing account"
					} else {
						"Cancelling sign-in"
					})
					.into_any_element()
				} else {
					close.into_any_element()
				}),
		);

		if let Login::Choose(account) = view.stage {
			return body.child(self.login_methods(account, live, panel_entity));
		}
		if let Some(f) = view.feedback {
			body = body.child(label(f.message, 11.).text_color(ui_theme::rgb(f.tone.color())));
		}

		if view.cancelling || view.installing {
			return body;
		}

		if let Some(code) = view.code {
			let shell = self.shell.clone();
			let hint = "Copy the code and open the sign-in page";
			let color = self.colors.accent();

			return body.child(
				accessible(
					gpui::div()
						.id("menu-device-code")
						.when(live, |b| b.track_focus(&self.login_focus[1]))
						.w_full()
						.min_h(gpui::px(56.))
						.flex()
						.items_center()
						.justify_center()
						.rounded(gpui::px(9.))
						.bg(color.opacity(0.12))
						.border_1()
						.border_color(color.opacity(0.42))
						.child(
							label(code.clone(), 20.)
								.font_weight(FontWeight::SEMIBOLD)
								.font_family(typography::code_family())
								.text_size(typography::code_size(20.))
								.line_height(typography::code_size(25.)),
						),
					format!("One-time sign-in code {code}"),
					live,
					move |_, cx| {
						let _ = shell.update(cx, |s, sx| {
							s.copy_account_login_value(sx);
							s.open_account_login_url(sx);
						});
					},
				)
				.when(!live, |b| b.opacity(1.))
				.aria_description(hint)
				.hover_hint(hint),
			);
		}

		if view.link {
			body = body.child(self.login_links(live));
		}

		body
	}

	fn observe_appearance(&mut self, window: &mut Window, cx: &mut Context<Self>) {
		if self.appearance.is_none() {
			self.colors = MenuColors::current(window);
			self.appearance = Some(cx.observe_window_appearance(window, |panel, window, cx| {
				panel.colors = MenuColors::current(window);

				panel.rows.invalidate();
				cx.notify();
			}));
		}
	}

	fn sync_login(&mut self, shell: &Shell) {
		if shell.account_login_task.is_some() {
			self.login = Some(Login::Active);
		} else if matches!(self.login, Some(Login::Active))
			&& shell.account_login_error.is_none()
			&& shell.account_login_status.as_ref().is_some_and(|s| {
				matches!(
					s.state,
					decodex_protocol::AccountLoginState::Completed
						| decodex_protocol::AccountLoginState::Cancelled
				)
			}) {
			self.login = None;
		}
	}
}

impl Render for MenuBarPanel {
	fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
		let Some(entity) = self.shell.upgrade() else { return gpui::div() };
		let root_focus = self.panel_focus(window, cx);

		self.observe_appearance(window, cx);

		let cards = Rc::new(RefCell::new(Vec::new()));
		let extent = Rc::new(DisclosureFrame::default());
		let shell = entity.read(cx);

		self.sync_login(shell);

		let login = self.login.clone().filter(|_| shell.menu_accounts.visible);
		let requested = login.map(|stage| modal::View::read(stage, entity.read(cx)));
		let actions = requested.as_ref().map_or(0, |view| view.actions().0);
		let frame = self.dialog_motion.frame(requested, &self.login_focus, window, cx);
		let shell = entity.read(cx);
		let panel = cx.weak_entity();
		let header = self.header(shell, panel.clone(), frame.is_none());
		let body = column()
			.w(gpui::px(WIDTH))
			.p(gpui::px(6.))
			.gap(gpui::px(8.))
			.max_h(gpui::px(self.available_height))
			.font_family(typography::text_family())
			.text_color(self.colors.primary);
		let body = if shell.accounts.accounts.is_empty() {
			if shell.accounts.load == AccountsLoadState::Ready {
				self.rows.clear();
			} else {
				self.rows.reset();
			}

			body.child(card(&cards, 18., false, header.child(self.empty(shell))))
		} else {
			self.quota_dates.measure(entity.read(cx), window);

			let rows = entity.update(cx, |s, sx| {
				self.rows.list(
					s,
					ListLayout {
						panel: panel.clone(),
						colors: self.colors,
						dates: &self.quota_dates,
						scroll: &self.scroll,
						cards: &cards,
						extent: &extent,
						cache_summaries: frame.is_none(),
					},
					sx,
				)
			});

			body.child(card(&cards, 18., false, header)).child(rows)
		};
		let dim = frame.as_ref().map_or(1., |(visible, _)| 1. - 0.52 * visible);
		let blocked = frame.is_some();
		// Keep the underlying controls at the same element paths while the dialog
		// is open so the opening control can receive keyboard focus again.
		let mut body = gpui::div()
			.grid()
			.grid_cols(1)
			.w(gpui::px(WIDTH))
			.max_h(gpui::px(self.available_height))
			.font_family(typography::text_family())
			.text_color(self.colors.primary)
			.child(modal::Layer::underlay(
				"menu-underlay",
				blocked,
				body.col_start(1).row_start(1).opacity(dim),
			));

		if let Some(frame) = frame {
			body = body.child(self.login_overlay(frame, actions, panel.clone(), &cards));
		}

		let details =
			self.notice_motion.frame(self.notice.as_ref(), self.colors, panel, window, cx);
		let callback = self.layout.clone();
		let material = Surface::MenuBar.material();
		let glass_style = GlassScope::MenuBar.configured();
		let max_height = gpui::px(self.available_height);

		gpui::div()
			.track_focus(&root_focus)
			.when(!blocked, |root| {
				root.on_action(|_: &FocusNext, w, cx| w.focus_next(cx))
					.on_action(|_: &FocusPrevious, w, cx| w.focus_prev(cx))
					.on_key_down(cx.listener(Self::escape_feedback))
			})
			.capture_any_mouse_down(|_, _, _| ui_motion::begin_interaction())
			.capture_key_down(|_, _, _| ui_motion::begin_interaction())
			.on_children_prepainted(move |children, window, _| {
				if let Some(bounds) = children.first() {
					let cards = cards.take();

					if let Some(callback) = &callback {
						let motion = extent.extent.get();
						let disclosure_height = motion.active.then(|| {
							(bounds.size.height + gpui::px(motion.remaining)).ceil().min(max_height)
						});

						callback(
							window,
							&MenuLayout {
								size: bounds.size,
								disclosure_height,
								cards,
								material,
								glass_style,
							},
						);
					}
				}
			})
			.child(body)
			.children(details)
	}
}

/// Additional space required by the unfinished disclosures in this frame.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct DisclosureExtent {
	pub(super) active: bool,
	pub(super) remaining: f32,
}

/// Collect disclosure height during the same layout pass that positions the native cards.
#[derive(Default)]
pub(super) struct DisclosureFrame {
	extent: Cell<DisclosureExtent>,
}

#[derive(Clone, Copy)]
struct MenuColors {
	primary: gpui::Rgba,
	secondary: gpui::Rgba,
	dialog: gpui::Rgba,
	warning: gpui::Rgba,
	critical: gpui::Rgba,
}
impl MenuColors {
	fn detail_colors(self) -> ui_theme::ColorScheme {
		let appearance = if self.primary.r > 0.5 { Theme::Dark } else { Theme::Light };

		ui_theme::ColorScheme::new(appearance, ColorTheme::Decodex)
	}

	fn accent(self) -> gpui::Rgba {
		self.detail_colors().usage_chart_ink()
	}

	fn reset_cards(self) -> super::reset_cards::MenuPalette {
		super::reset_cards::MenuPalette {
			primary: self.primary,
			secondary: self.detail_colors().rgb(TEXT_MUTED),
			date: self.detail_colors().rgb(WARNING),
			accent: self.accent(),
			warning: self.warning,
		}
	}

	fn muted(self, text: impl Into<SharedString>, size: f32) -> Div {
		label(text, size).text_color(self.secondary)
	}

	fn current(window: &Window) -> Self {
		#[cfg(all(target_os = "macos", not(test)))]
		{
			let Ok(handle) = HasWindowHandle::window_handle(window) else {
				return Self::fallback();
			};
			let RawWindowHandle::AppKit(handle) = handle.as_raw() else { return Self::fallback() };
			let view = unsafe { &*handle.ns_view.as_ptr().cast::<NSView>() };
			let colors = Cell::new(Self::fallback());

			view.effectiveAppearance().performAsCurrentDrawingAppearance(&block2::StackBlock::new(
				|| colors.set(Self::drawing_colors()),
			));

			colors.get()
		}
		#[cfg(not(all(target_os = "macos", not(test))))]
		{
			let _ = window;

			Self::fallback()
		}
	}

	#[cfg(all(target_os = "macos", not(test)))]
	fn drawing_colors() -> Self {
		let space = NSColorSpace::sRGBColorSpace();
		let resolved = |color: &NSColor, fallback: gpui::Rgba| {
			color
				.colorUsingColorSpace(&space)
				.map(|c| gpui::Rgba {
					r: c.redComponent() as f32,
					g: c.greenComponent() as f32,
					b: c.blueComponent() as f32,
					a: c.alphaComponent() as f32,
				})
				.unwrap_or(fallback)
		};
		// SwiftUI's hierarchical label styles use the card's vibrant material.
		// GPUI composites foreground text into the transparent Metal surface.
		let primary = gpui::Rgba { a: 1., ..resolved(&NSColor::labelColor(), ui_theme::rgb(TEXT)) };
		let secondary = primary.opacity(if primary.r > 0.5 { 0.54 } else { 0.68 });

		Self {
			primary,
			secondary,
			dialog: resolved(&NSColor::windowBackgroundColor(), ui_theme::popover_surface()),
			warning: resolved(&NSColor::systemOrangeColor(), ui_theme::rgb(WARNING)),
			critical: resolved(&NSColor::systemRedColor(), ui_theme::rgb(ERROR)),
		}
	}

	fn fallback() -> Self {
		Self {
			primary: ui_theme::rgb(TEXT),
			secondary: ui_theme::rgb(TEXT_MUTED),
			dialog: ui_theme::popover_surface(),
			warning: ui_theme::rgb(WARNING),
			critical: ui_theme::rgb(ERROR),
		}
	}
}

/// Let the ordinary roster read fill the hidden first frame before revealing it.
#[cfg(any(target_os = "macos", test))]
pub(crate) fn wait_for_menu_accounts(
	shell: &gpui::Entity<Shell>,
	cx: &mut App,
) -> Option<impl std::future::Future<Output = ()> + use<>> {
	let preparing = |shell: &Shell| {
		// An account-changed event can add a row before the list query completes.
		empty_accounts(shell.accounts.load, shell.connection) == EmptyAccounts::Loading
	};

	if !preparing(shell.read(cx)) {
		return None;
	}

	let (ready, observed) = tokio::sync::oneshot::channel();
	let mut ready = Some(ready);
	let observer = cx.observe(shell, move |shell, cx| {
		if !preparing(shell.read(cx))
			&& let Some(ready) = ready.take()
		{
			let _ = ready.send(());
		}
	});
	let deadline = cx.background_executor().timer(FIRST_MENU_OPEN_WAIT);

	Some(async move {
		let _observer = observer;
		let _ =
			futures_util::future::select(std::pin::pin!(observed), std::pin::pin!(deadline)).await;
	})
}

fn empty_accounts(load: AccountsLoadState, connection: ConnectionView) -> EmptyAccounts {
	match (load, connection) {
		(AccountsLoadState::Ready, _) => EmptyAccounts::Empty,
		(AccountsLoadState::Unavailable | AccountsLoadState::Refused, _) =>
			EmptyAccounts::Unavailable,
		(
			_,
			ConnectionView::Connecting { .. }
			| ConnectionView::OfflineRetrying { .. }
			| ConnectionView::PreparingComponents { failed: false },
		)
		| (
			AccountsLoadState::NeverRequested
			| AccountsLoadState::Loading
			| AccountsLoadState::Offline
			| AccountsLoadState::Stale,
			ConnectionView::Online { .. },
		) => EmptyAccounts::Loading,
		_ => EmptyAccounts::Unavailable,
	}
}

fn card(
	cards: &Rc<RefCell<Vec<MenuCard>>>,
	radius: f32,
	modal: bool,
	content: impl IntoElement,
) -> Div {
	card_with_opacity(cards, radius, modal, 1., content)
}

fn card_with_opacity(
	cards: &Rc<RefCell<Vec<MenuCard>>>,
	radius: f32,
	modal: bool,
	opacity: f32,
	content: impl IntoElement,
) -> Div {
	let cards = cards.clone();

	gpui::div()
		.relative()
		.w_full()
		.flex_none()
		.child(
			gpui::canvas(
				move |bounds, window, _| {
					cards.borrow_mut().push(MenuCard {
						bounds,
						clip: window.content_mask().bounds,
						radius,
						modal,
						opacity,
					});
				},
				|_, _, _, _| {},
			)
			.absolute()
			.inset_0(),
		)
		.child(content)
}

fn empty_action(
	id: &'static str,
	title: &'static str,
	colors: MenuColors,
	callback: impl Fn(&mut Window, &mut App) + 'static,
) -> controls::Button {
	let accent = colors.accent();

	accessible(
		label(title, 11.5)
			.id(id)
			.debug_selector(move || id.into())
			.min_h(gpui::px(24.))
			.px(gpui::px(6.))
			.flex()
			.items_center()
			.rounded(gpui::px(5.))
			.text_color(accent),
		title,
		true,
		callback,
	)
	.link(accent)
}

fn column() -> Div {
	gpui::div().flex().flex_col()
}

fn label(text: impl Into<SharedString>, size: f32) -> Div {
	gpui::div()
		.text_size(typography::text_size(size))
		.line_height(typography::text_size((size * 1.24).ceil()))
		.child(text.into())
}

fn icon(symbol: workspace_symbols::Symbol, size: f32) -> controls::Artwork {
	controls::Artwork::Symbol(symbol, size, None)
}

fn click_target(
	button: Stateful<Div>,
	name: impl Into<SharedString>,
	enabled: bool,
	callback: impl Fn(&mut Window, &mut App) + 'static,
) -> Stateful<Div> {
	button
		.role(Role::Button)
		.aria_label(name)
		.when(enabled, |b| b.tab_index(0))
		.when(!enabled, |b| b.opacity(0.45).on_click(|_, _, cx| cx.stop_propagation()))
		.when(enabled, |b| {
			b.cursor_pointer()
				.focus_visible(|s| {
					s.opacity(1.).shadow(vec![
						gpui::BoxShadow::new(
							gpui::px(0.),
							gpui::px(0.),
							ui_theme::ColorScheme::current().usage_chart_ink().into(),
						)
						.spread_radius(gpui::px(1.5))
						.inset(),
					])
				})
				.on_click(move |_, w, cx| {
					cx.stop_propagation();

					callback(w, cx);
				})
		})
}

fn accessible(
	button: Stateful<Div>,
	name: impl Into<SharedString>,
	enabled: bool,
	callback: impl Fn(&mut Window, &mut App) + 'static,
) -> controls::Button {
	controls::Button::new(click_target(button, name, enabled, callback), enabled)
}

fn action(
	id: impl Into<gpui::ElementId>,
	name: &'static str,
	enabled: bool,
	artwork: controls::Artwork,
	callback: impl Fn(&mut Window, &mut App) + 'static,
) -> controls::Button {
	let mut button = accessible(
		ui_theme::inline_action_slot()
			.id(id)
			.w(gpui::px(20.))
			.h(gpui::px(24.))
			.rounded(gpui::px(5.)),
		name,
		enabled,
		callback,
	)
	.hover_hint(name);

	button.artwork = Some(artwork);

	button
}

// GPUI tints an SVG's alpha mask, including the original status artwork packaged with this build.
fn template(png: &[u8], width: u32, height: u32) -> String {
	format!(
		r#"<svg xmlns="http://www.w3.org/2000/svg" xmlns:xlink="http://www.w3.org/1999/xlink" width="{width}" height="{height}"><image width="{width}" height="{height}" xlink:href="data:image/png;base64,{}"/></svg>"#,
		STANDARD.encode(png)
	)
}

fn logo() -> &'static str {
	static LOGO: LazyLock<String> = LazyLock::new(|| {
		let resource = env::current_exe()
			.ok()
			.and_then(|exe| {
				let macos = exe.parent()?;

				(macos.file_name()? == "MacOS")
					.then(|| macos.join("../Resources/StatusBarIcon-22@2x.png"))
			})
			.and_then(|path| fs::read(path).ok());
		let default = include_bytes!(
			"../../../assets/app-icon/liquid-glass/01-mercury-cloud/StatusBarIcon-22@2x.png"
		);

		template(resource.as_deref().unwrap_or(default), 44, 44)
	});

	&LOGO
}

#[cfg(test)]
pub(super) mod tests {
	use std::{fs, os::unix::fs::PermissionsExt as _, sync::Arc, time::Duration};

	use gpui::TestAppContext;

	#[cfg(test)] use crate::ui_theme::{ColorScheme, ColorTheme, appearance::Theme};
	use crate::{
		shell::{
			menubar_panel,
			menubar_panel::{
				AccountsLoadState, CONTENT_INSET, Cell, ConnectionView, EmptyAccounts,
				FIRST_MENU_OPEN_WAIT, Login, MenuBarPanel, MenuColors, Rc, RefCell, SCREEN_MARGIN,
				Shell, WIDTH,
			},
		},
		ui_frame, ui_theme,
	};

	pub(in crate::shell) fn fixture_profile() -> decodex_protocol::ClientProfile {
		let temporary = tempfile::tempdir().unwrap();
		let root = temporary.path().canonicalize().unwrap().join(".decodex");

		fs::create_dir(&root).unwrap();
		fs::set_permissions(&root, fs::Permissions::from_mode(0o700)).unwrap();

		let config = root.join("config.toml");

		fs::write(
			&config,
			concat!(
				"version = 1\nactive_profile = \"fixture\"\ncache = {}\n",
				"[profiles.fixture]\nkind = \"remote\"\nhost = \"fixture.example.test\"\nport = 49152\n",
				"expected_server_identity = \"b223b6da-1c31-472e-a723-df6cb58e399e\"\n",
			),
		)
		.unwrap();
		fs::set_permissions(config, fs::Permissions::from_mode(0o600)).unwrap();

		decodex_protocol::ClientProfile::load(&root, None).unwrap()
	}

	#[test]
	fn menu_detail_inks_follow_the_panel_appearance() {
		for (primary, appearance) in [(0xffffff, Theme::Dark), (0x000000, Theme::Light)] {
			let colors = MenuColors { primary: gpui::rgb(primary), ..MenuColors::fallback() };
			let expected = ColorScheme::new(appearance, ColorTheme::Decodex);

			assert_eq!(colors.accent(), expected.usage_chart_ink());
			assert_eq!(colors.reset_cards().accent, expected.usage_chart_ink());
			assert_eq!(colors.reset_cards().date, expected.rgb(ui_theme::WARNING));
			assert_eq!(
				colors.detail_colors().rgb(ui_theme::TEXT_MUTED),
				expected.rgb(ui_theme::TEXT_MUTED)
			);
			assert_eq!(colors.detail_colors().rgb(ui_theme::TEXT), expected.rgb(ui_theme::TEXT));
		}
	}

	#[gpui::test]
	fn material_frames_follow_the_account_viewport_and_the_login_dialog(cx: &mut TestAppContext) {
		cx.update(crate::shell::bind_keys);

		let (shell, _) =
			cx.add_window_view(|window, cx| Shell::new(window, cx, ConnectionView::Stopped));
		let layout = Rc::new(RefCell::new(None));
		let capture = layout.clone();
		let (panel, window) = cx.add_window_view(|_, cx| {
			MenuBarPanel::new(shell.downgrade(), cx).with_layout(Rc::new(move |_, layout| {
				capture.replace(Some(layout.clone()));
			}))
		});

		window.update(ui_frame::draw_current_frame);

		{
			let captured = layout.borrow();
			let empty = captured.as_ref().expect("the empty state reports its size");

			assert_eq!(empty.size.width, gpui::px(WIDTH));
			assert_eq!(empty.cards.len(), 1);
			assert_eq!(empty.cards[0].bounds.origin, gpui::point(gpui::px(6.), gpui::px(6.)));
			assert_eq!(empty.size.height, empty.cards[0].bounds.bottom() + gpui::px(6.));
		}
		shell.update(window, |s, cx| {
			s.menu_accounts.visible = true;

			s.visual_accounts_and_health();
			cx.notify();
		});

		panel.update(window, |p, cx| p.set_available_height(165. + SCREEN_MARGIN, cx));
		window.update(ui_frame::draw_current_frame);

		{
			let captured = layout.borrow();
			let menu = captured.as_ref().unwrap();

			assert_eq!(menu.size.height, gpui::px(165.));
			assert!(menu.cards.len() > 2);
			assert!(
				menu.cards.last().unwrap().bounds.bottom()
					> menu.cards.last().unwrap().clip.bottom()
			);
			assert!(menu.cards[1].clip.top() >= menu.cards[0].bounds.bottom());
		}

		window.simulate_keystrokes("tab");

		let opener = window.update(|w, cx| w.focused(cx).expect("Tab enters the menu"));

		window.simulate_keystrokes("tab");

		assert!(!window.update(|w, _| opener.is_focused(w)), "Tab moves to the next control");

		window.simulate_keystrokes("shift-tab");

		assert!(window.update(|w, _| opener.is_focused(w)), "Shift-Tab returns to the opener");

		let opacity =
			|| layout.borrow().as_ref().unwrap().cards.iter().find(|c| c.modal).map(|c| c.opacity);

		panel.update(window, |p, cx| p.choose_login(None, cx));
		window.update(ui_frame::draw_current_frame);

		verify_login_panel_materials(&panel, window, opacity);

		assert_eq!(opacity(), Some(1.));
		assert_eq!(
			layout.borrow().as_ref().unwrap().cards.last().unwrap().bounds.size.width,
			gpui::px(244.)
		);

		let height = || layout.borrow().as_ref().unwrap().cards.last().unwrap().bounds.size.height;
		let methods_height = height();

		shell.update(window, |s, _| s.account_login_error = Some("Offline.".into()));
		panel.update(window, |p, cx| {
			p.login = Some(Login::Active);

			cx.notify();
		});

		window.update(ui_frame::draw_current_frame);

		assert_eq!(height(), methods_height);

		window.executor().advance_clock(Duration::from_millis(80));
		window.update(ui_frame::draw_frame);

		let during = height();

		window.executor().advance_clock(Duration::from_millis(90));
		window.update(ui_frame::draw_frame);

		let end = height();

		assert!(
			during > methods_height.min(end) && during < methods_height.max(end),
			"phase heights {methods_height:?}, {during:?}, {end:?}"
		);

		let close = panel.read_with(window, |p, _| p.login_focus[0].clone());

		assert!(window.update(|w, _| close.is_focused(w)));

		window.simulate_keystrokes("escape");
		window.update(ui_frame::draw_current_frame);
		window.executor().advance_clock(Duration::from_millis(310));
		window.update(ui_frame::draw_frame);

		assert_eq!(opacity(), None);
		assert!(window.update(|w, _| opener.is_focused(w)));
	}

	fn verify_login_panel_materials(
		panel: &gpui::Entity<MenuBarPanel>,
		window: &mut gpui::VisualTestContext,
		opacity: impl Fn() -> Option<f32>,
	) {
		assert_eq!(opacity(), Some(0.));

		window.executor().advance_clock(Duration::from_millis(80));
		window.update(ui_frame::draw_frame);

		let opening = opacity().unwrap();

		assert!(opening > 0. && opening < 1.);

		window.simulate_keystrokes("tab");

		let focus = panel.read_with(window, |p, _| p.login_focus[2].clone());

		assert!(window.update(|w, _| focus.is_focused(w)));

		window.simulate_keystrokes("tab");

		let first = panel.read_with(window, |p, _| p.login_focus[0].clone());

		assert!(window.update(|w, _| first.is_focused(w)), "Tab wraps inside the dialog");

		window.simulate_keystrokes("shift-tab");

		assert!(window.update(|w, _| focus.is_focused(w)));

		window.simulate_keystrokes("escape");
		window.update(ui_frame::draw_current_frame);

		assert_eq!(opacity(), Some(opening));

		window.executor().advance_clock(Duration::from_millis(60));
		window.update(ui_frame::draw_frame);

		let closing = opacity().unwrap();

		assert!(closing > 0. && closing < opening);

		panel.update(window, |p, cx| p.choose_login(None, cx));
		window.update(ui_frame::draw_current_frame);

		assert_eq!(opacity(), Some(closing));

		window.executor().advance_clock(Duration::from_millis(310));
		window.update(ui_frame::draw_frame);
	}

	#[gpui::test]
	fn collapsed_account_shows_positive_credit_and_usd_on_one_line(cx: &mut TestAppContext) {
		let (shell, _) =
			cx.add_window_view(|window, cx| Shell::new(window, cx, ConnectionView::Stopped));
		let (_, window) = cx.add_window_view(|_, cx| MenuBarPanel::new(shell.downgrade(), cx));

		shell.update(window, |s, cx| {
			s.visual_accounts_and_health();

			s.menu_accounts.visible = true;

			let account = &mut s.accounts.accounts[0];

			account.five_hour_quota.result = decodex_protocol::AccountQuotaStateDto::NotApplicable;
			account.seven_day_quota.result = decodex_protocol::AccountQuotaStateDto::NotApplicable;

			cx.notify();
		});

		for (balance_micros, balance_decimal, visible) in [
			(Some(0), Some("0.00000001".to_owned()), true),
			(Some(0), None, false),
			(None, None, false),
		] {
			shell.update(window, |s, cx| {
				s.accounts.accounts[0].credits = Some(decodex_protocol::AccountCreditsDto {
					has_credits: true,
					unlimited: false,
					balance_micros,
					balance_decimal,
				});

				cx.notify();
			});

			window.update(ui_frame::draw_current_frame);

			let row = window.debug_bounds("account-credit-balance");
			let amount = window.debug_bounds("account-credit-amount");

			assert_eq!(row.is_some(), visible);
			assert_eq!(amount.is_some(), visible);

			if let (Some(row), Some(amount)) = (row, amount) {
				assert_eq!(amount.center().y, row.center().y);
				assert!(row.size.height < gpui::px(24.));
			}

			assert!(window.debug_bounds("menu-account-usage").is_none());
		}
	}

	#[gpui::test]
	fn first_menu_open_waits_for_the_account_roster(cx: &mut TestAppContext) {
		let connecting = ConnectionView::Connecting { attempt: 1 };
		let (shell, main) = cx.add_window_view(|window, cx| Shell::new(window, cx, connecting));
		let online = ConnectionView::Online { generation: 1, applied: None };

		shell.update(main, |s, _| s.accounts.load = AccountsLoadState::Offline);

		assert_eq!(
			menubar_panel::empty_accounts(AccountsLoadState::Offline, connecting),
			EmptyAccounts::Loading
		);
		assert_eq!(
			menubar_panel::empty_accounts(AccountsLoadState::Offline, online),
			EmptyAccounts::Loading
		);

		let opened = Rc::new(Cell::new(false));
		let reveal = opened.clone();
		let _wait = main.cx.update(|cx| {
			let ready = menubar_panel::wait_for_menu_accounts(&shell, cx).unwrap();

			cx.foreground_executor().spawn(async move {
				ready.await;

				reveal.set(true);
			})
		});

		main.run_until_parked();

		assert!(!opened.get());

		shell.update(main, |s, cx| {
			s.connection = ConnectionView::OfflineRetrying {
				next_attempt: 2,
				delay: std::time::Duration::from_millis(100),
			};

			cx.notify();
		});

		main.run_until_parked();

		assert!(!opened.get());

		shell.update(main, |s, cx| {
			s.connection = online;

			cx.notify();
		});

		main.run_until_parked();

		assert!(!opened.get());

		shell.update(main, |s, cx| {
			s.visual_accounts_and_health();
			s.accounts.accounts.truncate(1);

			s.accounts.load = AccountsLoadState::Loading;

			cx.notify();
		});

		main.run_until_parked();

		assert!(!opened.get());

		shell.update(main, |s, cx| {
			s.visual_accounts_and_health();
			cx.notify();
		});
		main.run_until_parked();

		assert!(opened.get());
		assert!(main.cx.update(|cx| menubar_panel::wait_for_menu_accounts(&shell, cx).is_none()));
	}

	#[gpui::test]
	fn first_menu_open_wait_is_bounded_and_cancellable(cx: &mut TestAppContext) {
		let (shell, _) = cx.add_window_view(|window, cx| {
			Shell::new(window, cx, ConnectionView::Connecting { attempt: 1 })
		});
		let opens = Rc::new(Cell::new(0));
		let queue_open = || {
			let opens = opens.clone();

			cx.update(|cx| {
				let ready = menubar_panel::wait_for_menu_accounts(&shell, cx).unwrap();

				cx.foreground_executor().spawn(async move {
					ready.await;

					opens.set(opens.get() + 1);
				})
			})
		};
		let cancelled = queue_open();

		cx.run_until_parked();

		drop(cancelled);

		let _wait = queue_open();

		cx.run_until_parked();

		assert_eq!(opens.get(), 0);

		cx.executor().advance_clock(FIRST_MENU_OPEN_WAIT);
		cx.run_until_parked();

		assert_eq!(opens.get(), 1);
	}

	#[test]
	fn first_menu_open_resolves_confirmed_empty_and_failed_reads() {
		let online = ConnectionView::Online { generation: 1, applied: None };

		assert_eq!(
			menubar_panel::empty_accounts(AccountsLoadState::Ready, online),
			EmptyAccounts::Empty
		);
		assert_eq!(
			menubar_panel::empty_accounts(AccountsLoadState::Unavailable, online),
			EmptyAccounts::Unavailable,
		);
		assert_eq!(
			menubar_panel::empty_accounts(AccountsLoadState::Offline, ConnectionView::Stopped),
			EmptyAccounts::Unavailable,
		);
	}

	#[gpui::test]
	fn empty_menu_keeps_add_in_the_header_and_centers_each_state(cx: &mut TestAppContext) {
		let profile = fixture_profile();
		let (shell, _) = cx.add_window_view(|w, cx| Shell::new(w, cx, ConnectionView::Stopped));
		let dismissed = Rc::new(Cell::new(false));
		let signal = dismissed.clone();
		let (panel, window) = cx.add_window_view(|_, cx| {
			MenuBarPanel::new(shell.downgrade(), cx)
				.with_dismiss(Rc::new(move |_| signal.set(true)))
		});

		shell.update(window, |s, cx| {
			s.account_login =
				Some(Arc::new(crate::account_login::AccountLoginController::new(profile)));
			s.menu_accounts.visible = true;

			cx.notify();
		});

		let online = ConnectionView::Online { generation: 1, applied: None };

		for (load, connection, recovery) in [
			(AccountsLoadState::Offline, ConnectionView::Stopped, Some("menu-diagnostics")),
			(AccountsLoadState::Unavailable, online, Some("menu-retry")),
			(AccountsLoadState::Loading, online, None),
			(AccountsLoadState::Ready, online, None),
		] {
			shell.update(window, |s, cx| {
				s.accounts.load = load;
				s.connection = connection;

				cx.notify();
			});

			window.update(ui_frame::draw_current_frame);

			let header = window.debug_bounds("menu-overview-header").unwrap();
			let status = window.debug_bounds("menu-account-state").unwrap();
			let privacy = window.debug_bounds("menu-email").unwrap();
			let add = window.debug_bounds("menu-add").unwrap();

			assert_eq!(add.right() + gpui::px(CONTENT_INSET), header.right());
			assert_eq!(privacy.right(), add.left());
			assert!(add.bottom() <= status.top());

			for selector in ["menu-diagnostics", "menu-retry"] {
				assert_eq!(window.debug_bounds(selector).is_some(), Some(selector) == recovery);
			}

			let usage_baseline = window.debug_bounds("menu-overview-usage-empty").unwrap();

			assert!(usage_baseline.size.height <= gpui::px(1.));
			assert!(window.debug_bounds("menu-metric-value-0").is_some());

			let label = if load == AccountsLoadState::Loading {
				"loading-feedback-Loading accounts…"
			} else {
				"menu-account-state-title"
			};
			let title = window.debug_bounds(label).unwrap();

			assert!((title.center().x - status.center().x).abs() <= gpui::px(1.));

			if let Some(open) = window.debug_bounds("menu-diagnostics") {
				window.simulate_click(open.center(), Default::default());

				assert!(dismissed.get(), "opening Diagnostics dismisses the menu");
			}
		}

		let add = window.debug_bounds("menu-add").unwrap();

		window.simulate_click(add.center(), Default::default());

		assert!(panel.read_with(window, |p, _| matches!(p.login, Some(Login::Choose(None)))));
	}

	#[gpui::test]
	fn first_menu_viewport_fits_the_last_card_without_a_disclosure(cx: &mut TestAppContext) {
		let (shell, main) = cx.add_window_view(|w, cx| Shell::new(w, cx, ConnectionView::Stopped));

		shell.update(main, |s, _| {
			s.visual_accounts_and_health();

			s.menu_accounts.visible = true;
		});

		let layout = Rc::new(RefCell::new(None));
		let capture = layout.clone();
		let (_, window) = cx.add_window_view(|_, cx| {
			MenuBarPanel::new(shell.downgrade(), cx).with_layout(Rc::new(move |_, layout| {
				capture.replace(Some(layout.clone()));
			}))
		});

		window.simulate_resize(gpui::size(gpui::px(WIDTH), gpui::px(101.)));
		window.update(ui_frame::draw_current_frame);

		let measured = layout.borrow().clone().unwrap();

		assert_eq!(measured.window_size(None), measured.size);

		let mut expanding = measured.clone();
		let expanded = measured.size.height + gpui::px(36.);

		expanding.disclosure_height = Some(expanded);

		assert_eq!(expanding.window_size(None).height, expanded);

		let previous = gpui::size(measured.size.width, expanded + gpui::px(10.));

		assert_eq!(expanding.window_size(Some(previous)), previous);
		assert_eq!(measured.window_size(Some(previous)), measured.size);

		let last = measured.cards.last().unwrap();

		assert!(last.bounds.bottom() > last.clip.bottom());
		assert!(last.bounds.bottom() <= measured.size.height);

		window.simulate_resize(measured.size);
		window.update(ui_frame::draw_current_frame);

		let layout = layout.borrow();
		let ready = layout.as_ref().unwrap();
		let last = ready.cards.last().unwrap();

		assert_eq!(ready.size, measured.size);
		assert!(last.bounds.bottom() <= last.clip.bottom());
	}

	#[gpui::test]
	fn tab_keeps_reset_cards_and_summary_controls_in_a_short_viewport(cx: &mut TestAppContext) {
		cx.update(crate::shell::bind_keys);

		let (shell, _) = cx.add_window_view(|w, cx| Shell::new(w, cx, ConnectionView::Stopped));
		let (panel, w) = cx.add_window_view(|_, cx| MenuBarPanel::new(shell.downgrade(), cx));
		let id = shell.update(w, |s, cx| {
			s.visual_accounts_and_health();
			s.accounts.accounts.truncate(1);

			s.menu_accounts.visible = true;

			cx.notify();

			s.accounts.accounts[0].account_id.clone()
		});
		let scroll = panel.update(w, |p, cx| {
			p.rows.toggle(&id, cx.background_executor().now());
			p.set_available_height(SCREEN_MARGIN + 198., cx);

			p.scroll.clone()
		});
		let draw = |w: &mut gpui::VisualTestContext| {
			w.update(ui_frame::draw_current_frame);
			w.executor().advance_clock(Duration::from_millis(260));
			w.update(ui_frame::draw_frame);
		};

		draw(w);

		let card = "reset-card-70000000-0000-4000-8000-000000000001-0";

		assert!(w.debug_bounds(card).unwrap().bottom() > scroll.bounds().bottom());

		for _ in 0..12 {
			w.simulate_keystrokes("tab");

			draw(w);

			if w.debug_bounds(card).unwrap().bottom() <= scroll.bounds().bottom() {
				break;
			}
		}

		let visible = w.debug_bounds(card).expect("focused reset card");

		assert!(visible.bottom() <= scroll.bounds().bottom());
		assert!(visible.top() >= scroll.bounds().top());

		w.simulate_keystrokes("space");

		draw(w);

		let target = w.debug_bounds("reset-confirmation-target").expect("account and expiry");

		assert!(target.bottom() <= visible.top());
		assert_eq!(w.debug_bounds(card), Some(visible));

		w.simulate_keystrokes("escape");

		draw(w);

		assert!(w.debug_bounds("reset-confirmation-target").is_none());

		for _ in 0..4 {
			w.simulate_keystrokes("shift-tab");

			draw(w);

			if scroll.offset().y >= gpui::px(-3.) {
				break;
			}
		}

		assert!(scroll.offset().y >= gpui::px(-3.), "Shift-Tab reveals the summary again");
	}

	#[gpui::test]
	fn wheel_scroll_exposes_the_last_account_and_its_material(cx: &mut TestAppContext) {
		let (shell, _) =
			cx.add_window_view(|window, cx| Shell::new(window, cx, ConnectionView::Stopped));
		let layout = Rc::new(RefCell::new(None));
		let capture = layout.clone();
		let (panel, window) = cx.add_window_view(|_, cx| {
			MenuBarPanel::new(shell.downgrade(), cx).with_layout(Rc::new(move |_, layout| {
				capture.replace(Some(layout.clone()));
			}))
		});

		shell.update(window, |s, cx| {
			s.menu_accounts.visible = true;

			s.visual_accounts_and_health();
			cx.notify();
		});

		panel.update(window, |p, cx| p.set_available_height(SCREEN_MARGIN + 165., cx));
		window.update(ui_frame::draw_current_frame);

		let scroll = panel.read_with(window, |p, _| p.scroll.clone());
		let before = layout.borrow().as_ref().unwrap().cards.last().unwrap().clone();

		assert!(before.bounds.bottom() > before.clip.bottom());

		let position = scroll.bounds().center();

		window.simulate_event(gpui::ScrollEvent {
			position,
			delta: gpui::ScrollDelta::Lines(gpui::point(0., -80.)),
			..Default::default()
		});
		window.update(ui_frame::draw_current_frame);

		let after = layout.borrow().as_ref().unwrap().cards.last().unwrap().clone();

		assert!(scroll.offset().y < gpui::px(0.), "the account list consumed the wheel event");
		assert!(after.bounds.bottom() <= after.clip.bottom() + gpui::px(1.), "last row {after:?}");
		assert_eq!(after.clip, before.clip);
	}
}
