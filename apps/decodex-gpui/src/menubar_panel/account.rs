use std::collections::{HashMap, HashSet, hash_map::Entry};

use gpui::{CursorStyle, MouseButton, Pixels, SharedString, TextRun, accesskit::Toggled};

use crate::{
	account_profile,
	shell::{
		self, AccountDrag, MoveAccountDown, MoveAccountUp, account_activity, account_feedback,
		menubar_panel,
		menubar_panel::{
			AccountDto, Context, DisclosureFrame, Div, FluentBuilder, InteractiveElement,
			IntoElement, MenuBarPanel, MenuColors, ParentElement, Rc, Role, Shell,
			StatefulInteractiveElement, Styled, WeakEntity, Window, controls, metrics, notice,
			rows_disclosure, usage_chart::Series, workspace_symbols,
		},
		quota_meter, reset_cards,
		workspace_symbols::Symbol,
	},
	ui_motion::{self, HoverHint as _},
	ui_theme::{self, ERROR, typography},
};
use decodex_protocol::{
	AccountLifecycleReadinessDto, AccountObservedStateDto, AccountProfileResult,
	AccountQuotaStateDto, AccountQuotaWindowDto, EntityId,
};

#[derive(Clone, Copy, Eq, PartialEq)]
pub(super) struct RowState {
	pub index: usize,
	pub grabbed: bool,
	pub expanded: bool,
}

#[derive(Clone, Default)]
pub(super) struct QuotaDates {
	dates: HashMap<i64, (SharedString, Pixels)>,
	width: Pixels,
	measurement_font: Option<(gpui::Font, Pixels)>,
}
impl QuotaDates {
	pub(super) fn measure(&mut self, shell: &Shell, window: &Window) {
		let dates: HashSet<_> = shell
			.accounts
			.accounts
			.iter()
			.flat_map(|a| shell.account_quota_windows(a))
			.filter_map(|(_, q)| match q.result {
				AccountQuotaStateDto::Current { resets_at_unix_micros, .. } =>
					Some(resets_at_unix_micros / 1_000_000),
				_ => None,
			})
			.collect();

		self.dates.retain(|date, _| dates.contains(date));

		let font = gpui::Font {
			features: ui_theme::tabular_figures(),
			..gpui::font(typography::text_family())
		};
		let size = typography::text_size(10.4);
		let measurement_font = (font.clone(), size);

		if self.measurement_font.as_ref() != Some(&measurement_font) {
			self.dates.clear();

			self.measurement_font = Some(measurement_font);
		}

		for date in dates {
			if let Entry::Vacant(entry) = self.dates.entry(date)
				&& let Some(text) = quota_meter::local_date_time(date)
			{
				let run = TextRun { len: text.len(), font: font.clone(), ..Default::default() };
				let text = SharedString::from(text);
				let width =
					window.text_system().shape_line(text.clone(), size, &[run], None).width.ceil();

				entry.insert((text, width));
			}
		}

		self.width = self.dates.values().map(|(_, w)| *w).fold(gpui::px(0.), |max, w| max.max(w));
	}

	fn style(
		&self,
		q: AccountQuotaWindowDto,
		colors: MenuColors,
	) -> shell::quota_meter::MenuMeterStyle {
		let date = match q.result {
			AccountQuotaStateDto::Current { resets_at_unix_micros, .. } =>
				self.dates.get(&(resets_at_unix_micros / 1_000_000)).map(|(s, _)| s.clone()),
			_ => None,
		};

		shell::quota_meter::MenuMeterStyle {
			reset_date: date,
			reset_width: self.width,
			secondary: colors.secondary,
			track: colors.secondary.opacity(if colors.primary.r > 0.5 { 0.20 } else { 0.16 }),
			healthy: colors.accent(),
			warning: colors.warning,
			critical: colors.critical,
		}
	}
}

pub(super) fn summary(
	shell: &Shell,
	account: &AccountDto,
	row: RowState,
	panel: WeakEntity<MenuBarPanel>,
	colors: MenuColors,
	dates: &QuotaDates,
	cx: &mut Context<Shell>,
) -> impl IntoElement {
	let RowState { index, grabbed, expanded } = row;
	let id = &account.account_id;
	let name = shell.menu_account_identity(account);
	let group = SharedString::from(format!("menu-account-{}", id.as_str()));
	let busy = shell.accounts.controls_busy();
	let can_manage = shell.accounts.can_manage && !busy;
	let choose = id.clone();
	let state = account_activity::current_result(shell, account);
	let needs_login = requires_login(account, state);
	let plan = state.and_then(shell::account_activity::plan);
	let identity = gpui::div()
		.flex_1()
		.min_w_0()
		.flex()
		.items_center()
		.gap(gpui::px(4.))
		.opacity(if account.enabled { 1. } else { 0.45 })
		.child(controls::identity(name.clone(), shell.menu_email_visible()))
		.children(plan.map(|p| colors.muted(p.as_str().to_owned(), 9.5).flex_none()));
	let controls = account_actions(shell, account, &name, &panel, colors, needs_login, cx);
	let show_reorder = (can_manage || busy)
		&& shell.accounts.accounts.len() > 1
		&& shell.accounts.routing.is_some();
	let held = panel.clone();
	let reorder = gpui::div().flex_none().w(gpui::px(20.)).when(show_reorder, |slot| {
		let up = id.clone();
		let down = id.clone();
		let drag = AccountDrag {
			id: id.clone(),
			label: name.clone().into(),
			revision: shell.accounts.routing.as_ref().map(|r| r.revision),
		};

		slot.child(
			menubar_panel::click_target(
				ui_theme::inline_action_slot()
					.id(("menu-account-reorder", index))
					.debug_selector(move || format!("menu-account-reorder-{index}"))
					.w(gpui::px(20.))
					.text_color(colors.secondary.opacity(0.68))
					.child(workspace_symbols::icon(Symbol::AccountReorder)),
				"Drag to reorder accounts",
				can_manage,
				|_, _| {},
			)
			.hover_hint("Drag to reorder accounts")
			.opacity(f32::from(grabbed))
			.group_hover(group.clone(), |style| style.opacity(1.))
			.hover(move |s| s.text_color(colors.accent()))
			.when(can_manage, |button| {
				button
					.cursor(if grabbed { CursorStyle::ClosedHand } else { CursorStyle::OpenHand })
					.on_mouse_down(MouseButton::Left, move |e, _, cx| {
						cx.stop_propagation();

						ui_motion::begin_interaction();

						let _ = held.update(cx, |p, cx| {
							p.rows.press(drag.clone(), e.position.y);
							cx.notify();
						});
					})
					.key_context("AccountOrder")
					.on_action(
						cx.listener(move |s, _: &MoveAccountUp, _, sx| s.move_account(&up, -1, sx)),
					)
					.on_action(cx.listener(move |s, _: &MoveAccountDown, _, sx| {
						s.move_account(&down, 1, sx)
					}))
			}),
		)
	});
	let feedback = (shell.account_status_target.as_ref() == Some(id))
		.then(|| shell::account_operation_feedback(shell))
		.flatten()
		.or_else(|| shell::deferred_codex_switch_feedback(shell, account))
		.map(|f| (f.message, f.tone.color()))
		.or_else(|| account_feedback::for_account(shell, account));
	let summary = gpui::div()
		.flex()
		.items_center()
		.gap(gpui::px(2.))
		.child(identity)
		.child(reorder)
		.children(feedback.map(|(message, color)| {
			notice::button(
				format!("menu-account-notice-{}", id.as_str()).into(),
				message,
				if color == ERROR
					|| account.lifecycle_readiness == AccountLifecycleReadinessDto::CredentialAbsent
				{
					colors.critical
				} else {
					colors.warning
				},
				panel.clone(),
			)
		}))
		.child(controls);
	let press = panel.clone();
	let body = with_usage(summary, shell, account, colors, dates, needs_login);
	let interactive = menubar_panel::click_target(
		body.id("menu-summary").aria_expanded(expanded),
		format!("Activity for {name}"),
		true,
		move |_, cx| {
			let _ = press.update(cx, |p, px| {
				p.rows.toggle(&choose, px.background_executor().now());
				px.notify();
			});
		},
	);

	menubar_panel::column()
		.child(interactive)
		.children(shell::account_login_replacement(shell, account, cx))
}

pub(super) fn row(
	summary: impl IntoElement,
	account_id: EntityId,
	expanded: bool,
	activated: Option<std::time::Instant>,
	colors: MenuColors,
	owner: WeakEntity<Shell>,
	extent: Option<Rc<DisclosureFrame>>,
) -> impl IntoElement {
	let row = menubar_panel::column()
		.id("menu-account-card")
		.group(SharedString::from(format!("menu-account-{}", account_id.as_str())))
		.w_full()
		.px(gpui::px(10.))
		.py(gpui::px(8.))
		.child(summary);

	row.child(
		rows_disclosure::disclosure("menu-account-details", expanded, extent, move |cx| {
			owner
				.update(cx, |s, sx| {
					let Some(account) =
						s.accounts.accounts.iter().find(|a| a.account_id == account_id)
					else {
						return gpui::div().into_any_element();
					};

					menubar_panel::column()
						.pt(gpui::px(8.))
						.gap(gpui::px(6.))
						.child(account_activity::panel_with_metrics(
							s,
							account,
							|profile| {
								metrics::account_grid(&account_activity::metrics(profile), colors)
									.into_any_element()
							},
							|days| {
								Series::new(days).map(|series| {
									series.render(colors, "menu-account-usage").into_any_element()
								})
							},
						))
						.children(reset_cards::menu_row(s, account, colors.reset_cards(), sx))
						.into_any_element()
				})
				.unwrap_or_else(|_| gpui::div().into_any_element())
		})
		.account_motion(activated),
	)
}

fn requires_login(account: &AccountDto, state: Option<&AccountProfileResult>) -> bool {
	// Readable historical usage survives a missing or removed credential. Only a failed provider
	// authentication or a recoverable refresh replaces the usage controls with sign-in.
	let profile_requires_login = match state {
		Some(AccountProfileResult::Cached { refresh_error, .. }) =>
			account_profile::requires_login(*refresh_error),
		Some(AccountProfileResult::Unavailable { error, .. }) =>
			account_profile::requires_login(*error),
		_ => false,
	};

	account.observed_state == AccountObservedStateDto::AuthFailed
		|| profile_requires_login
		|| shell::account_login_recovery_operation_id(account).is_some()
}

fn account_actions(
	shell: &Shell,
	account: &AccountDto,
	name: &str,
	panel: &WeakEntity<MenuBarPanel>,
	colors: MenuColors,
	needs_login: bool,
	cx: &mut Context<Shell>,
) -> Div {
	let id = &account.account_id;
	let busy = shell.accounts.controls_busy();
	let switch = shell.codex_switch_control(account);
	let can_manage = shell.accounts.can_manage && !busy;
	let mut controls = ui_theme::inline_action_group().text_color(colors.secondary);

	if !needs_login || switch.current || switch.pending {
		let target = id.clone();
		let shell_ref = cx.weak_entity();
		let accent = colors.accent();
		let ink = if switch.current { accent } else { colors.secondary };

		controls = controls.child(
			menubar_panel::action(
				"menu-codex-switch",
				switch.label,
				switch.enabled && (!needs_login || switch.cancellable),
				menubar_panel::icon(Symbol::AccountSwitch, 13.).tint(ink),
				move |_, cx| {
					let _ = shell_ref
						.update(cx, |s, sx| s.toggle_deferred_codex_account_switch(&target, sx));
				},
			)
			.debug_selector({
				let id = id.clone();

				move || format!("menu-codex-switch-{}", id.as_str())
			})
			.when(switch.full_opacity, |button| button.opacity(1.))
			.when_some(switch.highlight(accent), |button, fill| button.bg(fill))
			.text_color(ink),
		);
	}
	if needs_login {
		let account = account.clone();
		let panel = panel.clone();
		let can_sign_in = shell.account_login.is_some()
			&& shell.account_login_task.is_none()
			&& account.credential_binding.is_some();

		controls = controls.child(
			menubar_panel::action(
				"menu-reauth",
				"Sign in again",
				can_sign_in && can_manage,
				menubar_panel::icon(Symbol::AccountSignIn, 13.),
				move |_, cx| {
					let _ = panel.update(cx, |p, cx| p.choose_login(Some(account.clone()), cx));
				},
			)
			.when(busy && can_sign_in, |button| button.opacity(1.)),
		);
	} else {
		let enabled = account.enabled;
		let owner = cx.weak_entity();
		let power_id = id.clone();
		let power = menubar_panel::action(
			"menu-power",
			if enabled { "Disable for Decodex" } else { "Enable for Decodex" },
			can_manage,
			menubar_panel::icon(if enabled { Symbol::PowerOn } else { Symbol::PowerOff }, 16.)
				.tint(if enabled { colors.accent() } else { colors.secondary }),
			move |_, cx| {
				let _ = owner.update(cx, |s, sx| s.set_account_enabled(&power_id, !enabled, sx));
			},
		)
		.when(busy, |button| button.opacity(1.))
		.role(Role::Switch)
		.aria_label(format!("Account {name} enabled for Decodex"))
		.aria_toggled(if enabled { Toggled::True } else { Toggled::False })
		.text_color(if enabled { colors.accent() } else { colors.secondary });

		controls = controls.child(power);
	}

	let pending = shell.account_logout_armed(account);
	let target = id.clone();
	let s = cx.weak_entity();
	let remove = menubar_panel::action(
		"menu-remove",
		if pending { "Confirm account removal" } else { "Remove account from Decodex" },
		can_manage,
		menubar_panel::icon(if pending { Symbol::Confirm } else { Symbol::AccountLogout }, 13.),
		move |_, cx| {
			let _ = s.update(cx, |s, sx| s.logout_account(&target, sx));
		},
	)
	.when(busy, |button| button.opacity(1.))
	.text_color(if pending { colors.critical } else { colors.secondary });

	controls.child(remove)
}

fn with_usage(
	summary: Div,
	shell: &Shell,
	account: &AccountDto,
	colors: MenuColors,
	dates: &QuotaDates,
	needs_login: bool,
) -> Div {
	let quotas = shell.account_quota_windows(account);
	let fill = shell.reset_fill_for(account);
	let meters = quotas
		.into_iter()
		.filter(|(_, q)| {
			matches!(q.result, AccountQuotaStateDto::Current { .. })
				|| fill.as_ref().is_some_and(|f| {
					f.remaining(*q, std::time::Instant::now(), ui_motion::reduced()).is_some()
				})
		})
		.map(|(label, q)| quota_meter::menu_meter(label, q, fill.clone(), dates.style(q, colors)))
		.collect::<Vec<_>>();
	let credits = quota_meter::credit_summary(account.credits.as_ref(), colors.secondary);
	let show_usage = !needs_login && (!meters.is_empty() || credits.is_some());

	menubar_panel::column().gap(gpui::px(4.)).child(summary).when(show_usage, |b| {
		b.child(
			menubar_panel::column()
				.gap(gpui::px(2.))
				.opacity(if account.enabled { 1. } else { 0.45 })
				.children(meters)
				.children(credits),
		)
	})
}
