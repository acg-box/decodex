//! Keyboard navigation stays in the native command palette and leaves drafts intact.
use nsh_base::{CommandElement, CommandEntry, CommandItem, command, dialog};
use nsh_core::prelude::{
	Accessible, AnyElement, ComponentBuilder, FluentBuilder, FontWeight, Interactive, IntoElement,
	ModalAnimation, Owner, ParentElement, SharedString, Signal, Styled, dynamic, px, rgb, rgba,
	view,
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
	let query = client.search_query;
	nsh_core::prelude::cleanup(move || {
		query.try_set(String::new());
	});
	let archived = catalog::searchable_archive(client);
	let work = crate::work::work_pages(client, move || {
		let search = query.get().trim().to_owned();
		(!search.is_empty())
			.then_some(decodex_protocol::work::WorkQuery { search, ..Default::default() })
	});
	let close = move || client.search.set(false);
	let palette = nsh_core::prelude::component_ref::<nsh_base::Command>();
	nsh_core::element::after_render(move || {
		if let Some(api) = palette.api::<nsh_base::CommandApi>() {
			api.focus();
		}
	});
	let keep = crate::work::keep::capture(client, None, "");
	let can_keep = keep.is_some();
	let commands = quick_search(close)
		.component_ref(&palette)
		.items(move || {
			let query = query.get().trim().to_lowercase();
			work.with(|page| {
				commands(
					client,
					&query,
					archived,
					can_keep,
					page.filter(|_| {
						!work.loading() && work.error().is_none() && client.connected.get()
					}),
				)
			})
		})
		.filterable(false)
		.query(move || Some(SharedString::from(query.get())))
		.on_query_change(move |q: &SharedString| query.set(q.to_string()))
		.on_select(move |id: &SharedString| {
			let term = query.get_untracked().trim().to_owned();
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
					"native-search" => catalog.set(Some(Browser::SearchTitles(term))),
					"native" => catalog.set(Some(Browser::List(Origin::Native))),
					"archive" => catalog.set(Some(Browser::List(Origin::Archive))),
					"settings" => client.section.set(Section::Settings),
					"accounts" => client.section.set(Section::Accounts),
					"projects" => client.section.set(Section::Projects),
					"work" => crate::work::open_list(client),
					"work-map" => crate::work::overview::show_map(client),
					"new-work" => crate::work::keep::create(client),
					"keep-response" => client.work_draft.set(keep.clone()),
					"automations" => client.section.set(Section::Automations),
					"graph" => crate::workspace::show_graph(client),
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
	crate::workspace::dialog(
		"Search and commands",
		crate::workspace::Dialog::Palette,
		close,
		view().size_full().font_family(settings::font_family).child(commands),
	)
	.into_element()
}

fn quick_search(close: impl Fn() + 'static) -> CommandElement {
	let hint = |key: &'static str| {
		view()
			.items_center()
			.justify_center()
			.min_w(px(18.))
			.px(px(5.))
			.h(px(19.))
			.rounded(px(5.))
			.bg(rgba(settings::tint()))
			.border(px(1.))
			.border_color(rgb(muted()).alpha(0.16))
			.child(caption(key))
	};
	let footer = view()
		.flex_row()
		.gap(px(5.))
		.items_center()
		.px(px(12.))
		.h(px(29.))
		.flex_none()
		.border_t(px(1.))
		.border_color(rgb(muted()).alpha(0.1))
		.child(hint("↑"))
		.child(hint("↓"))
		.child(caption("Navigate"))
		.child(view().flex_1())
		.child(caption("Open"))
		.child(hint("↵"));
	command()
		.flex_1()
		.min_h(px(0.))
		.auto_focus(false)
		.placeholder("Search or jump to…")
		.accessibility_label("Search and commands")
		.search_bar_class("flex-row items-center px-[14px] gap-[12px] h-[44px]")
		.search_prefix(icon("activity-search", 14., muted))
		.search_suffix(hint("esc"))
		.search_class(format!(
			"text-[#{:06x}] placeholder:text-[#{:06x}] text-[12.5px] h-[36px] flex-1",
			ink(),
			muted()
		))
		.list_class("my-[4px] mx-[6px] flex-1")
		.separator(false)
		.group_class("justify-center h-[24px] px-[6px]")
		.render_group(|section: &nsh_base::CommandGroup| {
			view().justify_center().child(caption(section.heading.to_string()))
		})
		.item_class(format!(
			"cursor-pointer justify-center rounded-[6px] px-[12px] h-[32px] focus:bg-[#{:08x}]",
			settings::tint()
		))
		.render_item(|item: &CommandEntry| {
			let id = item.id.as_ref();
			let symbol = match id {
				"assistant" => "navigation-assistant",
				"project-chat" | "new" => "navigation-chats",
				"add-project" | "projects" => "navigation-folder",
				"native" | "native-search" => "document",
				"archive" => "archive",
				"settings" => "settings",
				"accounts" => "account-switch",
				"graph" | "work-map" => "graph",
				"work" => "all-work",
				"automations" => "activity-performance",
				_ if id.starts_with("work:") => "activity-work",
				_ if id.starts_with("project:") => "navigation-folder",
				_ if id.starts_with("archived:") => "archive",
				_ => "navigation-chats",
			};
			view()
				.flex_row()
				.items_center()
				.min_w_0()
				.gap(px(12.))
				.child(icon(symbol, 13., muted))
				.child(label(item.label.to_string(), ink()).min_w_0().flex_1())
				.when(id.contains(':'), |row| {
					row.when_some(item.keywords.first(), |v, location| {
						v.child(caption(location.to_string()).max_w(px(190.)))
					})
				})
		})
		.empty(view().p(px(12.)).child(label("No matches.", muted())))
		.footer(footer)
		.on_cancel(close)
}

fn commands(
	client: Client,
	query: &str,
	archived: Signal<Vec<Chat>>,
	can_keep: bool,
	work: Option<&decodex_protocol::work::WorkPage>,
) -> Vec<CommandItem> {
	let mut choices = Vec::new();
	let snapshot = client.snapshot.get();
	if let Some(s) = snapshot.as_ref() {
		let mut rows = model::conversations(s);
		Chat::sort(&mut rows, false);
		for chat in rows.into_iter().take(if query.is_empty() { 6 } else { usize::MAX }) {
			let project = s.projects.iter().find(|p| Some(&p.id) == chat.project.as_ref());
			let location =
				project.map_or_else(|| "Chats".into(), |p| format!("Project: {}", p.name));
			let detail = chat
				.assignment
				.map_or_else(|| location.to_string(), |v| format!("{v} ({location})"));
			let detail = chat_detail(query, &chat.title, detail, chat.status);
			choices.push(entry(format!("chat:{}", chat.id), chat.title, detail).group("Recent"));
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
		("work-map", "Work map", "Dependencies between goals"),
		("new-work", "New Work…", "Set a goal and completion criteria"),
		("automations", "Automations", "Schedules and runs"),
		("graph", "Graph", "Agent relationships"),
	] {
		choices.push(entry(id, title, detail).group("Commands"));
	}
	if can_keep {
		choices.push(
			entry("keep-response", "Save last response as Work…", "Current chat").group("Commands"),
		);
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
			for work in work.into_iter().flat_map(|page| &page.works) {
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
		choices = matches
			.into_iter()
			.map(|(_, mut entry)| {
				entry.group = None;
				entry
			})
			.collect();
		// The palette searches this workspace. Only send a title query to the native
		// catalog after its own explicit user action.
		if choices.is_empty() && client.connected.get() {
			choices.push(entry("native-search", "Search Codex titles", "No matches in Decodex"));
		}
	}
	choices
}

// A status search should tell the reader why a chat matched. Preserve the
// usual project and assignment preview for recent chats and title searches.
fn chat_detail(query: &str, title: &str, detail: String, status: &str) -> String {
	if !query.is_empty() && match_score(query, title, &detail).is_none() {
		format!("{status} ({detail})")
	} else {
		detail
	}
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
		.search_prefix(icon("activity-search", 16., muted))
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
	fn combine_status_with_topic_without_changing_the_default_preview() {
		let details = |q| super::chat_detail(q, "Survey", "Project: Field Notes".into(), "Running");
		assert_eq!(details(""), "Project: Field Notes");
		assert_eq!(details("survey"), "Project: Field Notes");
		assert_eq!(details("running"), "Running (Project: Field Notes)");
		let q = "running survey field";
		assert_eq!(super::match_score(q, "Survey", &details(q)), Some(4));
		assert_eq!(super::match_score("waiting survey", "Survey", &details(q)), None);
	}

	#[test]
	fn titles_rank_ahead_of_assignment_and_location_matches() {
		use super::match_score;
		assert_eq!(match_score("room", "Room", "Chats"), Some(0));
		assert_eq!(match_score("room", "Room options", "Chats"), Some(1));
		assert_eq!(match_score("room venue", "Venue", "Find room for 80 people"), Some(4));
		assert_eq!(match_score("room venue", "Venue", "Schedule visit"), None);
	}
}
