//! Settings and the menu bar use the same service projections and account controls.
mod activity;
mod cards;
mod journal;
mod login;
pub(crate) mod service;
pub(crate) use activity::warning_for;

use crate::motion::scroll;
use decodex_protocol::{
	AccountCommandRejectionDto, AccountDto, AccountLifecycleReadinessDto, AccountLoginMethod,
	AccountProfileEmailDto, AccountProfileResult, CommandPayload, DeferredCodexAccountSwitchState,
	EntityId, EntityRevision,
};
use nsh_base::{ButtonElement, button, switch};
use nsh_core::prelude::{
	AccessibilityRole, Accessible, CanDrop, ComponentBuilder, DragEvent, DragValue, Element,
	FluentBuilder, FontWeight, Interactive, IntoElement, IntoReactive, KeyEvent, MouseEvent,
	ParentElement, Points, ReadSignal, SharedString, Styled, Text, View, cleanup, computed,
	dynamic, each, open_url, px, rgb, rgba, set_clipboard_text, text, view,
};

use self::{
	login::{account_needs_login, account_readiness_status, codex_switch_available},
	service::{Controller, ListError, Load, Review, State, Surface, account_rejection_label},
};

pub(crate) fn panel(client: crate::Client) -> impl IntoElement {
	let inner = dynamic(move || {
		if client.connected.get()
			&& let Some(profile) = client.profile.get()
		{
			let controller = crate::menu::accounts(profile);
			controller.reload();
			cleanup(move || controller.hide_emails());
			let status =
				computed(move || controller.state.with(|s| (s.load, s.accounts.is_empty())));
			return dynamic(move || content(client, controller, status.get()));
		}
		if client.connecting.get() {
			loading_row().into_element()
		} else {
			unavailable(client, None, ListError::Offline).into_element()
		}
	});
	view()
		.w_full()
		.flex_1()
		.min_h(px(0.))
		.items_center()
		.px(px(24.))
		.pt(px(16.))
		.pb(px(24.))
		.child(view().w_full().max_w(px(620.)).min_h_0().flex_1().child(inner))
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
	text(value.into()).text_size(px(11.5)).line_height(px(16.5)).text_color(|| rgb(muted()))
}

fn label(value: impl Into<String>) -> Text {
	text(value.into()).text_size(px(12.5)).line_height(px(18.)).text_color(|| rgb(ink()))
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

fn hint(title: impl IntoReactive<SharedString>) -> View {
	view().rounded(px(5.)).p(px(6.)).max_w(px(256.)).bg(rgb(ink())).child(
		text(title).text_size(px(11.5)).line_height(px(16.5)).text_color(rgb(if crate::dark() {
			0x1a1720
		} else {
			0xffffff
		})),
	)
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
		.tooltip(hint(title))
		.cursor_pointer()
		.hover(|s| s.bg(rgba(tint())))
		.focus_visible(|s| s.bg(rgba(0x719ada60)))
		.active(|s| s.opacity(0.6))
		.child(crate::icon(
			name,
			match name {
				"eye" | "eye-slash" => 19.,
				"plus" => 14.5,
				_ => 14.,
			},
			color,
		))
		.on_press(press)
}

fn compact_card(body: View, radius: f32) -> View {
	crate::material(
		body.rounded(px(radius)),
		crate::settings::menu_material(),
		crate::settings::menu_clear_glass(),
	)
}

/// Keep the account actions and pooled usage visible when the roster exceeds the display.
pub(crate) fn menu(
	c: Option<Controller>,
	overview: Option<View>,
	room: Points,
	loading: bool,
) -> View {
	let s = c.map(|c| c.state.get_untracked()).unwrap_or_default();
	let mut card =
		view().flex_none().px(px(10.)).py(px(8.)).gap(px(6.)).child(dynamic(move || {
			let state = c.map(|c| c.state.get()).unwrap_or_default();
			menu_toolbar(c, &state)
		}));
	let panel = view().w_full().min_w_0().max_h(room).p(px(6.)).gap(px(8.));
	if let Some(controller) = c
		&& s.load == Load::Ready
		&& !s.accounts.is_empty()
	{
		card = card.child(overview);
		let list = rows(controller, true);
		return panel
			.child(compact_card(card, 18.))
			.child(scroll().min_h_0().flex_shrink(1.).child(list));
	}
	let load = match c {
		Some(_) => s.load,
		None if loading => Load::Loading,
		None => Load::Failed(ListError::Offline),
	};
	let title = match load {
		Load::Loading => "Loading accounts…",
		Load::Failed(ListError::Offline) => "Accounts unavailable",
		Load::Failed(_) => "Couldn’t load accounts",
		Load::Ready => "No accounts yet",
	};
	let mut empty = view().items_center().px(px(10.)).py(px(8.)).gap(px(4.)).child(
		text(title)
			.text_size(px(12.))
			.line_height(px(15.))
			.text_color(|| rgb(ink()))
			.opacity(0.78_f32),
	);
	if let Load::Failed(problem) = load {
		empty = empty.child(recover(problem, c, "Reload accounts", crate::menu::open_diagnostics));
	}
	card = card.child(crate::menu::empty_overview()).child(empty);
	panel.child(compact_card(card, 18.))
}

fn menu_toolbar(c: Option<Controller>, s: &State) -> View {
	let available = c.is_some() && s.load == Load::Ready && !s.busy;
	let visible = s.emails == Some(Surface::Menu);
	let title = if visible { "Hide email addresses" } else { "Show email addresses" };
	let bar = view()
		.flex_row()
		.items_center()
		.min_h(px(24.))
		.child(crate::menu::heading())
		.child(icon_button(
			if visible { "eye" } else { "eye-slash" },
			title,
			(available && !s.accounts.is_empty()) || visible,
			crate::menu::menu_accent(),
			move || {
				if let Some(c) = c {
					c.toggle_emails(Surface::Menu);
				}
			},
		))
		.child(icon_button(
			"plus",
			"Add account",
			available,
			crate::menu::menu_accent(),
			move || {
				if let Some(c) = c {
					c.state.update(|s| s.show_login_choices = !s.show_login_choices);
				}
			},
		));
	let mut controls = view().gap(px(6.)).child(bar);
	if let Some(c) = c {
		if (available && s.show_login_choices) || s.login.is_some() {
			controls = controls.child(login_controls(c, s));
		}
		controls = feedback(controls, s);
	}
	controls
}

fn feedback(mut root: View, s: &State) -> View {
	if let Some(message) = &s.message
		&& !s.target.as_ref().is_some_and(|id| s.accounts.iter().any(|r| &r.account_id == id))
	{
		root = root.child(note(message).selectable(true));
	}
	if let Some(prompt) = s.login.as_ref().and_then(|login| login.prompt.as_ref()) {
		root = root.child(
			label(format!("Device code  {}", prompt.user_code.as_str()))
				.font_weight(FontWeight::SEMIBOLD),
		);
	}
	root
}

impl ListError {
	pub(crate) fn title(self) -> &'static str {
		match self {
			Self::Offline => "Account service offline",
			Self::Unavailable => "Accounts unavailable",
			Self::Refused => "Could not load accounts",
			Self::Stale => "Account list needs a refresh",
		}
	}

	fn detail(self) -> &'static str {
		match self {
			Self::Offline => "Decodex could not reach the account service.",
			Self::Unavailable => "The account service could not load your accounts.",
			Self::Refused => "The account service returned an invalid response.",
			Self::Stale => "Reload accounts to see their current status.",
		}
	}
}

fn recover(
	problem: ListError,
	controller: Option<Controller>,
	retry: &'static str,
	diagnostics: impl Fn() + 'static,
) -> ButtonElement {
	if problem != ListError::Offline
		&& let Some(controller) = controller
	{
		return action(retry, false, move || controller.reload());
	}
	action("Open Diagnostics", false, diagnostics)
}

fn status_row() -> View {
	group().min_h(px(40.)).px(px(12.)).py(px(6.)).flex_row().items_center().flex_wrap().gap(px(8.))
}

fn loading_row() -> View {
	status_row()
		.child(crate::motion::loading("Loading accounts…", muted()))
		.child(label("Loading accounts…"))
}

fn unavailable(client: crate::Client, controller: Option<Controller>, problem: ListError) -> View {
	let icon = if problem == ListError::Refused {
		crate::icon("bell-error", 14., warning)
	} else {
		crate::icon("account-warning-amber", 14., 0xe0bc88_u32)
	};
	status_row()
		.child(icon)
		.child(
			view()
				.flex_1()
				.min_w(px(110.))
				.gap(px(2.))
				.child(label(problem.title()).selectable(true))
				.child(note(problem.detail()).selectable(true)),
		)
		.child(recover(problem, controller, "Retry", move || {
			crate::settings::open_diagnostics(client)
		}))
}

fn content(client: crate::Client, c: Controller, status: (Load, bool)) -> View {
	let (load, empty) = status;
	let root = view().w_full().flex_1().min_h_0().min_w_0().gap(px(16.));
	match load {
		Load::Loading => return root.child(loading_row()),
		Load::Failed(problem) => return root.child(unavailable(client, Some(c), problem)),
		Load::Ready => {},
	}
	if empty {
		return root.child(scroll().flex_1().min_h_0().child(dynamic(move || {
			let s = c.state.get();
			let empty = status_row()
				.child(crate::icon("team-members", 14., crate::settings::muted))
				.child(label("No accounts added").flex_1().min_w(px(110.)))
				.child(login_controls(c, &s));
			feedback(view().gap(px(16.)).child(empty), &s)
		})));
	}
	let root=root.child(group().flex_none().gap(px(2.)).px(px(12.)).py(px(6.))
		.child(label("Codex sign-in").font_weight(FontWeight::MEDIUM))
		.child(note("Use the arrows to switch Codex. Decodex selects an account automatically. Bars show quota left.")))
		.child(dynamic(move || c.state.with(|s|toolbar(c,s))));
	let roster = rows(c, false);
	let quota = dynamic(move || c.state.with(|s| weekly_quota(c, s)));
	// Keep all controls reachable when wrapping leaves no room for an independent roster.
	if nsh_core::element::window().height.0 < 550. || nsh_core::element::window().width.0 < 700. {
		return view()
			.flex_1()
			.min_h_0()
			.child(scroll().flex_1().min_h_0().child(root.flex_none().child(roster).child(quota)));
	}
	root.child(scroll().min_h_0().flex_shrink(1.).child(roster))
		.child(view().flex_none().child(quota))
}

fn toolbar(c: Controller, s: &State) -> View {
	let visible = s.emails == Some(Surface::Settings);
	let bar = actions()
		.justify_between()
		.gap(px(12.))
		.child(
			action(if visible { "Hide emails" } else { "Show emails" }, false, move || {
				c.toggle_emails(Surface::Settings)
			})
			.accessibility_label(if visible {
				"Hide email addresses"
			} else {
				"Show email addresses"
			})
			.disabled(s.busy && !visible),
		)
		.child(login_controls(c, s));
	feedback(view().flex_none().gap(px(16.)).child(bar), s)
}

// A profile refresh must not recreate the row or restart its disclosure.
fn rows(c: Controller, compact: bool) -> View {
	view().w_full().gap(px(8.)).child(each(
		move || c.state.with(|s| s.accounts.clone()),
		|row| row.account_id.clone(),
		move |row, _| {
			let open = computed(move || {
				c.state.with(|s| row.with(|r| s.expanded.contains(&r.account_id)))
			});
			let hovering = nsh_core::prelude::signal(false);
			let summary = account_row(c, row, compact, hovering);
			let details = move || {
				view()
					.child(dynamic(move || {
						c.state.with(|s| {
							row.with(|r| activity::details(s.details.get(&r.account_id), compact))
						})
					}))
					.child(cards::strip(c, row, compact))
			};
			let item = view()
				.min_w_0()
				.px(px(if compact { 10. } else { 12. }))
				.py(px(if compact { 8. } else { 7. }))
				.on_mouse_enter(move |_: &MouseEvent| hovering.set(true))
				.on_mouse_leave(move |_: &MouseEvent| hovering.set(false))
				.child(summary);
			let item = item.child(crate::motion::disclosure(open, None, details));
			let item = item.child(dynamic(move || {
				c.state.with(|s| row.with(|r| s.review_for(r).map(|review| confirm(c, r, review))))
			}));
			if compact { compact_card(item, 16.) } else { group().child(item) }
		},
	))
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

// Keep the focus target alive across quota refreshes and order changes.
fn reorder(
	c: Controller,
	row: ReadSignal<AccountDto>,
	hovering: nsh_core::prelude::Signal<bool>,
) -> impl IntoElement {
	let visible =
		computed(move || c.state.with(|s| s.routing.as_ref().is_some_and(|r| r.order.len() > 1)));
	nsh_core::prelude::when(
		move || visible.get(),
		move || {
			let how = format!(
				"Drag to reorder accounts or use {} and {}.",
				crate::settings::shortcut_label("alt+up"),
				crate::settings::shortcut_label("alt+down"),
			);
			let focus = nsh_core::prelude::element_ref();
			let focused = nsh_core::prelude::signal(false);
			let busy = computed(move || c.state.with(|s| s.busy));
			view()
				.w(px(20.))
				.h(px(24.))
				.items_center()
				.justify_center()
				.cursor(nsh_core::prelude::Cursor::Grab)
				.drag_value(move || {
					c.state.with(|s| match &s.routing {
						Some(r) if !s.busy => row.with(|item| {
							DragValue::new(Reorder(item.account_id.clone(), r.revision))
						}),
						_ => DragValue::new(()),
					})
				})
				.element_ref(&focus)
				.label(move || {
					row.with(|item| format!("Reorder account ({})", item.alias.as_str()))
				})
				.accessibility_description(how.clone())
				.tooltip(hint(how))
				.opacity(move || {
					if !hovering.get() && !focused.get() {
						0.0_f32
					} else if busy.get() {
						0.5
					} else {
						1.
					}
				})
				.focusable(true)
				.on_focus(move || focused.set(true))
				.on_blur(move || focused.set(false))
				.on_press(move || focus.focus())
				.focus_visible(|s| s.bg(rgba(0x719ada45)))
				.on_key_down(move |event: &KeyEvent| {
					let Some(delta) = crate::settings::account_step(event) else { return };
					let Some(routing) = c.state.with_untracked(|s| s.routing.clone()) else {
						return;
					};
					let from = row.with_untracked(|item| item.account_id.clone());
					let Some(i) = routing.order.iter().position(|v| v == &from) else { return };
					if let Some(to) = i.checked_add_signed(delta).and_then(|i| routing.order.get(i))
					{
						c.move_to(&from, to, routing.revision);
					}
				})
				.child(crate::icon("account-reorder", 13., muted))
		},
	)
}

fn account_row(
	c: Controller,
	row: ReadSignal<AccountDto>,
	compact: bool,
	hovering: nsh_core::prelude::Signal<bool>,
) -> View {
	let status = computed(move || {
		c.state.with(|s| {
			row.with(|row| {
				let action = if s.target.as_ref() == Some(&row.account_id) {
					s.message.clone()
				} else {
					None
				};
				action.or_else(|| row_notice(s, row, account_needs_login(row)).map(str::to_owned))
			})
		})
	});
	let summary = actions()
		.min_h(px(if compact { 24. } else { 27. }))
		.when(compact, |v| v.gap(px(2.)))
		.child(dynamic(move || {
			c.state.with(|s| {
				row.with(|row| identity(c, s, row, s.expanded.contains(&row.account_id), compact))
			})
		}))
		.child(reorder(c, row, hovering))
		.when(compact, |v| v.child(dynamic(move || status.get().map(menu_notice))))
		.child(dynamic(move || c.state.with(|s| row.with(|row| management(c, s, row)))));
	view()
		.min_w(px(0.))
		.gap(px(4.))
		.child(summary)
		.can_drop(CanDrop::new(|v| v.downcast_ref::<Reorder>().is_some()))
		.on_drop(move |event: &DragEvent| {
			if let Some(Reorder(source, revision)) = event.value.downcast_ref::<Reorder>() {
				let target = row.with_untracked(|item| item.account_id.clone());
				c.move_to(source, &target, *revision);
			}
		})
		.child(dynamic(move || {
			row.with(|row| {
				(!account_needs_login(row)).then(|| {
					c.state.with(|s| activity::quota(row, s.details.get(&row.account_id), compact))
				})
			})
		}))
		.when(!compact, |v| {
			v.child(dynamic(move || {
				status
					.get()
					.map(|message| note(message).text_color(|| rgb(warning())).selectable(true))
			}))
		})
}

fn row_notice(s: &State, row: &AccountDto, needs_login: bool) -> Option<&'static str> {
	if let Some(pending) = s.switch_for(&row.account_id) {
		return Some(match pending {
			DeferredCodexAccountSwitchState::Waiting =>
				"Waiting for ChatGPT and Codex to quit. Select the arrows to cancel.",
			DeferredCodexAccountSwitchState::Applying => "Switching Codex account…",
			DeferredCodexAccountSwitchState::Blocked {
				reason: AccountCommandRejectionDto::AuthSourceAccountUnknown,
			} => "Select the arrows to review the current Codex sign-in.",
			DeferredCodexAccountSwitchState::Blocked { reason } => account_rejection_label(reason),
		});
	}
	if needs_login {
		return Some(if row.unsettled_operation.is_some() {
			account_readiness_status(row)
		} else {
			"Sign in again."
		});
	}
	let detail = s.details.get(&row.account_id);
	if !s.expanded.contains(&row.account_id)
		&& let Some(d) = detail
	{
		match d.receipt {
			activity::Receipt::Known(_, decodex_protocol::ResetCardOperationResult::Prepared) =>
				return Some("The reset request is pending."),
			activity::Receipt::Unconfirmed
			| activity::Receipt::Known(
				_,
				decodex_protocol::ResetCardOperationResult::EffectAmbiguous,
			) =>
				return Some(
					"The reset is unconfirmed. Check this account before using another card.",
				),
			_ => {},
		}
	}
	warning_for(row, detail)
}

fn menu_notice(message: String) -> View {
	use nsh_core::prelude::{Align, Placement, Point, element_ref, overlay, signal, when};
	let anchor = element_ref();
	let open = signal(false);
	view()
		.size(px(20.))
		.items_center()
		.justify_center()
		.role(AccessibilityRole::Button)
		.label("Account status")
		.accessibility_description(message.clone())
		.accessibility_state(move || nsh_core::prelude::AccessibilityState {
			expanded: Some(open.get()),
			..Default::default()
		})
		.focusable(true)
		.cursor_pointer()
		.element_ref(&anchor)
		.rounded(px(4.))
		.hover(|s| s.bg(rgba(tint())))
		.focus_visible(|s| s.bg(rgba(0x719ada60)))
		.child(crate::icon("account-warning-amber", 13., warning))
		.on_press(move || open.update(|shown| *shown = !*shown))
		.child(when(open, move || {
			overlay()
				.anchor(&anchor)
				.placement(Placement::Bottom)
				.align(Align::End)
				.offset(px(4.))
				.margin(px(6.))
				.on_press_outside(move |_: &Point<Points>| open.set(false))
				.on_cancel(move || open.set(false))
				.child(compact_card(
					view().w(px(230.)).p(px(10.)).child(label(message.clone()).selectable(true)),
					10.,
				))
		}))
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
			.when(!row.enabled, |t| t.text_color(|| rgb(muted()))),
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
		.accessibility_state(nsh_core::prelude::AccessibilityState {
			expanded: Some(expanded),
			..Default::default()
		})
		.focusable(true)
		.cursor_pointer()
		.rounded(px(4.))
		.focus_visible(|s| s.bg(rgba(0x719ada60)))
		.child(header);
	if !account_needs_login(row) && row.lifecycle_readiness != AccountLifecycleReadinessDto::Ready {
		identity = identity.child(note(account_readiness_status(row)));
	}
	identity.on_press(move || {
		c.state.update(|s| {
			if !s.expanded.remove(&id) {
				s.expanded.insert(id.clone());
			}
			s.review = None;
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
						Err(message) => c.state.update(|s| {
							s.target = Some(row.account_id.clone());
							s.message = Some(message.into());
						}),
					},
					Review::Replace { confirmation, .. } => c.execute(
						CommandPayload::SwitchCodexAccount {
							account_id,
							replace_shared_login: Some(confirmation.clone()),
						},
						None,
					),
				}
			}))
			.child(action("Cancel", false, move || c.state.update(|s| s.review = None))),
	)
}
