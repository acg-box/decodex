//! Inspect the current conversation without changing transcript layout or starting inference.
mod resources;

use std::time::Duration;

use nsh_core::prelude::{
	self, Accessible, Element, Interactive, IntoElement, ParentElement, Styled, Text, View,
};
use time::{OffsetDateTime, format_description::well_known::Rfc3339};

use crate::{
	composer::{self, Client, voice},
	settings,
};
use decodex_protocol::{
	AgentActionDto, AgentClient, AgentDispatchStateDto, AgentWorkStatusDto, EntityId,
	TaskRecapPhase, TaskRecapStatus, WireText,
};

pub(super) fn panel(client: Client) -> impl IntoElement {
	// A different native thread, turn or service invalidates both retained observations.
	let target = prelude::computed(move || {
		let snapshot = client.snapshot.get()?;
		let id = client.selected.get()?;
		let work = snapshot.work_items.iter().find(|w| w.id == id)?;

		Some((
			EntityId::new(id).ok()?,
			work.codex_thread_id.clone(),
			work.active_turn_id.clone(),
			snapshot.runtime_source.clone(),
		))
	});

	prelude::scroll()
		.max_h(move || prelude::px((prelude::window().height.0 - 90.).clamp(130., 380.)))
		.child(prelude::dynamic(move || {
			let (work, thread, _, _) = target.get()?;
			let mut content = prelude::view()
				.test_id("work-inspection-scroll")
				.label("Conversation details")
				.p(prelude::px(10.))
				.gap(prelude::px(8.))
				.child(prelude::dynamic(move || metadata(client)));
			let Some(thread) = thread.and_then(|id| WireText::new(id).ok()) else {
				return Some(content.child(note("Start a conversation to generate a recap.")));
			};
			let reference = format!("Work: {}\nThread: {}", work.as_str(), thread.as_str());

			content = content
				.child(composer::separator())
				.child(recap(client, work.clone(), thread))
				.child(composer::separator())
				.child(resources::panel(client, work));

			Some(
				content
					.child(composer::separator())
					.child(voice::account_preferences(client))
					.child(composer::separator())
					.child(composer::row("Copy conversation reference", false, move || {
						drop(prelude::set_clipboard_text(reference.clone()));

						client.composer.menu.set(None);
					})),
			)
		}))
}

fn body(value: impl Into<String>) -> Text {
	prelude::text(value.into())
		.text_size(prelude::px(12.))
		.line_height(prelude::px(18.))
		.text_color(|| prelude::rgb(settings::ink()))
		.selectable(true)
}

fn note(value: impl Into<String>) -> Text {
	body(value).text_color(|| prelude::rgb(settings::muted()))
}

fn metadata(client: Client) -> Option<View> {
	let snapshot = client.snapshot.get()?;
	let id = client.selected.get()?;
	let work = snapshot.work_items.iter().find(|item| item.id == id)?;
	let status = match work.dispatch_state {
		AgentDispatchStateDto::Running => "Running",
		AgentDispatchStateDto::Dispatching => "Sending",
		AgentDispatchStateDto::Unknown => "Awaiting confirmation",
		AgentDispatchStateDto::Idle => match work.status {
			AgentWorkStatusDto::Open => "Open",
			AgentWorkStatusDto::Resolved => "Resolved",
			AgentWorkStatusDto::Wait => "Waiting",
			AgentWorkStatusDto::UserDecision => "Needs a decision",
			AgentWorkStatusDto::FollowUp => "Follow-up required",
		},
	};
	let mut panel =
		prelude::view().gap(prelude::px(4.)).child(body(&work.title)).child(note(status));

	if let Some(manager) =
		snapshot.agents.iter().find(|agent| agent.managed_conversation_ids.contains(&id))
	{
		panel = panel.child(note(format!("Managed by {}", manager.name)));
	}

	let parents = work.parent_goal_id.iter().map(|parent| ("Reports to", parent));
	let children = snapshot
		.work_items
		.iter()
		.filter(|w| w.parent_goal_id.as_ref() == Some(&id))
		.map(|w| ("Coordinates", &w.id));

	for (label, related) in parents.chain(children) {
		if let Some(item) = snapshot.work_items.iter().find(|item| &item.id == related) {
			let id = item.id.clone();

			panel =
				panel.child(composer::row(format!("{label}: {}", item.title), false, move || {
					client.composer.menu.set(None);
					client.open(id.clone());
				}));
		}
	}

	if let Some(due) = work.next_check_at_micros
		&& let Ok(utc) = OffsetDateTime::from_unix_timestamp_nanos(i128::from(due) * 1_000)
		&& let Ok(date) = utc.format(&Rfc3339)
	{
		panel = panel.child(note(format!("Next check: {date}")));
	}

	Some(panel)
}

fn matches_source(status: &TaskRecapStatus, work: &EntityId, thread: &WireText) -> bool {
	status.is_valid()
		&& &status.work_id == work
		&& status.thread_id.as_ref().is_none_or(|id| id == thread)
}

fn recap(client: Client, work: EntityId, thread: WireText) -> impl IntoElement {
	let source_work = work.clone();
	let source_thread = thread.clone();
	let result = prelude::resource(
		move || {
			if client.busy.get() {
				return None;
			}

			Some((client.profile.get()?, source_work.clone(), source_thread.clone()))
		},
		|(profile, work, thread), _| async move {
			crate::background(async move {
				AgentClient::new(profile)
					.recap(work.clone())
					.await
					.ok()
					.filter(|status| matches_source(status, &work, &thread))
			})
			.await
		},
	);

	prelude::effect(move || {
		if !client.busy.get()
			&& !result.loading()
			&& result.error().is_none()
			&& matches!(
				result.get().flatten().map(|status| status.phase),
				Some(TaskRecapPhase::Pending | TaskRecapPhase::Cancelling)
			) {
			prelude::set_timeout(Duration::from_secs(1), move || result.refetch());
		}
	});

	prelude::dynamic(move || {
		let mut panel = prelude::view().gap(prelude::px(4.)).child(note("Task recap"));

		if client.busy.get() || result.loading() {
			return panel.child(note("Checking recap…"));
		}

		let Some(status) = result.get().flatten().filter(|_| result.error().is_none()) else {
			return panel.child(note("Recap unavailable.")).child(composer::row(
				"Refresh",
				false,
				move || result.refetch(),
			));
		};
		let work_id = work.clone();

		if status.phase == TaskRecapPhase::Cancelling {
			return panel.child(note("Cancelling recap…"));
		}
		if status.phase == TaskRecapPhase::Pending
			&& let Some(request_id) = status.request_id
		{
			return panel.child(note("Generating recap…")).child(composer::row(
				"Cancel recap",
				false,
				move || {
					client.action(AgentActionDto::CancelRecap {
						work_id: work_id.clone(),
						request_id: request_id.clone(),
					});
				},
			));
		}

		settings::record_recap(client, &status);

		if let Some(recap) = status.recap {
			panel = panel.child(body(recap.summary.as_str()));

			if let Some(next) = recap.next_action {
				panel = panel.child(body(format!("Next: {}", next.as_str())));
			}
		} else if status.phase == TaskRecapPhase::Failed {
			panel = panel.child(note("Recap generation failed."));
		}

		let thread_id = thread.clone();

		panel.child(composer::row("Generate recap", false, move || {
			client.action(AgentActionDto::GenerateRecap {
				work_id: work_id.clone(),
				thread_id: thread_id.clone(),
			});
		}))
	})
}

#[cfg(test)]
mod tests {
	use crate::composer::details::{self, EntityId, TaskRecapPhase, TaskRecapStatus, WireText};

	#[test]
	fn a_rebound_conversation_cannot_take_over_an_earlier_recap_request() {
		let work = EntityId::new("forecast").expect("work");
		let original = WireText::new("quarter-1").expect("thread");
		let status = TaskRecapStatus {
			work_id: work.clone(),
			thread_id: Some(original.clone()),
			request_id: Some(WireText::new("recap-1").expect("request")),
			phase: TaskRecapPhase::Pending,
			recap: None,
		};

		assert!(details::matches_source(&status, &work, &original));
		assert!(!details::matches_source(
			&status,
			&work,
			&WireText::new("quarter-2").expect("thread")
		));
		assert!(!details::matches_source(
			&status,
			&EntityId::new("review").expect("work"),
			&original
		));
	}
}
