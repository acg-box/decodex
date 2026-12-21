//! Keyboard navigation stays in the native command palette and leaves drafts intact.
use nsh_base::{CommandElement, CommandEntry, CommandItem, command, dialog};
use nsh_core::prelude::{
	Accessible, AnyElement, FluentBuilder, FontWeight, Interactive, IntoElement, ModalAnimation,
	Owner, ParentElement, SharedString, Signal, Styled, dynamic, px, rgb, rgba, signal, view,
};

use super::{
	Browser, Chat, Origin, actions, caption, catalog, icon, ink, label, model, muted, settings,
};
use crate::{Client, Section};

pub(crate) fn search(client: Client) -> impl IntoElement {
	let catalog = client.browser.selection;
	let owner = Owner::current();
	dynamic(move || {
		if client.search.get() {
			catalog.set(None);
			palette(client, owner, catalog)
		} else {
			catalog::browser(client, catalog)
		}
	})
}

fn palette(client: Client, owner: Owner, catalog: Signal<Option<Browser>>) -> AnyElement {
	let query = signal(String::new());
	let archived = catalog::searchable_archive(client);
	let close = move || client.search.set(false);
	let commands = chooser("Search or jump to…", close)
		.items(move || commands(client, &query.get(), archived))
		.filterable(false)
		.on_query_change(move |q: &SharedString| query.set(q.trim().to_lowercase()))
		.on_select(move |id: &SharedString| {
			let preview = id.strip_prefix("archived:").and_then(|id| {
				archived.with_untracked(|rows| rows.iter().find(|chat| chat.id == id).cloned())
			});
			owner.run(|| {
				close();
				if let Some(chat) = preview {
					catalog.set(Some(Browser::Preview(Origin::Archive, chat)));
					return;
				}
				match id.as_ref() {
					"assistant" => client.assistant(),
					"new" => client.new_chat(None),
					"project-chat" => catalog.set(Some(Browser::Project)),
					"add-project" => crate::work::add_project(client),
					"native" => catalog.set(Some(Browser::List(Origin::Native))),
					"archive" => catalog.set(Some(Browser::List(Origin::Archive))),
					"settings" => client.section.set(Section::Settings),
					"accounts" => client.section.set(Section::Accounts),
					"projects" => client.section.set(Section::Projects),
					"work" => client.section.set(Section::Work),
					"automations" => client.section.set(Section::Automations),
					"graph" => client.section.set(Section::Graph),
					_ =>
						if let Some(id) = id.strip_prefix("chat:") {
							client.open(id.to_owned());
						} else if let Some(id) = id.strip_prefix("work:") {
							crate::work::open_work(client, id.to_owned());
						} else if let Some(id) = id.strip_prefix("project:") {
							client.browser.reveal_project.set(Some(id.to_owned()));
						},
				}
			});
		});
	sheet("Search and commands", commands, close)
}

fn commands(client: Client, query: &str, archived: Signal<Vec<Chat>>) -> Vec<CommandItem> {
	let mut choices = Vec::new();
	let snapshot = client.snapshot.get();
	if let Some(s) = snapshot.as_ref() {
		let mut rows = model::conversations(s);
		Chat::sort(&mut rows, false);
		for chat in rows.into_iter().take(if query.is_empty() { 6 } else { usize::MAX }) {
			let project = s.projects.iter().find(|p| Some(&p.id) == chat.project.as_ref());
			let location = project.map_or("Chats", |p| p.name.as_str());
			let detail = chat
				.assignment
				.map_or_else(|| location.to_string(), |v| format!("{v} ({location})"));
			choices.push(entry(format!("chat:{}", chat.id), chat.title, detail));
		}
	}
	for (id, title, detail) in [
		("assistant", "Open Assistant", "Personal Assistant"),
		("new", "New chat", "Chats"),
		("project-chat", "New chat in project", "Choose a project"),
		("add-project", "New project", "Choose a project folder"),
		("native", "Codex conversations", "Browse and add to Decodex"),
		("archive", "Archived conversations", "Browse and restore"),
		("settings", "Settings", "App preferences"),
		("accounts", "Accounts", "Settings"),
		("projects", "Projects", "Project folders and chats"),
		("work", "Work", "Outcomes and evidence"),
		("automations", "Automations", "Schedules and runs"),
		("graph", "Graph", "Agent relationships"),
	] {
		choices.push(entry(id, title, detail));
	}
	if !query.is_empty() {
		archived.with(|rows| {
			choices.extend(
				rows.iter().map(|chat| {
					entry(format!("archived:{}", chat.id), chat.title.clone(), "Archived")
				}),
			)
		});
		if let Some(s) = snapshot.as_ref() {
			for work in &s.portfolio.works {
				choices.push(entry(format!("work:{}", work.id), work.title.clone(), "Work"));
			}
			for p in &s.projects {
				choices.push(entry(
					format!("project:{}", p.id),
					p.name.clone(),
					p.directory.clone(),
				));
			}
		}
		let mut matches: Vec<_> = choices
			.into_iter()
			.filter_map(|item| {
				let rank = match_score(query, &item.label, &item.keywords[0])?;
				Some((rank, item))
			})
			.collect();
		matches.sort_by_key(|(rank, _)| *rank);
		choices = matches.into_iter().map(|(_, entry)| entry).collect();
	}
	choices
}

fn match_score(query: &str, title: &str, detail: &str) -> Option<u8> {
	let title = title.to_lowercase();
	if title == query {
		Some(0)
	} else if title.starts_with(query) {
		Some(1)
	} else if title.contains(query) {
		Some(2)
	} else if query.split_whitespace().all(|word| title.contains(word)) {
		Some(3)
	} else {
		let detail = detail.to_lowercase();
		query
			.split_whitespace()
			.all(|word| title.contains(word) || detail.contains(word))
			.then_some(4)
	}
}

pub(super) fn entry(
	id: impl Into<SharedString>,
	title: impl Into<SharedString>,
	detail: impl Into<SharedString>,
) -> CommandItem {
	CommandItem::new(id, title).keywords([detail.into()])
}

pub(super) fn chooser(placeholder: &'static str, close: impl Fn() + 'static) -> CommandElement {
	let colors = format!(
		"text-[#{:06x}] placeholder:text-[#{:06x}] text-[14px] h-[36px] flex-1",
		ink(),
		muted()
	);
	command()
		.flex_1()
		.min_h(px(0.))
		.auto_focus(true)
		.placeholder(placeholder)
		.accessibility_label(placeholder)
		.search_bar_class("flex-row items-center px-[8px] gap-[8px] h-[40px]")
		.search_prefix(icon("activity-search", 16., muted()))
		.search_class(colors)
		.list_class("mt-[4px] flex-1")
		.item_class(format!(
			"cursor-pointer justify-center rounded-[6px] px-[10px] h-[44px] focus:bg-[#{:08x}]",
			settings::accent_fill(0x33)
		))
		.render_item(|item: &CommandEntry| {
			view()
				.min_w(px(0.))
				.justify_center()
				.child(label(item.label.to_string(), ink()))
				.when_some(item.keywords.first(), |v, detail| v.child(caption(detail.to_string())))
		})
		.empty(view().p(px(12.)).child(label("No matches.", muted())))
		.on_cancel(close)
}

pub(super) fn sheet(
	title: &'static str,
	content: impl IntoElement,
	close: impl Fn() + Copy + 'static,
) -> AnyElement {
	dialog()
		.label(title)
		.animation(if settings::reduced_motion() {
			ModalAnimation::None
		} else {
			ModalAnimation::Fade
		})
		.on_cancel(close)
		.child(
			view()
				.size_full()
				.items_center()
				.justify_center()
				.p(px(16.))
				.child(
					view()
						.absolute()
						.size_full()
						.bg(rgba(0x00000040))
						.focusable(false)
						.on_press(close),
				)
				.child(
					view()
						.w_full()
						.max_w(px(540.))
						.h_full()
						.max_h(px(466.))
						.bg(rgb(settings::canvas()))
						.rounded(px(16.))
						.p(px(10.))
						.child(
							view()
								.flex_row()
								.items_center()
								.pl(px(8.))
								.child(label(title, ink()).font_weight(FontWeight::MEDIUM).flex_1())
								.child(actions::button("Close", "close", muted(), close)),
						)
						.child(content),
				),
		)
		.into_element()
}

#[cfg(test)]
mod tests {
	#[test]
	fn titles_rank_ahead_of_assignment_and_location_matches() {
		use super::match_score;
		assert_eq!(match_score("room", "Room", "Chats"), Some(0));
		assert_eq!(match_score("room", "Room options", "Chats"), Some(1));
		assert_eq!(match_score("room venue", "Venue", "Find room for 80 people"), Some(4));
		assert_eq!(match_score("room venue", "Venue", "Schedule visit"), None);
	}
}
