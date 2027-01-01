//! Show the conversation and native helper activity already used by the composer.
use std::collections::{HashMap, HashSet};

use nsh_core::prelude::{
	self, Element as _, FluentBuilder as _, Memo, ParentElement as _, Styled as _, View,
};

use crate::{
	Section,
	attention::{self, Prompt, Request},
	islands::{
		Observations, Roster, progress,
		progress::{Group, Row},
	},
	settings, sidebar,
	work::{
		self, graph,
		overview::{Client, Context, Inspection, WorkScope, inspector},
	},
	workspace,
};
use decodex_protocol::{
	AgentClient, AgentDeliveriesResult, AgentDeliveryKind, AgentDeliveryQuery,
	AgentDispatchStateDto, AgentExchangesResult, AgentSnapshotDto, AgentWorkItemDto,
	NativeAgentDto,
};

// Apply membership before counting or creating controls. A stale selected chat
// must not make its way into a different project's Work list.
#[derive(Clone, Default, PartialEq)]
pub(in crate::work) struct Pending {
	pub prompts: Vec<Prompt>,
	pub total: usize,
}

pub(super) fn label(snapshot: &AgentSnapshotDto, item: &AgentWorkItemDto) -> String {
	if snapshot.agents.iter().any(|a| a.id == item.id) {
		work::owner_label(snapshot, &item.id)
	} else {
		work::title(snapshot, item).into()
	}
}

// Fetch the existing public excerpts only when a visible surface has native
// questions. Never use a reply, an expired prompt or a similarly named chat.
pub(super) fn question_titles(
	client: Client,
	pending: Memo<Pending>,
) -> Memo<HashMap<String, String>> {
	let session = work::source(client);
	let key = prelude::computed(move || {
		let ids = pending.with(|p| {
			p.prompts
				.iter()
				.filter(|prompt| prompt.kind == Request::Question)
				.map(|prompt| prompt.key.clone())
				.collect::<Vec<_>>()
		});

		if ids.is_empty() || !client.visible.get() {
			return None;
		}

		let (profile, source) = session.get()?;

		Some((profile, source?, ids))
	});
	let titles = prelude::resource(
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

	prelude::computed(move || {
		let Some(current) = key.get() else { return HashMap::new() };

		titles.with(|value| {
			value
				.filter(|(origin, _)| origin == &current)
				.map(|(_, names)| names.clone())
				.unwrap_or_default()
		})
	})
}

// Only the global overview needs outcomes. A native unread marker alone may be
// an explicit mark on an empty chat. Reuse the existing result projection.
pub(super) fn outcomes(
	client: Client,
	visible: Memo<bool>,
	scope: Memo<WorkScope>,
) -> Memo<HashMap<String, AgentDeliveryKind>> {
	let session = work::source(client);
	let key = prelude::computed(move || {
		if !visible.get()
			|| !client.visible.get()
			|| client.surface.get() != Section::Chat
			|| scope.get() != WorkScope::All
		{
			return None;
		}

		let data = client.snapshot.get()?;

		if data.connection_initializing || data.unread_threads.is_empty() {
			return None;
		}

		let ids = data
			.work_items
			.iter()
			.filter_map(|w| {
				if w.dispatch_state != AgentDispatchStateDto::Idle
					|| data.archived_work_ids.contains(&w.id)
					|| data.pending_questions.contains_key(&w.id)
				{
					return None;
				}

				let revision = data.unread_threads.get(w.codex_thread_id.as_ref()?)?;

				Some((w.id.clone(), revision.clone(), w.updated_at_micros))
			})
			.collect::<Vec<_>>();

		if ids.is_empty() {
			return None;
		}

		let (profile, source) = session.get()?;

		Some((profile, source?, ids))
	});
	let results = prelude::resource(
		move || key.get(),
		|origin, _| async move {
			let profile = origin.0.clone();
			let entries = crate::background(async move {
				let query =
					AgentDeliveryQuery { agent_id: None, after: None, before: None, limit: 6 };
				let AgentDeliveriesResult::Available { entries, .. } =
					AgentClient::new(profile).deliveries(query).await.ok()?
				else {
					return None;
				};

				Some(entries.into_iter().map(|e| (e.work_id, e.kind)).collect::<HashMap<_, _>>())
			})
			.await
			.map_err(|_| ())?
			.ok_or(())?;

			Ok::<_, ()>((origin, entries))
		},
	);

	prelude::computed(move || {
		let Some(current) = key.get() else { return HashMap::new() };

		results.with(|entries| {
			entries
				.filter(|(origin, _)| *origin == current)
				.map(|(_, entries)| entries.clone())
				.unwrap_or_default()
		})
	})
}

pub(super) fn outcome_label(kind: Option<&AgentDeliveryKind>) -> &'static str {
	match kind {
		Some(AgentDeliveryKind::Result) => "Replied",
		Some(AgentDeliveryKind::Accepted) => "Resolved",
		Some(AgentDeliveryKind::Failed) => "Failed",
		Some(AgentDeliveryKind::Stopped) => "Stopped",
		Some(AgentDeliveryKind::Unconfirmed) => "Needs attention",
		Some(AgentDeliveryKind::Working) => "Running",
		Some(AgentDeliveryKind::NeedsInput) => "Needs you",
		Some(AgentDeliveryKind::Waiting) => "Waiting",
		Some(AgentDeliveryKind::Requested) | None => "Unread",
	}
}

pub(super) fn activity(client: Client, scope: &WorkScope, prompts: &[Prompt]) -> Option<View> {
	if client.surface.get() != Section::Chat || !client.connected.get() {
		return None;
	}

	let data = client.snapshot.get().filter(|s| !s.connection_initializing)?;
	let snapshot = data.as_ref();
	let current = client.selected.get().unwrap_or_default();
	let roster =
		prelude::use_context::<Roster>().and_then(|r| r.0.get()).filter(|c| c.owner == current);
	let children = roster.as_ref().map_or(&[][..], |c| c.agents.as_slice());
	let mut visible = tasks(snapshot, &current, scope, children);

	visible.retain(|entry| entry.native || !prompts.iter().any(|p| p.chat == entry.id));

	// Use the same read state as the sidebar. A scoped inspector never pulls
	// unrelated conversations into a project or a single chat.
	let global = *scope == WorkScope::All;
	let mut unread = global
		.then(|| sidebar::unread_chats(snapshot))
		.into_iter()
		.flatten()
		.filter(|(id, _)| id != &current && !prompts.iter().any(|p| p.chat == *id))
		.take(3)
		.peekable();

	if visible.is_empty() && unread.peek().is_none() {
		return None;
	}

	let mut section = prelude::view().gap(prelude::px(2.)).child(work::heading(if global {
		"Chat activity"
	} else {
		"Agent activity"
	}));

	for entry in visible {
		if entry.native {
			let Some(agent) = children.iter().find(|a| a.thread_id == entry.id).cloned() else {
				continue;
			};
			let owner = current.clone();

			section = section.child(inspector::row(
				&entry.title,
				entry.status,
				tint(entry.group),
				move || work::open_child(owner.clone(), agent.clone()),
			));
		} else if let Some(w) = snapshot.work_items.iter().find(|w| w.id == entry.id) {
			if global && w.parent_goal_id.is_none() && w.codex_thread_id.is_some() {
				section = section.child(inspector::row(
					&label(snapshot, w),
					entry.status,
					tint(entry.group),
					move || workspace::reveal_request(client, entry.id.clone()),
				));
			} else {
				section = section.child(task(snapshot, w));
			}
		}
	}
	for (id, title) in unread {
		let status =
			prelude::use_context::<Context>()?.outcomes.with(|m| outcome_label(m.get(&id)));

		section = section.child(inspector::row(&title, status, settings::accent(), move || {
			workspace::reveal_request(client, id.clone())
		}));
	}

	Some(section)
}

pub(super) fn tasks(
	snapshot: &AgentSnapshotDto,
	current: &str,
	scope: &WorkScope,
	children: &[NativeAgentDto],
) -> Vec<Row> {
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
		.collect::<HashSet<_>>();

	progress::rows_from(snapshot, children, |item| included(&item.id) || managed.contains(&item.id))
}

pub(in crate::work) fn relationships(
	client: Client,
	s: &AgentSnapshotDto,
	item: &AgentWorkItemDto,
) -> View {
	let id = item.id.clone();
	let assignment = item.codex_thread_id.as_ref().and_then(|t| s.assignment_previews.get(t));
	let state = progress::task_state(s, item).map(|(_, status)| status).unwrap_or_else(|| {
		if graph::ready(item.dispatch_state, item.status) { "Resolved" } else { "Not running" }
	});
	let latest = reply(item);

	prelude::view()
		.gap(prelude::px(5.))
		.when_some(assignment, |v, title| v.child(work::body(title).selectable(true)))
		.child(work::note(state))
		.when_some(latest, |v, text| {
			v.child(
				work::group()
					.child(work::heading("Latest reply"))
					.child(work::body(text).number_of_lines(4).selectable(true)),
			)
		})
		.when(client.selected.get().as_ref() != Some(&id), |v| {
			v.child(work::actions().child(work::action("Open conversation", move || {
				workspace::reveal_request(client, id.clone())
			})))
		})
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

/// Live conversations and durable assignments have different identities. A
/// chat can work on another outcome while an earlier assignment is still open.
pub(in crate::work) fn active_chats(
	snapshot: &AgentSnapshotDto,
	scope: &WorkScope,
	prompts: &[Prompt],
) -> Vec<Row> {
	if snapshot.connection_initializing {
		return Vec::new();
	}

	// The selected chat can belong to another project. Do not include it or its
	// roster unconditionally, as the conversation inspector does.
	let mut rows = tasks(snapshot, "", scope, &[]);

	rows.retain_mut(|row| {
		if row.group != Group::Active || prompts.iter().any(|p| p.chat == row.id) {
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

fn inspect(id: String) {
	prelude::global::<Inspection>().set(Inspection::Actor {
		key: id.clone(),
		work: id,
		native: None,
	});
}

fn tint(group: Group) -> u32 {
	let colors = settings::palette();

	match group {
		Group::Attention => colors.amber,
		Group::Active => colors.blue,
		Group::Waiting => colors.text_muted,
	}
}

fn reply(item: &AgentWorkItemDto) -> Option<String> {
	let thread = item.codex_thread_id.as_ref()?;

	prelude::use_context::<Observations>()?
		.0
		.with(|observed| observed.get(thread)?.reply().map(str::to_owned))
}

fn task(snapshot: &AgentSnapshotDto, item: &AgentWorkItemDto) -> View {
	let id = item.id.clone();
	let (status, color) = match progress::task_state(snapshot, item) {
		Some((group, label)) => (label, tint(group)),
		None if graph::ready(item.dispatch_state, item.status) =>
			("Resolved", settings::palette().status_success),
		None => ("Not running", settings::muted()),
	};

	inspector::row(&label(snapshot, item), status, color, move || inspect(id.clone()))
}
