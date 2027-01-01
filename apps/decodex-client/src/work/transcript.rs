//! Inspect one native descendant without changing the selected conversation or its draft.
mod followup;
pub(crate) use followup::Inputs;

use nsh_core::prelude::{self, Element, FluentBuilder, Memo, ParentElement, Styled, View};

use crate::{
	Client,
	timeline::{self, metrics},
	work::{self},
};
use decodex_protocol::{
	AgentActivityDto, AgentClient, AgentTimelineContent, AgentTimelineResult, EntityId,
	NativeAgentDto, WireText,
};

pub(super) fn reader(client: Client, owner: &EntityId, agent: &NativeAgentDto) -> View {
	let Ok(thread) = EntityId::new(&agent.thread_id) else { return prelude::view() };
	let owner = owner.clone();
	let show = prelude::signal(false);

	prelude::view()
		.gap(prelude::px(4.))
		.child(work::actions().child(prelude::dynamic(move || {
			work::action(
				if show.get() { "Hide transcript" } else { "Read transcript" },
				move || show.update(|v| *v = !*v),
			)
		})))
		.child(prelude::when(
			move || show.get(),
			move || pages(client, owner.clone(), thread.clone()),
		))
}

fn pages(client: Client, owner: EntityId, thread: EntityId) -> View {
	let inspect = followup::target(client, owner.clone(), thread.clone());
	let revision = prelude::computed(move || client.native.revision(inspect.get().as_ref()));
	let messages = messages(client, owner, thread, revision);

	work::group().child(messages).child(followup::editor(client, inspect, revision))
}

fn messages(client: Client, owner: EntityId, thread: EntityId, revision: Memo<u64>) -> View {
	let session = work::source(client);
	let cursors = prelude::signal(Vec::<(EntityId, WireText)>::new());
	let request = prelude::resource(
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
				AgentTimelineResult::Available { account_id, page, .. } => (
					account_id,
					page.entries.into_iter().map(|entry| entry.content).collect(),
					page.next_cursor,
					false,
				),
				AgentTimelineResult::Saved { account_id, items, next_cursor, .. } =>
					(account_id, items, next_cursor, false),
				AgentTimelineResult::Summary { account_id, items, .. } if account.is_none() =>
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

	work::group()
		.child(
			work::actions()
				.child(work::action("Refresh transcript", move || request.refetch()))
				.child(prelude::when(
					move || !cursors.get().is_empty(),
					move || {
						work::action("Newer messages", move || {
							cursors.update(|v| {
								v.pop();
							})
						})
					},
				)),
		)
		.child(prelude::dynamic(move || {
			if session.get().is_none() || request.error().is_some() && !request.loading() {
				return prelude::view()
					.child(work::note("This transcript is unavailable. Refresh to try again."));
			}
			if request.loading() {
				return prelude::view().child(work::note("Reading transcript…"));
			}

			request.with(|value| {
				let Some((items, next, partial)) = value else { return prelude::view() };
				let mut result = prelude::view()
					.gap(prelude::px(6.))
					.when(*partial, |v| v.child(work::note("Only a recent summary is available.")))
					.when_some(next.clone(), |v, cursor| {
						v.child(work::actions().child(work::action("Older messages", move || {
							cursors.update(|v| v.push(cursor.clone()))
						})))
					});
				let mut empty = true;

				for item in items {
					match item {
						AgentTimelineContent::Item { kind, text, activity, truncated, .. }
							if !text.is_empty() || activity.is_some() =>
						{
							result = result.child(transcript_item(
								kind,
								text,
								activity.as_ref(),
								*truncated,
							));
						},
						AgentTimelineContent::Speech { role, text, .. } =>
							result = result
								.child(work::heading(role))
								.child(work::body(text).selectable(true)),
						AgentTimelineContent::TurnBoundary {
							completed: true,
							status: Some(status),
							..
						} => result = result.child(work::note(format!("Turn: {status}"))),
						_ => continue,
					}

					empty = false;
				}

				result.when(empty, |v| v.child(work::note("No text is available on this page.")))
			})
		}))
}

fn transcript_item(
	kind: &str,
	text: &str,
	activity: Option<&AgentActivityDto>,
	truncated: bool,
) -> View {
	let label = match kind {
		"agentMessage" => "Subagent",
		"userMessage" => "Input",
		_ => activity.map(|a| a.label.trim()).filter(|s| !s.is_empty()).unwrap_or("Activity"),
	};

	prelude::view()
		.gap(prelude::px(6.))
		.child(
			prelude::view()
				.flex_row()
				.gap(prelude::px(7.))
				.items_start()
				.child(work::heading(label).min_w_0().flex_1().selectable(true))
				.when_some(activity.and_then(|a| a.duration_ms), |v, ms| {
					v.child(work::note(metrics::activity_elapsed(ms)).flex_none())
				}),
		)
		.when(!text.is_empty(), |v| {
			if kind == "userMessage" {
				v.child(work::body(text).selectable(true))
			} else {
				v.child(timeline::response(text))
			}
		})
		.when_some(activity, |v, a| {
			let detail = if a.label.trim() == label {
				a.detail.clone()
			} else {
				format!("{}\n{}", a.label, a.detail)
			};

			v.when(!detail.trim().is_empty(), |v| {
				v.child(work::note(detail.trim()).selectable(true))
			})
		})
		.when(truncated, |v| v.child(work::note("This item is incomplete.")))
}
