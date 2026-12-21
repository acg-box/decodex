//! Inspect the current conversation without changing transcript layout or starting inference.
use std::time::Duration;

use decodex_protocol::{
	AgentActionDto, AgentClient, AgentDispatchStateDto, AgentResourcesResult, AgentWorkStatusDto,
	EntityId, TaskRecapPhase, TaskRecapStatus, WireText,
};
use nsh_core::prelude::{
	Accessible, Element, Interactive, IntoElement, ParentElement, Styled, Text, View, computed,
	dynamic, effect, open_url, px, resource, rgb, scroll, set_clipboard_text, set_timeout, text,
	view, window,
};
use url::Url;

use super::{Client, ink, muted, row, separator};

fn body(value: impl Into<String>) -> Text {
	text(value.into())
		.text_size(px(12.))
		.line_height(px(18.))
		.text_color(|| rgb(ink()))
		.selectable(true)
}

fn note(value: impl Into<String>) -> Text {
	body(value).text_color(|| rgb(muted()))
}

pub(super) fn panel(client: Client) -> impl IntoElement {
	// A different native thread, turn or service invalidates both retained observations.
	let target = computed(move || {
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
	scroll().max_h(move || px((window().height.0 - 90.).clamp(130., 380.))).child(dynamic(
		move || {
			let (work, thread, _, _) = target.get()?;
			let mut content = view()
				.test_id("work-inspection-scroll")
				.label("Conversation details")
				.p(px(10.))
				.gap(px(8.))
				.child(dynamic(move || metadata(client)));
			let Some(thread) = thread.and_then(|id| WireText::new(id).ok()) else {
				return Some(content.child(note("Start a conversation to generate a recap.")));
			};
			let work_id = work.clone();
			let resources = resource(
				move || client.profile.get().map(|profile| (profile, work_id.clone())),
				|(profile, work), _| async move {
					crate::background(async move {
						AgentClient::new(profile)
							.resources(work)
							.await
							.unwrap_or(AgentResourcesResult::Unavailable)
					})
					.await
				},
			);
			let reference = format!("Work: {}\nThread: {}", work.as_str(), thread.as_str());
			content = content.child(separator()).child(recap(client, work, thread)).child(dynamic(
				move || {
					if resources.error().is_some() {
						return Some(view().child(note("Records are unavailable.")));
					}
					let mut panel = view().gap(px(2.));
					match resources.get()? {
						AgentResourcesResult::Available { resources } if !resources.is_empty() => {
							panel = panel.child(note("Records"));
							for resource in resources {
								let payload = serde_json::from_str::<serde_json::Value>(
									&resource.payload_json,
								)
								.unwrap_or_default();
								let title = payload["title"]
									.as_str()
									.or_else(|| payload["name"].as_str())
									.unwrap_or(&resource.identity_key);
								let url = payload["url"]
									.as_str()
									.and_then(|v| Url::parse(v).ok())
									.filter(|u| {
										matches!(u.scheme(), "https" | "http")
											&& u.username().is_empty()
											&& u.password().is_none()
									});
								if let Some(url) = url {
									panel = panel.child(row(title, false, move || {
										drop(open_url(url.to_string()));
									}));
								} else {
									panel = panel.child(body(title));
								}
							}
						},
						AgentResourcesResult::Unavailable
						| AgentResourcesResult::CapacityExceeded => {
							panel = panel.child(note("Records are unavailable."));
						},
						_ => return None,
					}
					Some(panel)
				},
			));
			Some(
				content
					.child(separator())
					.child(super::voice::account_preferences(client))
					.child(separator())
					.child(row("Copy conversation reference", false, move || {
						drop(set_clipboard_text(reference.clone()));
						client.composer.menu.set(None);
					})),
			)
		},
	))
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
	let mut panel = view().gap(px(4.)).child(body(&work.title)).child(note(status));
	if let Some(manager) =
		snapshot.agents.iter().find(|agent| agent.managed_conversation_ids.contains(&id))
	{
		panel = panel.child(note(format!("Managed by {}", manager.name)));
	}
	let parents = work.parent_goal_id.iter().map(|parent| ("Reports to", parent));
	let dependencies = snapshot.dependencies.iter().filter_map(|edge| {
		if edge.work_item_id == id {
			Some(("Requires", &edge.depends_on_id))
		} else if edge.depends_on_id == id {
			Some(("Required by", &edge.work_item_id))
		} else {
			None
		}
	});
	let children = snapshot
		.work_items
		.iter()
		.filter(|w| w.parent_goal_id.as_ref() == Some(&id))
		.map(|w| ("Coordinates", &w.id));
	for (label, related) in parents.chain(dependencies).chain(children) {
		if let Some(item) = snapshot.work_items.iter().find(|item| &item.id == related) {
			let id = item.id.clone();
			panel = panel.child(row(format!("{label}: {}", item.title), false, move || {
				client.composer.menu.set(None);
				client.open(id.clone());
			}));
		}
	}
	if let Some(due) = work.next_check_at_micros
		&& let Ok(utc) = time::OffsetDateTime::from_unix_timestamp_nanos(i128::from(due) * 1000)
		&& let Ok(date) = utc.format(&time::format_description::well_known::Rfc3339)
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
	let result = resource(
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
	effect(move || {
		if !client.busy.get()
			&& !result.loading()
			&& result.error().is_none()
			&& matches!(
				result.get().flatten().map(|status| status.phase),
				Some(TaskRecapPhase::Pending | TaskRecapPhase::Cancelling)
			) {
			set_timeout(Duration::from_secs(1), move || result.refetch());
		}
	});
	dynamic(move || {
		let mut panel = view().gap(px(4.)).child(note("Task recap"));
		if client.busy.get() || result.loading() {
			return panel.child(note("Checking recap…"));
		}
		let Some(status) = result.get().flatten().filter(|_| result.error().is_none()) else {
			return panel.child(note("Recap unavailable.")).child(row(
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
			return panel.child(note("Generating recap…")).child(row(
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
		crate::settings::record_recap(client, &status);
		if let Some(recap) = status.recap {
			panel = panel.child(body(recap.summary.as_str()));
			if let Some(next) = recap.next_action {
				panel = panel.child(body(format!("Next: {}", next.as_str())));
			}
		} else if status.phase == TaskRecapPhase::Failed {
			panel = panel.child(note("Recap generation failed."));
		}
		let thread_id = thread.clone();
		panel.child(row("Generate recap", false, move || {
			client.action(AgentActionDto::GenerateRecap {
				work_id: work_id.clone(),
				thread_id: thread_id.clone(),
			});
		}))
	})
}

#[cfg(test)]
mod tests {
	use super::{EntityId, TaskRecapPhase, TaskRecapStatus, WireText, matches_source};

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
		assert!(matches_source(&status, &work, &original));
		assert!(!matches_source(&status, &work, &WireText::new("quarter-2").expect("thread")));
		assert!(!matches_source(&status, &EntityId::new("review").expect("work"), &original));
	}
}
