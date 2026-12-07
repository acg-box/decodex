use decodex_protocol::{AccountLifecycleReadinessDto, AccountProfileResult, AccountQuotaStateDto};
use gpui::{CursorStyle, SharedString};

use super::*;
use crate::shell::{self, AccountDrag, MoveAccountDown, MoveAccountUp};

pub(super) fn summary(
	shell: &Shell,
	account: &AccountDto,
	index: usize,
	panel: WeakEntity<MenuBarPanel>,
	colors: MenuColors,
	dates: &QuotaDates,
	grabbed: bool,
	expanded: bool,
	cx: &mut Context<Shell>,
) -> impl IntoElement {
	let id = &account.account_id;
	let name = shell.menu_account_identity(account);
	let group = SharedString::from(format!("menu-account-{}", id.as_str()));
	let unsupported = account.lifecycle_readiness == AccountLifecycleReadinessDto::UnsupportedPlan;

	let busy = shell.accounts.controls_busy();
	let fixed = shell.menu_account_pinned(account);
	let can_manage = shell.accounts.can_manage && !busy;
	let route_available = fixed
		|| (account.enabled
			&& account.unsettled_operation.is_none()
			&& matches!(
				account.lifecycle_readiness,
				AccountLifecycleReadinessDto::Ready
					| AccountLifecycleReadinessDto::CallbackCapabilityUnready
			));
	let checking = !fixed && shell.menu_account_projection_pending(account);
	let can_route = shell.accounts.can_route && route_available && !busy && !checking;
	let choose = id.clone();
	let state = shell
		.account_activity
		.get(id)
		.and_then(|activity| activity.current(account))
		.and_then(|snapshot| snapshot.result.as_ref());
	// Readable historical usage survives a missing or removed credential. Only a failed provider
	// authentication or a recoverable refresh replaces the usage controls with sign-in.
	let profile_requires_login = match state {
		Some(AccountProfileResult::Cached { refresh_error, .. }) =>
			crate::account_profile::requires_login(*refresh_error),
		Some(AccountProfileResult::Unavailable { error, .. }) =>
			crate::account_profile::requires_login(*error),
		_ => false,
	};
	let needs_login = unsupported
		|| account.observed_state == decodex_protocol::AccountObservedStateDto::AuthFailed
		|| profile_requires_login
		|| shell::account_login_recovery_operation_id(account).is_some();
	let plan = match state {
		Some(
			AccountProfileResult::Current(p) | AccountProfileResult::Cached { profile: p, .. },
		) => p.plan_type.as_ref(),
		Some(AccountProfileResult::Unavailable { plan_type, .. }) => plan_type.as_ref(),
		_ => None,
	};
	let identity = div()
		.flex_1()
		.min_w_0()
		.flex()
		.items_center()
		.gap(px(4.))
		.opacity(if account.enabled { 1. } else { 0.45 })
		.child(controls::identity(name.clone(), shell.menu_email_visible()))
		.children(plan.map(|p| colors.muted(p.as_str().to_owned(), 9.5).flex_none()));
	let mut controls = ui_theme::inline_action_group().text_color(colors.secondary);
	if needs_login {
		let account = account.clone();
		let panel = panel.clone();
		controls = controls.child(action(
			"menu-reauth",
			"Sign in again",
			shell.account_login.is_some()
				&& shell.account_login_task.is_none()
				&& can_manage
				&& account.credential_binding.is_some(),
			icon(Symbol::AccountSignIn, 13.),
			move |_, cx| {
				let _ = panel.update(cx, |p, cx| p.choose_login(Some(account.clone()), cx));
			},
		));
	} else {
		let enabled = account.enabled;
		let owner = cx.weak_entity();
		let power_id = id.clone();
		let power =
			action(
				"menu-power",
				if enabled { "Disable account" } else { "Enable account" },
				can_manage,
				icon(if enabled { Symbol::PowerOn } else { Symbol::PowerOff }, 16.)
					.tint(if enabled { colors.accent } else { colors.secondary }),
				move |_, cx| {
					let _ =
						owner.update(cx, |s, sx| s.set_account_enabled(&power_id, !enabled, sx));
				},
			)
			.role(Role::Switch)
			.aria_label(format!("Account {name} enabled"))
			.aria_toggled(if enabled {
				gpui::accesskit::Toggled::True
			} else {
				gpui::accesskit::Toggled::False
			})
			.text_color(if enabled { colors.accent } else { colors.secondary });
		let shell_ref = cx.weak_entity();
		let route = id.clone();
		controls = controls
			.child(
				action(
					"menu-route",
					if fixed {
						"Use automatic routing"
					} else if checking {
						"Checking Codex sign-in…"
					} else {
						"Route through this account"
					},
					can_route,
					icon(
						if fixed { Symbol::AccountRouteActive } else { Symbol::AccountRoute },
						13.,
					)
					.tint(if fixed { colors.accent } else { colors.secondary }),
					move |_, cx| {
						let _ = shell_ref.update(cx, |s, sx| {
							if fixed {
								s.select_balanced_accounts(sx)
							} else {
								s.select_fixed_account(&route, None, sx)
							}
						});
					},
				)
				.when(route_available && (busy || checking), |button| button.opacity(1.))
				.text_color(if fixed { colors.accent } else { colors.secondary }),
			)
			.child(power);
	}
	let pending = shell.account_logout_armed(account);
	let target = id.clone();
	let s = cx.weak_entity();
	let remove = action(
		"menu-remove",
		if pending { "Confirm account removal" } else { "Remove account from Decodex" },
		can_manage,
		icon(if pending { Symbol::Confirm } else { Symbol::AccountLogout }, 13.),
		move |_, cx| {
			let _ = s.update(cx, |s, sx| s.logout_account(&target, sx));
		},
	)
	.text_color(if pending { colors.critical } else { colors.secondary });
	let drag = can_manage && shell.accounts.accounts.len() > 1 && shell.accounts.routing.is_some();
	let held = panel.clone();
	let reorder = div().flex_none().w(px(20.)).when(drag, |slot| {
		let up = id.clone();
		let down = id.clone();
		let drag = AccountDrag {
			id: id.clone(),
			label: name.clone().into(),
			revision: shell.accounts.routing.as_ref().map(|r| r.revision),
		};
		slot.child(
			click_target(
				ui_theme::inline_action_slot()
					.id(("menu-account-reorder", index))
					.debug_selector(move || format!("menu-account-reorder-{index}"))
					.w(px(20.))
					.text_color(colors.secondary.opacity(0.68))
					.child(workspace_symbols::icon(Symbol::AccountReorder)),
				"Drag to reorder accounts",
				true,
				|_, _| {},
			)
			.hover_hint("Drag to reorder accounts")
			.opacity(f32::from(grabbed))
			.group_hover(group.clone(), |style| style.opacity(1.))
			.hover(move |s| s.text_color(colors.accent))
			.cursor(if grabbed { CursorStyle::ClosedHand } else { CursorStyle::OpenHand })
			.on_mouse_down(gpui::MouseButton::Left, move |e, _, cx| {
				cx.stop_propagation();
				crate::ui_motion::begin_interaction();
				let _ = held.update(cx, |p, cx| {
					p.rows.press(drag.clone(), e.position.y);
					cx.notify();
				});
			})
			.key_context("AccountOrder")
			.on_action(cx.listener(move |s, _: &MoveAccountUp, _, sx| s.move_account(&up, -1, sx)))
			.on_action(
				cx.listener(move |s, _: &MoveAccountDown, _, sx| s.move_account(&down, 1, sx)),
			),
		)
	});
	let feedback = (shell.account_status_target.as_ref() == Some(id))
		.then(|| shell::account_operation_feedback(shell))
		.flatten()
		.map(|f| (f.message, f.tone.color()))
		.or_else(|| shell::account_feedback::for_account(shell, account));
	let summary = div()
		.flex()
		.items_center()
		.gap(px(2.))
		.child(identity)
		.child(reorder)
		.children(feedback.map(|(message, color)| {
			notice::button(
				format!("menu-account-notice-{}", id.as_str()).into(),
				message,
				if color == ui_theme::ERROR
					|| account.lifecycle_readiness == AccountLifecycleReadinessDto::CredentialAbsent
				{
					colors.critical
				} else {
					colors.warning
				},
				panel.clone(),
			)
		}))
		.child(controls.child(remove));
	let press = panel.clone();
	let quotas = shell.account_quota_windows(account);
	let fill = shell.reset_fill_for(account);
	let meters = quotas
		.into_iter()
		.filter(|(_, q)| {
			matches!(q.result, AccountQuotaStateDto::Current { .. })
				|| fill.as_ref().is_some_and(|f| {
					f.remaining(*q, std::time::Instant::now(), crate::ui_motion::reduced())
						.is_some()
				})
		})
		.map(|(label, q)| {
			shell::quota_meter::menu_meter(label, q, fill.clone(), dates.style(q, colors))
		})
		.collect::<Vec<_>>();
	let credits = shell::quota_meter::credit_summary(account.credits.as_ref(), colors.secondary);
	let show_usage = !needs_login && !unsupported && (!meters.is_empty() || credits.is_some());
	let body = column().gap(px(4.)).child(summary).when(show_usage, |b| {
		b.child(
			column()
				.gap(px(2.))
				.opacity(if account.enabled { 1. } else { 0.45 })
				.children(meters)
				.children(credits),
		)
	});
	let interactive = click_target(
		body.id("menu-summary").aria_expanded(expanded),
		format!("Activity for {name}"),
		true,
		move |_, cx| {
			let _ = press.update(cx, |p, px| {
				p.rows.toggle(&choose, px.background_executor().now());
				p.disclosure_changed(px);
			});
		},
	);
	column().child(interactive).children(shell::account_login_replacement(shell, account, cx))
}

pub(super) fn row(
	summary: impl IntoElement,
	account_id: decodex_protocol::EntityId,
	expanded: bool,
	activated: Option<std::time::Instant>,
	colors: MenuColors,
	owner: WeakEntity<Shell>,
	extent: Option<Rc<DisclosureFrame>>,
) -> impl IntoElement {
	let row = column()
		.id("menu-account-card")
		.group(SharedString::from(format!("menu-account-{}", account_id.as_str())))
		.w_full()
		.px(px(10.))
		.py(px(8.))
		.child(summary);
	row.child(
		super::rows_disclosure::disclosure("menu-account-details", expanded, extent, move |cx| {
			owner
				.update(cx, |s, sx| {
					let Some(account) =
						s.accounts.accounts.iter().find(|a| a.account_id == account_id)
					else {
						return div().into_any_element();
					};
					column()
						.pt(px(8.))
						.gap(px(6.))
						.child(shell::account_activity::panel_with_metrics(
							s,
							account,
							|profile| {
								metrics::account_grid(
									&shell::account_activity::metrics(profile),
									colors,
								)
								.into_any_element()
							},
							|days| {
								usage_chart::Series::new(days).map(|series| {
									series.render(colors, "menu-account-usage").into_any_element()
								})
							},
						))
						.children(shell::reset_cards::menu_row(
							s,
							account,
							colors.reset_cards(),
							sx,
						))
						.into_any_element()
				})
				.unwrap_or_else(|_| div().into_any_element())
		})
		.account_motion(activated),
	)
}

#[derive(Clone, Default)]
pub(super) struct QuotaDates {
	dates: std::collections::HashMap<i64, (SharedString, gpui::Pixels)>,
	width: gpui::Pixels,
}

impl QuotaDates {
	pub(super) fn measure(&mut self, shell: &Shell, window: &Window) {
		let dates: std::collections::HashSet<_> = shell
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
			..gpui::font(ui_theme::FONT_FAMILY)
		};
		for date in dates {
			if let std::collections::hash_map::Entry::Vacant(entry) = self.dates.entry(date)
				&& let Some(text) = shell::quota_meter::local_date_time(date)
			{
				let run =
					gpui::TextRun { len: text.len(), font: font.clone(), ..Default::default() };
				let text = SharedString::from(text);
				let width = window
					.text_system()
					.shape_line(text.clone(), px(10.4), &[run], None)
					.width
					.ceil();
				entry.insert((text, width));
			}
		}
		self.width = self.dates.values().map(|(_, w)| *w).fold(px(0.), |max, w| max.max(w));
	}

	fn style(
		&self,
		q: decodex_protocol::AccountQuotaWindowDto,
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
			healthy: colors.accent,
			warning: colors.warning,
			critical: colors.critical,
		}
	}
}
