//! Native catalog reads are explicit. Selecting a preview never starts a turn.
use std::time::Duration;

use crate::motion::scroll;
use decodex_protocol::{
	AgentActionDto as Action, AgentClient, AgentSnapshotResult, AgentTimelineContent,
	AgentTimelineResult, EntityId, WireText, work::ThreadRegistration,
};
use nsh_core::prelude::{
	AnyElement, FontWeight, IntoElement, Owner, ParentElement, SharedString, Signal, Stored,
	Styled, View, dynamic, effect, px, rgb, signal, spawn, stored, text, timer, view,
};

use super::{
	Chat,
	actions::confirm,
	caption, ink, label, muted, row,
	search::{chooser, entry, sheet},
};
use crate::Client;

#[derive(Clone, Eq, PartialEq)]
pub(super) enum Origin {
	Native,
	Agent(String),
	Archive,
}

#[derive(Clone, Eq, PartialEq)]
pub(super) enum Browser {
	List(Origin),
	Project,
	Preview(Origin, Chat),
	Assign(Chat),
}

type Selection = Signal<Option<Browser>>;

pub(super) fn browser(client: Client, selection: Selection) -> AnyElement {
	let source = super::source(client);
	let initial = stored(None);
	let owner = Owner::current();
	dynamic(move || {
		let Some(choice) = selection.get() else {
			initial.replace(None);
			return None;
		};
		let present = source.get();
		let before = initial.with(|s| s.get_or_insert_with(|| present.clone()).clone());
		let close = move || selection.set(None);
		if present.is_none() || before != present {
			return Some(sheet(
				"Conversations",
				label("Reconnect and reopen this list.", muted()),
				close,
			));
		}
		Some(match choice {
			Browser::List(origin) => listing(client, selection, origin),
			Browser::Project => projects(client, selection, owner),
			Browser::Preview(origin, chat) => preview(client, selection, chat, origin),
			Browser::Assign(chat) => assign(client, selection, chat),
		})
	})
}

fn projects(client: Client, selection: Selection, owner: Owner) -> AnyElement {
	let close = move || selection.set(None);
	let list = chooser("Search projects…", close)
		.items(move || {
			let mut items: Vec<_> = client
				.snapshot
				.get()
				.iter()
				.flat_map(|s| &s.projects)
				.map(|p| entry(format!("project:{}", p.id), p.name.clone(), p.directory.clone()))
				.collect();
			items.push(entry("new", "New project", "Choose a project folder"));
			items
		})
		.on_select(move |id: &SharedString| {
			owner.run(|| {
				close();
				if let Some(project) = id.strip_prefix("project:") {
					client.new_chat(Some(project.to_owned()));
				} else if id == "new" {
					crate::work::add_project(client);
				}
			});
		});
	sheet("New chat in project", list, close)
}

#[derive(Clone, Copy)]
struct Catalog {
	client: Client,
	archived: bool,
	rows: Signal<Vec<Chat>>,
	next: Signal<Option<String>>,
	loading: Signal<bool>,
	error: Signal<Option<String>>,
	search: Signal<String>,
	request: Stored<u64>,
}

pub(super) fn searchable_archive(client: Client) -> Signal<Vec<Chat>> {
	let catalog = Catalog::new(client, true);
	let source = super::source(client);
	effect(move || {
		if source.get().is_some() {
			catalog.fetch(false);
		} else {
			catalog.request.with(|request| *request = request.wrapping_add(1));
			catalog.rows.set(Vec::new());
		}
	});
	catalog.rows
}

impl Catalog {
	fn new(client: Client, archived: bool) -> Self {
		Self {
			client,
			archived,
			rows: signal(Vec::new()),
			next: signal(None),
			loading: signal(false),
			error: signal(None),
			search: signal(String::new()),
			request: stored(0),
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
		spawn(async move {
			if !more && !query.is_empty() {
				timer(Duration::from_millis(180)).await;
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
					let mut chats: Vec<_> = snapshot
						.work_items
						.iter()
						.filter(|item| snapshot.archived_work_ids.contains(&item.id))
						.map(|item| Chat::saved(&snapshot, item, None))
						.collect();
					Chat::sort(&mut chats, false);
					Some((chats, None))
				} else {
					let page = service.native_threads(cursor, filter).await.ok()??;
					let chats = page.threads.iter().map(Chat::native).collect();
					Some((chats, page.next_cursor))
				}
			})
			.await;
			if request != self.request.get() {
				return;
			}
			self.loading.set(false);
			if let Ok(Some((rows, cursor))) = result {
				self.next.set(cursor);
				self.rows.update(|saved| {
					let mut seen: std::collections::HashSet<_> =
						saved.iter().map(|row| row.id.clone()).collect();
					saved.extend(rows.into_iter().filter(|row| seen.insert(row.id.clone())));
				});
			} else {
				self.error.set(Some("The conversation list could not be loaded.".into()));
			}
		});
	}
}

fn listing(client: Client, selection: Selection, origin: Origin) -> AnyElement {
	let archived = origin == Origin::Archive;
	let target = match &origin {
		Origin::Agent(id) => Some(id.clone()),
		_ => None,
	};
	let catalog = Catalog::new(client, archived);
	catalog.fetch(false);
	let close = move || selection.set(None);
	let title = if archived { "Archived" } else { "Codex conversations" };
	let list = chooser("Search conversations…", close)
		.filterable(archived)
		.on_query_change(move |query: &SharedString| {
			if !archived && query.as_ref() != catalog.search.get_untracked() {
				catalog.search.set(query.to_string());
				catalog.fetch(false);
			}
		})
		.items(move || {
			let mut entries: Vec<_> = catalog.rows.with(|rows| {
				rows.iter()
					.map(|chat| {
						entry(
							format!("chat:{}", chat.id),
							chat.title.clone(),
							chat.assignment.clone().unwrap_or_else(|| title.into()),
						)
					})
					.collect()
			});
			if let Some(error) = catalog.error.get() {
				entries.push(entry("retry", "Try again", error));
			} else if catalog.loading.get() {
				entries.push(entry("busy", "Loading…", title).disabled(true));
			} else if catalog.next.get().is_some() {
				entries.push(entry("more", "Load more", title));
			}
			entries
		})
		.on_select(move |id: &SharedString| {
			if id == "more" || id == "retry" {
				catalog.fetch(catalog.next.get_untracked().is_some());
			} else if let Some(id) = id.strip_prefix("chat:")
				&& let Some(chat) =
					catalog.rows.with_untracked(|rows| rows.iter().find(|r| r.id == id).cloned())
			{
				selection.set(Some(Browser::Preview(origin.clone(), chat)));
			}
		});
	if let Some(id) = target {
		let destination = text(move || {
			agent_name(client, &id).map_or_else(
				|| "This agent is no longer available.".to_string(),
				|name| format!("Choose a conversation for {name}."),
			)
		})
		.text_color(rgb(ink()))
		.font_family(crate::settings::font_family)
		.text_size(px(13.))
		.truncate()
		.mx(px(8.));
		sheet(
			"Adopt a conversation",
			view().flex_1().min_h_0().child(destination).child(list),
			close,
		)
	} else {
		sheet(title, list, close)
	}
}

fn archive_excerpt(client: Client, chat: &Chat) -> AnyElement {
	let (Some(profile), Ok(work), Some(thread)) = (
		client.profile.get(),
		EntityId::new(&chat.id),
		chat.thread.as_ref().and_then(|t| EntityId::new(t).ok()),
	) else {
		return caption("No saved message is available.").into_element();
	};
	let excerpt = signal(String::from("Loading preview…"));
	spawn(async move {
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
			Ok(Some(None)) => "There are no messages to preview.".into(),
			_ => "The preview could not be loaded. Reopen this conversation to try again.".into(),
		});
	});
	text(move || excerpt.get())
		.font_family(crate::settings::font_family)
		.text_size(px(13.))
		.text_color(rgb(ink()))
		.into_element()
}

fn message_excerpt(items: impl DoubleEndedIterator<Item = AgentTimelineContent>) -> Option<String> {
	let text = items.rev().find_map(|item| match item {
		AgentTimelineContent::Item { kind, text, phase, .. }
			if matches!(kind.as_str(), "userMessage" | "agentMessage")
				&& phase.as_deref() != Some("commentary")
				&& !text.trim().is_empty() =>
			Some(text),
		AgentTimelineContent::Speech { text, .. } if !text.trim().is_empty() => Some(text),
		_ => None,
	})?;
	let mut chars = text.trim().chars();
	let mut excerpt: String = chars.by_ref().take(1_600).collect();

	if chars.next().is_some() {
		excerpt.push('…')
	}

	Some(excerpt)
}

fn preview(client: Client, selection: Selection, chat: Chat, origin: Origin) -> AnyElement {
	let archived = origin == Origin::Archive;
	let close = move || selection.set(None);
	let title = if archived { "Archived conversation" } else { "Codex conversation" };
	let mut body = view()
		.gap(px(8.))
		.p(px(8.))
		.flex_1()
		.min_h(px(0.))
		.child(
			text(chat.title.clone())
				.font_family(crate::settings::font_family)
				.text_size(px(16.))
				.font_weight(FontWeight::MEDIUM)
				.text_color(rgb(ink())),
		)
		.child(scroll().min_h(px(0.)).flex_1().child(if archived {
			archive_excerpt(client, &chat)
		} else {
			text(chat.assignment.clone().unwrap_or_default())
				.font_family(crate::settings::font_family)
				.text_size(px(13.))
				.text_color(rgb(ink()))
				.into_element()
		}));
	if archived {
		if let Ok(work_id) = EntityId::new(&chat.id)
			&& let Some(thread_id) = chat.thread.as_ref().and_then(|id| WireText::new(id).ok())
		{
			let restore = Action::RestoreArchivedThread {
				work_id: work_id.clone(),
				thread_id: thread_id.clone(),
			};
			let delete = Action::DeleteArchivedThread { work_id, thread_id };
			body = body
				.child(choice("Restore", move || {
					client.action(restore.clone());
					close();
				}))
				.child(choice("Delete permanently", move || {
					let title = format!("Delete “{}”?", chat.title);
					let delete = delete.clone();
					spawn(async move {
						if confirm(
							title,
							"This permanently deletes the conversation and any subagents.",
							"Delete",
						)
						.await
						{
							client.action(delete);
							close();
						}
					});
				}));
		}
	} else if EntityId::new(&chat.id).is_ok() {
		let local = client.snapshot.with(|s| {
			s.as_ref()?
				.work_items
				.iter()
				.find(|w| w.codex_thread_id.as_deref() == Some(&chat.id))
				.map(|w| w.id.clone())
		});
		if let Some(id) = local {
			body = body.child(choice("Open chat", move || {
				client.open(id.clone());
				close();
			}));
		} else if let Origin::Agent(id) = &origin {
			if let Some(name) = agent_name(client, id) {
				let agent = id.clone();
				body = body
					.child(caption(format!("{name} will permanently manage this conversation.")))
					.child(choice("Assign to agent", move || {
						confirm_adoption(client, selection, &chat, Some(agent.clone()));
					}));
			} else {
				body = body.child(caption("This agent is no longer available."));
			}
		} else {
			let promote = chat.clone();
			body = body
				.child(caption(
					"The conversation keeps its history and folder. Ownership is permanent.",
				))
				.child(choice("Add to Chats", move || {
					confirm_adoption(client, selection, &promote, None);
				}))
				.child(choice("Assign to an agent…", move || {
					selection.set(Some(Browser::Assign(chat.clone())))
				}));
		}
	}
	sheet(
		title,
		body.child(choice("Back to conversations", move || {
			selection.set(Some(Browser::List(origin.clone())));
		})),
		close,
	)
}

fn choice(name: &'static str, press: impl Fn() + 'static) -> View {
	row(false, name, press).px(px(8.)).child(label(name, ink()))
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
	let answer = nsh_base::alert_dialog()
		.title(title)
		.description(description)
		.cancel("cancel", "Cancel")
		.action("confirm", action)
		.show();
	spawn(async move {
		if !answer.await.is_ok_and(|r| r.action.as_deref() == Some("confirm"))
			|| selection.get_untracked() != expected
		{
			return;
		}
		let available = client.connected.get_untracked()
			&& client.snapshot.with_untracked(|snapshot| {
				snapshot
					.as_ref()
					.is_some_and(|s| super::model::can_register(s, thread_id.as_str(), &relation))
			});
		if available {
			client.action(Action::RegisterNativeThread { thread_id, relation });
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
	let list = chooser("Search agents…", close)
		.items(move || {
			let mut items = Vec::new();
			if let Some(s) = client.snapshot.get() {
				for agent in s.agents.iter().filter(|a| !s.archived_work_ids.contains(&a.id)) {
					items.push(entry(agent.id.clone(), agent.name.clone(), "Permanent owner"));
				}
			}
			items
		})
		.on_select(move |id: &SharedString| {
			confirm_adoption(client, selection, &chat, Some(id.to_string()))
		});
	sheet("Assign to an agent", list, close)
}

#[cfg(test)]
mod tests {
	use super::*;

	fn item(kind: &str, phase: Option<&str>, text: &str) -> AgentTimelineContent {
		AgentTimelineContent::Item {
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
		assert_eq!(message_excerpt(items.into_iter()).as_deref(), Some("Done."));
	}

	#[test]
	fn archive_bounds_committed_speech_at_a_character_boundary() {
		let item = AgentTimelineContent::Speech {
			item_id: "speech".into(),
			session_id: "session".into(),
			role: "user".into(),
			text: "林".repeat(1601),
			truncated: false,
		};
		assert_eq!(message_excerpt([item].into_iter()), Some("林".repeat(1600) + "…"));
	}
}
