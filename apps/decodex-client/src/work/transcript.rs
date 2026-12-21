//! Inspect one native descendant without changing the selected conversation or its draft.
mod followup;
pub(crate) use followup::Inputs;

use decodex_protocol::{
	AgentClient, AgentTimelineContent as Content, AgentTimelineResult as Timeline, EntityId,
	NativeAgentDto, WireText,
};
use nsh_core::prelude::{
	Element, FluentBuilder, Memo, ParentElement, Styled, View, computed, dynamic, px, resource,
	signal, view, when,
};

use super::{action, actions, body, group, heading, note, source};
use crate::Client;

pub(super) fn reader(client: Client, owner: &EntityId, agent: &NativeAgentDto) -> View {
	let Ok(thread) = EntityId::new(&agent.thread_id) else { return view() };
	let owner = owner.clone();
	let show = signal(false);
	view()
		.gap(px(4.))
		.child(actions().child(dynamic(move || {
			action(if show.get() { "Hide transcript" } else { "Read transcript" }, move || {
				show.update(|v| *v = !*v)
			})
		})))
		.child(when(move || show.get(), move || pages(client, owner.clone(), thread.clone())))
}

fn pages(client: Client, owner: EntityId, thread: EntityId) -> View {
	let inspect = followup::target(client, owner.clone(), thread.clone());
	let revision = computed(move || client.native.revision(inspect.get().as_ref()));
	let messages = messages(client, owner, thread, revision);
	group().child(messages).child(followup::editor(client, inspect, revision))
}

fn messages(client: Client, owner: EntityId, thread: EntityId, revision: Memo<u64>) -> View {
	let session = source(client);
	let cursors = signal(Vec::<(EntityId, WireText)>::new());
	let request = resource(
		move || {
			Some((
				session.get()?.0,
				owner.clone(),
				thread.clone(),
				cursors.get().last().cloned(),
				revision.get(),
			))
		},
		|(profile, owner, thread, cursor, _), _| async move {
			let account = cursor.as_ref().map(|(id, _)| id.clone());
			let result = crate::background(async move {
				AgentClient::new(profile)
					.timeline(owner, thread, cursor.map(|(_, token)| token))
					.await
			})
			.await
			.map_err(|_| ())?
			.map_err(|_| ())?;
			let (observed, items, next, partial) = match result {
				Timeline::Available { account_id, page, .. } => (
					account_id,
					page.entries.into_iter().map(|entry| entry.content).collect(),
					page.next_cursor,
					false,
				),
				Timeline::Saved { account_id, items, next_cursor, .. } =>
					(account_id, items, next_cursor, false),
				Timeline::Summary { account_id, items, .. } if account.is_none() =>
					(account_id, items, None, true),
				_ => return Err(()),
			};
			if account.is_some_and(|id| id != observed) {
				return Err(());
			}
			Ok((
				items,
				next.and_then(|s| WireText::new(s).ok()).map(|token| (observed, token)),
				partial,
			))
		},
	);
	group()
		.child(actions().child(action("Refresh transcript", move || request.refetch())).child(
			when(
				move || !cursors.get().is_empty(),
				move || {
					action("Newer messages", move || {
						cursors.update(|v| {
							v.pop();
						})
					})
				},
			),
		))
		.child(dynamic(move || {
			if session.get().is_none() || request.error().is_some() && !request.loading() {
				return view().child(note("This transcript is unavailable. Refresh to try again."));
			}
			if request.loading() {
				return view().child(note("Reading transcript…"));
			}
			request.with(|value| {
				let Some((items, next, partial)) = value else { return view() };
				let mut result = view()
					.gap(px(6.))
					.when(*partial, |v| v.child(note("Only a recent summary is available.")))
					.when_some(next.clone(), |v, cursor| {
						v.child(actions().child(action("Older messages", move || {
							cursors.update(|v| v.push(cursor.clone()))
						})))
					});
				let mut empty = true;
				for item in items {
					match item {
						Content::Item { kind, text, activity, truncated, .. }
							if !text.is_empty() || activity.is_some() =>
						{
							let label = match kind.as_str() {
								"agentMessage" => "Subagent",
								"userMessage" => "Input",
								_ => kind,
							};
							result = result
								.child(heading(label))
								.when(!text.is_empty(), |v| {
									if kind == "userMessage" {
										v.child(body(text).selectable(true))
									} else {
										v.child(crate::timeline::response(text))
									}
								})
								.when_some(activity.as_ref(), |v, a| {
									v.child(
										note(format!("{}\n{}", a.label, a.detail)).selectable(true),
									)
								})
								.when(*truncated, |v| v.child(note("This item is incomplete.")));
						},
						Content::Speech { role, text, .. } =>
							result = result.child(heading(role)).child(body(text).selectable(true)),
						Content::TurnBoundary { completed: true, status: Some(status), .. } =>
							result = result.child(note(format!("Turn: {status}"))),
						_ => continue,
					}
					empty = false;
				}
				result.when(empty, |v| v.child(note("No text is available on this page.")))
			})
		}))
}
