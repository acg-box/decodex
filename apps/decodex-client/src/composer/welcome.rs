//! Start a conversation in Chats or a project. A chosen folder overrides either default.
use std::{collections::hash_map::RandomState, hash::BuildHasher, path::Path, sync::LazyLock};

use decodex_protocol::{
	AgentActionDto, AgentDispatchStateDto, AgentHistoryResult, ConversationWorkingDirectory,
	EntityId, MissingChatFolder,
};
use nsh_core::{
	element::input,
	file_dialog::OpenDialog,
	prelude::{
		AccessibilityRole, Accessible, FluentBuilder, Interactive, IntoElement, ParentElement,
		Styled, View, dynamic, pick_paths, px, request_animation_frame, rgb, scroll, signal, spawn,
		text, view, when,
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

pub(crate) fn empty(client: Client) -> bool {
	if client.pending.get().is_some() || super::voice::live(client) {
		return false;
	}
	let Some(id) = client.selected.get() else { return true };
	let Some(snapshot) = client.snapshot.get() else { return false };
	!snapshot.archived_work_ids.contains(&id)
		&& snapshot.work_items.iter().any(|work| {
			work.id == id
				&& work.codex_thread_id.is_none()
				&& work.dispatch_state == AgentDispatchStateDto::Idle
				&& work.active_turn_id.is_none()
		})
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
	if client.draft.with(String::is_empty) && client.alert.with(Option::is_none) && empty(client) {
		QUOTE.clone()
	} else {
		"Message".into()
	}
}

pub(crate) fn welcome(client: Client) -> impl IntoElement {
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
							.child(icon("chevron-down", 12., ink())),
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
				.child(icon("navigation-folder", 13., muted()))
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
			let result = pick_paths(OpenDialog::folders().title(title)).await;
			if client.composer.active.get() != origin {
				return;
			}
			let paths = match result {
				Ok(Some(paths)) => paths,
				Ok(None) => return,
				Err(error) =>
					return client.error(format!("Could not open the folder picker. {error}")),
			};
			let Some(cwd) = paths
				.first()
				.and_then(|p| p.to_str())
				.and_then(|path| ConversationWorkingDirectory::new(path).ok())
			else {
				return client.error("Choose an available working folder.".into());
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

pub(super) fn blocked(client: Client) -> bool {
	client.selected.get().is_some_and(|work| {
		client.snapshot.get().is_some_and(|snapshot| snapshot.archived_work_ids.contains(&work))
	}) || missing_folder(client).is_some()
}

pub(super) fn notice(client: Client) -> View {
	let notice = view().test_id("composer-blocked").items_center().gap(px(4.));
	if let Some(missing) = missing_folder(client)
		&& let Some(work_id) = client.selected.get().and_then(|id| EntityId::new(id).ok())
	{
		notice
			.child(
				text("Working folder is unavailable. Restore it to continue.")
					.text_size(px(12.5))
					.text_color(|| rgb(ink())),
			)
			.child(
				button("Choose working folder")
					.px(px(8.))
					.h(px(28.))
					.on_press(move || {
						choose_folder(client, Choice::Restore(work_id.clone(), missing.clone()))
					})
					.child(
						text("Choose working folder…")
							.text_size(px(12.))
							.text_color(rgb(super::accent())),
					),
			)
	} else {
		notice.child(
			text("Restore this archived conversation to send a message.")
				.text_size(px(12.5))
				.text_color(|| rgb(ink())),
		)
	}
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
							.when(checked, |item| item.child(icon("confirm", 12., ink()))),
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
				.child(icon("plus", 16., ink()))
				.child(text("Add project…").text_size(px(12.)).text_color(|| rgb(ink())).flex_1()),
		)
}

#[cfg(test)]
mod tests {
	use super::{AgentHistoryResult, verified_empty};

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
