//! Settings and the menu bar use the same service projections and account controls.
pub(crate) mod notice;
pub(crate) mod service;

mod activity;
mod cards;
mod journal;
mod login;

use nsh_base::ButtonElement;
use nsh_core::{
	element,
	prelude::{
		self, AccessibilityRole, AccessibilityState, Accessible, CanDrop, Cursor, DragEvent,
		DragValue, Element, FluentBuilder, FontWeight, Interactive, IntoElement, KeyEvent, Memo,
		MouseEvent, ParentElement, Points, ReadSignal, Signal, Styled, Text, View,
	},
};

use self::service::{Controller, ListError, Load, Review, State, Surface};
use crate::{
	Client,
	feedback::{Feedback, Tone},
	motion,
	overlay::{self, Overlay},
	service::WorkspaceIssue,
	settings,
};
use activity::{QuotaDates, warning_for};
use decodex_protocol::{
	AccountDto, AccountLoginMethod, AccountProfileEmailDto, AccountProfileResult, CommandPayload,
	DeferredCodexAccountSwitchState, EntityId, EntityRevision, WireText,
};
use service::Details;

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

struct Reorder(EntityId, EntityRevision);

pub(crate) fn panel(client: Client) -> impl IntoElement {
	let inner = prelude::dynamic(move || {
		if client.connected.get()
			&& let Some(profile) = client.profile.get()
		{
			let controller = crate::menu::accounts(profile);

			controller.reload();

			prelude::cleanup(move || controller.hide_emails());

			let status = prelude::computed(move || {
				controller.state.with(|s| (s.load, s.accounts.is_empty()))
			});

			return prelude::dynamic(move || content(client, controller, status.get()));
		}
		if client.connecting.get() {
			loading_row().into_element()
		} else {
			unavailable(client, None, ListError::Offline).into_element()
		}
	});

	prelude::view()
		.w_full()
		.flex_1()
		.min_h(prelude::px(0.))
		.items_center()
		.pt(prelude::px(16.))
		.pb(prelude::px(24.))
		.child(
			prelude::view()
				.w_full()
				.max_w(prelude::px(620.))
				.min_h_0()
				.flex_1()
				.child(prelude::dynamic(move || {
					let issue @ WorkspaceIssue::Quota(_) = client.workspace_issue.get()? else {
						return None;
					};

					Some(notice::inline(issue.feedback()).mb(prelude::px(12.)))
				}))
				.child(inner)
				.child(
					settings::grok_account(client, activity::local_date_time)
						.map(|row| prelude::view().flex_none().pt(prelude::px(12.)).child(row)),
				),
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
	let mut card = prelude::view()
		.flex_none()
		.px(prelude::px(10.))
		.py(prelude::px(8.))
		.gap(prelude::px(6.))
		.child(menu_toolbar(c));
	let panel = prelude::view().w_full().min_w_0().max_h(room).pt(prelude::px(6.));

	if let Some(controller) = c
		&& s.load == Load::Ready
		&& !s.accounts.is_empty()
	{
		card = card.child(overview);

		// Reserve the same edge space inside the scroll clip for the card shadows.
		let list = rows(controller, true).p(prelude::px(6.));

		return panel
			.gap(prelude::px(2.))
			.child(compact_card(card).mx(prelude::px(6.)))
			.child(motion::scroll().min_h_0().flex_shrink(1.).child(list));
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
	let mut empty = prelude::view()
		.items_center()
		.px(prelude::px(10.))
		.py(prelude::px(8.))
		.gap(prelude::px(4.))
		.child(
			prelude::text(title)
				.text_size(prelude::px(12.))
				.line_height(prelude::px(15.))
				.text_color(|| prelude::rgb(ink()))
				.opacity(0.78_f32),
		);

	if let Load::Failed(problem) = load {
		empty = empty.child(recover(problem, c, "Reload accounts", crate::menu::open_diagnostics));
	}

	card = card.child(crate::menu::empty_overview()).child(empty);

	panel.px(prelude::px(6.)).pb(prelude::px(6.)).child(compact_card(card))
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
	prelude::text(value.into())
		.text_size(prelude::px(11.5))
		.line_height(prelude::px(16.5))
		.text_color(|| prelude::rgb(muted()))
}

fn label(value: impl Into<String>) -> Text {
	prelude::text(value.into())
		.text_size(prelude::px(12.5))
		.line_height(prelude::px(18.))
		.text_color(|| prelude::rgb(ink()))
}

fn actions() -> View {
	prelude::view().flex_row().items_center().flex_wrap().gap(prelude::px(6.))
}

fn group() -> View {
	prelude::view()
		.w_full()
		.min_w(prelude::px(0.))
		.rounded(prelude::px(8.))
		.border(prelude::px(0.5))
		.border_color(prelude::rgba(tint()))
		.bg(prelude::rgba(if crate::dark() { 0xffffff07 } else { 0x26193004 }))
}

fn action(title: impl Into<String>, primary: bool, press: impl Fn() + 'static) -> ButtonElement {
	let title = title.into();

	if primary {
		settings::primary_action(title.clone(), title, press)
	} else {
		settings::choice_button(title.clone(), title, false, press)
	}
}

fn icon_button(
	name: &'static str,
	title: &'static str,
	enabled: bool,
	color: u32,
	press: impl Fn() + 'static,
) -> View {
	prelude::view()
		.w(prelude::px(20.))
		.h(prelude::px(24.))
		.rounded(prelude::px(5.))
		.items_center()
		.justify_center()
		.role(AccessibilityRole::Button)
		.label(title)
		.disabled(!enabled)
		.tooltip(overlay::hint(title))
		.cursor_pointer()
		.hover(|s| s.bg(prelude::rgba(tint())))
		.focus_visible(|s| s.bg(prelude::rgba(0x719ada60)))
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

fn compact_card(body: View) -> View {
	crate::material(
		Overlay::Panel.frame(body),
		settings::menu_material(),
		settings::menu_clear_glass(),
	)
}

fn menu_toolbar(c: Option<Controller>) -> View {
	let notice = prelude::computed(move || {
		c?.state.with(|s| notice::global_notice(s).filter(|f| f.tone != Tone::Success))
	});
	let actions = prelude::computed(move || {
		let Some(c) = c else { return (false, false, false) };

		c.state.with(|s| {
			(
				s.load == Load::Ready && !s.busy,
				s.emails == Some(Surface::Menu),
				!s.accounts.is_empty(),
			)
		})
	});
	let bar = prelude::view()
		.flex_row()
		.items_center()
		.min_h(prelude::px(24.))
		.child(crate::menu::heading())
		.child(prelude::dynamic(move || notice.get().map(notice::menu_notice)))
		.child(c.map(|c| activity_retry(c, true)))
		.child(prelude::dynamic(move || {
			let (available, visible, has_accounts) = actions.get();
			let title = if visible { "Hide email addresses" } else { "Show email addresses" };

			prelude::view()
				.flex_row()
				.items_center()
				.child(icon_button(
					if visible { "eye" } else { "eye-slash" },
					title,
					(available && has_accounts) || visible,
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
				))
		}));

	prelude::view().gap(prelude::px(6.)).child(bar).child(prelude::dynamic(move || {
		let c = c?;

		c.state.with(|s| {
			if (actions.get().0 && s.show_login_choices) || s.login.is_some() {
				Some(with_prompt(login_controls(c, s), s))
			} else {
				None
			}
		})
	}))
}

// The daemon refreshes all account observations together. A per-row button would
// imply a narrower request than the service can make.
fn activity_retry(c: Controller, compact: bool) -> impl IntoElement {
	let visible = prelude::computed(move || c.state.with(notice::activity_retry_available));
	let busy = prelude::computed(move || c.state.with(|s| s.busy));

	prelude::dynamic(move || {
		if !visible.get() {
			return None;
		}

		let refreshing = c.refreshing_activity.get();
		let enabled = !busy.get() && !refreshing;
		let name = if refreshing {
			"Refreshing activity for all accounts"
		} else {
			"Refresh activity for all accounts"
		};
		let press = move || c.retry_activity();

		Some(if compact {
			let color = crate::menu::menu_accent();

			if refreshing {
				prelude::view()
					.w(prelude::px(20.))
					.h(prelude::px(24.))
					.items_center()
					.justify_center()
					.child(motion::loading(name, color))
			} else {
				icon_button("reset-cards", name, enabled, color, press)
			}
			.into_element()
		} else {
			settings::refresh_button(name.into(), move || refreshing, press)
				.disabled(!enabled)
				.into_element()
		})
	})
}

fn feedback(mut root: View, s: &State) -> View {
	if let Some(message) = notice::global_notice(s) {
		root = root.child(notice::inline(message));
	}

	with_prompt(root, s)
}

fn with_prompt(mut root: View, s: &State) -> View {
	if let Some(prompt) = s.login.as_ref().and_then(|login| login.prompt.as_ref()) {
		root = root.child(
			label(format!("Device code  {}", prompt.user_code.as_str()))
				.font_weight(FontWeight::SEMIBOLD),
		);
	}

	root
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
	group()
		.min_h(prelude::px(40.))
		.px(prelude::px(12.))
		.py(prelude::px(6.))
		.flex_row()
		.items_center()
		.flex_wrap()
		.gap(prelude::px(8.))
}

fn loading_row() -> View {
	status_row()
		.child(motion::loading("Loading accounts…", muted()))
		.child(label("Loading accounts…"))
}

fn unavailable(client: Client, controller: Option<Controller>, problem: ListError) -> View {
	let icon = if problem == ListError::Refused {
		crate::icon("bell-error", 14., warning)
	} else {
		crate::icon("account-warning-amber", 14., 0xe0bc88_u32)
	};

	status_row()
		.child(icon)
		.child(
			prelude::view()
				.flex_1()
				.min_w(prelude::px(110.))
				.gap(prelude::px(2.))
				.child(label(problem.title()).selectable(true))
				.child(note(problem.detail()).selectable(true)),
		)
		.child(recover(problem, controller, "Retry", move || settings::open_diagnostics(client)))
}

fn content(client: Client, c: Controller, status: (Load, bool)) -> View {
	let (load, empty) = status;
	let root = prelude::view().w_full().flex_1().min_h_0().min_w_0().gap(prelude::px(16.));

	match load {
		Load::Loading => return root.child(loading_row()),
		Load::Failed(problem) => return root.child(unavailable(client, Some(c), problem)),
		Load::Ready => {},
	}

	if empty {
		return root.child(motion::scroll().flex_1().min_h_0().child(prelude::dynamic(
			move || {
				let s = c.state.get();
				let empty = status_row()
					.child(crate::icon("team-members", 14., crate::settings::muted))
					.child(label("No accounts added").flex_1().min_w(prelude::px(110.)))
					.child(login_controls(c, &s));

				feedback(prelude::view().gap(prelude::px(16.)).child(empty), &s)
			},
		)));
	}

	let root=root.child(group().flex_none().gap(prelude::px(2.)).px(prelude::px(12.)).py(prelude::px(6.))
		.child(label("Codex sign-in").font_weight(FontWeight::MEDIUM))
		.child(note("Use the arrows to switch Codex. Decodex selects an account automatically. Bars show quota left.")))
		.child(prelude::dynamic(move || c.state.with(|s|toolbar(c,s))));
	let roster = rows(c, false);
	let quota = prelude::dynamic(move || c.state.with(|s| weekly_quota(c, s)));

	// Keep all controls reachable when wrapping leaves no room for an independent roster.
	if element::window().height.0 < 550. || element::window().width.0 < 700. {
		return prelude::view().flex_1().min_h_0().child(
			motion::scroll().flex_1().min_h_0().child(root.flex_none().child(roster).child(quota)),
		);
	}

	root.child(motion::scroll().min_h_0().flex_shrink(1.).child(roster))
		.child(prelude::view().flex_none().child(quota))
}

fn toolbar(c: Controller, s: &State) -> View {
	let visible = s.emails == Some(Surface::Settings);
	let bar = actions()
		.justify_between()
		.gap(prelude::px(12.))
		.child(
			actions()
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
				.child(activity_retry(c, false)),
		)
		.child(login_controls(c, s));

	feedback(prelude::view().flex_none().gap(prelude::px(16.)).child(bar), s)
}

// A profile refresh must not recreate the row or restart its disclosure.
fn rows(c: Controller, compact: bool) -> View {
	let dates = activity::quota_dates(c, compact);

	prelude::view().w_full().gap(prelude::px(8.)).child(prelude::each(
		move || c.state.with(|s| s.accounts.clone()),
		|row| row.account_id.clone(),
		move |row, _| {
			let open = prelude::computed(move || {
				c.state.with(|s| row.with(|r| s.expanded.contains(&r.account_id)))
			});
			let hovering = prelude::signal(false);
			let summary = account_row(c, row, compact, hovering, dates);
			let details = move || {
				prelude::view()
					.child(prelude::dynamic(move || {
						c.state.with(|s| {
							row.with(|r| {
								activity::details(
									s.details.get(&r.account_id),
									self::login::account_needs_login(r),
									compact,
								)
							})
						})
					}))
					.child(cards::strip(c, row, compact))
			};
			let item = prelude::view()
				.min_w_0()
				.px(prelude::px(if compact { 10. } else { 12. }))
				.py(prelude::px(if compact { 8. } else { 7. }))
				.on_mouse_enter(move |_: &MouseEvent| hovering.set(true))
				.on_mouse_leave(move |_: &MouseEvent| hovering.set(false))
				.child(summary);
			let item = item.child(motion::disclosure(open, None, details));
			let item = item.child(prelude::dynamic(move || {
				c.state.with(|s| row.with(|r| s.review_for(r).map(|review| confirm(c, r, review))))
			}));

			if compact { compact_card(item) } else { group().child(item) }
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
						drop(prelude::set_clipboard_text(value.clone()));
					},
				))
				.child(action("Open sign-in page", false, move || {
					drop(prelude::open_url(link.clone()));
				}));
		}

		controls = controls.child(
			action("Cancel", false, move || {
				c.state.update(|s| {
					s.cancelling = true;
					s.message = Some(Feedback::new(Tone::Info, "Cancelling sign-in…"));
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
	let mut row = group().flex_row().items_center().gap(prelude::px(12.)).px(prelude::px(12.)).py(prelude::px(9.))
        .child(prelude::view().flex_1().gap(prelude::px(2.)).child(label("Auto-activate weekly quota"))
            .child(note("Send a small request at the start of each weekly quota window. It uses quota. No chat is saved.")));

	if let Some(weekly) = s.weekly {
		row = row.child(settings::switch(
			"Auto-activate weekly quota",
			weekly.auto_activate_quota,
			!s.busy,
			move |value| {
				c.execute(
					CommandPayload::SetDesktopSettings { auto_activate_quota: value },
					Some(weekly.revision),
				);
			},
		));
	} else {
		row = row.child(action("Retry", false, move || c.reload()));
	}

	row
}

// Keep the focus target alive across quota refreshes and order changes.
fn reorder(c: Controller, row: ReadSignal<AccountDto>, hovering: Signal<bool>) -> impl IntoElement {
	let visible = prelude::computed(move || {
		c.state.with(|s| s.routing.as_ref().is_some_and(|r| r.order.len() > 1))
	});

	prelude::when(
		move || visible.get(),
		move || {
			let how = format!(
				"Drag to reorder accounts or use {} and {}.",
				settings::shortcut_label("alt+up"),
				settings::shortcut_label("alt+down"),
			);
			let focus = prelude::element_ref();
			let focused = prelude::signal(false);
			let busy = prelude::computed(move || c.state.with(|s| s.busy));

			prelude::view()
				.w(prelude::px(20.))
				.h(prelude::px(24.))
				.items_center()
				.justify_center()
				.cursor(Cursor::Grab)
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
				.tooltip(overlay::hint(how))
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
				.focus_visible(|s| s.bg(prelude::rgba(0x719ada45)))
				.on_key_down(move |event: &KeyEvent| {
					let Some(delta) = settings::account_step(event) else { return };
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
	hovering: Signal<bool>,
	dates: Memo<QuotaDates>,
) -> View {
	let status =
		prelude::computed(move || c.state.with(|s| row.with(|r| notice::row_notice(s, r))));
	let summary = actions()
		.min_h(prelude::px(if compact { 24. } else { 27. }))
		.when(compact, |v| v.gap(prelude::px(2.)))
		.child(prelude::dynamic(move || {
			c.state.with(|s| {
				row.with(|row| identity(c, s, row, s.expanded.contains(&row.account_id), compact))
			})
		}))
		.child(reorder(c, row, hovering))
		.when(compact, |v| v.child(prelude::dynamic(move || status.get().map(notice::menu_notice))))
		.child(prelude::dynamic(move || c.state.with(|s| row.with(|row| management(c, s, row)))));

	prelude::view()
		.min_w(prelude::px(0.))
		.gap(prelude::px(4.))
		.child(summary)
		.can_drop(CanDrop::new(|v| v.downcast_ref::<Reorder>().is_some()))
		.on_drop(move |event: &DragEvent| {
			if let Some(Reorder(source, revision)) = event.value.downcast_ref::<Reorder>() {
				let target = row.with_untracked(|item| item.account_id.clone());

				c.move_to(source, &target, *revision);
			}
		})
		.child(prelude::dynamic(move || {
			row.with(|row| {
				(!self::login::account_needs_login(row)).then(|| {
					c.state.with(|s| {
						dates.with(|dates| {
							activity::quota(row, s.details.get(&row.account_id), dates)
						})
					})
				})
			})
		}))
		.when(!compact, |v| v.child(prelude::dynamic(move || status.get().map(notice::inline))))
}

fn profile_labels<'a>(
	state: &'a State,
	id: &EntityId,
) -> (Option<&'a AccountProfileEmailDto>, Option<&'a WireText>) {
	match state.details.get(id).and_then(|d| d.profile.as_ref()) {
		Some(
			AccountProfileResult::Current(p) | AccountProfileResult::Cached { profile: p, .. },
		) => (Some(&p.email), p.plan_type.as_ref()),
		Some(AccountProfileResult::Unavailable { email, plan_type, .. }) =>
			(Some(email), plan_type.as_ref()),
		None => (None, None),
	}
}

fn identity(c: Controller, s: &State, row: &AccountDto, expanded: bool, compact: bool) -> View {
	let id = row.account_id.clone();
	let (email, plan) = profile_labels(s, &id);
	let surface = if compact { Surface::Menu } else { Surface::Settings };
	let display = match email {
		Some(AccountProfileEmailDto::Visible(e)) if s.emails == Some(surface) => e.as_str(),
		_ => row.alias.as_str(),
	};
	let mut header = prelude::view()
		.flex_row()
		.items_center()
		.gap(prelude::px(6.))
		.min_w(prelude::px(0.))
		.child(
			label(display)
				.min_w_0()
				.flex_shrink(1.)
				.truncate()
				.font_weight(FontWeight::MEDIUM)
				.when(!row.enabled, |t| t.text_color(|| prelude::rgb(muted()))),
		);

	if let Some(plan) = plan {
		header = header.child(note(plan.as_str()));
	}

	header = header.child(note(if expanded { "⌄" } else { "›" }));

	let identity = prelude::view()
		.flex_1()
		.min_w(prelude::px(80.))
		.min_h(prelude::px(24.))
		.justify_center()
		.role(AccessibilityRole::Button)
		.label(format!("Activity and reset cards for {display}"))
		.tooltip(overlay::hint(if expanded {
			"Hide activity and reset cards"
		} else {
			"Show activity and reset cards"
		}))
		.accessibility_state(AccessibilityState { expanded: Some(expanded), ..Default::default() })
		.focusable(true)
		.cursor_pointer()
		.rounded(prelude::px(4.))
		.focus_visible(|s| s.bg(prelude::rgba(0x719ada60)))
		.child(header);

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
	let mut controls = prelude::view().flex_row().items_center();
	let id = row.account_id.clone();
	let current = s
		.current
		.as_ref()
		.is_some_and(|(current, rev)| *current == id && *rev == row.account_revision);
	let pending = s.switch_for(&id);
	let waiting = pending == Some(DeferredCodexAccountSwitchState::Waiting);
	let applying =
		s.pending.as_ref().is_some_and(|p| p.state == DeferredCodexAccountSwitchState::Applying);
	let needs_login = self::login::account_needs_login(row);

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
			&& (waiting || (!current && self::login::codex_switch_available(row)));
		let mut switch = icon_button(
			"account-switch",
			name,
			enabled,
			if current { accent() } else { muted() },
			move || c.toggle_switch(id.clone()),
		);

		if current || pending.is_some() {
			switch = switch.bg(prelude::rgba(if current { 0x719ada45 } else { 0x719ada22 }));
		}

		controls = controls.child(switch);
	}

	// A profile refresh can require a new login while local controls are still usable.
	// Offer the same revision-bound sign-in without changing routing or eligibility.
	let renew = row.unsettled_operation.is_none()
		&& (s.details.get(&row.account_id).is_some_and(Details::activity_needs_login)
			|| matches!(
				row.lifecycle_readiness,
				decodex_protocol::AccountLifecycleReadinessDto::StoreMismatch
					| decodex_protocol::AccountLifecycleReadinessDto::ProviderMismatch
			));

	if needs_login || renew {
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
	}
	if !needs_login {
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

	prelude::view().gap(prelude::px(6.)).py(prelude::px(4.)).child(label(message)).child(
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
							s.message = Some(Feedback::new(Tone::Error, message));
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
