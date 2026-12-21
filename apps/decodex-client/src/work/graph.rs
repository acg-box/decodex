//! Render execution dependencies and native descendants separately from business Work.
use decodex_protocol::{
	AgentClient, AgentDispatchStateDto as Dispatch, AgentSnapshotDto, AgentWorkItemDto,
	AgentWorkStatusDto as Status, ClientProfile, EntityId, NativeAgentDto, NativeAgentsResult,
	WireText,
};
use nsh_core::prelude::{
	Element, FluentBuilder, ParentElement, Resource, Signal, Styled, View, batch, computed,
	dynamic, px, resource, rgb, rgba, signal, view, when,
};

use super::{
	accent, action, actions, body, control, group, heading, muted, note, page, rows, search,
	source, title,
};
use crate::{Client, icon};

pub(super) fn label(dispatch: Dispatch, status: Status, blocked: bool) -> &'static str {
	match dispatch {
		Dispatch::Unknown => "Needs attention",
		Dispatch::Running => "Running",
		Dispatch::Dispatching => "Starting",
		Dispatch::Idle => match status {
			Status::Resolved => "Resolved",
			_ if blocked => "Blocked",
			Status::UserDecision => "Needs you",
			Status::Wait => "Waiting",
			Status::FollowUp => "Follow-up",
			Status::Open => "Open",
		},
	}
}

pub(super) fn ready(dispatch: Dispatch, status: Status) -> bool {
	dispatch == Dispatch::Idle && status == Status::Resolved
}

/// Return the native children of one exact conversation. The flag marks a partial tree.
pub(crate) async fn native_descendants(
	profile: ClientProfile,
	id: EntityId,
) -> Result<(Vec<NativeAgentDto>, bool), ()> {
	let client = AgentClient::new(profile);
	let mut list = Vec::new();
	let mut cursor = None;
	for _ in 0..10 {
		let Ok(NativeAgentsResult::Available { agents, next_cursor }) =
			client.native_agents(id.clone(), None, cursor).await
		else {
			return Err(());
		};
		list.extend(agents);
		let Some(next) = next_cursor else { return Ok((list, false)) };
		cursor = Some(WireText::new(next).map_err(|_| ())?);
	}
	Ok((list, true))
}

pub(super) fn panel(client: Client) -> View {
	let focus = signal(client.selected.get_untracked());
	let query = signal(String::new());
	let session = source(client);
	let target = computed(move || {
		let id = focus.get()?;
		let snapshot = client.snapshot.get()?;
		let chat = snapshot.work_items.iter().find(|w| w.id == id)?;
		Some((EntityId::new(id).ok()?, chat.codex_thread_id.clone()?))
	});
	let native = resource(
		move || Some((session.get()?.0, target.get()?.0)),
		|(profile, id), _| async move {
			crate::background(super::native_descendants(profile, id)).await.map_err(|_| ())?
		},
	);
	page("Agent graph")
		.child(search("Find a conversation", query))
		.child(when(
			move || query.get().trim().is_empty() && client.snapshot.get().is_some(),
			move || super::canvas::dependency_graph(client, focus, None),
		))
		.child(rows(dynamic(move || {
			let Some(snapshot) = client.snapshot.get() else {
				return view().child(note("Connect to see Agent relationships."));
			};
			let search = query.get().trim().to_lowercase();
			let current = focus.get();
			let owner = snapshot.work_items.iter().find(|w| current.as_ref() == Some(&w.id));
			let mut panel = view().gap(px(8.));
			if search.is_empty()
				&& let Some(owner) = owner
			{
				panel = panel
					.child(
						actions()
							.child(action("All Agents", move || focus.set(None)))
							.when(target.get().is_some(), |v| {
								v.child(action("Refresh Subagents", move || native.refetch()))
							}),
					)
					.child(node(client, &snapshot, owner, focus, query, true));
				for child in snapshot.work_items.iter().filter(|w| {
					w.parent_goal_id.as_ref() == Some(&owner.id)
						|| snapshot.side_chat_sources.get(&w.id) == Some(&owner.id)
						|| snapshot
							.agents
							.iter()
							.any(|a| a.id == owner.id && a.managed_conversation_ids.contains(&w.id))
				}) {
					panel = panel.child(
						branch(1).child(node(client, &snapshot, child, focus, query, false)),
					);
				}
				if let Some((owner, root)) = target.get() {
					if session.get().is_none() {
						return panel.child(note("Connect to see Subagents."));
					}
					panel = panel.child(
						group()
							.child(heading("Native Subagents"))
							.child(dynamic(move || native_tree(client, native, &owner, &root))),
					);
				}
				return panel;
			}
			let mut empty = true;
			for item in &snapshot.work_items {
				if snapshot.archived_work_ids.contains(&item.id)
					|| search.is_empty()
						&& (item.parent_goal_id.is_some()
							|| snapshot.side_chat_sources.contains_key(&item.id))
					|| !search.is_empty()
						&& !title(&snapshot, item).to_lowercase().contains(&search)
						&& !item.title.to_lowercase().contains(&search)
				{
					continue;
				}
				empty = false;
				panel = panel.child(node(client, &snapshot, item, focus, query, false));
			}
			panel.when(empty, |v| {
				v.child(note(if search.is_empty() {
					"Start a chat to see its Agent and Subagents."
				} else {
					"No matching conversations."
				}))
			})
		})))
}

fn branch(depth: usize) -> View {
	view()
		.ml(px((depth.min(8) * 12) as f32))
		.pl(px(10.))
		.border_l_1()
		.border_color(rgba(0xe49a7088))
}

fn node(
	client: Client,
	snapshot: &AgentSnapshotDto,
	item: &AgentWorkItemDto,
	focus: Signal<Option<String>>,
	query: Signal<String>,
	focused: bool,
) -> View {
	let parents = snapshot
		.dependencies
		.iter()
		.filter(|e| e.work_item_id == item.id)
		.filter_map(|e| snapshot.work_items.iter().find(|w| w.id == e.depends_on_id))
		.collect::<Vec<_>>();
	let blocked = parents.iter().any(|p| !ready(p.dispatch_state, p.status));
	let status = label(item.dispatch_state, item.status, blocked);
	let name = title(snapshot, item);
	let id = item.id.clone();
	let open = id.clone();
	let mut node = view().gap(px(4.)).child(
		view()
			.flex_row()
			.gap(px(6.))
			.items_center()
			.child(
				control(format!("Inspect {name} ({status})"), move || {
					batch(|| {
						query.set(String::new());
						focus.set(Some(id.clone()));
					});
				})
				.flex_1()
				.min_w(px(0.))
				.when(focused, |v| v.bg(rgba(0xe49a7024)))
				.child(
					view()
						.flex_row()
						.items_center()
						.gap(px(8.))
						.child(icon("agents", 14., muted()))
						.child(body(name).flex_1())
						.child(
							note(status)
								.when(blocked || item.status == Status::UserDecision, |s| {
									s.text_color(rgb(accent()))
								}),
						),
				),
			)
			.child(action("Open chat", move || client.open(open.clone()))),
	);
	if focused {
		if snapshot.agents.iter().any(|agent| agent.id == item.id) {
			node = node.child(super::usage::agent(client, &item.id));
		}
		if let Some(parent) = item
			.parent_goal_id
			.as_ref()
			.or_else(|| snapshot.side_chat_sources.get(&item.id))
			.and_then(|id| snapshot.work_items.iter().find(|w| &w.id == id))
		{
			let parent_id = parent.id.clone();
			node = node.child(
				control("Inspect parent", move || focus.set(Some(parent_id.clone())))
					.child(note(format!("Parent: {}", title(snapshot, parent)))),
			);
		}
		if let Some(assignment) = item
			.codex_thread_id
			.as_ref()
			.and_then(|thread| snapshot.assignment_previews.get(thread))
		{
			node = node.child(body(assignment).selectable(true));
		}
	}
	for parent in parents {
		let relation = if ready(parent.dispatch_state, parent.status) {
			"Resolved prerequisite"
		} else {
			"Waiting for"
		};
		let label = format!("{relation}: {}", title(snapshot, parent));
		let target = parent.id.clone();
		node = node.child(
			control(label.clone(), move || {
				batch(|| {
					query.set(String::new());
					focus.set(Some(target.clone()));
				});
			})
			.child(note(label)),
		);
	}
	node
}

pub(super) fn dock_children(
	client: Client,
	focus: Signal<Option<String>>,
	show: Signal<bool>,
) -> View {
	let session = source(client);
	let target = computed(move || {
		let id = focus.get()?;
		let snapshot = client.snapshot.get()?;
		let root = snapshot.work_items.iter().find(|w| w.id == id)?.codex_thread_id.clone()?;
		Some((EntityId::new(id).ok()?, root))
	});
	let native = resource(
		move || Some((session.get()?.0, target.get()?.0)),
		|(profile, id), _| async move {
			crate::background(super::native_descendants(profile, id)).await.map_err(|_| ())?
		},
	);
	view()
		.flex_1()
		.min_h_0()
		.gap(px(4.))
		.child(
			actions()
				.child(action("Back to graph", move || show.set(false)))
				.child(action("Refresh Subagents", move || native.refetch())),
		)
		.child(rows(dynamic(move || {
			let Some((owner, root)) = target.get().filter(|_| session.get().is_some()) else {
				return view().child(note("No connected conversation is selected."));
			};
			native_tree(client, native, &owner, &root)
		})))
}

fn native_tree(
	client: Client,
	native: Resource<(Vec<NativeAgentDto>, bool), ()>,
	owner: &EntityId,
	root: &str,
) -> View {
	if native.loading() {
		return view().child(note("Reading native Subagents…"));
	}
	if native.error().is_some() {
		return view().child(note("Subagents are unavailable. Refresh to try again."));
	}
	native.with(|data| {
		let Some((agents, partial)) = data else {
			return view().child(note("Connect to see Subagents."));
		};
		let mut tree = view().gap(px(8.));
		// Bound ancestry walks even when a provider returns incomplete or cyclic lineage.
		for agent in agents {
			let mut depth = 1;
			let mut cursor = agent.parent_thread_id.as_str();
			while cursor != root && depth < 8 {
				let Some(parent) = agents.iter().find(|a| a.thread_id == cursor) else { break };
				depth += 1;
				cursor = &parent.parent_thread_id;
			}
			let parent = agents
				.iter()
				.find(|a| a.thread_id == agent.parent_thread_id)
				.map_or(agent.parent_thread_id.as_str(), |a| a.title.as_str());
			tree = tree.child(
				branch(depth)
					.gap(px(4.))
					.child(heading(format!("{} ({})", agent.title, agent.status)))
					.when(agent.parent_thread_id != root, |v| {
						v.child(note(format!("Parent: {parent}")))
					})
					.when(!agent.task.is_empty(), |v| v.child(body(&agent.task).selectable(true)))
					.when_some(agent.model.as_ref(), |v, model| {
						v.child(note(format!("Model: {model}")))
					})
					.child(note(format!("Thread: {}", agent.thread_id)).selectable(true))
					.child(super::transcript::reader(client, owner, agent)),
			);
		}
		tree.when(agents.is_empty(), |v| {
			v.child(note("No native Subagents for this conversation."))
		})
		.when(*partial, |v| v.child(note("Only the first ten pages of Subagents are shown.")))
	})
}

#[cfg(test)]
mod tests {
	use super::{Dispatch, Status, label, ready};

	#[test]
	fn acknowledged_execution_and_resolved_dependencies_are_separate() {
		assert!(ready(Dispatch::Idle, Status::Resolved));
		assert!(!ready(Dispatch::Unknown, Status::Resolved));
		assert!(!ready(Dispatch::Idle, Status::Wait));
		assert_eq!(label(Dispatch::Running, Status::Open, true), "Running");
		assert_eq!(label(Dispatch::Idle, Status::Open, true), "Blocked");
		assert_eq!(label(Dispatch::Idle, Status::UserDecision, false), "Needs you");
	}
}
