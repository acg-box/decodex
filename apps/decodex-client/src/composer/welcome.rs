//! Start a conversation in Chats or a project. A chosen folder overrides either default.
use std::path::Path;

use nsh_core::{
	element,
	prelude::{
		self, AccessibilityRole, Accessible as _, Element as _, FluentBuilder as _,
		Interactive as _, IntoElement, ParentElement as _, Styled as _, View,
	},
};

use crate::{
	Section,
	composer::{self, Client, Menu, TRANSITION, options, voice},
	motion, overlay, prompt,
	settings::{self},
	startup,
};
use decodex_protocol::{
	AgentActionDto, AgentDispatchStateDto, AgentHistoryResult, AgentModelSettingsResult,
	AgentSnapshotDto, ConversationWorkingDirectory, EntityId, MissingChatFolder,
};

enum Choice {
	Draft,
	Project,
	Restore(EntityId, MissingChatFolder),
}

#[derive(Clone, Eq, PartialEq)]
enum Block {
	Archived,
	RetryStart(EntityId, i64),
	Folder(MissingChatFolder),
	Provider(crate::prompt::ProviderChange),
	ProviderUnavailable(String),
	InUse(String, Option<String>),
	Notice(&'static str, Option<String>),
}

pub(super) fn idle_unbound(snapshot: &AgentSnapshotDto, id: &str) -> bool {
	!snapshot.archived_work_ids.contains(id)
		&& snapshot.work_items.iter().any(|work| {
			work.id == id
				&& work.codex_thread_id.is_none()
				&& work.dispatch_state == AgentDispatchStateDto::Idle
				&& work.active_turn_id.is_none()
		})
}

pub(super) fn choose_draft_folder(client: Client) {
	choose_folder(client, Choice::Draft);
}

pub(super) fn notice(client: Client) -> impl IntoElement {
	let current = prelude::computed(move || block(client));

	prelude::dynamic(move || {
		let notice = prelude::view()
			.test_id("composer-blocked")
			.w_full()
			.items_center()
			.gap(prelude::px(4.));
		let message = |content: String| {
			prelude::text(content)
				.text_size(prelude::px(12.5))
				.text_color(|| prelude::rgb(settings::ink()))
				.selectable(true)
		};
		let action = |content: &'static str| {
			composer::button(content).px(prelude::px(8.)).h(prelude::px(28.)).child(
				prelude::text(content)
					.text_size(prelude::px(12.))
					.text_color(|| prelude::rgb(settings::accent())),
			)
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
			Block::Provider(change) => notice.child(prompt::fork_notice(client, Some(change))),
			Block::InUse(..) => notice.child(prompt::fork_notice(client, None)),
			Block::ProviderUnavailable(detail) => notice
				.child(message(detail))
				.child(action("New chat").on_press(move || client.new_chat_here())),
			Block::Notice(reason, detail) => {
				let reveal = prelude::signal(false);
				let guidance = detail.as_deref().and_then(account_guidance);
				let mut controls = prelude::view()
					.flex_row()
					.flex_wrap()
					.gap(prelude::px(6.))
					.items_center()
					.child(message(guidance.unwrap_or(reason).into()));

				controls = if guidance.is_some() {
					controls.child(
						action("Accounts").on_press(move || client.section.set(Section::Accounts)),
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

				notice.child(controls).child(prelude::when(reveal, move || {
					motion::scroll()
						.max_h(prelude::px(118.))
						.child(message(detail.clone().unwrap_or_default()))
				}))
			},
		};

		Some(body.child(prelude::when(
			move || voice::active(client),
			move || action("Stop recording").on_press(move || voice::dismiss(client)),
		)))
	})
}

pub(super) fn projects(client: Client) -> impl IntoElement {
	let query = prelude::signal(String::new());
	let choose = move |selection| {
		client.new_chat(selection);
		client.composer.menu.set(None);
	};

	prelude::view()
		.test_id("workspace-picker-menu")
		.gap(prelude::px(4.))
		.child(
			element::input()
				.label("Search projects")
				.placeholder("Search projects")
				.auto_focus(true)
				.text_size(prelude::px(12.5))
				.text_color(|| prelude::rgb(settings::ink()))
				.px(prelude::px(8.))
				.h(prelude::px(28.))
				.value(query)
				.on_change(move |s: &str| query.set(s.into())),
		)
		.child(prelude::scroll().max_h(prelude::px(260.)).child(prelude::dynamic(move || {
			let selected = client.project.get();
			let filter = query.get().trim().to_lowercase();
			let mut list =
				prelude::view()
					.child(composer::row("Chats", selected.is_none(), move || choose(None)));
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
						composer::button(name.clone())
							.px(prelude::px(8.))
							.py(prelude::px(4.))
							.gap(prelude::px(8.))
							.on_press(move || choose(Some(id.clone())))
							.child(
								prelude::view()
									.flex_1()
									.gap(prelude::px(1.))
									.child(
										prelude::text(name)
											.text_size(prelude::px(12.))
											.line_height(prelude::px(16.))
											.truncate()
											.text_color(|| prelude::rgb(settings::ink())),
									)
									.child(
										prelude::text(project.directory.clone())
											.text_size(prelude::px(11.))
											.line_height(prelude::px(14.))
											.truncate()
											.text_color(|| prelude::rgb(settings::muted())),
									),
							)
							.when(checked, |item| {
								item.child(crate::icon("confirm", 12., crate::settings::ink))
							}),
					);
				}
			}

			list.when(!any && !filter.is_empty(), |list| {
				list.child(
					prelude::text("No matching projects.")
						.text_size(prelude::px(12.))
						.text_color(|| prelude::rgb(settings::muted())),
				)
			})
		})))
		.child(composer::separator())
		.child(
			composer::button("Add project from folder")
				.h(prelude::px(28.))
				.px(prelude::px(8.))
				.gap(prelude::px(8.))
				.on_press(move || choose_folder(client, Choice::Project))
				.child(crate::icon("plus", 16., crate::settings::ink))
				.child(
					prelude::text("Add project…")
						.text_size(prelude::px(12.))
						.text_color(|| prelude::rgb(settings::ink()))
						.flex_1(),
				),
		)
}

pub(crate) fn empty(client: Client) -> bool {
	if client.pending.get().is_some()
		|| client.input_preview().is_some()
		|| client.has_local_input()
		|| voice::is_live(client)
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

pub(crate) fn welcome(client: Client) -> impl IntoElement {
	prelude::dynamic(move || {
		// On first launch an installation or connection failure has no chat to return to.
		if client.snapshot.with(Option::is_none)
			&& let Some(message) = client.connection_error.get()
		{
			let recovery = startup::recovery(&message);

			return prelude::view()
				.flex_1()
				.items_center()
				.justify_center()
				.gap(prelude::px(8.))
				.px(prelude::px(16.))
				.child(
					prelude::text(message)
						.selectable(true)
						.max_w(prelude::px(440.))
						.text_color(|| prelude::rgb(settings::ink())),
				)
				.child(
					composer::button(recovery.label)
						.px(prelude::px(8.))
						.h(prelude::px(28.))
						.child(
							prelude::text(recovery.label)
								.text_color(|| prelude::rgb(settings::accent())),
						)
						.on_press(move || client.connect(recovery.install)),
				)
				.into_element();
		}
		// A local answer has no workspace, folder or model to choose.
		if client.task_reply.get().is_some() {
			return prelude::view().flex_1().into_element();
		}

		start(client).into_element()
	})
}

pub(crate) fn blocked(client: Client) -> bool {
	block(client).is_some()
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

fn start(client: Client) -> impl IntoElement {
	let arrived = prelude::signal(settings::reduced_motion());
	let opacity = motion::extent(move || if arrived.get() { 1. } else { 0. }, TRANSITION);

	prelude::request_animation_frame(move |_| arrived.set(true));

	prelude::view()
		.test_id("conversation-start")
		.opacity(opacity)
		.flex_1()
		.w_full()
		.items_center()
		.justify_end()
		.pb(prelude::px(12.))
		.gap(prelude::px(6.))
		.child(
			prelude::text(move || {
				let personal = client.selected.get().is_some_and(|id| {
					client
						.snapshot
						.get()
						.is_some_and(|snapshot| snapshot.assistant.is_conversation(&id))
				});

				if personal { "What’s next?" } else { "What would you like to do?" }
			})
			.test_id("conversation-start-heading")
			.role(AccessibilityRole::Header)
			.text_size(prelude::px(20.))
			.text_color(|| prelude::rgb(settings::ink())),
		)
		.child(prelude::when(
			move || client.selected.get().is_none() && client.project.get().is_some(),
			move || {
				prelude::view()
					.test_id("conversation-start-project")
					.w(prelude::px(280.))
					.items_center()
					.child(composer::popup(
						client,
						Menu::Project,
						composer::button("Choose workspace")
							.test_id("workspace-picker-trigger")
							.h(prelude::px(28.))
							.px(prelude::px(12.))
							.gap(prelude::px(8.))
							.rounded(prelude::px(7.))
							.label(move || format!("Choose workspace: {}", project_name(client)))
							.child(
								prelude::text(move || project_name(client))
									.max_w(prelude::px(160.))
									.truncate()
									.text_size(prelude::px(12.5))
									.text_color(|| prelude::rgb(settings::ink())),
							)
							.child(crate::icon("chevron-down", 12., crate::settings::ink)),
					))
			},
		))
		.child(prelude::when(
			move || client.selected.get().is_none() && client.composer.cwd.get().is_some(),
			move || prelude::dynamic(move || folder_controls(client)),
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
	let Some(folder) = client.composer.cwd.get() else { return prelude::view() };
	let label = Path::new(&folder).file_name().and_then(|name| name.to_str()).unwrap_or(&folder);
	let reset =
		if client.project.get().is_some() { "Use project folder" } else { "Use default folder" };

	prelude::view()
		.flex_row()
		.items_center()
		.justify_center()
		.gap(prelude::px(4.))
		.child(
			composer::button(format!("Choose working folder. Current folder: {folder}"))
				.test_id("choose-chat-folder")
				.max_w(prelude::px(180.))
				.h(prelude::px(28.))
				.px(prelude::px(8.))
				.gap(prelude::px(4.))
				.tooltip(overlay::hint(format!("Choose working folder…\n{folder}")))
				.on_press(move || choose_draft_folder(client))
				.child(crate::icon("navigation-folder", 13., crate::settings::muted))
				.child(
					prelude::text(label.to_owned())
						.text_size(prelude::px(12.))
						.text_color(|| prelude::rgb(settings::muted()))
						.truncate(),
				),
		)
		.child(super::symbol_button("close", reset, 12.).on_press(move || {
			client.composer.cwd.set(None);
			client.composer.focus();
		}))
}

fn choose_folder(client: Client, choice: Choice) {
	client.composer.menu.set(None);

	let origin = client.composer.active.get();

	client.composer.owner.run(|| {
		prelude::spawn(async move {
			let title = if matches!(choice, Choice::Project) {
				"Add project"
			} else {
				"Choose working folder"
			};
			let result = prelude::file_dialog().title(title).open_folder().await;

			if client.composer.active.get() != origin {
				return;
			}

			super::restore_editor_focus(client);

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
	if let Some(observation) = options::provider_refusal(client) {
		let selected = |id: &EntityId, thread: &EntityId| {
			id.as_str() == work && Some(thread.as_str()) == item.codex_thread_id.as_deref()
		};

		match observation {
			AgentModelSettingsResult::ProviderMismatch {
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
			AgentModelSettingsResult::ProviderUnavailable {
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

#[cfg(test)]
mod tests {
	use crate::{
		client::tests,
		composer::welcome::{self, AgentHistoryResult, Block},
	};
	use decodex_protocol::{AgentDispatchStateDto, AgentPendingEventDto};

	#[test]
	fn retry_start_requires_an_unbound_chat_and_a_pending_user_message() {
		tests::run(|client| {
			let mut view = tests::snapshot(&["new"]);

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

			assert!(!matches!(welcome::block(client), Some(Block::RetryStart(..))));

			view.work_items[0].codex_thread_id = None;

			client.snapshot.set(Some(view.clone().into()));

			assert!(matches!(welcome::block(client), Some(Block::RetryStart(_, 19))));

			view.pending_events[0].delivery_claimed = true;

			client.snapshot.set(Some(view.into()));

			assert!(!matches!(welcome::block(client), Some(Block::RetryStart(..))));
		});
	}

	#[test]
	fn only_a_complete_empty_history_allows_an_existing_chat_to_show_the_welcome() {
		assert!(!welcome::verified_empty(None));
		assert!(!welcome::verified_empty(Some(&AgentHistoryResult::Unavailable)));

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

		assert!(welcome::verified_empty(Some(&history)));

		if let AgentHistoryResult::Available { has_more, .. } = &mut history {
			*has_more = true;
		}

		assert!(!welcome::verified_empty(Some(&history)));

		if let AgentHistoryResult::Available { has_more, questions_recovering, .. } = &mut history {
			*has_more = false;
			*questions_recovering = true;
		}

		assert!(!welcome::verified_empty(Some(&history)));
	}
}
