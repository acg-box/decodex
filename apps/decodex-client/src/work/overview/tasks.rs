//! Show the execution facts already used by the composer. Agent task
//! dependencies have a different meaning from the inputs of saved Work.
use super::{Client, Inspection, WorkScope, inspector::row};
use crate::{
	Section,
	attention::{self, Prompt},
	islands::{
		Roster,
		progress::{self, Group},
	},
	settings,
	work::{
		action, actions, body, graph, group, heading, note, open_child, relations::data::reviews,
	},
};
use decodex_protocol::{
	AgentClient, AgentExchangesResult, AgentSnapshotDto, AgentWorkItemDto as Item, NativeAgentDto,
};
use nsh_core::prelude::{
	Element, FluentBuilder, Memo, ParentElement, Styled, View, computed, global, px, resource,
	use_context, view,
};
use std::collections::HashMap;

fn related<'a>(snapshot: &'a AgentSnapshotDto, id: &str, downstream: bool) -> Vec<&'a Item> {
	snapshot
		.dependencies
		.iter()
		.filter_map(|edge| {
			let (from, to) = if downstream {
				(&edge.depends_on_id, &edge.work_item_id)
			} else {
				(&edge.work_item_id, &edge.depends_on_id)
			};
			if from != id || snapshot.archived_work_ids.contains(to) {
				return None;
			}
			snapshot.work_items.iter().find(|w| &w.id == to)
		})
		.collect()
}

pub(super) fn label(snapshot: &AgentSnapshotDto, item: &Item) -> String {
	if snapshot.agents.iter().any(|a| a.id == item.id) {
		crate::work::owner_label(snapshot, &item.id)
	} else {
		crate::work::title(snapshot, item).into()
	}
}

pub(super) fn detail(snapshot: &AgentSnapshotDto, item: &Item, status: &str) -> String {
	if status == "Waiting on work" {
		let names = related(snapshot, &item.id, false)
			.into_iter()
			.filter(|w| !graph::ready(w.dispatch_state, w.status))
			.map(|w| label(snapshot, w))
			.collect::<Vec<_>>();
		if !names.is_empty() {
			return format!("Waiting for {}", names.join(", "));
		}
		return "Waiting for an unavailable task".into();
	}
	status.into()
}

fn inspect(id: String) {
	global::<Inspection>().set(Inspection::Actor { key: id.clone(), work: id, native: None });
}

fn tint(group: Group) -> u32 {
	let colors = settings::palette();
	match group {
		Group::Attention => colors.amber,
		Group::Active => colors.blue,
		Group::Waiting => colors.text_muted,
	}
}

fn reply(item: &Item) -> Option<String> {
	let thread = item.codex_thread_id.as_ref()?;
	use_context::<crate::islands::Observations>()?
		.0
		.with(|observed| observed.get(thread)?.reply().map(str::to_owned))
}

fn review(item: &Item, status: &str) -> Option<reviews::OwnerReview> {
	matches!(status, "Running" | "Starting").then(|| reviews::owner_review(item))?
}

fn task(snapshot: &AgentSnapshotDto, item: &Item) -> View {
	let id = item.id.clone();
	let (status, color) = match progress::task_state(snapshot, item) {
		Some((group, label)) =>
			(detail(snapshot, item, review(item, label).map_or(label, |r| r.status)), tint(group)),
		None if graph::ready(item.dispatch_state, item.status) =>
			("Resolved".into(), settings::palette().status_success),
		None => ("Not running".into(), settings::muted()),
	};
	row(&label(snapshot, item), &status, color, move || inspect(id.clone()))
}

pub(in crate::work) fn relationships(client: Client, s: &AgentSnapshotDto, item: &Item) -> View {
	let id = item.id.clone();
	let assignment = item.codex_thread_id.as_ref().and_then(|t| s.assignment_previews.get(t));
	let state = progress::task_state(s, item).map(|(_, status)| status).unwrap_or_else(|| {
		if graph::ready(item.dispatch_state, item.status) { "Resolved" } else { "Not running" }
	});
	let latest = reply(item);
	let review = review(item, state);
	let state = review.as_ref().map_or(state, |r| r.status);
	let mut panel = view()
		.gap(px(5.))
		.when_some(assignment, |v, title| v.child(body(title).selectable(true)))
		.when(state != "Waiting on work", |v| v.child(note(state)))
		.when_some(latest, |v, text| {
			v.child(
				group()
					.child(heading("Latest reply"))
					.child(body(text).number_of_lines(4).selectable(true)),
			)
		});
	if let Some(review) = review {
		for (child, name) in review.waiting_on {
			let owner = id.clone();
			let slot = s.agent_slots.get(&child.display_slot_key(&id));
			let label = slot.map_or_else(|| name.clone(), |n| format!("A{n} {name}"));
			panel = panel.child(row(&label, "", settings::palette().blue, move || {
				open_child(owner.clone(), child.clone())
			}));
		}
	}
	for (label, downstream, done) in [
		("Waiting for", false, false),
		("Satisfied dependencies", false, true),
		("Needed by", true, false),
	] {
		let mut related = related(s, &id, downstream)
			.into_iter()
			.filter(|w| downstream || graph::ready(w.dispatch_state, w.status) == done)
			.peekable();
		if related.peek().is_some() {
			panel =
				panel.child(group().child(heading(label)).children(related.map(|w| task(s, w))));
		} else if !downstream && !done && state == "Waiting on work" {
			panel = panel.child(note(detail(s, item, state)));
		}
	}
	panel.when(client.selected.get().as_ref() != Some(&id), |v| {
		v.child(actions().child(action("Open conversation", move || {
			crate::workspace::reveal_request(client, id.clone())
		})))
	})
}

// Apply membership before counting or creating controls. A stale selected chat
// must not make its way into a different project's Work list.
#[derive(Clone, Default, PartialEq)]
pub(in crate::work) struct Pending {
	pub prompts: Vec<Prompt>,
	pub total: usize,
}

pub(in crate::work) fn pending(client: Client, scope: &WorkScope) -> Pending {
	let Some(snapshot) =
		client.snapshot.get().filter(|s| !s.connection_initializing && client.connected.get())
	else {
		return Pending::default();
	};
	let current = (client.surface.get() == Section::Chat).then(|| client.selected.get()).flatten();
	let mut prompts = attention::prompts(client, &snapshot);
	let total = attention::pending_count(&prompts, &snapshot);
	prompts.retain(|p| {
		matches!(scope, WorkScope::All) || &p.scope == scope || Some(&p.chat) == current.as_ref()
	});
	Pending { prompts, total }
}

// Fetch the existing public excerpts only when a visible surface has native
// questions. Never use a reply, an expired prompt or a similarly named chat.
pub(super) fn question_titles(
	client: Client,
	pending: Memo<Pending>,
) -> Memo<HashMap<String, String>> {
	let session = super::source(client);
	let key = computed(move || {
		let ids = pending.with(|p| {
			p.prompts
				.iter()
				.filter(|prompt| prompt.kind == attention::Request::Question)
				.map(|prompt| prompt.key.clone())
				.collect::<Vec<_>>()
		});
		if ids.is_empty() || !client.visible.get() {
			return None;
		}
		let (profile, source) = session.get()?;
		Some((profile, source?, ids))
	});
	let titles = resource(
		move || key.get(),
		|origin, _| async move {
			let (profile, expected, ids) = origin.clone();
			let result = crate::background(async move {
				let AgentExchangesResult::Available { source, questions, .. } =
					AgentClient::new(profile).exchanges(None).await.ok()?
				else {
					return None;
				};
				if source != expected {
					return None;
				}
				Some(
					questions
						.into_iter()
						.filter(|q| q.pending)
						.filter_map(|q| {
							let id =
								attention::question_key(&q.work_id, &q.thread_id, &q.question.id);
							(ids.contains(&id) && !q.question.title.trim().is_empty())
								.then_some((id, q.question.title))
						})
						.collect::<HashMap<_, _>>(),
				)
			})
			.await
			.ok()
			.flatten()
			.ok_or(())?;
			Ok::<_, ()>((origin, result))
		},
	);
	computed(move || {
		let Some(current) = key.get() else { return HashMap::new() };
		titles.with(|value| {
			value
				.filter(|(origin, _)| origin == &current)
				.map(|(_, names)| names.clone())
				.unwrap_or_default()
		})
	})
}

pub(super) fn activity(client: Client, scope: &WorkScope, prompts: &[Prompt]) -> Option<View> {
	if client.surface.get() != Section::Chat || !client.connected.get() {
		return None;
	}
	let data = client.snapshot.get().filter(|s| !s.connection_initializing)?;
	let snapshot = data.as_ref();
	let current = client.selected.get().unwrap_or_default();
	let roster = use_context::<Roster>().and_then(|r| r.0.get()).filter(|c| c.owner == current);
	let children = roster.as_ref().map_or(&[][..], |c| c.agents.as_slice());
	let mut visible = tasks(snapshot, &current, scope, children);
	visible.retain(|entry| entry.native || !prompts.iter().any(|p| p.chat == entry.id));
	if visible.is_empty() {
		return None;
	}
	let mut section = view().gap(px(2.)).child(heading("Agent activity"));
	for entry in visible {
		if entry.native {
			let Some(agent) = children.iter().find(|a| a.thread_id == entry.id).cloned() else {
				continue;
			};
			let owner = current.clone();
			section =
				section.child(row(&entry.title, entry.status, tint(entry.group), move || {
					open_child(owner.clone(), agent.clone())
				}));
		} else if let Some(w) = snapshot.work_items.iter().find(|w| w.id == entry.id) {
			section = section.child(task(snapshot, w));
		}
	}
	Some(section)
}

/// Live conversations and durable assignments have different identities. A
/// chat can work on another outcome while an earlier assignment is still open.
pub(in crate::work) fn active_chats(
	snapshot: &AgentSnapshotDto,
	scope: &WorkScope,
	prompts: &[Prompt],
) -> Vec<progress::Row> {
	if snapshot.connection_initializing {
		return Vec::new();
	}
	// The selected chat can belong to another project. Do not include it or its
	// roster unconditionally, as the conversation inspector does.
	let mut rows = tasks(snapshot, "", scope, &[]);
	rows.retain_mut(|row| {
		if row.group != Group::Active
			|| prompts.iter().any(|p| p.chat == row.id && !p.kind.optional())
		{
			return false;
		}
		let Some(chat) = snapshot.work_items.iter().find(|w| w.id == row.id) else {
			return false;
		};
		row.title = label(snapshot, chat);
		true
	});
	rows
}

pub(super) fn tasks(
	snapshot: &AgentSnapshotDto,
	current: &str,
	scope: &WorkScope,
	children: &[NativeAgentDto],
) -> Vec<progress::Row> {
	let project = match scope {
		WorkScope::Project(id) => snapshot.projects.iter().find(|p| p.id == *id),
		_ => None,
	};
	let included = |id: &str| {
		id == current
			|| match scope {
				WorkScope::All => true,
				WorkScope::Project(_) => project.is_some_and(|p| {
					p.lead_agent_id.as_deref() == Some(id) || p.agent_ids.iter().any(|a| a == id)
				}),
				WorkScope::Owner(owner) => owner == id,
				WorkScope::Plan(_) => false,
			}
	};
	let managed = snapshot
		.agents
		.iter()
		.filter(|a| included(&a.id) && !snapshot.archived_work_ids.contains(&a.id))
		.flat_map(|a| &a.managed_conversation_ids)
		.collect::<std::collections::HashSet<_>>();
	progress::rows_from(snapshot, children, |item| included(&item.id) || managed.contains(&item.id))
}
