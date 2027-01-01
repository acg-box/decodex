//! Native catalog reads are explicit. Selecting a preview never starts a turn.
mod page;

use std::{collections::HashSet, rc::Rc, time::Duration};

use nsh_core::prelude::{
	self, AnyElement, Element, FluentBuilder, FontWeight, IntoElement, Owner, ParentElement,
	SharedString, Signal, Stored, Styled, View,
};

use crate::{
	Client, Section, composer, overlay, settings,
	sidebar::{self, Chat, actions, model, search},
	timeline, work,
};
use decodex_protocol::{
	AgentActionDto, AgentAnswerPair, AgentClient, AgentSnapshotDto, AgentSnapshotResult,
	AgentTimelineContent, AgentTimelineResult, EntityId, WireText, work::ThreadRegistration,
};

pub(super) type Archived = (Chat, Rc<AgentSnapshotDto>);

type Selection = Signal<Option<Browser>>;

#[derive(Clone, Eq, PartialEq)]
pub(super) enum Origin {
	Native,
	Agent(String),
	Archive,
}

#[derive(Clone, Eq, PartialEq)]
pub(super) enum Browser {
	List(Origin),
	SearchTitles(String),
	Project,
	Reference,
	Preview(Origin, String),
	Assign(Chat),
}

#[derive(Clone, Debug, PartialEq)]
enum Excerpt {
	Plain(String),
	Reply(String),
	Answers(Vec<AgentAnswerPair>),
}

#[derive(Clone, Copy)]
struct Catalog {
	client: Client,
	archived: bool,
	rows: Signal<Vec<Chat>>,
	saved: Stored<Option<Rc<AgentSnapshotDto>>>,
	next: Signal<Option<String>>,
	loading: Signal<bool>,
	error: Signal<Option<String>>,
	search: Signal<String>,
	request: Stored<u64>,
}
impl Catalog {
	fn new(client: Client, archived: bool) -> Self {
		Self {
			client,
			archived,
			rows: prelude::signal(Vec::new()),
			saved: prelude::stored(None),
			next: prelude::signal(None),
			loading: prelude::signal(false),
			error: prelude::signal(None),
			search: prelude::signal(String::new()),
			request: prelude::stored(0),
		}
	}

	fn fetch(self, more: bool) {
		if more && self.loading.get_untracked() {
			return;
		}

		let Some(profile) = self.client.profile.get() else { return };
		let request = self.request.get().wrapping_add(1);

		self.request.replace(request);

		let query = self.search.get_untracked();
		let cursor = if more { self.next.get_untracked() } else { None };

		self.loading.set(true);
		self.error.set(None);

		if !more {
			self.rows.set(Vec::new());
			self.next.set(None);
		}

		prelude::spawn(async move {
			if !more && !query.is_empty() {
				prelude::timer(Duration::from_millis(180)).await;

				if request != self.request.get() {
					return;
				}
			}

			let archived = self.archived;
			let filter = (!query.is_empty()).then(|| query.clone());
			let result = crate::background(async move {
				let service = AgentClient::new(profile);

				if archived {
					let Ok(AgentSnapshotResult::Available(snapshot)) =
						service.archive_catalog().await
					else {
						return None;
					};

					if snapshot.connection_initializing {
						return None;
					}

					let chats = Self::archived_chats(&snapshot);

					Some((chats, None, Some(snapshot)))
				} else {
					let page = service.native_threads(cursor, filter).await.ok()??;
					let chats = page
						.threads
						.iter()
						.map(|candidate| {
							let mut chat = Chat::native(candidate);

							chat.project =
								candidate.project.as_ref().map(|project| project.name.clone());

							chat
						})
						.collect();

					Some((chats, page.next_cursor, None))
				}
			})
			.await;

			if request != self.request.get() {
				return;
			}

			self.loading.set(false);

			if let Ok(Some((rows, cursor, data))) = result {
				self.saved.replace(data.map(Rc::from));
				self.next.set(cursor);

				self.rows.update(|saved| {
					let mut seen: HashSet<_> = saved.iter().map(|row| row.id.clone()).collect();

					saved.extend(rows.into_iter().filter(|row| seen.insert(row.id.clone())));
				});
			} else {
				self.error.set(Some("The conversation list could not be loaded.".into()));
			}
		});
	}

	fn archived_chats(snapshot: &AgentSnapshotDto) -> Vec<Chat> {
		let mut chats: Vec<_> = snapshot
			.work_items
			.iter()
			.filter(|item| snapshot.archived_work_ids.contains(&item.id))
			.map(|item| {
				let mut chat = Chat::saved(snapshot, item, None);

				chat.project = snapshot
					.projects
					.iter()
					.find(|p| p.agent_ids.contains(&item.id))
					.map(|p| p.name.clone());
				chat.assignment = snapshot.side_chat_sources.get(&item.id).map(|source| {
					snapshot.work_items.iter().find(|w| &w.id == source).map_or_else(
						|| "Source conversation unavailable".into(),
						|w| format!("From {}", Chat::saved(snapshot, w, None).title),
					)
				});

				chat
			})
			.collect();

		Chat::sort(&mut chats, false);

		chats
	}
}

pub(super) fn browser(client: Client, selection: Selection) -> AnyElement {
	let source = super::source(client);
	let initial = prelude::stored(None);
	let owner = Owner::current();

	prelude::dynamic(move || {
		let Some(choice) = selection.get() else {
			initial.replace(None);

			return None;
		};
		let present = source.get();
		let before = initial.with(|s| s.get_or_insert_with(|| present.clone()).clone());
		let close = move || selection.set(None);

		if matches!(choice, Browser::Preview(..) | Browser::List(..) | Browser::SearchTitles(_)) {
			overlay::dismiss_on_window_blur(move || {
				if !client.browser.adoption_sheet.get_untracked() {
					close();
				}
			});
		}
		if present.is_none() || before != present {
			return Some(search::sheet(
				"Conversations",
				sidebar::label("Reconnect and reopen this list.", settings::muted()),
				close,
			));
		}

		Some(match choice {
			Browser::List(origin) => page::listing(client, selection, origin, None, None),
			Browser::SearchTitles(query) =>
				page::listing(client, selection, Origin::Native, None, Some(query)),
			Browser::Project => projects(client, selection, owner),
			Browser::Reference => composer::references(client, close).into_element(),
			Browser::Preview(origin, id) =>
				page::listing(client, selection, origin, Some(id), None),
			Browser::Assign(chat) => assign(client, selection, chat),
		})
	})
}

pub(super) fn searchable_archive(client: Client) -> Signal<Vec<Chat>> {
	let catalog = Catalog::new(client, true);
	let source = super::source(client);

	prelude::effect(move || {
		if source.get().is_some() {
			catalog.fetch(false);
		} else {
			catalog.request.with(|request| *request = request.wrapping_add(1));

			catalog.rows.set(Vec::new());
		}
	});

	catalog.rows
}

pub(super) fn read(client: Client, chat: Chat, data: Rc<AgentSnapshotDto>) -> View {
	let source = super::source(client);
	let requested = source.get_untracked();

	prelude::effect(move || {
		if source.get() != requested || client.surface.get() != Section::Chat {
			client.browser.dismiss_archive();
		}
	});

	let done = move || {
		client.browser.dismiss_archive();
	};
	let confirm = prelude::signal(false);
	let notice = prelude::computed(move || {
		if confirm.get() {
			"Delete this conversation and any subagents permanently?"
		} else {
			"Unarchive to reply."
		}
	});
	let restore = page::restore(&chat);
	let delete = page::delete(&chat);
	let buttons = prelude::view()
		.flex_row()
		.items_center()
		.gap(prelude::px(4.))
		.when_some(restore, |row, op| {
			row.child(actions::button("Unarchive", "unarchive", settings::muted(), move || {
				client.action(op.clone());

				done();
			}))
		})
		.when_some(delete, |row, op| {
			row.child(prelude::dynamic(move || {
				let op = op.clone();

				if confirm.get() {
					prelude::view()
						.flex_row()
						.child(settings::action("Cancel", move || confirm.set(false)))
						.child(settings::action("Delete", move || {
							client.action(op.clone());

							done();
						}))
				} else {
					actions::button("Delete conversation", "trash", settings::muted(), move || {
						confirm.set(true)
					})
				}
			}))
		});
	let title = prelude::view()
		.flex_row()
		.items_center()
		.gap(prelude::px(8.))
		.h(prelude::px(40.))
		.px(prelude::px(16.))
		.flex_none()
		.child(actions::button("Back to chat", "chevron-left", settings::muted(), done))
		.child(sidebar::label(chat.title, settings::ink()).font_weight(FontWeight::MEDIUM).flex_1())
		.child(actions::button("View archive", "archive", settings::muted(), move || {
			super::archive(client)
		}));
	let footer = composer::input_surface()
		.w_full()
		.max_w(prelude::px(880.))
		.min_h(prelude::px(56.))
		.px(prelude::px(14.))
		.py(prelude::px(8.))
		.flex_row()
		.items_center()
		.gap(prelude::px(8.))
		.child(crate::icon("archive", 14., settings::muted))
		.child(
			prelude::view()
				.flex_1()
				.min_w_0()
				.child(sidebar::label("Archived", settings::ink()))
				.child(
					prelude::text(move || notice.get())
						.text_size(prelude::px(11.5))
						.text_color(|| prelude::rgb(settings::muted())),
				),
		)
		.child(buttons);
	let transcript = match chat.thread {
		Some(thread) => timeline::archived(client, data, chat.id, thread),
		None => prelude::view()
			.flex_1()
			.items_center()
			.justify_center()
			.child(sidebar::caption("There is no saved thread to display.")),
	};

	prelude::view().flex_1().min_h_0().min_w_0().child(title).child(transcript).child(
		prelude::view()
			.items_center()
			.flex_none()
			.px(prelude::px(16.))
			.pt(prelude::px(8.))
			.pb(prelude::px(20.))
			.child(footer),
	)
}

fn projects(client: Client, selection: Selection, owner: Owner) -> AnyElement {
	let close = move || selection.set(None);
	let list = search::chooser("Search projects…", close)
		.items(move || {
			let mut items: Vec<_> = client
				.snapshot
				.get()
				.iter()
				.flat_map(|s| &s.projects)
				.map(|p| {
					search::entry(format!("project:{}", p.id), p.name.clone(), p.directory.clone())
				})
				.collect();

			items.push(search::entry("new", "New project", "Choose a project folder"));

			items
		})
		.on_select(move |id: &SharedString| {
			owner.run(|| {
				close();

				if let Some(project) = id.strip_prefix("project:") {
					client.new_chat(Some(project.to_owned()));
				} else if id == "new" {
					work::add_project(client);
				}
			});
		});

	search::sheet("New chat in project", list, close)
}

fn archive_excerpt(client: Client, chat: &Chat) -> AnyElement {
	let (Some(profile), Ok(work), Some(thread)) = (
		client.profile.get(),
		EntityId::new(&chat.id),
		chat.thread.as_ref().and_then(|t| EntityId::new(t).ok()),
	) else {
		return sidebar::caption("No saved message is available.").into_element();
	};
	let excerpt = prelude::signal(Excerpt::Plain("Loading preview…".into()));

	prelude::spawn(async move {
		let result = crate::background(async move {
			let reply = AgentClient::new(profile)
				.timeline(work.clone(), thread.clone(), None)
				.await
				.ok()?;

			match reply {
				AgentTimelineResult::Available { work_id, page, .. }
					if work_id == work && page.thread_id == thread.as_str() =>
					Some(message_excerpt(page.entries.into_iter().map(|entry| entry.content))),
				AgentTimelineResult::Saved { work_id, thread_id, items, .. }
				| AgentTimelineResult::Summary { work_id, thread_id, items, .. }
					if work_id == work && thread_id == thread.as_str() =>
					Some(message_excerpt(items.into_iter())),
				_ => None,
			}
		})
		.await;

		excerpt.set(match result {
			Ok(Some(Some(message))) => message,
			Ok(Some(None)) => Excerpt::Plain("There are no messages to preview.".into()),
			_ => Excerpt::Plain(
				"The preview could not be loaded. Reopen this conversation to try again.".into(),
			),
		});
	});

	prelude::dynamic(move || match excerpt.get() {
		Excerpt::Reply(message) => timeline::saved_response(client, message),
		Excerpt::Answers(answers) => timeline::answer_pairs(&answers, None).into_element(),
		Excerpt::Plain(message) => prelude::text(message)
			.font_family(crate::settings::font_family)
			.text_size(prelude::px(12.5))
			.line_height(prelude::px(19.))
			.selectable(true)
			.text_color(|| prelude::rgb(settings::ink()))
			.into_element(),
	})
	.into_element()
}

fn message_excerpt(
	items: impl DoubleEndedIterator<Item = AgentTimelineContent>,
) -> Option<Excerpt> {
	let (text, reply, answers) = items.rev().find_map(|item| match item {
		AgentTimelineContent::Item { kind, text, phase, answers, .. }
			if matches!(kind.as_str(), "userMessage" | "agentMessage")
				&& phase.as_deref() != Some("commentary")
				&& !text.trim().is_empty() =>
			Some((text, kind == "agentMessage", answers)),
		AgentTimelineContent::Speech { text, .. } if !text.trim().is_empty() =>
			Some((text, false, Vec::new())),
		_ => None,
	})?;

	if !answers.is_empty() && text.chars().count() <= 1_600 {
		return Some(Excerpt::Answers(answers));
	}

	let mut chars = text.trim().chars();
	let mut excerpt: String = chars.by_ref().take(1_600).collect();

	if chars.next().is_some() {
		// A cut link would expose its raw address and may point to a different chat.
		if reply
			&& let Some(start) = excerpt.rfind("](")
			&& !excerpt[start..].contains(')')
		{
			excerpt.truncate(start);

			if let Some(open) = excerpt.rfind('[') {
				excerpt.remove(open);
			}
		}

		excerpt.push('…')
	}

	Some(if reply { Excerpt::Reply(excerpt) } else { Excerpt::Plain(excerpt) })
}

fn agent_name(client: Client, id: &str) -> Option<String> {
	client.snapshot.with(|s| {
		let s = s.as_ref()?;

		if s.archived_work_ids.contains(id) {
			return None;
		}

		s.agents.iter().find(|agent| agent.id == id).map(|agent| agent.name.clone())
	})
}

fn confirm_adoption(client: Client, selection: Selection, chat: &Chat, agent: Option<String>) {
	let Ok(thread_id) = EntityId::new(&chat.id) else { return };
	let (title, description, action, relation) = if let Some(agent_id) = agent {
		let Some(name) = agent_name(client, &agent_id) else {
			selection.set(None);
			client.error("This agent is no longer available.".into());

			return;
		};

		(
			format!("Assign “{}” to {name}?", chat.title),
			"This agent will permanently manage the conversation.",
			"Assign to agent",
			ThreadRegistration::Assign { agent_id },
		)
	} else {
		(
			format!("Add “{}” to Chats?", chat.title),
			"This permanently adds the conversation to Chats and keeps its history and folder.",
			"Add to Chats",
			ThreadRegistration::Promote {},
		)
	};
	let expected = selection.get_untracked();

	// The native sheet temporarily becomes the key window. Preserve this
	// list and its filter until the user confirms an actual transfer.
	client.browser.adoption_sheet.set(true);

	let answer = nsh_base::alert_dialog()
		.title(title)
		.description(description)
		.cancel("cancel", "Cancel")
		.action("confirm", action)
		.show();

	prelude::spawn(async move {
		let choice = answer.await;

		client.browser.adoption_sheet.set(false);

		if !choice.is_ok_and(|r| r.action.as_deref() == Some("confirm"))
			|| selection.get_untracked() != expected
		{
			return;
		}

		let available = client.connected.get_untracked()
			&& client.snapshot.with_untracked(|snapshot| {
				snapshot
					.as_ref()
					.is_some_and(|s| model::can_register(s, thread_id.as_str(), &relation))
			});

		if available {
			client.action(AgentActionDto::RegisterNativeThread { thread_id, relation });
		} else {
			client.error(
				"The conversation or agent changed. Reopen Codex conversations and try again."
					.into(),
			);
		}

		selection.set(None);
	});
}

fn assign(client: Client, selection: Selection, chat: Chat) -> AnyElement {
	let close = move || selection.set(None);
	let list = search::chooser("Search agents…", close)
		.items(move || {
			let mut items = Vec::new();

			if let Some(s) = client.snapshot.get() {
				for agent in s.agents.iter().filter(|a| !s.archived_work_ids.contains(&a.id)) {
					items.push(search::entry(
						agent.id.clone(),
						agent.name.clone(),
						"Permanent owner",
					));
				}
			}

			items
		})
		.on_select(move |id: &SharedString| {
			confirm_adoption(client, selection, &chat, Some(id.to_string()))
		});

	search::sheet("Assign to an agent", list, close)
}

#[cfg(test)]
mod tests {
	use crate::sidebar::catalog::{self, AgentTimelineContent};

	fn item(kind: &str, phase: Option<&str>, text: &str) -> AgentTimelineContent {
		AgentTimelineContent::Item {
			answers: vec![],
			collaboration: None,
			turn_id: "turn".into(),
			item_id: "message".into(),
			kind: kind.into(),
			phase: phase.map(str::to_owned),
			text: text.into(),
			truncated: false,
			activity: None,
			attachments: vec![],
		}
	}

	#[test]
	fn archive_shows_the_last_public_message() {
		let items = [
			item("userMessage", None, "Draft"),
			item("agentMessage", Some("final_answer"), "  Done. "),
			item("agentMessage", Some("commentary"), "Checking"),
			item("commandExecution", None, "output"),
			item("agentMessage", None, " "),
		];

		assert_eq!(
			catalog::message_excerpt(items.into_iter()),
			Some(super::Excerpt::Reply("Done.".into()))
		);
	}

	#[test]
	fn archived_replies_keep_source_links_but_user_text_stays_literal() {
		let link = "集合点：[松门六号](codex://threads/tour)";
		let excerpt =
			|kind: &str, text: &str| catalog::message_excerpt([item(kind, None, text)].into_iter());

		assert_eq!(excerpt("agentMessage", link), Some(super::Excerpt::Reply(link.into())));
		assert_eq!(excerpt("userMessage", link), Some(super::Excerpt::Plain(link.into())));

		let prefix = "林".repeat(1_585);

		assert_eq!(
			excerpt("agentMessage", &format!("{prefix}{link}")),
			Some(super::Excerpt::Reply(format!("{prefix}集合点：松门六号…")))
		);
	}

	#[test]
	fn archive_bounds_committed_speech_at_a_character_boundary() {
		let item = AgentTimelineContent::Speech {
			item_id: "speech".into(),
			session_id: "session".into(),
			role: "user".into(),
			text: "林".repeat(1_601),
			truncated: false,
		};

		assert_eq!(
			catalog::message_excerpt([item].into_iter()),
			Some(super::Excerpt::Plain("林".repeat(1_600) + "…"))
		);
	}
}
