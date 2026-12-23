//! The notification center observes current issues. Dismissing a notice leaves its source alone.
use std::collections::{BTreeMap, HashSet};

use decodex_protocol::{AgentHistoryResult, AgentSnapshotDto};
use nsh_base::{PopoverEvent, popover};
use nsh_core::prelude::{
	AccessibilityRole, Accessible, Align, Element, FontWeight, Interactive, IntoElement,
	IntoReactive, Memo, ParentElement, Placement, SharedString, Signal, Stored, Styled, View,
	computed, dynamic, effect, global, px, rgb, rgba, scroll, signal, stored, text, view, window,
};
use unicode_segmentation::UnicodeSegmentation as _;

use super::{accent, ink, muted};
use crate::{Client, Section, accounts, icon, material, menu, settings, startup};

const COUNT: &str = "DecodexNotificationCount";
const QUESTIONS: &str = "DecodexQuestionNotices";

#[derive(Clone, Copy)]
struct Preferences {
	count: bool,
	questions: bool,
}

impl Default for Preferences {
	fn default() -> Self {
		Self {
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

pub(crate) fn show_count() -> bool {
	global::<Preferences>().get().count
}

pub(crate) fn show_questions() -> bool {
	global::<Preferences>().get().questions
}

pub(crate) fn set_show_count(value: bool) {
	settings::preference(COUNT, Some(if value { "true" } else { "false" }));
	global::<Preferences>().update(|p| p.count = value);
}

pub(crate) fn set_show_questions(value: bool) {
	settings::preference(QUESTIONS, Some(if value { "true" } else { "false" }));
	global::<Preferences>().update(|p| p.questions = value);
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Tone {
	Error,
	Warning,
	Info,
}

impl Tone {
	fn color(self) -> u32 {
		match self {
			Self::Error =>
				if crate::dark() {
					0xff938c
				} else {
					0xb62a31
				},
			Self::Warning =>
				if crate::dark() {
					0xffca73
				} else {
					0x985307
				},
			Self::Info => accent(),
		}
	}
}

#[derive(Clone, PartialEq)]
enum Action {
	None,
	Connect(startup::Recovery),
	Accounts,
	Open(String),
	Work(String),
	Plan,
	Input(String),
	Outcome(String),
}

#[derive(Clone, PartialEq)]
struct Notice {
	title: &'static str,
	detail: String,
	tone: Tone,
	action: Action,
	identity: Option<String>,
}
type Key = (&'static str, String);

impl Notice {
	fn new(title: &'static str, detail: impl Into<String>, tone: Tone, action: Action) -> Self {
		Self { title, detail: detail.into(), tone, action, identity: None }
	}

	fn key(&self) -> Key {
		(self.title, self.identity.as_ref().unwrap_or(&self.detail).clone())
	}

	fn identified(mut self, identity: String) -> Self {
		self.identity = Some(identity);
		self
	}
}

// Only a newly observed live question is an arrival. A history reload sets the baseline.
#[derive(Default)]
struct Questions {
	scope: Option<String>,
	ready: bool,
	seen: HashSet<String>,
	pending: BTreeMap<String, String>,
	identity: String,
}

impl Questions {
	fn observe(
		&mut self,
		scope: Option<String>,
		history: Option<&AgentHistoryResult>,
		enabled: bool,
	) -> Option<String> {
		if self.scope != scope {
			*self = Self { scope, ..Default::default() };
		}
		let Some(AgentHistoryResult::Available {
			questions,
			questions_recovering: false,
			questions_truncated: false,
			expired_question_ids,
			misalignment: None,
			..
		}) = history
		else {
			self.ready = false;
			self.pending.clear();
			return None;
		};
		let scope = self.scope.as_ref()?;
		self.pending.retain(|id, title| {
			enabled
				&& questions.iter().any(|q| {
					&q.id == id
						&& q.arrived_live
						&& &q.title == title
						&& !expired_question_ids.contains(id)
				})
		});
		let mut added = Vec::new();
		for question in questions {
			if self.seen.insert(question.id.clone())
				&& self.ready
				&& enabled
				&& question.arrived_live
				&& !expired_question_ids.contains(&question.id)
			{
				self.pending.insert(question.id.clone(), question.title.clone());
				added.push(&question.id);
			}
		}
		self.ready = true;
		if !added.is_empty() {
			self.identity = serde_json::json!([scope, added]).to_string();
		}
		let title = self.pending.values().next()?.trim();
		Some(if self.pending.len() > 1 {
			format!("{} new agent questions", self.pending.len())
		} else if title.is_empty() {
			"New agent question".to_owned()
		} else {
			let mut short = title.graphemes(true).take(30).collect::<String>();
			if short.len() < title.len() {
				short.push('…')
			}
			short
		})
	}
}

fn requests(
	client: Client,
	snapshot: &AgentSnapshotDto,
	questions: &mut Questions,
	notices: &mut Vec<Notice>,
) {
	let enabled = show_questions();
	let active = |work: &str| {
		snapshot
			.work_items
			.iter()
			.find(|item| item.id == work && !snapshot.archived_work_ids.contains(&item.id))
	};
	let selected = client.selected.get();
	let scope = selected.as_deref().and_then(active).and_then(|item| {
		Some(
			serde_json::json!([
				item.id,
				item.codex_thread_id.as_ref()?,
				snapshot.runtime_source.as_ref()?
			])
			.to_string(),
		)
	});
	if let Some(detail) = questions.observe(scope, client.history.get().as_deref(), enabled)
		&& let Some(id) = selected
	{
		notices.push(
			Notice::new("Question", detail, Tone::Warning, Action::Open(id))
				.identified(questions.identity.clone()),
		);
	}
	if enabled && let Some(plan) = snapshot.work_status.pending_plan {
		let key = serde_json::json!([snapshot.runtime_source, "draft", plan]).to_string();
		notices.push(
			Notice::new("Work", "A proposed plan is ready to review.", Tone::Warning, Action::Plan)
				.identified(key),
		);
	}
	if enabled && let Some(decision) = &snapshot.work_status.decision {
		let key = serde_json::json!([snapshot.runtime_source, decision.work_id, decision.sequence])
			.to_string();
		notices.push(
			Notice::new(
				"Work",
				"A question needs your decision.",
				Tone::Warning,
				Action::Work(decision.work_id.clone()),
			)
			.identified(key),
		);
	}
	if enabled && let Some(input) = &snapshot.work_status.input {
		let key =
			serde_json::json!([snapshot.runtime_source, "input", input.work_id, input.sequence])
				.to_string();
		notices.push(
			Notice::new(
				"Work",
				"A decision or result is ready to use.",
				Tone::Warning,
				Action::Input(input.work_id.clone()),
			)
			.identified(key),
		);
	}
	if enabled && let Some(review) = &snapshot.work_status.review {
		let key =
			serde_json::json!([snapshot.runtime_source, "review", review.work_id, review.sequence])
				.to_string();
		notices.push(
			Notice::new(
				"Work",
				"An outcome is due for review.",
				Tone::Info,
				Action::Outcome(review.work_id.clone()),
			)
			.identified(key),
		);
	}
	for event in &snapshot.pending_events {
		let title = match event.event_kind.as_str() {
			"permission_pending" => "Approval required",
			"user_input_pending" if enabled => "Question",
			"server_request_pending" => "Request pending",
			_ => continue,
		};
		let Some(item) = active(&event.work_item_id) else { continue };
		let key =
			serde_json::json!([snapshot.runtime_source, item.id, event.id, event.source_event_id])
				.to_string();
		notices.push(
			Notice::new(title, &item.title, Tone::Warning, Action::Open(item.id.clone()))
				.identified(key),
		);
	}
}

fn collect(client: Client, questions: Stored<Questions>) -> Vec<Notice> {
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
	if let Some(message) = client.alert.get() {
		notices.push(Notice::new("Workspace", message, Tone::Warning, Action::None));
	}
	if client.connected.get()
		&& let Some(snapshot) = client.snapshot.get().filter(|s| !s.connection_initializing)
	{
		questions.with(|q| requests(client, &snapshot, q, &mut notices));
	} else {
		questions.replace(Questions::default());
	}
	if let Some(controller) = menu::active_accounts() {
		controller.state.with(|state| {
			if let accounts::service::Load::Failed(problem) = state.load {
				notices.push(Notice::new(
					"Accounts",
					problem.title(),
					if problem == accounts::service::ListError::Refused {
						Tone::Error
					} else {
						Tone::Warning
					},
					Action::Accounts,
				));
			}
			if let Some(message) = &state.message {
				notices.push(Notice::new("Accounts", message, Tone::Info, Action::Accounts));
			}
			for row in &state.accounts {
				let Some(details) = state.details.get(&row.account_id) else { continue };
				let Some(warning) = accounts::warning_for(row, Some(details)) else { continue };
				let key =
					format!("{}/{:?}/{warning}", row.account_id.as_str(), row.account_revision);
				let detail = format!("{} — {warning}", row.alias.as_str());
				let tone =
					if warning.starts_with("Sign in again") { Tone::Error } else { Tone::Warning };
				notices.push(
					Notice::new("Account profile", detail, tone, Action::Accounts).identified(key),
				);
			}
		})
	}
	let mut seen = HashSet::new();
	notices.retain(|n| seen.insert(n.key()));
	notices.sort_by_key(|n| n.tone);
	notices
}

fn visible(
	mut notices: Vec<Notice>,
	dismissed: &HashSet<Key>,
	accounts_visible: bool,
) -> Vec<Notice> {
	notices
		.retain(|n| !dismissed.contains(&n.key()) && !(accounts_visible && n.title == "Accounts"));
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
		.rounded(px(6.))
		.min_h(px(24.))
		.min_w(px(24.))
		.transition_colors()
		.duration(|| if settings::reduced_motion() { 0. } else { 150_f32 })
		.ease_out()
		.hover(|v| v.bg(rgba(0x8897ad35)))
		.focus_visible(|v| v.bg(rgba(0x719bdf60)))
}

fn bell(notices: Memo<Vec<Notice>>) -> View {
	control(move || {
		notices.with(|rows| {
			if rows.is_empty() {
				"Notifications".to_owned()
			} else {
				format!("Notifications ({})", rows.len())
			}
		})
	})
	.relative()
	.rounded(px(5.))
	.w(px(24.))
	.h(px(24.))
	.window_drag(false)
	.tooltip(view().px(px(8.)).py(px(6.)).child(text("Notifications").text_size(px(12.))))
	.child(dynamic(move || {
		let (count, tone) = notices.with(|n| (n.len(), n.first().map(|n| n.tone)));
		let name = match tone {
			None => "bell",
			Some(Tone::Error) => "bell-error",
			Some(Tone::Warning) => "bell-attention",
			Some(Tone::Info) => "bell-info",
		};
		let color = tone.map_or_else(muted, Tone::color);
		let mut glyph = view().size(px(16.)).relative().child(icon(name, 16., color));
		if show_count() && count > 0 {
			let label = if count > 99 { "99+".into() } else { count.to_string() };
			glyph = glyph.child(
				view()
					.absolute()
					.right(px(-7.))
					.top(px(-7.))
					.min_w(px(14.))
					.h(px(14.))
					.px(px(3.))
					.rounded(px(7.))
					.bg(rgb(color))
					.justify_center()
					.items_center()
					.child(text(label).text_size(px(9.)).text_color(rgb(if crate::dark() {
						0x17171a
					} else {
						0xffffff
					}))),
			);
		}
		glyph
	}))
}

fn row(
	client: Client,
	open: Signal<bool>,
	notice: Notice,
	dismissed: Signal<HashSet<Key>>,
) -> View {
	let key = notice.key();
	let mut item = view()
		.gap(px(4.))
		.pb(px(8.))
		.border_b(px(0.5))
		.border_color(rgba(0x80889855))
		.child(
			view()
				.flex_row()
				.items_center()
				.child(
					text(notice.title)
						.flex_1()
						.text_size(px(12.))
						.font_weight(FontWeight::SEMIBOLD)
						.text_color(rgb(notice.tone.color())),
				)
				.child(
					control(format!("Dismiss {}", notice.title))
						.child(icon("close", 10., muted))
						.on_press(move || {
							dismissed.update(|set| {
								set.insert(key.clone());
							})
						}),
				),
		)
		.child(
			text(notice.detail)
				.selectable(true)
				.text_color(|| rgb(ink()))
				.text_size(px(12.))
				.line_height(px(17.)),
		);
	let label = match notice.action {
		Action::None => return item,
		Action::Connect(recovery) => recovery.label,
		Action::Accounts => "Accounts",
		Action::Open(_) => "Open conversation",
		Action::Work(_) => "Answer question",
		Action::Plan => "Review plan",
		Action::Input(_) => "Check dependency",
		Action::Outcome(_) => "Review outcome",
	};
	item = item.child(
		view().flex_row().child(
			control(label)
				.px(px(4.))
				.child(text(label).text_size(px(12.)).text_color(|| rgb(accent())))
				.on_press(move || {
					open.set(false);
					match &notice.action {
						Action::None => {},
						Action::Connect(recovery) => client.connect(recovery.install),
						Action::Accounts => client.section.set(Section::Accounts),
						Action::Open(work) => client.open(work.clone()),
						Action::Plan => crate::work::overview::plans::open(client, None),
						Action::Work(id) | Action::Input(id) | Action::Outcome(id) =>
							crate::work::overview::inspect(client, id),
					}
				}),
		),
	);
	item
}

pub(crate) fn panel(client: Client, status: Signal<bool>) -> impl IntoElement {
	let questions = stored(Questions::default());
	let dismissed = signal(HashSet::<Key>::new());
	let source = computed(move || collect(client, questions));
	// Prune against the source, before suppressing duplicates already visible in Settings.
	effect(move || {
		let active = source.with(|rows| rows.iter().map(Notice::key).collect::<HashSet<_>>());
		dismissed.update(|keys| keys.retain(|key| active.contains(key)));
	});
	let notices = computed(move || {
		dismissed.with(|keys| visible(source.get(), keys, settings::accounts_visible(client)))
	});
	let first = nsh_core::prelude::element_ref();
	let popup = popover()
		.on_open(move || first.focus())
		.placement(Placement::Bottom)
		.align(Align::End)
		.margin(px(8.))
		.offset(px(4.))
		.open(move || Some(status.get()))
		.on_open_change(move |event: &PopoverEvent| {
			if let PopoverEvent::OpenChange(value, _) = event {
				status.set(*value);
				if *value {
					super::dismiss();
				}
			}
		});
	let fade = || (!settings::reduced_motion()).then(|| SharedString::from("opacity-0"));
	popup
		.popup_class(|| {
			(!settings::reduced_motion())
				.then(|| SharedString::from("transition-opacity duration-150 ease-out"))
		})
		.popup_starting_class(fade)
		.popup_ending_class(fade)
		.trigger(bell(notices))
		.child(dynamic(move || {
			let card =
				view().w(px(304.)).rounded(px(16.)).p(px(12.)).gap(px(8.)).window_drag(false);
			let mut header = view().flex_row().items_center().gap(px(4.)).child(
				text("Notifications")
					.text_size(px(12.))
					.text_color(|| rgb(ink()))
					.font_weight(FontWeight::SEMIBOLD)
					.flex_1(),
			);
			let rows = notices.get();
			if !rows.is_empty() {
				header = header.child(
					control("Clear all notifications")
						.px(px(4.))
						.child(text("Clear all").text_size(px(11.)).text_color(|| rgb(muted())))
						.on_press(move || {
							dismissed.update(|keys| {
								keys.extend(notices.get_untracked().iter().map(Notice::key))
							})
						}),
				);
			}
			header = header
				.child(
					control("Notification settings")
						.element_ref(&first)
						.child(icon("settings", 13., muted))
						.on_press(move || {
							status.set(false);
							settings::open_general(client);
						}),
				)
				.child(
					control("Close notifications")
						.child(icon("close", 12., muted))
						.on_press(move || status.set(false)),
				);
			let card =
				material(card, settings::overlay_material(), settings::overlay_clear_glass())
					.child(header);
			if rows.is_empty() {
				card.child(text("No notifications.").text_size(px(12.)).text_color(|| rgb(muted())))
			} else {
				card.child(
					scroll().max_h(move || px((window().height.0 - 136.).clamp(100., 340.))).child(
						view()
							.gap(px(8.))
							.children(rows.into_iter().map(|n| row(client, status, n, dismissed))),
					),
				)
			}
		}))
}

#[cfg(test)]
mod tests {
	use super::*;
	use decodex_protocol::AgentAsyncQuestionDto;
	use nsh_core::prelude::{Component, EventKind, EventPayload, NoEvent, Scope, size};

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

	#[test]
	fn question_notices_only_follow_live_arrivals_in_a_ready_scope() {
		let mut state = Questions::default();
		let scope = Some("work-a".to_owned());
		let initial = history(&[("initial", true)], &[]);
		let restored = history(&[("restored", false), ("expired", true)], &["expired"]);
		let arriving = history(&[("new", true)], &[]);
		assert_eq!(state.observe(scope.clone(), Some(&initial), true), None);
		assert_eq!(state.observe(scope.clone(), Some(&restored), true), None);
		assert_eq!(
			state.observe(scope.clone(), Some(&arriving), true).as_deref(),
			Some("Continue?")
		);
		assert_eq!(
			state.observe(scope.clone(), Some(&history(&[("new", true)], &["new"])), true),
			None
		);
		assert_eq!(state.observe(Some("work-b".into()), Some(&arriving), true), None);
	}

	#[test]
	fn re_enabling_or_recovering_does_not_replay_pending_questions() {
		let mut state = Questions::default();
		let scope = Some("work".to_owned());
		let arriving = history(&[("1", true)], &[]);
		state.observe(scope.clone(), Some(&history(&[], &[])), true);
		assert_eq!(state.observe(scope.clone(), Some(&arriving), false), None);
		assert_eq!(state.observe(scope.clone(), Some(&arriving), true), None);
		assert_eq!(state.observe(scope.clone(), None, true), None);
		assert_eq!(state.observe(scope, Some(&history(&[("2", true)], &[])), true), None);
	}

	#[test]
	fn dismissal_is_bound_to_its_source_and_not_to_a_shared_label() {
		let item =
			Notice::new("Approval required", "Build", Tone::Warning, Action::Open("same".into()));
		let dismissed = item.clone().identified("one".into());
		let next = item.identified("two".into());
		let accounts = Notice::new("Accounts", "Updating…", Tone::Info, Action::Accounts);
		let seen = HashSet::from([dismissed.key()]);
		let notices = vec![dismissed, next.clone(), accounts];
		let shown = visible(notices.clone(), &seen, true);
		assert_eq!(shown.len(), 1);
		assert_eq!(shown[0].key(), next.key());
		assert_eq!(visible(notices, &seen, false).len(), 2);
	}

	#[test]
	fn bell_opens_the_panel_and_clearing_it_keeps_the_connection_error() {
		use nsh_core::{ApproxTextEngine, Core, MountBatch, MountItem, element::Root};

		struct Center;
		impl Component for Center {
			type Event = NoEvent;
			type Props = ();

			fn view(_: (), _: Scope<NoEvent>) -> impl IntoElement {
				let client = Client::new();
				client.connection_error.set(Some("The local service stopped.".into()));
				client.alert.set(Some("Review your last message.".into()));
				let status = signal(false);
				view().flex_row().child(panel(client, status)).child(text(move || {
					if client.connection_error.get().is_some() { "Offline" } else { "Recovered" }
				}))
			}
		}
		let mut core = Core::new(ApproxTextEngine, size(px(480.), px(360.)));
		core.mount_root(&Root::new::<Center>(|| ()));
		let control = |batch: &MountBatch, label: &str| {
			batch.items.iter().find_map(|item| match item {
				MountItem::ViewProps { id, props }
					if props.accessibility.label.as_deref() == Some(label) =>
					Some(*id),
				_ => None,
			})
		};
		let first = core.commit().expect("notification bell");
		let bell = control(&first, "Notifications (2)").expect("accessible count");
		assert!(core.component_event(bell, EventKind::Press, &EventPayload::None));
		let open = core.commit().expect("open panel");
		assert!(control(&open, "Retry").is_some());
		assert!(control(&open, "Notification settings").is_some());
		let clear = control(&open, "Clear all notifications").expect("clear all");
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
}
