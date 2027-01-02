//! The notification center observes current issues. Dismissing a notice leaves its source alone.
mod delivery;

pub(crate) use delivery::writing;

use std::{collections::HashSet, slice};

use nsh_base::PopoverEvent;
use nsh_core::{
	Checked,
	prelude::{
		self, AccessibilityRole, AccessibilityState, Accessible, Element, ElementRef, FontWeight,
		Interactive, IntoElement, IntoReactive, Memo, ParentElement, SharedString, Signal, Stored,
		Styled, View, view,
	},
};

use crate::{
	Client, Section,
	accounts::{
		notice,
		service::{ListError, Load},
	},
	attention::{self, Prompt, Request},
	feedback::Tone,
	islands, menu,
	overlay::{self, Overlay},
	service::WorkspaceIssue,
	settings,
	startup::{self, Recovery},
	work::overview,
	workspace,
};
use decodex_core::work::WORK_PAGE_SIZE;
use decodex_protocol::{
	AgentSnapshotDto,
	work::{WorkNotice, WorkNoticeKind},
};
use delivery::{Arrivals, Dismissed, Gate};

type Key = (&'static str, String);

pub(crate) const QUIET_HINT: &str =
	"Mute optional reminders. Blocking requests and errors stay visible.";

const QUIET: &str = "DecodexQuietMode";
const COUNT: &str = "DecodexNotificationCount";
const QUESTIONS: &str = "DecodexQuestionNotices";

#[derive(Clone, Copy)]
struct Preferences {
	quiet: bool,
	count: bool,
	questions: bool,
}
impl Default for Preferences {
	fn default() -> Self {
		Self {
			quiet: matches!(
				settings::preference(QUIET, None).as_deref(),
				Some("true" | "1" | "YES")
			),
			count: matches!(
				settings::preference(COUNT, None).as_deref(),
				Some("true" | "1" | "YES")
			),
			questions: !matches!(
				settings::preference(QUESTIONS, None).as_deref(),
				Some("false" | "0" | "NO")
			),
		}
	}
}

#[derive(Clone, PartialEq)]
struct Notice {
	title: &'static str,
	detail: String,
	question: Option<String>,
	tone: Tone,
	action: Action,
	identity: Option<String>,
}
impl Notice {
	fn new(title: &'static str, detail: impl Into<String>, tone: Tone, action: Action) -> Self {
		Self { title, detail: detail.into(), question: None, tone, action, identity: None }
	}

	fn pending(&self) -> bool {
		match &self.action {
			Action::Chat(_) => true,
			Action::Work(work) => work.kind != WorkNoticeKind::Delivery,
			_ => false,
		}
	}

	// Display outstanding requests first, but keep the severity order for the bell.
	fn panel_order(&self) -> bool {
		!self.pending()
	}

	fn optional(&self) -> bool {
		match &self.action {
			Action::Chat(p) => p.kind.optional(),
			Action::Work(_) => true,
			Action::Accounts => matches!(self.tone, Tone::Info | Tone::Success),
			_ => false,
		}
	}

	fn key(&self) -> Key {
		(self.title, self.identity.as_ref().unwrap_or(&self.detail).clone())
	}

	fn identified(mut self, identity: String) -> Self {
		self.identity = Some(identity);

		self
	}
}

#[derive(Clone, Default, PartialEq)]
struct Feed {
	notices: Vec<Notice>,
	pending: usize,
}

#[derive(Clone, PartialEq)]
enum Action {
	None,
	Connect(Recovery),
	Accounts,
	Chat(Prompt),
	Work(WorkNotice),
}

pub(crate) fn quiet() -> bool {
	prelude::global::<Preferences>().get().quiet
}

pub(crate) fn set_quiet(value: bool) {
	settings::preference(QUIET, Some(if value { "true" } else { "false" }));

	prelude::global::<Preferences>().update(|p| p.quiet = value);
}

pub(crate) fn show_count() -> bool {
	prelude::global::<Preferences>().get().count
}

pub(crate) fn show_questions() -> bool {
	prelude::global::<Preferences>().get().questions
}

pub(crate) fn set_show_count(value: bool) {
	settings::preference(COUNT, Some(if value { "true" } else { "false" }));

	prelude::global::<Preferences>().update(|p| p.count = value);
}

pub(crate) fn set_show_questions(value: bool) {
	settings::preference(QUESTIONS, Some(if value { "true" } else { "false" }));

	prelude::global::<Preferences>().update(|p| p.questions = value);
}

pub(crate) fn panel(client: Client, status: Signal<bool>) -> impl IntoElement {
	let dismissed = prelude::signal(Dismissed::load());
	let (source, notices) = notifications(client, dismissed);
	let labels = overview::notification_labels(
		client,
		prelude::computed(move || {
			status.get()
				&& notices.with(|rows| rows.iter().any(|n| matches!(n.action, Action::Work(_))))
		}),
	);
	let first = prelude::element_ref();
	let has_notices = prelude::computed(move || notices.with(|rows| !rows.is_empty()));

	overlay::controlled_popover(status)
		.on_open(move || first.focus())
		.on_close(move || {
			// AppKit can still route Edit commands to the outgoing panel after
			// the answer editor mounts. Return the keyboard after NSH removes it.
			if !status.get_untracked()
				&& client.task_reply.get_untracked().is_some()
				&& client.section.get_untracked() == Section::Chat
				&& let Some(window) = client.window.get()
			{
				window.focus();
				client.composer.focus();
			}
		})
		.open(move || Some(status.get()))
		.on_open_change(move |event: &PopoverEvent| {
			if let PopoverEvent::OpenChange(value, _) = event {
				status.set(*value);

				if *value {
					super::dismiss();
				}
			}
		})
		.trigger(bell(notices, status))
		.child(prelude::dynamic(move || {
			let card = Overlay::Panel
				.view()
				.w(prelude::px(304.))
				.p(prelude::px(12.))
				.gap(prelude::px(8.))
				.window_drag(false);
			let header =
				notification_header(client, status, first, notices, dismissed, has_notices.get());

			// Keep the focused header mounted while task questions load.
			card.child(header).child(prelude::dynamic(move || {
				let mut rows = notices.get();

				rows.sort_by_key(Notice::panel_order);

				labels.with(|names| {
					for n in &mut rows {
						if let Action::Work(work) = &n.action
							&& let Some(label) =
								names.get(&(work.kind == WorkNoticeKind::Plan, work.target.clone()))
						{
							n.detail.clone_from(&label.title);

							if work.kind == WorkNoticeKind::Decision {
								n.question.clone_from(&label.question);
							}
						}
					}
				});

				let card = view().gap(prelude::px(8.)).min_h_0();
				let pending = source.with(|feed| feed.pending);
				let footer = (pending > 0).then(|| footer(client, status, pending, &rows));
				let count = rows.len();
				let card = if rows.is_empty() {
					let message =
						if pending > 0 { "No new notifications." } else { "No notifications." };

					card.child(
						prelude::text(message)
							.text_size(prelude::px(12.))
							.text_color(|| prelude::rgb(settings::muted())),
					)
				} else {
					card.child(
						prelude::scroll()
							.max_h(move || {
								prelude::px((prelude::window().height.0 - 168.).clamp(100., 384.))
							})
							.child(view().gap(prelude::px(8.)).children(
								rows.into_iter().enumerate().map(|(index, n)| {
									row(
										client,
										status,
										n,
										dismissed,
										pending > 0 || index + 1 < count,
									)
								}),
							)),
					)
				};

				card.children(footer)
			}))
		}))
}

fn notification_header(
	client: Client,
	status: Signal<bool>,
	first: ElementRef,
	notices: Memo<Vec<Notice>>,
	dismissed: Signal<Dismissed>,
	has_notices: bool,
) -> View {
	let mut header = view().flex_row().items_center().gap(prelude::px(4.)).child(
		prelude::text("Notifications")
			.text_size(prelude::px(12.))
			.text_color(|| prelude::rgb(settings::ink()))
			.font_weight(FontWeight::SEMIBOLD)
			.flex_1(),
	);

	if has_notices {
		let (label, hint) = if quiet() {
			("Clear visible notifications", "Clear visible notifications. Pending items stay open.")
		} else {
			("Clear all notifications", "Clear all notifications. Pending items stay open.")
		};

		header = header.child(
			workspace::tile(
				"trash",
				hint,
				|| false,
				move || dismissed.update(|keys| keys.dismiss(&notices.get_untracked())),
			)
			.label(label)
			.hint("Pending items stay open."),
		);
	}

	header
		.child(quiet_button().element_ref(&first))
		.child(workspace::tile(
			"settings",
			"Notification settings",
			|| false,
			move || {
				status.set(false);

				settings::open_general(client);
			},
		))
		.child(workspace::tile("close", "Close notifications", || false, move || status.set(false)))
}

fn requests(
	client: Client,
	snapshot: &AgentSnapshotDto,
	profile: &str,
	arrivals: &mut Arrivals,
	notices: &mut Vec<Notice>,
) -> usize {
	let enabled = !quiet();

	arrivals.begin(profile, snapshot);

	let prompts = attention::prompts(client, snapshot);
	// The list follows the current records, even if a question was restored
	// from history or its reminder was dismissed, quieted or delayed.
	let pending = attention::pending_count(&prompts, snapshot);

	for p in prompts {
		let key = delivery::fingerprint(profile, &p.key);
		let title = match p.kind {
			Request::Approval => "Approval required",
			Request::Input => "Answer required",
			Request::Elicitation => "Request pending",
			Request::Decision => "Decision needed",
			Request::OptionalInput | Request::Question => {
				if !arrivals.arrival(&key, p.live, None, enabled && show_questions()) {
					continue;
				}
				"Agent question"
			},
		};
		let tone = if p.kind.optional() { Tone::Info } else { Tone::Warning };

		notices.push(Notice::new(title, p.caption(true), tone, Action::Chat(p)).identified(key));
	}
	for work in &snapshot.work_status.notices {
		let key = delivery::fingerprint(
			profile,
			&serde_json::to_string(work).expect("serializable target"),
		);
		let (title, detail, tone) = match work.kind {
			WorkNoticeKind::Decision =>
				("Decision needed", "A question needs your decision.", Tone::Info),
			WorkNoticeKind::Plan => ("Proposed plan", "A plan is ready to review.", Tone::Info),
			WorkNoticeKind::Input => ("Check input", "An input is ready to check.", Tone::Info),
			WorkNoticeKind::Review => ("Review due", "An outcome is due for review.", Tone::Info),
			WorkNoticeKind::Delivery => {
				if !arrivals.arrival(&key, true, Some(work.sequence), enabled) {
					continue;
				}

				("Delivered", "A result has been assessed.", Tone::Success)
			},
		};

		if enabled {
			notices
				.push(Notice::new(title, detail, tone, Action::Work(work.clone())).identified(key));
		}
	}

	arrivals.finish(snapshot.work_status.revision, notices);

	pending
}

fn collect(client: Client, profile: Memo<String>, arrivals: Stored<Arrivals>) -> Feed {
	let mut notices = Vec::new();

	if let Some(message) = client.connection_error.get() {
		let action = Action::Connect(startup::recovery(&message));

		notices.push(Notice::new("Disconnected", message, Tone::Error, action));
	} else if client.connecting.get() {
		notices.push(Notice::new(
			"Connecting",
			"Decodex is connecting to the local service.",
			Tone::Info,
			Action::None,
		));
	}
	if let Some(issue) = client.workspace_issue.get() {
		let feedback = issue.feedback();
		let (title, action) = match issue {
			WorkspaceIssue::Quota(_) => ("Usage limits", Action::Accounts),
			WorkspaceIssue::Unavailable | WorkspaceIssue::CapacityExceeded =>
				("Workspace", Action::None),
		};

		notices.push(Notice::new(title, feedback.text, feedback.tone, action));
	}
	if let Some((id, message)) = client.workspace_alert.get() {
		notices.push(Notice::new("Workspace", message, Tone::Warning, Action::None).identified(id));
	}

	let pending = if client.connected.get()
		&& let Some(snapshot) = client.snapshot.get().filter(|s| !s.connection_initializing)
	{
		arrivals.with(|a| requests(client, &snapshot, &profile.get(), a, &mut notices))
	} else {
		arrivals.replace(Arrivals::default());

		0
	};

	if let Some(controller) = menu::active_accounts() {
		controller.state.with(|state| {
			if let Load::Failed(problem) = state.load {
				notices.push(Notice::new(
					"Accounts",
					problem.title(),
					if problem == ListError::Refused { Tone::Error } else { Tone::Warning },
					Action::Accounts,
				));
			}
			if let Some(message) = notice::global_notice(state) {
				notices.push(Notice::new("Accounts", message.text, message.tone, Action::Accounts));
			}

			for row in &state.accounts {
				let Some(message) = notice::row_notice(state, row) else {
					continue;
				};
				let key = format!(
					"{}/{:?}/{}",
					row.account_id.as_str(),
					row.account_revision,
					message.text
				);
				let detail = format!("{} — {}", row.alias.as_str(), message.text);

				notices.push(
					Notice::new("Accounts", detail, message.tone, Action::Accounts).identified(key),
				);
			}
		})
	}

	let mut seen = HashSet::new();
	let muted = quiet();

	notices.retain(|n| !(muted && n.optional()) && seen.insert(n.key()));
	notices.sort_by_key(|n| n.tone);

	Feed { notices, pending }
}

fn visible(mut notices: Vec<Notice>, dismissed: &Dismissed, accounts_visible: bool) -> Vec<Notice> {
	notices
		.retain(|n| !dismissed.contains(n) && !(accounts_visible && n.action == Action::Accounts));

	notices
}

fn control(label: impl IntoReactive<SharedString>) -> View {
	view()
		.focusable(true)
		.cursor_pointer()
		.role(AccessibilityRole::Button)
		.label(label)
		.items_center()
		.justify_center()
		.rounded(prelude::px(6.))
		.min_h(prelude::px(24.))
		.min_w(prelude::px(24.))
		.transition_colors()
		.duration(|| if settings::reduced_motion() { 0. } else { 150_f32 })
		.ease_out()
		.hover(|s| s.bg(|| prelude::rgba(settings::palette().hover_fill())))
		.active(|s| s.bg(|| prelude::rgba(settings::palette().pressed_fill())))
		.focus_visible(|s| s.bg(|| prelude::rgba(settings::accent_fill(0x48))))
}

fn bell(notices: Memo<Vec<Notice>>, status: Signal<bool>) -> View {
	workspace::toolbar_menu("Notifications", status)
		.hint(|| if quiet() { "Quiet mode is on." } else { "" })
		.label(move || {
			notices.with(|rows| {
				if rows.is_empty() {
					"Notifications".to_owned()
				} else {
					format!("Notifications ({})", rows.len())
				}
			})
		})
		.relative()
		.window_drag(false)
		.child(prelude::dynamic(move || {
			let (count, tone) = notices.with(|n| (n.len(), n.first().map(|n| n.tone)));
			let name = match tone {
				_ if quiet() => "bell-quiet",
				None => "bell",
				Some(Tone::Error) => "bell-error",
				Some(Tone::Warning) => "bell-attention",
				Some(Tone::Info | Tone::Success) => "bell-info",
			};
			let color = tone.map_or_else(
				|| if status.get() { settings::accent() } else { settings::muted() },
				Tone::color,
			);
			let mut glyph =
				view().size(prelude::px(16.)).relative().child(crate::icon(name, 16., color));

			if show_count() && count > 0 {
				let label = if count > 99 { "99+".into() } else { count.to_string() };

				glyph = glyph.child(
					view()
						.absolute()
						.right(prelude::px(-7.))
						.top(prelude::px(-7.))
						.min_w(prelude::px(14.))
						.h(prelude::px(14.))
						.px(prelude::px(3.))
						.rounded(prelude::px(7.))
						.bg(prelude::rgb(color))
						.justify_center()
						.items_center()
						.child(prelude::text(label).text_size(prelude::px(9.)).text_color(
							prelude::rgb(if crate::dark() { 0x17171a } else { 0xffffff }),
						)),
				);
			}

			glyph
		}))
}

fn row(
	client: Client,
	open: Signal<bool>,
	notice: Notice,
	dismissed: Signal<Dismissed>,
	divider: bool,
) -> View {
	let to_dismiss = notice.clone();
	let tone = notice.tone;
	let title = notice.title;
	let direct = matches!(notice.action, Action::Chat(_) | Action::Work(_));
	let scope = if direct { format!(" ({})", notice.detail) } else { String::new() };
	let dismiss = workspace::toolbar_button("Dismiss notification", || false)
		.label(format!("Dismiss {title}{scope}"))
		.child(crate::icon("close", 10., settings::muted))
		.on_press(move || dismissed.update(|set| set.dismiss(slice::from_ref(&to_dismiss))));
	let item = view()
		.gap(prelude::px(4.))
		.pb(prelude::px(if divider { 8. } else { 0. }))
		.border_b(prelude::px(if divider { 0.5 } else { 0. }))
		.border_color(|| prelude::rgba(settings::palette().pressed_fill()));
	let label = match &notice.action {
		Action::None => title,
		Action::Connect(recovery) => recovery.label,
		Action::Accounts => "Accounts",
		Action::Chat(p) => p.kind.verb(),
		Action::Work(w) => match w.kind {
			WorkNoticeKind::Plan => "Review plan",
			WorkNoticeKind::Decision => "Answer question",
			WorkNoticeKind::Input => "Check input",
			WorkNoticeKind::Review => "Review outcome",
			WorkNoticeKind::Delivery => "View result",
		},
	};
	let heading = |name: &'static str| {
		prelude::text(name)
			.text_size(prelude::px(12.))
			.font_weight(FontWeight::SEMIBOLD)
			.text_color(move || {
				prelude::rgb(if tone == Tone::Info { settings::ink() } else { tone.color() })
			})
	};
	let passive = matches!(notice.action, Action::None);
	let question = match &notice.action {
		Action::Chat(p)
			if matches!(p.kind, Request::Question | Request::Input | Request::OptionalInput) =>
			overview::question(&p.key),
		_ => notice.question,
	};
	let press = move || {
		open.set(false);

		match &notice.action {
			Action::None => {},
			Action::Connect(recovery) => client.connect(recovery.install),
			Action::Accounts => client.section.set(Section::Accounts),
			Action::Chat(p) => p.open(client),
			Action::Work(w) => attention::open_work(client, w),
		}
	};

	if direct {
		let answering = question.is_some();
		let row = overview::pending_row(notice.detail, question, answering, label, press);

		return item.flex_row().items_start().child(row.flex_1()).child(dismiss);
	}

	let detail = prelude::text(notice.detail)
		.selectable(true)
		.text_color(|| prelude::rgb(settings::ink()))
		.text_size(prelude::px(12.))
		.line_height(prelude::px(17.));
	let action = control(label).on_press(press);
	// Keep errors selectable. Use the account heading itself as the destination.
	let mut header = view().flex_row().items_center().gap(prelude::px(4.));

	if passive {
		header = header.child(heading(title).flex_1());
	} else if title == label {
		header = header.child(
			action
				.flex_1()
				.flex_row()
				.justify_start()
				.gap(prelude::px(4.))
				.child(heading(title))
				.child(crate::icon("chevron-right", 11., settings::muted)),
		);
	} else {
		header = header.child(heading(title).flex_1()).child(
			action.px(prelude::px(4.)).child(
				prelude::text(label)
					.text_size(prelude::px(12.))
					.text_color(|| prelude::rgb(islands::accent())),
			),
		);
	}

	item.child(header.child(dismiss)).child(detail)
}

fn pending_help(pending: usize, rows: &[Notice]) -> String {
	let visible = rows.iter().filter(|n| n.pending()).count();

	if pending <= visible || pending >= WORK_PAGE_SIZE {
		return "Clearing notifications leaves pending items open.".into();
	}

	match pending - visible {
		1 => "Includes 1 item without a reminder.".into(),
		n => format!("Includes {n} items without reminders."),
	}
}

fn help(control: View, message: String) -> View {
	control.hint(message.clone()).tooltip(overlay::hint(message))
}

fn footer(client: Client, status: Signal<bool>, pending: usize, rows: &[Notice]) -> View {
	let label = attention::pending_label("View all pending items", pending);

	view().flex_row().child(
		help(control(label.clone()), pending_help(pending, rows))
			.px(prelude::px(3.))
			.child(
				prelude::text(label)
					.text_size(prelude::px(12.))
					.text_color(|| prelude::rgb(islands::accent())),
			)
			.on_press(move || {
				status.set(false);

				overview::show_pending(client);
			}),
	)
}

fn quiet_button() -> View {
	let enabled = quiet();
	let hint = if enabled { "Resume optional reminders." } else { QUIET_HINT };

	workspace::tile(if enabled { "bell-quiet-on" } else { "bell-quiet" }, hint, quiet, || {
		set_quiet(!quiet())
	})
	.role(AccessibilityRole::Switch)
	.label("Quiet mode")
	.hint(hint)
	.accessibility_state(AccessibilityState {
		checked: Some(if enabled { Checked::True } else { Checked::False }),
		..Default::default()
	})
}

fn notifications(client: Client, dismissed: Signal<Dismissed>) -> (Memo<Feed>, Memo<Vec<Notice>>) {
	let profile = prelude::computed(move || {
		client.profile.with(|p| p.as_ref().map(|p| p.draft_scope_key()).unwrap_or_default())
	});
	let arrivals = prelude::stored(Arrivals::default());
	let source = prelude::computed(move || collect(client, profile, arrivals));

	prelude::effect(move || {
		source.with(|feed| dismissed.update(|keys| keys.retain(&feed.notices)))
	});

	let writing = delivery::writing_now(client);
	let gate = prelude::stored(Gate::default());
	let notices = prelude::computed(move || {
		let rows = dismissed
			.with(|keys| visible(source.get().notices, keys, settings::accounts_visible(client)));

		gate.with(|g| g.filter(rows, writing.get()))
	});

	(source, notices)
}

#[cfg(test)]
mod tests {
	use std::time::{Duration, SystemTime};

	use nsh_core::{
		ApproxTextEngine, Core, MountBatch, MountItem,
		element::{Accessible, Interactive, ParentElement, Root, Styled},
		prelude::{self, Component, EventKind, EventPayload, NoEvent, Scope},
		time::Clock,
	};

	use crate::{
		client::tests::{self},
		composer,
		islands::status::{
			self, AccessibilityRole, Action, AgentSnapshotDto, Arrivals, Checked, Client,
			Dismissed, Gate, IntoElement, Notice, Preferences, Prompt, Request, Tone, WorkNotice,
			WorkNoticeKind, WorkspaceIssue, attention, delivery, view,
		},
	};
	use decodex_protocol::{
		AgentAccountQuotaRecovery::{Exhausted, Unavailable},
		AgentAsyncQuestionDto, AgentDispatchStateDto, AgentHistoryResult, AgentPendingEventDto,
		AgentQuestionTargetDto, AgentWorkStatusDto,
	};

	struct Center;
	impl Component for Center {
		type Event = NoEvent;
		type Props = ();

		fn view(_: (), _: Scope<NoEvent>) -> impl IntoElement {
			let client = Client::new();

			client.connection_error.set(Some("The local service stopped.".into()));
			client.error("Could not save navigation settings.".into());
			client.chat_error("Could not attach the file.".into());

			let status = prelude::signal(false);

			view()
				.flex_row()
				.child(status::panel(client, status))
				.child(
					view()
						.label("Refresh notices")
						.on_press(move || client.error("Updated workspace notice.".into())),
				)
				.child(prelude::text(move || {
					if client.connection_error.get().is_some() { "Offline" } else { "Recovered" }
				}))
		}
	}

	struct Editor;
	impl Component for Editor {
		type Event = NoEvent;
		type Props = ();

		fn view(_: (), _: Scope<NoEvent>) -> impl IntoElement {
			let client = Client::new();

			prelude::global::<Preferences>().set(Preferences {
				quiet: false,
				count: false,
				questions: true,
			});

			client.connected.set(true);
			client.snapshot.set(Some(tests::snapshot(&["active", "research"]).into()));
			client.selected.set(Some("active".into()));
			client.draft.set("Field notes".into());

			let (_, delivered) =
				status::notifications(client, prelude::signal(Dismissed::default()));

			view()
				.size_full()
				.child(composer::panel(client))
				.child(status::control("Arrive").on_press(move || {
					let mut data = tests::snapshot(&["active", "research"]);

					data.work_status.revision = 2;
					data.work_status.notices = vec![work("estimate", 2, WorkNoticeKind::Delivery)];

					data.pending_events.push(event("research", 9, "permission_pending"));
					client.snapshot.set(Some(data.into()));
				}))
				.child(prelude::text(move || {
					delivered
						.with(|rows| rows.iter().map(|n| n.title).collect::<Vec<_>>().join(" + "))
				}))
		}
	}

	struct PendingFixture<const ELICIT: bool>;
	impl<const ELICIT: bool> Component for PendingFixture<ELICIT> {
		type Event = NoEvent;
		type Props = ();

		fn view(_: (), _: Scope<NoEvent>) -> impl IntoElement {
			let client = Client::new();

			client.connected.set(true);

			let mut s = tests::snapshot(&["A", "B"]);
			let kind = if ELICIT { "server_request_pending" } else { "permission_pending" };

			s.pending_events.push(event("A", 1, kind));
			s.pending_questions.insert(
				"B".into(),
				AgentQuestionTargetDto { id: "prior".into(), arrived_live: false },
			);
			client.snapshot.set(Some(s.into()));

			let open = prelude::signal(true);

			view().child(status::panel(client, open)).child(prelude::text(move || {
				if open.get() { None } else { client.selected.get() }.unwrap_or_default()
			}))
		}
	}

	fn history(ids: &[(&str, bool)], expired: &[&str]) -> AgentHistoryResult {
		AgentHistoryResult::Available {
			missing_folder: None,
			questions: ids
				.iter()
				.map(|(id, live)| AgentAsyncQuestionDto {
					id: (*id).into(),
					arrived_live: *live,
					title: "Continue?".into(),
					options: Vec::new(),
				})
				.collect(),
			expired_question_ids: expired.iter().copied().map(String::from).collect(),
			questions_truncated: false,
			questions_recovering: false,
			misalignment: None,
			usage: None,
			entries: Vec::new(),
			has_more: false,
			next_before: None,
			live: Vec::new(),
		}
	}

	fn event(chat: &str, id: i64, kind: &str) -> AgentPendingEventDto {
		AgentPendingEventDto {
			id,
			work_item_id: chat.into(),
			event_kind: kind.into(),
			source_event_id: format!("origin-{id}"),
			created_at_micros: id,
			is_blocking: None,
			delivery_claimed: false,
		}
	}

	fn work(target: &str, sequence: i64, kind: WorkNoticeKind) -> WorkNotice {
		WorkNotice {
			kind,
			target: target.into(),
			sequence,
			question_owner: None,
			input_version: String::new(),
		}
	}

	fn batch(client: Client, s: &AgentSnapshotDto, a: &mut Arrivals) -> Vec<Notice> {
		let mut rows = Vec::new();

		status::requests(client, s, "home", a, &mut rows);

		rows
	}

	#[test]
	fn question_notices_only_follow_live_arrivals_in_a_ready_scope() {
		tests::run(|client| {
			client.connected.set(true);

			prelude::global::<Preferences>().set(Preferences {
				questions: true,
				count: false,
				quiet: false,
			});

			let s = tests::snapshot(&["A"]);

			client.selected.set(Some("A".into()));

			let mut a = Arrivals::default();
			let mut show = |h: AgentHistoryResult| {
				client.history.set(Some(h.into()));

				batch(client, &s, &mut a)
			};

			assert!(show(history(&[("initial", true)], &[])).is_empty());
			assert!(
				show(history(&[("restored", false), ("expired", true)], &["expired"])).is_empty()
			);
			assert_eq!(show(history(&[("new", true)], &[])).len(), 1);
			assert!(show(history(&[("new", true)], &["new"])).is_empty());
			assert!(show(history(&[("new", true)], &[])).is_empty());
		});
	}

	#[test]
	fn background_question_is_visible_without_replaying_restores_or_re_enabling() {
		tests::run(|client| {
			client.connected.set(true);

			let prefs = prelude::global::<Preferences>();

			prefs.set(Preferences { questions: false, count: false, quiet: false });

			let mut s = tests::snapshot(&["A", "B"]);

			client.selected.set(Some("A".into()));

			let mut a = Arrivals::default();

			assert!(batch(client, &s, &mut a).is_empty());

			s.pending_questions
				.insert("B".into(), AgentQuestionTargetDto { id: "b1".into(), arrived_live: true });

			assert!(batch(client, &s, &mut a).is_empty());

			prefs.update(|p| p.questions = true);

			assert!(batch(client, &s, &mut a).is_empty());
			assert_eq!(attention::prompts(client, &s)[0].chat, "B");

			s.pending_questions.get_mut("B").unwrap().id = "b2".into();

			assert_eq!(batch(client, &s, &mut a).len(), 1);

			s.runtime_source = Some(decodex_protocol::EntityId::new("reconnected").unwrap());

			assert!(batch(client, &s, &mut a).is_empty());

			s.archived_work_ids.insert("B".into());

			assert!(attention::prompts(client, &s).is_empty());
		});
	}

	#[test]
	fn an_approval_can_cover_a_restored_question_without_turning_it_into_a_new_message() {
		tests::run(|client| {
			client.connected.set(true);

			prelude::global::<Preferences>().set(Preferences {
				quiet: false,
				questions: true,
				count: false,
			});

			let mut s = tests::snapshot(&["A"]);

			s.pending_questions.insert(
				"A".into(),
				AgentQuestionTargetDto { id: "covered".into(), arrived_live: true },
			);
			s.pending_events.push(event("A", 9, "permission_pending"));

			let mut a = Arrivals::default();

			assert_eq!(batch(client, &s, &mut a)[0].title, "Approval required");

			s.pending_events.clear();

			assert!(batch(client, &s, &mut a).is_empty());
			assert!(matches!(
				attention::prompts(client, &s).as_slice(),
				[Prompt { kind: Request::Question, .. }]
			));

			s.pending_questions.get_mut("A").unwrap().id = "replacement".into();

			assert_eq!(batch(client, &s, &mut a)[0].title, "Agent question");

			s.work_items[0].status = decodex_protocol::AgentWorkStatusDto::Resolved;

			assert!(attention::prompts(client, &s).is_empty());
		});
	}

	#[test]
	fn only_an_explicit_idle_decision_is_an_action_and_native_permissions_take_precedence() {
		tests::run(|client| {
			client.connected.set(true);

			prelude::global::<Preferences>().set(Preferences {
				quiet: true,
				questions: true,
				count: false,
			});

			let mut a = Arrivals::default();
			let mut s = tests::snapshot(&["A"]);

			s.work_items[0].dispatch_state = AgentDispatchStateDto::Unknown;

			assert!(batch(client, &s, &mut a).is_empty());

			s.work_items[0].status = AgentWorkStatusDto::UserDecision;

			for state in [
				AgentDispatchStateDto::Unknown,
				AgentDispatchStateDto::Dispatching,
				AgentDispatchStateDto::Running,
			] {
				s.work_items[0].dispatch_state = state;

				assert!(batch(client, &s, &mut a).is_empty());
			}

			s.work_items[0].dispatch_state = AgentDispatchStateDto::Idle;

			let decision = batch(client, &s, &mut a);

			assert_eq!(decision.len(), 1);
			assert_eq!(decision[0].title, "Decision needed");

			s.pending_events.push(event("A", 2, "permission_pending"));

			let approval = batch(client, &s, &mut a);

			assert_eq!(approval.len(), 1);
			assert_eq!(approval[0].title, "Approval required");

			s.pending_events.clear();

			s.work_items[0].status = AgentWorkStatusDto::Wait;

			assert!(batch(client, &s, &mut a).is_empty());
		});
	}

	#[test]
	fn codex_nonblocking_input_can_wait_but_must_never_cover_a_permission_request() {
		tests::run(|client| {
			client.connected.set(true);

			let prefs = prelude::global::<Preferences>();

			prefs.set(Preferences { quiet: false, questions: true, count: false });

			let mut s = tests::snapshot(&["A"]);
			let mut a = Arrivals::default();

			assert!(batch(client, &s, &mut a).is_empty());

			let mut q = event("A", 1, "user_input_pending");

			q.is_blocking = Some(false);

			s.pending_events.push(q);

			let questions = batch(client, &s, &mut a);

			assert_eq!(questions.len(), 1);
			assert!(questions[0].optional());

			prefs.update(|p| p.quiet = true);

			assert!(batch(client, &s, &mut a).is_empty());
			assert_eq!(attention::prompts(client, &s)[0].kind, Request::OptionalInput);

			s.pending_events.push(event("A", 2, "permission_pending"));

			let approval = batch(client, &s, &mut a);

			assert_eq!(approval.len(), 1);
			assert_eq!(approval[0].title, "Approval required");
			assert_eq!(attention::first(&s, "A").unwrap().0.id, 2);

			s.pending_events.pop();

			prefs.update(|p| p.quiet = false);

			assert!(batch(client, &s, &mut a).is_empty());

			for flag in [None, Some(true)] {
				s.pending_events[0].is_blocking = flag;

				assert_eq!(batch(client, &s, &mut a)[0].title, "Answer required");
			}
		});
	}

	#[test]
	fn repeated_or_replaced_requests_follow_the_form_even_when_quiet() {
		tests::run(|client| {
			client.connected.set(true);

			prelude::global::<Preferences>().set(Preferences {
				questions: false,
				count: false,
				quiet: true,
			});

			let mut s = tests::snapshot(&["A", "B"]);
			let approval = event("A", 5, "permission_pending");

			s.pending_events = vec![
				event("A", 4, "agent_turn_completed"),
				approval.clone(),
				approval,
				event("A", 6, "user_input_pending"),
				event("B", 7, "server_request_pending"),
			];

			s.work_status.notices.push(work("research", 1, WorkNoticeKind::Decision));

			let mut a = Arrivals::default();
			let initial = batch(client, &s, &mut a);

			assert_eq!(initial.len(), 2);
			assert_eq!(initial[0].title, "Approval required");

			let mut seen = Dismissed::default();

			seen.remember(&initial[0]);

			assert_eq!(status::visible(batch(client, &s, &mut a), &seen, false).len(), 1);

			s.runtime_source = Some(decodex_protocol::EntityId::new("reconnected").unwrap());

			assert_eq!(status::visible(batch(client, &s, &mut a), &seen, false).len(), 1);

			s.pending_events.retain(|e| e.id != 5);

			let next = status::visible(batch(client, &s, &mut a), &seen, false);

			assert_eq!(next.len(), 2);
			assert_eq!(next[0].title, "Answer required");

			s.pending_events.clear();

			assert!(batch(client, &s, &mut a).is_empty());

			prelude::global::<Preferences>().update(|p| p.quiet = false);

			let decisions = batch(client, &s, &mut a);

			assert_eq!(decisions.len(), 1);
			assert!(decisions[0].optional() && decisions[0].tone == Tone::Info);
		});
	}

	#[test]
	fn writing_holds_only_new_optional_notices_and_drops_obsolete_results() {
		tests::run(|client| {
			client.connected.set(true);

			prelude::global::<Preferences>().set(Preferences {
				questions: true,
				count: true,
				quiet: false,
			});

			let mut s = tests::snapshot(&["A"]);

			s.work_status.revision = 4;
			s.work_status.notices = vec![
				work("past", 3, WorkNoticeKind::Delivery),
				work("agenda", 4, WorkNoticeKind::Plan),
			];

			let mut a = Arrivals::default();
			let mut gate = Gate::default();

			assert_eq!(gate.filter(batch(client, &s, &mut a), false).len(), 1);

			s.work_status.revision = 6;

			s.work_status.notices.extend([
				work("brief", 5, WorkNoticeKind::Delivery),
				work("flights", 6, WorkNoticeKind::Review),
			]);
			s.pending_events.push(event("A", 1, "permission_pending"));

			let during = gate.filter(batch(client, &s, &mut a), true);

			assert_eq!(during.len(), 2);
			assert!(during.iter().any(|n| n.title == "Approval required"));

			s.work_status.notices.retain(|w| w.target != "flights");
			s.pending_events.clear();

			assert_eq!(gate.filter(batch(client, &s, &mut a), true).len(), 1);

			let after = gate.filter(batch(client, &s, &mut a), false);

			assert_eq!(after.len(), 2);
			assert!(after.iter().any(|n| n.title == "Delivered"));
			assert_eq!(batch(client, &s, &mut Arrivals::default()).len(), 1);
		});
	}

	#[test]
	fn quota_has_one_account_action_even_in_quiet_mode_and_can_recur_after_recovery() {
		tests::run(|client| {
			prelude::global::<Preferences>().set(Preferences {
				questions: true,
				count: true,
				quiet: true,
			});

			client.chat_error("Could not attach the map.".into());

			let profile = prelude::computed(String::new);
			let arrivals = prelude::stored(Arrivals::default());
			let rows = || status::collect(client, profile, arrivals).notices;

			assert!(rows().is_empty());

			let mut seen = Dismissed::default();

			client.workspace_issue.set(Some(WorkspaceIssue::Quota(Unavailable)));

			let first = rows();

			assert_eq!(first.len(), 1);
			assert!(matches!(first[0].action, Action::Accounts));
			assert!(first[0].tone == Tone::Warning);
			assert!(status::visible(first.clone(), &seen, true).is_empty());

			seen.dismiss(&first);

			assert!(status::visible(rows(), &seen, false).is_empty());

			client.workspace_issue.set(Some(WorkspaceIssue::Quota(Exhausted)));

			let exhausted = status::visible(rows(), &seen, false);

			assert_eq!(exhausted.len(), 1);
			assert!(exhausted[0].tone == Tone::Error);

			client.workspace_issue.set(None);

			assert!(rows().is_empty());

			seen.retain(&rows());
			client.workspace_issue.set(Some(WorkspaceIssue::Quota(Unavailable)));

			assert_eq!(status::visible(rows(), &seen, false).len(), 1);
		});
	}

	#[test]
	fn dismissal_is_bound_to_its_source_and_not_to_a_shared_label() {
		let item = Notice::new(
			"Check input",
			"Build",
			Tone::Warning,
			Action::Work(work("same", 1, WorkNoticeKind::Input)),
		);
		let dismissed = item.clone().identified(delivery::fingerprint("one", "A"));
		let next = item.identified(delivery::fingerprint("two", "A"));
		let accounts = Notice::new("Accounts", "Updating…", Tone::Info, Action::Accounts);
		let mut seen = Dismissed::default();

		seen.remember(&dismissed);

		let activity = Notice::new(
			"Account profile",
			"Could not update activity.",
			Tone::Warning,
			Action::Accounts,
		);
		let notices = vec![dismissed, next.clone(), accounts, activity];
		let shown = status::visible(notices.clone(), &seen, true);

		assert_eq!(shown.len(), 1);
		assert_eq!(shown[0].key(), next.key());
		assert_eq!(status::visible(notices, &seen, false).len(), 3);
	}

	#[test]
	fn the_panel_puts_questions_before_account_alerts_without_changing_bell_severity() {
		let feed = [
			Notice::new("Accounts", "Sign in", Tone::Error, Action::Accounts),
			Notice::new(
				"Check input",
				"Map",
				Tone::Warning,
				Action::Work(work("map", 1, WorkNoticeKind::Input)),
			),
			Notice::new(
				"Decision needed",
				"Friday",
				Tone::Info,
				Action::Work(work("visit", 2, WorkNoticeKind::Decision)),
			),
			Notice::new(
				"Delivered",
				"Guide",
				Tone::Success,
				Action::Work(work("guide", 3, WorkNoticeKind::Delivery)),
			),
		];
		let mut panel = feed.clone();

		panel.sort_by_key(Notice::panel_order);

		assert!(feed[0].tone == Tone::Error);
		assert_eq!(panel.map(|row| row.detail), ["Map", "Friday", "Sign in", "Guide"]);
	}

	#[test]
	fn pending_help_excludes_deliveries_and_status_messages_and_respects_the_page_limit() {
		let rows = [
			Notice::new(
				"Delivered",
				"Guide",
				Tone::Success,
				Action::Work(work("guide", 1, WorkNoticeKind::Delivery)),
			),
			Notice::new("Accounts", "Updated", Tone::Info, Action::Accounts),
			Notice::new(
				"Decision needed",
				"Walk",
				Tone::Warning,
				Action::Work(work("route", 2, WorkNoticeKind::Decision)),
			),
		];

		assert_eq!(status::pending_help(2, &rows), "Includes 1 item without a reminder.");
		assert_eq!(
			status::pending_help(1, &rows),
			"Clearing notifications leaves pending items open."
		);
		assert_eq!(
			status::pending_help(decodex_core::work::WORK_PAGE_SIZE, &rows),
			status::pending_help(1, &rows)
		);
	}

	#[test]
	fn clearing_the_bell_keeps_the_same_pending_total_including_restored_questions() {
		let mut core =
			Core::new(ApproxTextEngine, prelude::size(prelude::px(500.), prelude::px(420.)));

		core.mount_root(&Root::new::<PendingFixture<false>>(|| ()));

		let open = core.commit().unwrap();
		let clear = open
			.items
			.iter()
			.find_map(|item| match item {
				MountItem::ViewProps { id, props }
					if props.accessibility.label.as_deref() == Some("Clear all notifications") =>
					Some(*id),
				_ => None,
			})
			.expect("one new reminder");
		let pending = |items: &[MountItem], hint: &str| {
			assert!(items.iter().any(|item| matches!(item, MountItem::ViewProps { props, .. }
				if props.accessibility.label.as_deref() == Some("View all pending items (2)")
					&& props.accessibility.hint.as_deref() == Some(hint))));
		};

		pending(&open.items, "Includes 1 item without a reminder.");

		assert!(core.component_event(clear, EventKind::Press, &EventPayload::None));

		let cleared = core.commit().unwrap();

		pending(&cleared.items, "Includes 2 items without reminders.");
	}

	#[test]
	fn reviewing_a_native_request_closes_notifications_and_opens_its_chat() {
		let mut core =
			Core::new(ApproxTextEngine, prelude::size(prelude::px(500.), prelude::px(420.)));

		core.mount_root(&Root::new::<PendingFixture<true>>(|| ()));

		let open = core.commit().unwrap();
		let review = open
			.items
			.iter()
			.find_map(|item| match item {
				MountItem::ViewProps { id, props }
					if props
						.accessibility
						.label
						.as_deref()
						.is_some_and(|l| l.ends_with("(Review request)")) =>
					Some(*id),
				_ => None,
			})
			.expect("request in the native panel");

		assert!(core.component_event(review, EventKind::Press, &EventPayload::None));

		let closed = core.commit().unwrap();

		assert!(closed.items.iter().any(|item| matches!(item,
			MountItem::Text { text, .. } if text.text == "A"
		)));
	}

	#[test]
	fn bell_opens_the_panel_and_clearing_it_keeps_the_connection_error() {
		let mut core =
			Core::new(ApproxTextEngine, prelude::size(prelude::px(480.), prelude::px(360.)));

		core.mount_root(&Root::new::<Center>(|| ()));

		let find_control = |batch: &MountBatch, label: &str| {
			batch.items.iter().find_map(|item| match item {
				MountItem::ViewProps { id, props }
					if props.accessibility.label.as_deref() == Some(label) =>
					Some(*id),
				_ => None,
			})
		};
		let first = core.commit().expect("notification bell");
		let bell = find_control(&first, "Notifications (2)").expect("accessible count");

		assert!(core.component_event(bell, EventKind::Press, &EventPayload::None));

		let open = core.commit().expect("open panel");

		assert!(find_control(&open, "Retry").is_some());
		assert!(
			open.items.iter().any(|item| matches!(item,
				MountItem::ViewStyle { style, .. } if style.border_radius == prelude::px(16.) &&
					style.effects.as_ref().is_some_and(|e| e.box_shadows.iter().any(|layer| layer.blur == prelude::px(6.)))
			)),
			"Notifications use the shared panel surface"
		);

		let header = [
			"Clear all notifications",
			"Quiet mode",
			"Notification settings",
			"Close notifications",
		];
		let mut last = None;

		for label in header {
			let id = find_control(&open, label).expect("named header button");
			let rect = core.measure(id).expect("header layout");

			assert_eq!(
				rect.frame.size,
				prelude::size(prelude::px(24.), prelude::px(24.)),
				"{label}"
			);

			if let Some((x, y)) = last {
				assert_eq!(rect.page.y.0, y);
				assert_eq!(rect.page.x.0, x + 28.);
			}

			last = Some((rect.page.x.0, rect.page.y.0));
		}

		assert!(!open.items.iter().any(|item| matches!(item, MountItem::Text{text,..}
            if matches!(text.text.as_ref(), "Clear" | "Clear all" | "Quiet mode" | "Could not attach the file."))));

		let mute = find_control(&open, "Quiet mode").expect("mute");
		let refresh = find_control(&first, "Refresh notices").unwrap();

		assert!(core.component_event(refresh, EventKind::Press, &EventPayload::None));

		let refreshed = core.commit().expect("notice detail changed");

		assert!(refreshed.items.iter().any(|item| matches!(item, MountItem::Text { text, .. }
			if text.text == "Updated workspace notice.")));
		// A refresh must not discard the header element that holds keyboard focus.
		assert!(core.measure(mute).is_some());
		assert!(core.component_event(mute, EventKind::Press, &EventPayload::None));

		let quiet = core.commit().expect("muted panel");

		assert!(quiet.items.iter().any(|item| matches!(item,
			MountItem::ViewProps { props, .. }
			if props.accessibility.label.as_deref() == Some("Quiet mode")
				&& props.accessibility.role == AccessibilityRole::Switch
				&& props.accessibility.state.checked == Some(Checked::True)
		)));

		let clear = find_control(&quiet, "Clear visible notifications").expect("clear visible");

		assert!(core.component_event(clear, EventKind::Press, &EventPayload::None));

		let cleared = core.commit().expect("cleared panel");

		assert!(
			cleared.items.iter().any(
				|item| matches!(item,MountItem::Text{text,..} if text.text=="No notifications.")
			)
		);
		assert!(
			!cleared
				.items
				.iter()
				.any(|item| matches!(item,MountItem::Text{text,..} if text.text=="Recovered"))
		);
	}

	#[tokio::test]
	async fn a_real_editor_defers_one_delivery_until_the_last_keystroke_without_hiding_approval() {
		let clock = Clock::manual(SystemTime::UNIX_EPOCH);
		let _clock = clock.enter();
		let mut core =
			Core::new(ApproxTextEngine, prelude::size(prelude::px(900.), prelude::px(700.)));

		core.mount_root(&Root::new::<Editor>(|| ()));

		let first = core.commit().unwrap();
		let input = first
			.items
			.iter()
			.find_map(|item| match item {
				MountItem::InputValue { id, text, .. } if text == "Field notes" => Some(*id),
				_ => None,
			})
			.unwrap();
		let arrive = first
			.items
			.iter()
			.find_map(|item| match item {
				MountItem::ViewProps { id, props }
					if props.accessibility.label.as_deref() == Some("Arrive") =>
					Some(*id),
				_ => None,
			})
			.unwrap();
		let edit = |core: &mut Core<_>, count, value: &str| {
			core.input_changed(input, value, count);

			assert!(core.component_event(
				input,
				EventKind::ChangeText,
				&EventPayload::Text { text: value.into(), count }
			));
		};
		let messages = |core: &mut Core<_>| {
			let mut changes = Vec::new();

			for _ in 0..4 {
				core.run_component_tasks();

				if let Some(batch) = core.commit() {
					for item in batch.items {
						if let MountItem::Text { text, .. } = item
							&& text.text.contains("Approval")
						{
							changes.push(text.text.to_string());
						}
					}
				}
			}

			changes
		};

		assert!(core.component_event(input, EventKind::Focus, &EventPayload::None));

		edit(&mut core, 1, "Field notes 潮");
		messages(&mut core);

		assert!(core.component_event(arrive, EventKind::Press, &EventPayload::None));
		assert_eq!(messages(&mut core), ["Approval required"]);

		clock.advance_to(clock.now() + Duration::from_millis(1_000));

		edit(&mut core, 2, "Field notes 潮汐");
		messages(&mut core);

		clock.advance_to(clock.now() + Duration::from_millis(800));

		assert!(messages(&mut core).is_empty());

		clock.advance_to(clock.now() + Duration::from_millis(710));

		assert_eq!(messages(&mut core), ["Approval required + Delivered"]);
	}
}
