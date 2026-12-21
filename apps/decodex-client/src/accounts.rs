//! Settings and the menu bar use the same service projections and account controls.
mod activity;
mod journal;
mod login;
pub(crate) mod service;
pub(crate) use activity::warning_for;

use decodex_protocol::{
	AccountCommandRejectionDto, AccountDto, AccountLifecycleReadinessDto, AccountLoginMethod,
	AccountProfileEmailDto, AccountProfileResult, ClientProfile, CommandPayload,
	DeferredCodexAccountSwitchState, EntityId, EntityRevision,
};
use nsh_base::{ButtonElement, button, switch};
use nsh_core::{
	LayoutAnimation, LayoutCurve, LayoutTransition,
	prelude::{
		AccessibilityRole, Accessible, CanDrop, ComponentBuilder, DragEvent, DragValue, Element,
		FluentBuilder, FontWeight, Interactive, IntoElement, ParentElement, Styled, Text, View,
		animate_layout, cleanup, dynamic, open_url, px, reduce_motion, rgb, rgba, scroll,
		set_clipboard_text, text, view,
	},
};

use self::{
	login::{account_needs_login, account_readiness_status, codex_switch_available},
	service::{Controller, Review, State, Surface, account_rejection_label},
};

pub(crate) fn panel(profile: Option<ClientProfile>) -> impl IntoElement {
	let inner = if let Some(profile) = profile {
		let controller = crate::menu::accounts(profile);
		controller.reload();
		cleanup(move || controller.hide_emails());
		dynamic(move || content(controller, None))
	} else {
		note("The local service is unavailable. Reconnect to manage accounts.").into_element()
	};
	scroll().flex_1().min_h(px(0.)).child(
		view().w_full().items_center().px(px(18.)).py(px(16.)).child(
			view()
				.w_full()
				.max_w(px(620.))
				.gap(px(12.))
				.child(
					text("Accounts")
						.font_weight(FontWeight::SEMIBOLD)
						.text_size(px(15.))
						.text_color(rgb(ink())),
				)
				.child(inner),
		),
	)
}

fn ink() -> u32 {
	if crate::dark() { 0xeeeaf0 } else { 0x26232c }
}
fn muted() -> u32 {
	if crate::dark() { 0xaaa4af } else { 0x686372 }
}
fn tint() -> u32 {
	if crate::dark() { 0xffffff14 } else { 0x2619300e }
}
fn accent() -> u32 {
	if crate::dark() { 0x8baaf7 } else { 0x416c9b }
}
fn warning() -> u32 {
	if crate::dark() { 0xff9d94 } else { 0xad292e }
}

fn note(value: impl Into<String>) -> Text {
	text(value.into()).text_size(px(11.5)).line_height(px(16.5)).text_color(rgb(muted()))
}

fn label(value: impl Into<String>) -> Text {
	text(value.into()).text_size(px(12.5)).line_height(px(18.)).text_color(rgb(ink()))
}

fn actions() -> View {
	view().flex_row().items_center().flex_wrap().gap(px(6.))
}

fn group() -> View {
	view()
		.w_full()
		.min_w(px(0.))
		.rounded(px(8.))
		.border(px(0.5))
		.border_color(rgba(tint()))
		.bg(rgba(if crate::dark() { 0xffffff07 } else { 0x26193004 }))
}

fn action(title: impl Into<String>, primary: bool, press: impl Fn() + 'static) -> ButtonElement {
	let title = title.into();
	button()
		.accessibility_label(title.clone())
		.cursor_pointer()
		.min_h(px(25.))
		.px(px(8.))
		.rounded(px(5.))
		.justify_center()
		.bg(if primary { rgb(accent()) } else { rgba(tint()) })
		.focus_visible(|s| s.bg(rgba(0x719ada60)))
		.hover(|s| s.opacity(0.82))
		.active(|s| s.opacity(0.65))
		.disabled_style(|s| s.opacity(0.5))
		.child(
			label(title).when(primary, |t| {
				t.text_color(rgb(if crate::dark() { 0x1b1b24 } else { 0xffffff }))
			}),
		)
		.on_press(press)
}

fn icon_button(
	name: &'static str,
	title: &'static str,
	enabled: bool,
	color: u32,
	press: impl Fn() + 'static,
) -> View {
	view()
		.w(px(20.))
		.h(px(24.))
		.rounded(px(5.))
		.items_center()
		.justify_center()
		.role(AccessibilityRole::Button)
		.label(title)
		.disabled(!enabled)
		.tooltip(
			view().rounded(px(5.)).p(px(6.)).bg(rgb(ink())).child(
				note(title).text_color(rgb(if crate::dark() { 0x1a1720 } else { 0xffffff })),
			),
		)
		.cursor_pointer()
		.hover(|s| s.bg(rgba(tint())))
		.focus_visible(|s| s.bg(rgba(0x719ada60)))
		.active(|s| s.opacity(0.6))
		.child(crate::icon(name, 14., color))
		.on_press(press)
}

fn compact_card(body: View) -> View {
	crate::material(
		body.rounded(px(12.)),
		crate::settings::menu_material(),
		crate::settings::menu_clear_glass(),
	)
}

/// The menu has a combined status and action card above its compact account list.
pub(crate) fn content(c: Controller, overview: Option<View>) -> View {
	let s = c.state.get();
	let compact = overview.is_some();
	let mut root = view().w_full().min_w(px(0.)).gap(px(if compact { 8. } else { 12. }));
	if let Some(overview) = overview {
		let mut card = view().px(px(9.)).py(px(7.)).gap(px(6.)).child(toolbar(c, &s, true));
		if s.loaded && !s.offline && !s.accounts.is_empty() {
			card = card.child(overview);
		}
		root = root.child(compact_card(card));
	}
	if !s.loaded {
		return root.child(note("Loading accounts…"));
	}
	if s.offline {
		return root
			.child(note("Could not load accounts. Check the local service."))
			.child(actions().child(action("Retry", false, move || c.reload())));
	}
	if !compact {
		root = root.child(
            view()
                .gap(px(2.))
                .child(label("Codex sign-in").font_weight(FontWeight::MEDIUM))
                .child(note("Use the arrows beside an account to switch Codex. Decodex chooses an enabled account automatically.")),
        ).child(toolbar(c, &s, false));
	}
	if let Some(message) = &s.message {
		root = root.child(note(message));
	}
	if let Some(prompt) = s.login.as_ref().and_then(|login| login.prompt.as_ref()) {
		root = root.child(
			label(format!("Device code  {}", prompt.user_code.as_str()))
				.font_weight(FontWeight::SEMIBOLD),
		);
	}
	if s.accounts.is_empty() {
		root = root.child(note("Add a Codex account to start a conversation."));
		return if compact { root } else { root.child(weekly_quota(c, &s)) };
	}
	let mut list = if compact { view().gap(px(6.)) } else { group() };
	for (i, row) in s.accounts.iter().enumerate() {
		let mut item = account_row(c, &s, row, compact);
		if compact {
			item = compact_card(item);
		} else if i > 0 {
			item = item.border_t(px(0.5)).border_color(rgba(tint()));
		}
		list = list.child(item);
	}
	root = root.child(list);
	if !compact {
		root = root.child(weekly_quota(c, &s));
	}
	root
}

fn toolbar(c: Controller, s: &State, compact: bool) -> View {
	if compact {
		let available = s.loaded && !s.offline && !s.busy;
		let visible = s.emails == Some(Surface::Menu);
		let title = if visible { "Hide emails" } else { "Show emails" };
		let bar = actions()
			.child(crate::menu::heading())
			.child(icon_button(
				if visible { "eye-slash" } else { "eye" },
				title,
				(available && !s.accounts.is_empty()) || visible,
				ink(),
				move || c.toggle_emails(Surface::Menu),
			))
			.child(icon_button("plus", "Add account", available, ink(), move || {
				c.state.update(|s| s.show_login_choices = !s.show_login_choices)
			}));
		return view()
			.gap(px(6.))
			.child(bar)
			.when((available && s.show_login_choices) || s.login.is_some(), |v| {
				v.child(login_controls(c, s))
			});
	}
	let mut bar = actions().justify_between();
	if !s.accounts.is_empty() {
		let visible = s.emails == Some(Surface::Settings);
		bar = bar.child(
			action(if visible { "Hide emails" } else { "Show emails" }, false, move || {
				c.toggle_emails(Surface::Settings)
			})
			.disabled(s.busy && !visible),
		);
	}
	bar.child(login_controls(c, s))
}

fn login_controls(c: Controller, s: &State) -> View {
	let mut controls = actions();
	if let Some(login) = &s.login {
		let link = login
			.authorization_url
			.as_ref()
			.or_else(|| login.prompt.as_ref().map(|p| &p.verification_url));
		if let Some(link) = link {
			let link = link.as_str().to_owned();
			let value = login
				.prompt
				.as_ref()
				.map(|p| p.user_code.as_str().to_owned())
				.unwrap_or_else(|| link.clone());
			controls = controls
				.child(action(
					if login.prompt.is_some() { "Copy code" } else { "Copy link" },
					false,
					move || {
						drop(set_clipboard_text(value.clone()));
					},
				))
				.child(action("Open sign-in page", false, move || {
					drop(open_url(link.clone()));
				}));
		}
		controls = controls.child(
			action("Cancel", false, move || {
				c.state.update(|s| {
					s.cancelling = true;
					s.message = Some("Cancelling sign-in…".into());
				})
			})
			.disabled(s.cancelling),
		);
	} else {
		controls = controls
			.child(
				action("Add account", true, move || {
					c.sign_in(AccountLoginMethod::BrowserRedirect, None)
				})
				.disabled(s.busy),
			)
			.child(
				action("Device code", false, move || {
					c.sign_in(AccountLoginMethod::DeviceCode, None)
				})
				.disabled(s.busy),
			);
	}
	controls
}

fn weekly_quota(c: Controller, s: &State) -> View {
	let mut row = group().flex_row().items_center().gap(px(12.)).px(px(12.)).py(px(9.))
        .child(view().flex_1().gap(px(2.)).child(label("Auto-activate weekly quota"))
            .child(note("Send a small request at the start of each weekly quota window. It uses quota. No chat is saved.")));
	if let Some(weekly) = s.weekly {
		row = row.child(
			switch()
				.accessibility_label("Auto-activate weekly quota")
				.checked(weekly.auto_activate_quota)
				.disabled(s.busy)
				.cursor_pointer()
				.track_class("w-8 h-[19px] p-[2px] rounded-full bg-zinc-400 checked:bg-blue-500")
				.thumb_class(
					"w-[15px] h-[15px] rounded-full bg-white checked:translate-x-[13px] transition-transform",
				)
				.on_change(move |value: &bool| {
					c.execute(
						CommandPayload::SetDesktopSettings { auto_activate_quota: *value },
						Some(weekly.revision),
					);
				}),
		);
	} else {
		row = row.child(action("Retry", false, move || c.reload()));
	}
	row
}

struct Reorder(EntityId, EntityRevision);

fn account_row(c: Controller, s: &State, row: &AccountDto, compact: bool) -> View {
	let id = row.account_id.clone();
	let details = s.details.get(&id);
	let expanded = s.expanded.contains(&id);
	let needs_login = account_needs_login(row);
	let mut summary = actions().min_h(px(27.)).child(identity(c, s, row, expanded, compact));
	if let Some(routing) = &s.routing
		&& routing.order.len() > 1
		&& !s.busy
	{
		summary = summary.child(
			view()
				.w(px(20.))
				.h(px(24.))
				.items_center()
				.justify_center()
				.drag_value(DragValue::new(Reorder(id.clone(), routing.revision)))
				.label("Drag to reorder account")
				.child(crate::icon("account-reorder", 13., muted())),
		);
	}
	summary = summary.child(management(c, s, row));
	let target = id.clone();
	let mut item = view()
		.key(id.as_str().to_owned())
		.min_w(px(0.))
		.px(px(if compact { 9. } else { 12. }))
		.py(px(7.))
		.gap(px(4.))
		.child(summary)
		.can_drop(CanDrop::new(|v| v.downcast_ref::<Reorder>().is_some()))
		.on_drop(move |event: &DragEvent| {
			if let Some(Reorder(source, revision)) = event.value.downcast_ref::<Reorder>() {
				c.move_to(source, &target, *revision);
			}
		});
	if needs_login {
		let status = if row.unsettled_operation.is_some() {
			account_readiness_status(row)
		} else {
			"Sign in again."
		};
		item = item.child(note(status).text_color(rgb(warning())));
	} else {
		item = item.child(activity::quota(row, compact));
		if let Some(problem) = warning_for(row, details) {
			item = item.child(note(problem).text_color(rgb(warning())));
		}
	}
	if let Some(pending) = s.switch_for(&id) {
		let message = match pending {
			DeferredCodexAccountSwitchState::Waiting =>
				"Waiting for ChatGPT and Codex to quit. Select the arrows to cancel.",
			DeferredCodexAccountSwitchState::Applying => "Switching Codex account…",
			DeferredCodexAccountSwitchState::Blocked {
				reason: AccountCommandRejectionDto::AuthSourceAccountUnknown,
			} => "Select the arrows to review the current Codex sign-in.",
			DeferredCodexAccountSwitchState::Blocked { reason } => account_rejection_label(reason),
		};
		item = item.child(note(message));
	}
	if expanded {
		item = item.child(activity::details(c, s, row, details));
	}
	if let Some(review) = s.review_for(row) {
		item = item.child(confirm(c, row, review));
	}
	item
}

fn identity(c: Controller, s: &State, row: &AccountDto, expanded: bool, compact: bool) -> View {
	let id = row.account_id.clone();
	let details = s.details.get(&id).and_then(|d| d.profile.as_ref());
	let (email, plan) = match details {
		Some(
			AccountProfileResult::Current(p) | AccountProfileResult::Cached { profile: p, .. },
		) => (Some(&p.email), p.plan_type.as_ref()),
		Some(AccountProfileResult::Unavailable { email, plan_type, .. }) =>
			(Some(email), plan_type.as_ref()),
		None => (None, None),
	};
	let surface = if compact { Surface::Menu } else { Surface::Settings };
	let display = match email {
		Some(AccountProfileEmailDto::Visible(e)) if s.emails == Some(surface) => e.as_str(),
		_ => row.alias.as_str(),
	};
	let mut header = view().flex_row().items_center().gap(px(6.)).min_w(px(0.)).child(
		label(display)
			.truncate()
			.font_weight(FontWeight::MEDIUM)
			.when(!row.enabled, |t| t.text_color(rgb(muted()))),
	);
	if let Some(plan) = plan {
		header = header.child(note(plan.as_str()));
	}
	header = header.child(note(if expanded { "⌄" } else { "›" }));
	let mut identity = view()
		.flex_1()
		.min_w(px(80.))
		.min_h(px(24.))
		.justify_center()
		.role(AccessibilityRole::Button)
		.label(format!("Activity for {display}"))
		.cursor_pointer()
		.rounded(px(4.))
		.focus_visible(|s| s.bg(rgba(0x719ada60)))
		.child(header);
	if !account_needs_login(row) && row.lifecycle_readiness != AccountLifecycleReadinessDto::Ready {
		identity = identity.child(note(account_readiness_status(row)));
	}
	identity.on_press(move || {
		if !reduce_motion() && !compact {
			animate_layout(LayoutAnimation {
				update: Some(LayoutTransition::new(LayoutCurve::EaseInEaseOut, 200.)),
				..Default::default()
			});
		}
		c.state.update(|s| {
			if !s.expanded.remove(&id) {
				s.expanded.insert(id.clone());
			}
		});
		c.reload();
	})
}

fn management(c: Controller, s: &State, row: &AccountDto) -> View {
	let mut controls = view().flex_row().items_center();
	let id = row.account_id.clone();
	let current = s
		.current
		.as_ref()
		.is_some_and(|(current, rev)| *current == id && *rev == row.account_revision);
	let pending = s.switch_for(&id);
	let waiting = pending == Some(DeferredCodexAccountSwitchState::Waiting);
	let applying =
		s.pending.as_ref().is_some_and(|p| p.state == DeferredCodexAccountSwitchState::Applying);
	let needs_login = account_needs_login(row);
	if !needs_login || current || pending.is_some() {
		let name = if waiting {
			"Cancel Codex account switch"
		} else if current {
			"Current Codex account"
		} else {
			"Switch Codex to this account"
		};
		let enabled = s.switches_available
			&& !s.busy
			&& !applying
			&& (waiting || (!current && codex_switch_available(row)));
		let mut switch = icon_button(
			"account-switch",
			name,
			enabled,
			if current { accent() } else { muted() },
			move || c.toggle_switch(id.clone()),
		);
		if current || pending.is_some() {
			switch = switch.bg(rgba(if current { 0x719ada45 } else { 0x719ada22 }));
		}
		controls = controls.child(switch);
	}
	if needs_login {
		let selected = row.clone();
		controls = controls.child(icon_button(
			"account-sign-in",
			"Sign in again",
			!s.busy,
			ink(),
			move || {
				c.sign_in(AccountLoginMethod::BrowserRedirect, Some(&selected));
			},
		));
	} else {
		let enabled = row.enabled;
		let id = row.account_id.clone();
		let revision = row.account_revision;
		controls = controls.child(icon_button(
			if enabled { "power-on" } else { "power-off" },
			if enabled { "Disable account in Decodex" } else { "Enable account in Decodex" },
			!s.busy,
			if enabled { accent() } else { muted() },
			move || {
				c.execute(
					CommandPayload::SetAccountEnabled { account_id: id.clone(), enabled: !enabled },
					Some(revision),
				);
			},
		));
	}
	let selected = row.clone();
	controls.child(icon_button(
		"account-logout",
		"Remove account from Decodex",
		!s.busy,
		muted(),
		move || c.review(&selected, Review::Remove),
	))
}

fn confirm(c: Controller, row: &AccountDto, review: &Review) -> View {
	let alias = row.alias.as_str();
	let (message, title) = match review {
		Review::Remove => (
			format!(
				"Remove {alias} and its saved sign-in from Decodex? The shared Codex sign-in will stay in place."
			),
			"Remove account",
		),
		Review::Replace { source, .. } => (
			format!(
				"Replace the shared Codex sign-in for {source} with {alias}? Quit ChatGPT and Codex first."
			),
			"Replace sign-in and switch",
		),
		Review::Redeem(card) => (
			format!(
				"Use one Reset Card for {alias} ({})? You cannot undo this action.",
				activity::expiry(*card)
			),
			"Use Reset Card",
		),
	};
	let row = row.clone();
	let review = review.clone();
	view().gap(px(6.)).py(px(4.)).child(label(message)).child(
		actions()
			.child(action(title, true, move || {
				if !c.state.with_untracked(|s| s.review_for(&row) == Some(&review)) {
					return;
				}
				let account_id = row.account_id.clone();
				match &review {
					Review::Remove => match service::identity() {
						Ok(operation_id) => c.execute(
							CommandPayload::LogoutAccount { operation_id, account_id },
							Some(row.account_revision),
						),
						Err(message) => c.state.update(|s| s.message = Some(message.into())),
					},
					Review::Replace { confirmation, .. } => c.execute(
						CommandPayload::SwitchCodexAccount {
							account_id,
							replace_shared_login: Some(confirmation.clone()),
						},
						None,
					),
					Review::Redeem(card) => c.redeem(&row, *card),
				}
			}))
			.child(action("Cancel", false, move || c.state.update(|s| s.review = None))),
	)
}
