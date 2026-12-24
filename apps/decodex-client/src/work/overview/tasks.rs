//! Show the execution facts already used by the composer. Agent task
//! dependencies have a different meaning from the inputs of saved Work.
use super::{Client, Inspection, WorkScope, inspector::row};
use crate::{
	islands::{
		Roster,
		progress::{self, Group},
	},
	settings,
	work::{
		action, actions, body, graph, group, heading, note, open_child, relations::data::reviews,
	},
};
use decodex_protocol::{AgentSnapshotDto, AgentWorkItemDto as Item, NativeAgentDto};
use nsh_core::prelude::{
	Element, FluentBuilder, ParentElement, Styled, View, global, px, use_context, view,
};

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
		Some((group, "Not running")) if reply(item).is_some() =>
			("Reply received".into(), tint(group)),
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
	let state = if state == "Not running" && latest.is_some() { "Reply received" } else { state };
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
		v.child(actions().child(action("Open conversation", move || client.open(id.clone()))))
	})
}

pub(super) fn entries(
	client: Client,
	snapshot: &AgentSnapshotDto,
	scope: &WorkScope,
) -> Option<View> {
	let current = client.selected.get().unwrap_or_default();
	let roster = use_context::<Roster>().and_then(|r| r.0.get()).filter(|c| c.owner == current);
	let children = roster.as_ref().map_or(&[][..], |c| c.agents.as_slice());
	let visible = tasks(snapshot, &current, scope, children);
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
