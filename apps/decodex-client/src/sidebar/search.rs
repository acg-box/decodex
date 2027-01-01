//! Keyboard navigation stays in the native command palette and leaves drafts intact.
mod messages;

use nsh_base::{Command, CommandApi, CommandElement, CommandEntry, CommandGroup, CommandItem};
use nsh_core::{
	EllipsizeMode, element,
	prelude::{
		self, AnyElement, ComponentBuilder, FluentBuilder, FontWeight, IntoElement, Owner,
		ParentElement, SharedString, Signal, Styled,
	},
};

use crate::{
	Client, Section, composer,
	overlay::{self, Overlay},
	sidebar::{self, Browser, Chat, Origin, actions, catalog, model, settings},
	work::{self, keep, overview, saved},
	workspace::{self, Dialog, SEARCH_HEIGHT},
};
use decodex_protocol::work::{WorkPage, WorkQuery};
use messages::Search;

// The bottom result and the glass share a corner center, even with a single match.
const RESULT_INSET: f32 = 8.;
const RESULT_RADIUS: f32 = Overlay::Panel.radius() - RESULT_INSET;
const RESULT_HEIGHT: f32 = 36.;
const HEADING_HEIGHT: f32 = 26.;
const _: () = assert!(RESULT_RADIUS > 0. && RESULT_RADIUS <= 18.);

pub(crate) fn search(client: Client) -> impl IntoElement {
	let catalog = client.browser.selection;
	let owner = Owner::current();

	prelude::dynamic(move || {
		if client.search.get() {
			catalog.set(None);

			palette(client, owner, catalog)
		} else {
			catalog::browser(client, catalog)
		}
	})
}

pub(crate) fn chooser(placeholder: &'static str, close: impl Fn() + 'static) -> CommandElement {
	let colors = format!(
		"text-[#{:06x}] placeholder:text-[#{:06x}] text-[14px] h-[36px] flex-1",
		crate::settings::ink(),
		crate::settings::muted()
	);

	nsh_base::command()
		.flex_1()
		.min_h(prelude::px(0.))
		.auto_focus(true)
		.placeholder(placeholder)
		.accessibility_label(placeholder)
		.search_bar_class("flex-row items-center px-[8px] gap-[8px] h-[40px]")
		.search_prefix(crate::icon("activity-search", 16., crate::settings::muted))
		.search_class(colors)
		.list_class("mt-[4px] flex-1")
		.item_class(format!(
			"cursor-pointer justify-center rounded-[6px] px-[10px] h-[44px] {}",
			overlay::choice_class()
		))
		.render_item(|item: &CommandEntry| {
			let content = prelude::view()
				.h_full()
				.min_w(prelude::px(0.))
				.justify_center()
				.child(sidebar::label(item.label.to_string(), crate::settings::ink()))
				.when_some(item.keywords.first(), |v, detail| {
					v.child(sidebar::caption(detail.to_string()))
				});

			if item.checked {
				prelude::view()
					.flex_row()
					.h_full()
					.items_center()
					.gap(prelude::px(8.))
					.child(content.flex_1())
					.child(sidebar::label("✓", settings::accent()))
			} else {
				content
			}
		})
		.empty(
			prelude::view()
				.p(prelude::px(12.))
				.child(sidebar::label("No matches.", crate::settings::muted())),
		)
		.on_cancel(close)
}

pub(super) fn entry(
	id: impl Into<SharedString>,
	title: impl Into<SharedString>,
	detail: impl Into<SharedString>,
) -> CommandItem {
	CommandItem::new(id, title).keywords([detail.into()])
}

pub(super) fn sheet(
	title: &'static str,
	content: impl IntoElement,
	close: impl Fn() + Copy + 'static,
) -> AnyElement {
	workspace::dialog(
		title,
		Dialog::Form,
		close,
		prelude::view()
			.size_full()
			.p(prelude::px(10.))
			.child(
				prelude::view()
					.flex_row()
					.items_center()
					.pl(prelude::px(8.))
					.child(
						sidebar::label(title, crate::settings::ink())
							.font_weight(FontWeight::MEDIUM)
							.flex_1(),
					)
					.child(actions::button("Close", "close", crate::settings::muted(), close)),
			)
			.child(content),
	)
	.into_element()
}

fn palette(client: Client, owner: Owner, catalog: Signal<Option<Browser>>) -> AnyElement {
	let query = client.search_query;

	prelude::cleanup(move || {
		query.try_set(String::new());
	});

	let archived = catalog::searchable_archive(client);
	let messages = Search::new(client);
	let work = work::work_pages(client, move || {
		let search = query.get().trim().to_owned();

		(!search.is_empty()).then_some(WorkQuery { search, ..Default::default() })
	});
	let close = move || client.search.set(false);

	overlay::dismiss_on_window_blur(close);

	let palette = prelude::component_ref::<Command>();

	element::after_render(move || {
		if let Some(api) = palette.api::<CommandApi>() {
			api.focus();
		}
	});

	let follow_up = prelude::computed(move || crate::work::saved::Target::focused(client));
	let local = prelude::computed(move || {
		let query = query.get().trim().to_lowercase();

		work.with(|page| {
			commands(
				client,
				&query,
				archived,
				follow_up.get(),
				page.filter(|_| {
					!work.loading() && work.error().is_none() && client.connected.get()
				}),
			)
		})
	});
	let choices = prelude::computed(move || messages.choices(local.get()));
	let height = prelude::computed(move || choices.with(|items| search_height(items)));
	let highlighted = prelude::signal(None::<SharedString>);
	let commands = quick_search(close)
		.component_ref(&palette)
		.items(move || choices.get())
		.filterable(false)
		// Command keeps keyboard focus in the field and reports its active descendant.
		// Name the list separately for readers that flatten adjacent text options.
		.accessibility_label(move || {
			Some(choices.with(|items| results_label(items, highlighted.get().as_deref())))
		})
		.on_highlight_change(move |id: &Option<SharedString>| highlighted.set(id.clone()))
		.query(move || Some(SharedString::from(query.get())))
		.on_query_change(move |q: &SharedString| query.set(q.to_string()))
		.on_select(move |id: &SharedString| {
			if messages.select(owner, id) {
				return;
			}

			let term = query.get_untracked().trim().to_owned();
			let reply = follow_up.get_untracked();
			let preview = id.strip_prefix("archived:").filter(|id| {
				archived.with_untracked(|rows| rows.iter().any(|chat| chat.id == *id))
			});

			owner.run(|| {
				close();

				if let Some(id) = preview {
					super::preview_archived(client, id.to_owned());

					return;
				}

				run_command(client, catalog, id, term, reply);
			});
		});

	workspace::dialog(
		"Search and commands",
		Dialog::Search(height),
		close,
		prelude::view().size_full().font_family(settings::font_family).child(commands),
	)
	.into_element()
}

fn run_command(
	client: Client,
	catalog: Signal<Option<Browser>>,
	id: &str,
	term: String,
	reply: Option<crate::work::saved::Target>,
) {
	match id {
		"assistant" => client.assistant(),
		"new" => client.new_chat_here(),
		"project-chat" => catalog.set(Some(Browser::Project)),
		"reference-chat" => super::reference_chat(client),
		"add-project" => work::add_project(client),
		"native-search" => catalog.set(Some(Browser::SearchTitles(term))),
		"native" => catalog.set(Some(Browser::List(Origin::Native))),
		"archive" => catalog.set(Some(Browser::List(Origin::Archive))),
		"settings" => client.section.set(Section::Settings),
		"accounts" => client.section.set(Section::Accounts),
		"projects" => client.section.set(Section::Projects),
		"work" => work::open_all(client),
		"work-map" => overview::show_map(client),
		"new-work" => keep::create(client),
		"save-reply" | "remove-reply" => {
			if let Some(target) = reply.filter(|r| r.saved == (id == "remove-reply")) {
				target.toggle(client);
			}
		},
		"quote-response" =>
			if let Some(target) = reply {
				target.quote(client);
			},
		"saved-replies" => {
			work::reset_inspector();
			workspace::examine_graph();
		},
		"automations" => client.section.set(Section::Automations),
		"graph" => workspace::show_graph(client),
		"overview" => workspace::toggle_overview(client),
		"dock" => workspace::toggle_dock(client),
		_ =>
			if let Some(id) = id.strip_prefix("chat:").or_else(|| id.strip_prefix("assistant:")) {
				client.open(id.to_owned());
			} else if let Some(id) = id.strip_prefix("work:") {
				work::open_work(client, id.to_owned());
			} else if let Some(id) = id.strip_prefix("project:") {
				client.browser.reveal_project.set(Some(id.to_owned()));
			},
	}
}

fn search_height(items: &[CommandItem]) -> f32 {
	// Command inserts one heading per contiguous named section and no separators.
	let rows = 52. + 2. * RESULT_INSET + RESULT_HEIGHT * items.len().max(1) as f32;

	if rows >= SEARCH_HEIGHT {
		return SEARCH_HEIGHT;
	}

	let headings = items
		.chunk_by(|a, b| a.group == b.group)
		.filter(|section| section[0].group.is_some())
		.count();

	(rows + HEADING_HEIGHT * headings as f32).min(SEARCH_HEIGHT)
}

fn results_label(items: &[CommandItem], highlighted: Option<&str>) -> SharedString {
	let Some((index, item)) =
		items.iter().enumerate().find(|(_, item)| Some(item.id.as_ref()) == highlighted)
	else {
		return "Search results".into();
	};
	let kind = match item.id.split_once(':').map(|(kind, _)| kind) {
		Some("chat") => "chat",
		Some("assistant") => "Assistant chat",
		Some("message") => "message",
		Some("archived") => "archived chat",
		Some("project") => "project",
		Some("work") => "task",
		_ => "command",
	};
	let source = if kind == "message" {
		item.keywords.first().map(|chat| format!(" in {chat}")).unwrap_or_default()
	} else {
		String::new()
	};

	format!("Search results. {}, {kind}{source} ({} of {})", item.label, index + 1, items.len())
		.into()
}

fn quick_search(close: impl Fn() + Copy + 'static) -> CommandElement {
	nsh_base::command()
		.flex_1()
		.min_h(prelude::px(0.))
		.auto_focus(false)
		.placeholder("Search chats and commands…")
		.search_accessibility_label("Search chats and commands")
		.search_bar_class(format!(
			"flex-row items-center px-[18px] gap-[12px] h-[52px] border-b border-[#{:08x}]",
			settings::tint()
		))
		.search_prefix(crate::icon("activity-search", 18., crate::settings::muted))
		.search_class(format!(
			"text-[#{:06x}] placeholder:text-[#{:06x}] text-[15px] h-[38px] flex-1",
			crate::settings::ink(),
			crate::settings::muted()
		))
		.list_class(format!("m-[{RESULT_INSET}px] flex-1"))
		.separator(false)
		.group_class(format!("justify-center h-[{HEADING_HEIGHT}px] px-[10px]"))
		.render_group(|section: &CommandGroup| {
			prelude::view().h_full().justify_center().child(
				sidebar::caption(section.heading.to_string())
					.text_size(prelude::px(11.))
					.font_weight(FontWeight::MEDIUM),
			)
		})
		.item_class(format!(
			"cursor-pointer justify-center rounded-[{RESULT_RADIUS}px] px-[10px] h-[{RESULT_HEIGHT}px] {}",
			overlay::choice_class()
		))
		.render_item(|item: &CommandEntry| {
			let id = item.id.as_ref();
			let symbol = match id {
				"messages" | "messages-more" | "messages-retry" | "messages-status" =>
					"activity-search",
				"assistant" => "navigation-assistant",
				"reference-chat" => "link",
				_ if id.starts_with("assistant:") => "navigation-assistant",
				"project-chat" | "new" => "new-chat",
				"add-project" | "projects" => "navigation-folder",
				"native" | "native-search" => "document",
				"archive" => "archive",
				"settings" => "settings",
				"accounts" => "account-switch",
				"graph" | "work-map" => "graph",
				"work" | "new-work" => "all-work",
				"save-reply" => "bookmark",
				"remove-reply" | "saved-replies" => "bookmark-selected",
				"overview" => "sidebar",
				"quote-response" => "ask-side-chat",
				"dock" => "agents",
				"automations" => "activity-performance",
				_ if id.starts_with("work:") => "activity-work",
				_ if id.starts_with("project:") => "navigation-folder",
				_ if id.starts_with("archived:") => "archive",
				_ => "navigation-chats",
			};

			prelude::view()
				.h_full()
				.flex_row()
				.items_center()
				.min_w_0()
				.gap(prelude::px(12.))
				.child(crate::icon(symbol, 16., crate::settings::muted))
				.child(
					sidebar::label(
						item.label.to_string(),
						if item.disabled {
							crate::settings::muted()
						} else {
							crate::settings::ink()
						},
					)
					.text_size(prelude::px(13.))
					.min_w_0()
					.flex_1(),
				)
				.when_some(item.shortcut_label.as_ref(), |row, key| {
					row.child(sidebar::caption(key.to_string()).text_size(prelude::px(12.)))
				})
				.when_some(
					item.keywords
						.first()
						.filter(|detail| id.contains(':') && item.group.as_ref() != Some(*detail)),
					|row, detail| {
						row.child(
							sidebar::caption(detail.to_string())
								.text_size(prelude::px(11.5))
								.max_w(prelude::relative(0.36))
								.text_overflow(EllipsizeMode::Middle),
						)
					},
				)
		})
		.empty(
			prelude::view()
				.p(prelude::px(12.))
				.child(sidebar::label("No matches.", crate::settings::muted())),
		)
		.on_cancel(close)
}

fn commands(
	client: Client,
	query: &str,
	archived: Signal<Vec<Chat>>,
	follow_up: Option<crate::work::saved::Target>,
	work: Option<&WorkPage>,
) -> Vec<CommandItem> {
	let mut choices = Vec::new();
	let snapshot = client.snapshot.get();

	if let Some(s) = snapshot.as_ref() {
		let mut rows = model::conversations(s);

		Chat::sort(&mut rows, false);

		for chat in rows.into_iter().take(if query.is_empty() { 6 } else { usize::MAX }) {
			let project = s.projects.iter().find(|p| Some(&p.id) == chat.project.as_ref());
			let (kind, location) = if s.assistant.is_conversation(&chat.id) {
				("assistant", "Assistant".to_owned())
			} else {
				("chat", project.map_or_else(|| "Chats".into(), |p| format!("Project: {}", p.name)))
			};
			let detail = chat
				.assignment
				.map_or_else(|| location.to_string(), |v| format!("{v} ({location})"));
			let detail = chat_detail(query, &chat.title, detail, chat.status);
			let heading = if query.is_empty() { "Recent" } else { "Chats" };

			choices.push(entry(format!("{kind}:{}", chat.id), chat.title, detail).group(heading));
		}
	}

	for (id, title, detail) in [
		("assistant", "Open Assistant", "Personal Assistant"),
		("new", "New chat", "Chats"),
		("project-chat", "New chat in project", "Choose a project"),
		("reference-chat", "Reference chat…", "Add a chat to this message"),
		("add-project", "New project", "Choose a project folder"),
		("native", "Codex conversations", "Browse and add to Decodex"),
		("archive", "Archived conversations", "Browse and restore"),
		("settings", "Settings", "App preferences"),
		("accounts", "Accounts", "Settings"),
		("projects", "Projects", "Project folders and chats"),
		("work", "All tasks", "Work progress and results"),
		("work-map", "Task map", "Dependencies between tasks"),
		("new-work", "New task…", "Set a goal and completion criteria"),
		("automations", "Automations", "Schedules and runs"),
		("overview", "Toggle overview", "Right sidebar"),
		("dock", "Toggle Agents Dock", "Agent relationships"),
		("graph", "Graph", "Agent relationships"),
	] {
		if query.is_empty() && matches!(id, "new-work" | "work-map" | "reference-chat")
			|| id == "reference-chat" && !composer::can_reference(client)
			|| id == "new-work" && !keep::can_create(client)
		{
			continue;
		}

		let item = entry(id, title, detail).group("Commands");

		choices.push(match id {
			"new" => item.shortcut("mod+n"),
			"settings" => item.shortcut("mod+,"),
			"overview" => item.shortcut(settings::shortcut("mod+b")),
			"dock" => item.shortcut(settings::shortcut("mod+j")),
			_ => item,
		});
	}

	if let Some(next) = follow_up {
		let id = if next.saved { "remove-reply" } else { "save-reply" };

		choices.push(entry(id, next.label(), "Current chat response").group("Commands"));

		if composer::can_add_context(client) {
			choices.push(
				entry("quote-response", "Quote this reply in draft", "Current chat response")
					.group("Commands"),
			);
		}
	}

	if saved::available(client) {
		choices.push(
			entry("saved-replies", "Show saved replies", "Current chat overview").group("Commands"),
		);
	}
	if !query.is_empty() {
		archived.with(|rows| {
			choices.extend(rows.iter().map(|chat| {
				entry(format!("archived:{}", chat.id), chat.title.clone(), "Archived")
					.group("Archived")
			}))
		});

		if let Some(s) = snapshot.as_ref() {
			for work in work.into_iter().flat_map(|page| &page.works) {
				choices.push(
					entry(format!("work:{}", work.id), work.title.clone(), "Task").group("Tasks"),
				);
			}
			for p in &s.projects {
				choices.push(
					entry(format!("project:{}", p.id), p.name.clone(), p.directory.clone())
						.group("Projects"),
				);
			}
		}

		choices = filtered(query, choices);
	}

	choices
}

// The best match still gets Return. Keep each section together in order of
// its first match, and omit the heading when all results are the same kind.
fn filtered(query: &str, choices: Vec<CommandItem>) -> Vec<CommandItem> {
	let mut matches: Vec<_> = choices
		.into_iter()
		.filter_map(|item| {
			let rank = match_score(query, &item.label, &item.keywords[0])?;

			Some((rank, item))
		})
		.collect();

	matches.sort_by_key(|(rank, _)| *rank);

	let mut sections: Vec<Vec<CommandItem>> = Vec::new();

	for (_, item) in matches {
		if let Some(section) = sections.iter_mut().find(|s| s[0].group == item.group) {
			section.push(item);
		} else {
			sections.push(vec![item]);
		}
	}

	if let [only] = sections.as_mut_slice() {
		for item in only {
			item.group = None;
		}
	}

	sections.into_iter().flatten().collect()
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

#[cfg(test)]
mod tests {
	use nsh_core::prelude;

	use crate::{
		client::tests,
		sidebar::search::{self},
	};

	#[test]
	fn filtered_results_fit_the_content_and_never_extend_the_search_sheet() {
		let flat = || super::entry("settings", "Settings", "");

		assert_eq!(super::search_height(&[]), 104.);
		assert_eq!(super::search_height(&[flat()]), 104.);
		assert_eq!(super::search_height(&[flat(), flat()]), 140.);

		let mixed = [flat().group("Commands"), flat().group("Commands"), flat().group("Chats")];

		assert_eq!(super::search_height(&mixed), 228.);
		assert_eq!(
			super::search_height(&(0..40).map(|_| flat()).collect::<Vec<_>>()),
			super::SEARCH_HEIGHT
		);
	}

	#[test]
	fn task_tools_stay_searchable_without_crowding_the_default_commands() {
		tests::run(|client| {
			let archived = prelude::signal(Vec::new());
			let ids = |query| {
				super::commands(client, query, archived, None, None)
					.into_iter()
					.map(|item| item.id.to_string())
					.collect::<Vec<_>>()
			};
			let initial = ids("");

			assert!(initial.iter().any(|id| id == "work"));
			assert!(!initial.iter().any(|id| matches!(id.as_str(), "work-map" | "new-work")));
			assert!(ids("work").iter().any(|id| id == "work"));
			assert!(ids("map").iter().any(|id| id == "work-map"));
		});
	}

	#[test]
	fn mixed_results_start_with_the_best_match_and_show_each_heading_once() {
		let choices = vec![
			search::entry("chat:1", "Workshop agenda", "Chats").group("Chats"),
			search::entry("work-map", "Work map", "Dependencies").group("Commands"),
			search::entry("work", "Work", "Outcomes").group("Commands"),
			search::entry("project:1", "Fieldwork", "/Notes/Fieldwork").group("Projects"),
		];
		let single = search::filtered("agenda", choices.clone());

		assert_eq!(single.len(), 1);
		assert!(single[0].group.is_none());
		assert_eq!(super::search_height(&single), 104.);

		let mixed = search::filtered("work", choices);

		assert_eq!(
			mixed.iter().map(|item| (item.id.as_str(), item.group.as_deref())).collect::<Vec<_>>(),
			[
				("work", Some("Commands")),
				("work-map", Some("Commands")),
				("chat:1", Some("Chats")),
				("project:1", Some("Projects")),
			]
		);
	}

	#[test]
	fn the_active_result_is_identified_by_its_id_even_when_titles_match() {
		let items =
			[search::entry("work", "Work", "Outcomes"), search::entry("chat:1", "Work", "Chats")];

		assert_eq!(
			search::results_label(&items, Some("work")),
			"Search results. Work, command (1 of 2)"
		);
		assert_eq!(
			search::results_label(&items, Some("chat:1")),
			"Search results. Work, chat (2 of 2)"
		);
		assert_eq!(search::results_label(&items[..1], Some("chat:1")), "Search results");

		let items = [
			search::entry("assistant:1", "Meeting", "Assistant"),
			search::entry("chat:2", "Meeting", "Chats"),
		];

		assert_eq!(
			search::results_label(&items, Some("assistant:1")),
			"Search results. Meeting, Assistant chat (1 of 2)"
		);
		assert_eq!(search::results_label(&[], None), "Search results");
	}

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
		assert_eq!(search::match_score("room", "Room", "Chats"), Some(0));
		assert_eq!(search::match_score("room", "Room options", "Chats"), Some(1));
		assert_eq!(search::match_score("room venue", "Venue", "Find room for 80 people"), Some(4));
		assert_eq!(search::match_score("room venue", "Venue", "Schedule visit"), None);
	}
}
