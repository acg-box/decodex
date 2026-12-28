//! Start a conversation in Chats or a project. A chosen folder overrides either default.
use std::{collections::hash_map::RandomState, hash::BuildHasher, path::Path, sync::LazyLock};

use decodex_protocol::{
	AgentActionDto, AgentDispatchStateDto, AgentHistoryResult, ConversationWorkingDirectory,
	EntityId, MissingChatFolder,
};
use nsh_core::{
	element::input,
	prelude::{
		AccessibilityRole, Accessible, Element, FluentBuilder, Interactive, IntoElement,
		ParentElement, Styled, View, dynamic, file_dialog, px, request_animation_frame, rgb,
		scroll, signal, spawn, text, view, when,
	},
};

use super::{Client, Menu, button, hint, icon, ink, muted, popup, row, separator};

// Use a single attributed quote throughout the session, including offline launches.
static QUOTE: LazyLock<String> = LazyLock::new(|| {
	#[derive(serde::Deserialize)]
	struct Quote {
		q: String,
		a: String,
	}
	let quotes: Vec<Quote> =
		serde_json::from_str(include_str!("../../../../assets/quotes/zenquotes-curated.json"))
			.expect("checked-in quote collection");
	let quote = &quotes[RandomState::new().hash_one(0u8) as usize % quotes.len()];
	format!("{} — {}", quote.q, quote.a)
});

pub(super) fn idle_unbound(snapshot: &decodex_protocol::AgentSnapshotDto, id: &str) -> bool {
	!snapshot.archived_work_ids.contains(id)
		&& snapshot.work_items.iter().any(|work| {
			work.id == id
				&& work.codex_thread_id.is_none()
				&& work.dispatch_state == AgentDispatchStateDto::Idle
				&& work.active_turn_id.is_none()
		})
}

pub(crate) fn empty(client: Client) -> bool {
	if client.pending.get().is_some()
		|| client.input_preview().is_some()
		|| client.has_local_input()
		|| super::voice::live(client)
	{
		return false;
	}
	let Some(id) = client.selected.get() else { return true };
	let Some(snapshot) = client.snapshot.get() else { return false };
	idle_unbound(&snapshot, &id)
		&& client.live.get().is_empty()
		&& client.request.get().is_none()
		&& verified_empty(client.history.get().as_deref())
}

fn verified_empty(history: Option<&AgentHistoryResult>) -> bool {
	let Some(AgentHistoryResult::Available {
		missing_folder: None,
		entries,
		live,
		questions,
		questions_recovering: false,
		questions_truncated: false,
		has_more: false,
		next_before: None,
		misalignment: None,
		..
	}) = history
	else {
		return false;
	};
	entries.is_empty() && live.is_empty() && questions.is_empty()
}

pub(super) fn placeholder(client: Client) -> String {
	if client.draft.with(String::is_empty)
		&& client.chat_alert.with(Option::is_none)
		&& empty(client)
	{
		QUOTE.clone()
	} else {
		"Message".into()
	}
}

pub(crate) fn welcome(client: Client) -> impl IntoElement {
	dynamic(move || {
		// On first launch an installation or connection failure has no chat to return to.
		if client.snapshot.with(Option::is_none)
			&& let Some(message) = client.connection_error.get()
		{
			let recovery = crate::startup::recovery(&message);
			return view()
				.flex_1()
				.items_center()
				.justify_center()
				.gap(px(8.))
				.px(px(16.))
				.child(text(message).selectable(true).max_w(px(440.)).text_color(|| rgb(ink())))
				.child(
					button(recovery.label)
						.px(px(8.))
						.h(px(28.))
						.child(text(recovery.label).text_color(|| rgb(super::accent())))
						.on_press(move || client.connect(recovery.install)),
				)
				.into_element();
		}
		// A local answer has no workspace, folder or model to choose.
		if client.task_reply.get().is_some() {
			return view().flex_1().into_element();
		}
		start(client).into_element()
	})
}

fn start(client: Client) -> impl IntoElement {
	let arrived = signal(crate::settings::reduced_motion());
	let opacity =
		crate::motion::extent(move || if arrived.get() { 1. } else { 0. }, super::TRANSITION);
	request_animation_frame(move |_| arrived.set(true));
	view()
		.test_id("conversation-start")
		.opacity(opacity)
		.flex_1()
		.w_full()
		.items_center()
		.justify_center()
		.gap(px(8.))
		.child(
			text(move || {
				let personal = client.selected.get().is_some_and(|id| {
					client
						.snapshot
						.get()
						.is_some_and(|snapshot| snapshot.assistant.agent_id.as_ref() == Some(&id))
				});
				if personal { "What’s next?" } else { "What would you like to do?" }
			})
			.test_id("conversation-start-heading")
			.role(AccessibilityRole::Header)
			.text_size(px(20.))
			.text_color(|| rgb(ink())),
		)
		.child(when(
			move || client.selected.get().is_none(),
			move || {
				view()
					.test_id("conversation-start-project")
					.w(px(280.))
					.items_center()
					.gap(px(8.))
					.child(popup(
						client,
						Menu::Project,
						button("Choose workspace")
							.test_id("workspace-picker-trigger")
							.h(px(28.))
							.px(px(12.))
							.gap(px(8.))
							.rounded(px(7.))
							.label(move || format!("Choose workspace: {}", project_name(client)))
							.child(
								text(move || project_name(client))
									.max_w(px(160.))
									.truncate()
									.text_size(px(12.5))
									.text_color(|| rgb(ink())),
							)
							.child(icon("chevron-down", 12., ink)),
					))
					.child(dynamic(move || folder_controls(client)))
			},
		))
}

fn project_name(client: Client) -> String {
	let selected = client.project.get();
	let snapshot = client.snapshot.get();
	snapshot
		.as_ref()
		.and_then(|s| s.projects.iter().find(|p| selected.as_ref() == Some(&p.id)))
		.map_or_else(|| "Chats".into(), |p| format!("Project: {}", p.name))
}

fn folder_controls(client: Client) -> View {
	let custom = client.composer.cwd.get();
	let selected = client.project.get();
	let snapshot = client.snapshot.get();
	let project = snapshot
		.as_ref()
		.and_then(|s| s.projects.iter().find(|p| selected.as_ref() == Some(&p.id)));
	let label = match custom.as_deref() {
		Some(path) => Path::new(path).file_name().and_then(|name| name.to_str()).unwrap_or(path),
		None if project.is_some() => "Project folder",
		None => "Codex chat folder",
	};
	let folder =
		custom.as_deref().or_else(|| project.map(|p| p.directory.as_str())).unwrap_or(label);
	view()
		.flex_row()
		.items_center()
		.justify_center()
		.gap(px(4.))
		.child(
			button(format!("Choose working folder. Current folder: {folder}"))
				.test_id("choose-chat-folder")
				.max_w(px(180.))
				.h(px(28.))
				.px(px(8.))
				.gap(px(4.))
				.tooltip(hint(format!("Choose working folder…\n{folder}")))
				.on_press(move || choose_folder(client, Choice::Draft))
				.child(icon("navigation-folder", 13., muted))
				.child(
					text(label.to_owned())
						.text_size(px(12.))
						.text_color(|| rgb(muted()))
						.truncate(),
				),
		)
		.when(custom.is_some(), |controls| {
			let reset =
				if project.is_some() { "Use project folder" } else { "Use Codex chat folder" };
			controls.child(
				button(reset)
					.h(px(28.))
					.px(px(6.))
					.on_press(move || client.composer.cwd.set(None))
					.child(text(reset).text_size(px(12.)).text_color(|| rgb(ink()))),
			)
		})
}

enum Choice {
	Draft,
	Project,
	Restore(EntityId, MissingChatFolder),
}

fn choose_folder(client: Client, choice: Choice) {
	client.composer.menu.set(None);
	let origin = client.composer.active.get();
	client.composer.owner.run(|| {
		spawn(async move {
			let title = if matches!(choice, Choice::Project) {
				"Add project"
			} else {
				"Choose working folder"
			};
			let result = file_dialog().title(title).open_folder().await;
			if client.composer.active.get() != origin {
				return;
			}
			let path = match result {
				Ok(Some(path)) => path,
				Ok(None) => return,
				Err(error) =>
					return client.chat_error(format!("Could not open the folder picker. {error}")),
			};
			let Some(cwd) =
				path.to_str().and_then(|path| ConversationWorkingDirectory::new(path).ok())
			else {
				return client.chat_error("Choose an available working folder.".into());
			};
			match choice {
				Choice::Draft => client.composer.cwd.set(Some(cwd.as_str().into())),
				Choice::Project => client.add_project(cwd.as_str()),
				Choice::Restore(work_id, missing) => {
					if missing_folder(client).as_ref() == Some(&missing) {
						client.action(AgentActionDto::RestoreChatFolder { work_id, missing, cwd });
					}
				},
			}
		});
	});
}

fn missing_folder(client: Client) -> Option<MissingChatFolder> {
	let work = client.selected.get()?;
	let snapshot = client.snapshot.get()?;
	let item = snapshot.work_items.iter().find(|w| w.id == work)?;
	let history = client.history.get()?;
	let AgentHistoryResult::Available { missing_folder: Some(missing), .. } = history.as_ref()
	else {
		return None;
	};
	(item.codex_thread_id.as_deref() == Some(missing.thread_id.as_str())
		&& item.dispatch_state == AgentDispatchStateDto::Idle
		&& item.active_turn_id.is_none())
	.then(|| missing.as_ref().clone())
}

#[derive(Clone, PartialEq, Eq)]
enum Block {
	Archived,
	RetryStart(EntityId, i64),
	Folder(MissingChatFolder),
	Provider(crate::prompt::ProviderChange),
	ProviderUnavailable(String),
	InUse(String, Option<String>),
	Notice(&'static str, Option<String>),
}

fn block(client: Client) -> Option<Block> {
	let work = client.selected.get()?;
	let snapshot = client.snapshot.get()?;
	if snapshot.archived_work_ids.contains(&work) {
		return Some(Block::Archived);
	}
	let item = snapshot.work_items.iter().find(|w| w.id == work)?;
	if let Some(folder) = missing_folder(client) {
		return Some(Block::Folder(folder));
	}
	if let Some(observation) = super::options::provider_refusal(client) {
		use decodex_protocol::AgentModelSettingsResult as Observation;
		let selected = |id: &EntityId, thread: &EntityId| {
			id.as_str() == work && Some(thread.as_str()) == item.codex_thread_id.as_deref()
		};
		match observation {
			Observation::ProviderMismatch {
				work_id,
				thread_id,
				account_id,
				model_provider,
				current_model_provider,
			} if selected(&work_id, &thread_id) => {
				return Some(Block::Provider(crate::prompt::ProviderChange {
					work_id,
					thread_id,
					account_id,
					model_provider,
					current_model_provider,
				}));
			},
			Observation::ProviderUnavailable {
				work_id,
				thread_id,
				model_provider,
				required_model_provider,
				..
			} if selected(&work_id, &thread_id) => {
				let saved = model_provider.as_str();
				let detail = match required_model_provider {
					None =>
						format!("Restore the configuration for “{saved}” to continue this chat."),
					Some(ref required) if required.as_str() != saved => format!(
						"This chat uses “{saved}”. Your organization requires “{}”. Start a new chat or contact your administrator.",
						required.as_str()
					),
					Some(_) => format!(
						"Your organization changed the requirements for “{saved}”. Start a new chat or contact your administrator."
					),
				};
				return Some(Block::ProviderUnavailable(detail));
			},
			_ => {},
		}
	}
	for event in snapshot.pending_events.iter().rev().filter(|event| event.work_item_id == work) {
		let reason = match event.event_kind.as_str() {
			"thread_in_use_needs_attention" =>
				return Some(Block::InUse(work, item.codex_thread_id.clone())),
			"reconnection_needs_attention" => "Reconnecting to Codex…",
			"configuration_needs_attention" => "The agent configuration is unavailable.",
			"recovery_needs_attention" | "wake_failed" => "Could not resume this conversation.",
			_ => continue,
		};
		let detail = client.history.with(|history| {
			let AgentHistoryResult::Available { entries, .. } = history.as_deref()? else {
				return None;
			};
			entries
				.iter()
				.find(|e| e.id == event.id && e.kind == "system")
				.map(|e| e.text.clone())
				.filter(|text| !text.trim().is_empty())
		});
		return Some(Block::Notice(reason, detail));
	}
	if item.dispatch_state != AgentDispatchStateDto::Unknown {
		return None;
	}
	if item.codex_thread_id.is_none()
		&& item.active_turn_id.is_none()
		&& item.parent_goal_id.is_none()
		&& matches!(
			item.status,
			decodex_protocol::AgentWorkStatusDto::Open | decodex_protocol::AgentWorkStatusDto::Wait
		)
		&& let Some(event) = snapshot.pending_events.iter().find(|event| {
			event.work_item_id == work
				&& event.event_kind == "user_message"
				&& !event.delivery_claimed
		}) {
		return Some(Block::RetryStart(EntityId::new(work).ok()?, event.id));
	}
	Some(Block::Notice("Delivery is unconfirmed.", None))
}

fn account_guidance(detail: &str) -> Option<&'static str> {
	Some(match detail.strip_prefix("Agent account requires recovery: ") {
		Some("RefreshQuota") => "Account status is unknown. Check Accounts.",
		Some("ConfigureFixedAccount") => "Review accounts in Settings.",
		Some("EnableAccount") => "Enable the selected account.",
		Some("EnrollCredentials" | "RestoreProviderAgreement") => "Sign in again in Accounts.",
		Some("ResolveCredentialOperation" | "RepairCredentialStore") =>
			"Check account setup in Accounts.",
		Some("UpgradeCodex") => "Update Codex to use this account.",
		_ if detail.contains("account has reached its usage limit") =>
			"Check Accounts for the usage limit reset time.",
		_ => return None,
	})
}

pub(crate) fn blocked(client: Client) -> bool {
	block(client).is_some()
}

pub(super) fn notice(client: Client) -> impl IntoElement {
	let current = nsh_core::prelude::computed(move || block(client));
	dynamic(move || {
		let notice = view().test_id("composer-blocked").w_full().items_center().gap(px(4.));
		let message = |content: String| {
			text(content).text_size(px(12.5)).text_color(|| rgb(ink())).selectable(true)
		};
		let action = |content: &'static str| {
			button(content)
				.px(px(8.))
				.h(px(28.))
				.child(text(content).text_size(px(12.)).text_color(|| rgb(super::accent())))
		};
		let body = match current.get()? {
			Block::Folder(missing) => {
				let work_id = EntityId::new(client.selected.get()?).ok()?;
				notice
					.child(message("Working folder is unavailable. Restore it to continue.".into()))
					.child(action("Choose working folder…").on_press(move || {
						choose_folder(client, Choice::Restore(work_id.clone(), missing.clone()))
					}))
			},
			Block::Archived => notice
				.child(message("Restore this archived conversation to send a message.".into())),
			Block::RetryStart(work_id, event_id) => notice
				.flex_row()
				.justify_center()
				.child(message("Your message is still queued.".into()))
				.child(
					action("Try again")
						.disabled(move || client.busy.get() || !client.connected.get())
						.on_press(move || {
							if current.get() == Some(Block::RetryStart(work_id.clone(), event_id)) {
								client.action(AgentActionDto::RetryInput {
									work_id: work_id.clone(),
									thread_id: None,
									event_id,
								});
							}
						}),
				),
			Block::Provider(change) =>
				notice.child(crate::prompt::fork_notice(client, Some(change))),
			Block::InUse(..) => notice.child(crate::prompt::fork_notice(client, None)),
			Block::ProviderUnavailable(detail) => notice
				.child(message(detail))
				.child(action("New chat").on_press(move || client.new_chat(client.project.get()))),
			Block::Notice(reason, detail) => {
				let reveal = signal(false);
				let guidance = detail.as_deref().and_then(account_guidance);
				let mut controls = view()
					.flex_row()
					.flex_wrap()
					.gap(px(6.))
					.items_center()
					.child(message(guidance.unwrap_or(reason).into()));
				controls = if guidance.is_some() {
					controls.child(
						action("Accounts")
							.on_press(move || client.section.set(crate::Section::Accounts)),
					)
				} else {
					controls.child(action("Refresh").on_press(move || {
						client.refresh();
						client.composer.refresh_settings();
					}))
				};
				if detail.is_some() {
					controls = controls.child(
						action("Technical details")
							.on_press(move || reveal.update(|open| *open = !*open)),
					);
				}
				notice.child(controls).child(when(reveal, move || {
					crate::motion::scroll()
						.max_h(px(118.))
						.child(message(detail.clone().unwrap_or_default()))
				}))
			},
		};
		Some(body.child(when(
			move || super::voice::active(client),
			move || action("Stop recording").on_press(move || super::voice::dismiss(client)),
		)))
	})
}

pub(super) fn projects(client: Client) -> impl IntoElement {
	let query = signal(String::new());
	let choose = move |selection| {
		client.new_chat(selection);
		client.composer.menu.set(None);
	};
	view()
		.test_id("workspace-picker-menu")
		.gap(px(4.))
		.child(
			input()
				.label("Search projects")
				.placeholder("Search projects")
				.auto_focus(true)
				.text_size(px(12.5))
				.text_color(|| rgb(ink()))
				.px(px(8.))
				.h(px(28.))
				.value(query)
				.on_change(move |s: &str| query.set(s.into())),
		)
		.child(scroll().max_h(px(260.)).child(dynamic(move || {
			let selected = client.project.get();
			let filter = query.get().trim().to_lowercase();
			let mut list = view().child(row("Chats", selected.is_none(), move || choose(None)));
			let mut any = false;
			if let Some(snapshot) = client.snapshot.get() {
				for project in &snapshot.projects {
					if !project.name.to_lowercase().contains(&filter)
						&& !project.directory.to_lowercase().contains(&filter)
					{
						continue;
					}
					any = true;
					let id = project.id.clone();
					let checked = selected.as_ref() == Some(&id);
					let name = format!("Project: {}", project.name);
					list = list.child(
						button(name.clone())
							.px(px(8.))
							.py(px(4.))
							.gap(px(8.))
							.on_press(move || choose(Some(id.clone())))
							.child(
								view()
									.flex_1()
									.gap(px(1.))
									.child(
										text(name)
											.text_size(px(12.))
											.line_height(px(16.))
											.truncate()
											.text_color(|| rgb(ink())),
									)
									.child(
										text(project.directory.clone())
											.text_size(px(11.))
											.line_height(px(14.))
											.truncate()
											.text_color(|| rgb(muted())),
									),
							)
							.when(checked, |item| item.child(icon("confirm", 12., ink))),
					);
				}
			}
			list.when(!any && !filter.is_empty(), |list| {
				list.child(
					text("No matching projects.").text_size(px(12.)).text_color(|| rgb(muted())),
				)
			})
		})))
		.child(separator())
		.child(
			button("Add project from folder")
				.h(px(28.))
				.px(px(8.))
				.gap(px(8.))
				.on_press(move || choose_folder(client, Choice::Project))
				.child(icon("plus", 16., ink))
				.child(text("Add project…").text_size(px(12.)).text_color(|| rgb(ink())).flex_1()),
		)
}

#[cfg(test)]
mod tests {
	use super::{AgentHistoryResult, verified_empty};

	#[test]
	fn retry_start_requires_an_unbound_chat_and_a_pending_user_message() {
		use super::{Block, block};
		use decodex_protocol::{AgentDispatchStateDto, AgentPendingEventDto};
		crate::client::tests::run(|client| {
			let mut view = crate::client::tests::snapshot(&["new"]);
			view.work_items[0].dispatch_state = AgentDispatchStateDto::Unknown;
			view.pending_events.push(AgentPendingEventDto {
				id: 19,
				source_event_id: "message".into(),
				work_item_id: "new".into(),
				event_kind: "user_message".into(),
				is_blocking: None,
				created_at_micros: 1,
				delivery_claimed: false,
			});
			client.selected.set(Some("new".into()));
			client.snapshot.set(Some(view.clone().into()));
			assert!(!matches!(block(client), Some(Block::RetryStart(..))));
			view.work_items[0].codex_thread_id = None;
			client.snapshot.set(Some(view.clone().into()));
			assert!(matches!(block(client), Some(Block::RetryStart(_, 19))));
			view.pending_events[0].delivery_claimed = true;
			client.snapshot.set(Some(view.into()));
			assert!(!matches!(block(client), Some(Block::RetryStart(..))));
		});
	}

	#[test]
	fn only_a_complete_empty_history_allows_an_existing_chat_to_show_the_welcome() {
		assert!(!verified_empty(None));
		assert!(!verified_empty(Some(&AgentHistoryResult::Unavailable)));
		let mut history = AgentHistoryResult::Available {
			missing_folder: None,
			questions: vec![],
			expired_question_ids: vec![],
			questions_truncated: false,
			questions_recovering: false,
			misalignment: None,
			usage: None,
			entries: vec![],
			has_more: false,
			next_before: None,
			live: vec![],
		};
		assert!(verified_empty(Some(&history)));
		if let AgentHistoryResult::Available { has_more, .. } = &mut history {
			*has_more = true;
		}
		assert!(!verified_empty(Some(&history)));
		if let AgentHistoryResult::Available { has_more, questions_recovering, .. } = &mut history {
			*has_more = false;
			*questions_recovering = true;
		}
		assert!(!verified_empty(Some(&history)));
	}
}
