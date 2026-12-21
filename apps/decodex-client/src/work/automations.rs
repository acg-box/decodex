//! Upcoming schedules and recorded native deliveries use separate identities.
use decodex_protocol::{
	AgentActionDto, AgentAutomationHistoryResult, AgentAutomationRun, AgentAutomationRunStatus,
	AgentAutomationSchedule as Schedule, AgentClient, AgentScheduledFollowupOrigin as Origin,
	AgentSnapshotDto, AgentWorkStatusDto, AssistantCommand, AssistantWake, EntityId, WireText,
	contains_credential_material,
};
use nsh_core::prelude::{
	Element, FluentBuilder, ParentElement, Signal, Styled, View, dynamic, px, resource, signal,
	view, when,
};
use time::{OffsetDateTime, UtcOffset};

use super::{action, actions, agent_name, body, control, group, heading, note, page, rows, source};
use crate::Client;

struct Upcoming<'a> {
	key: Schedule,
	due: i64,
	interval: Option<u32>,
	instruction: Option<&'a str>,
}

fn upcoming(snapshot: &AgentSnapshotDto) -> Vec<Upcoming<'_>> {
	let mut items = Vec::new();
	if let Some(owner_id) =
		snapshot.assistant.agent_id.as_ref().and_then(|id| EntityId::new(id).ok())
	{
		append(&mut items, Origin::Assistant { owner_id }, &snapshot.assistant.wakes);
	}
	for agent in snapshot.agents.iter() {
		if let Ok(owner_id) = EntityId::new(&agent.id) {
			append(&mut items, Origin::Agent { owner_id }, &agent.scheduled_wakes);
		}
	}
	for item in &snapshot.work_items {
		if item.status == AgentWorkStatusDto::Wait
			&& !snapshot.archived_work_ids.contains(&item.id)
			&& let Some(due) = item.next_check_at_micros
			&& let Ok(owner_id) = EntityId::new(&item.id)
		{
			items.push(Upcoming {
				key: Schedule { origin: Origin::WorkCheck { owner_id }, task_id: None },
				due,
				interval: None,
				instruction: None,
			});
		}
	}
	items.sort_by_key(|task| task.due);
	items
}

fn append<'a>(items: &mut Vec<Upcoming<'a>>, origin: Origin, wakes: &'a [AssistantWake]) {
	for wake in wakes {
		if let Some(due) = wake.due_at_micros
			&& let Ok(task_id) = WireText::new(&wake.id)
		{
			items.push(Upcoming {
				key: Schedule { origin: origin.clone(), task_id: Some(task_id) },
				due,
				interval: wake.interval_seconds,
				instruction: Some(&wake.instruction),
			});
		}
	}
}

fn timestamp(micros: i64) -> String {
	let Ok(utc) = OffsetDateTime::from_unix_timestamp_nanos(i128::from(micros) * 1_000) else {
		return "Unknown".into();
	};
	let (date, zone) = match UtcOffset::local_offset_at(utc) {
		Ok(offset) => (utc.to_offset(offset), "local time"),
		Err(_) => (utc, "UTC"),
	};
	format!(
		"{:04}-{:02}-{:02} {:02}:{:02} ({zone})",
		date.year(),
		u8::from(date.month()),
		date.day(),
		date.hour(),
		date.minute()
	)
}

fn frequency(interval: Option<u32>) -> String {
	let Some(seconds) = interval else { return "Once".into() };
	let (unit, label) = [(86_400, "day"), (3_600, "hour"), (60, "minute"), (1, "second")]
		.into_iter()
		.find(|(unit, _)| seconds.is_multiple_of(*unit))
		.unwrap_or((1, "second"));
	match seconds / unit {
		1 => format!("Every {label}"),
		count => format!("Every {count} {label}s"),
	}
}

fn name(task_id: Option<&WireText>) -> &str {
	task_id
		.map(WireText::as_str)
		.filter(|s| !s.trim().is_empty() && !contains_credential_material(s))
		.unwrap_or(if task_id.is_none() { "Scheduled check" } else { "Scheduled task" })
}

fn owner<'a>(snapshot: &'a AgentSnapshotDto, origin: &'a Origin) -> &'a str {
	let id = origin.owner_id().as_str();
	match origin {
		Origin::Assistant { .. } => "Assistant",
		Origin::Agent { .. } => agent_name(snapshot, id),
		Origin::WorkCheck { .. } => snapshot
			.work_items
			.iter()
			.find(|item| item.id == id)
			.map_or(id, |item| item.title.as_str()),
	}
}

#[derive(Clone, Default, Eq, PartialEq)]
struct History {
	schedule: Option<Schedule>,
	cursors: Vec<i64>,
}

pub(super) fn panel(client: Client) -> View {
	let history = signal(History::default());
	let session = source(client);
	let runs = resource(
		move || Some((session.get()?.0, history.get())),
		|(profile, scope), _| async move {
			crate::background(async move {
				let service = AgentClient::new(profile);
				let before = scope.cursors.last().copied();
				let result = match scope.schedule {
					Some(key) => service.automation_schedule_history(key, before).await,
					None => service.automation_history(before).await,
				};
				match result {
					Ok(AgentAutomationHistoryResult::Available { runs, next_before }) =>
						Ok((runs, next_before)),
					_ => Err(()),
				}
			})
			.await
			.map_err(|_| ())?
		},
	);
	let confirm = signal(None::<Schedule>);
	let expanded = signal(None::<i64>);
	page("Automations").child(rows(dynamic(move || {
		let Some(snapshot) = client.snapshot.get() else {
			return view().child(note("Connect to see automations."));
		};
		let scope = history.get();
		let mut contents = view().gap(px(8.));
		let tasks = upcoming(&snapshot);
		if let Some(selected) = &scope.schedule {
			contents = contents.child(actions().child(action("All automations", move || {
				confirm.set(None);
				history.set(History::default());
			})));
			if let Some(task) = tasks.iter().find(|t| t.key == *selected) {
				contents = contents.child(schedule_detail(client, &snapshot, task, confirm));
			} else {
				contents = contents
					.child(heading(name(selected.task_id.as_ref())))
					.child(note("No upcoming run is listed for this schedule."));
			}
		} else {
			contents = contents
				.child(heading(format!("Upcoming ({})", tasks.len())))
				.when(tasks.is_empty(), |v| {
					v.child(note("No upcoming tasks. Ask an Agent to schedule a follow-up."))
				});
			for task in tasks {
				let title = name(task.key.task_id.as_ref()).to_owned();
				let subtitle = format!(
					"Owner: {}\nNext run: {}\nFrequency: {}",
					owner(&snapshot, &task.key.origin),
					timestamp(task.due),
					frequency(task.interval)
				);
				contents = contents.child(
					control(format!("{title}\n{subtitle}"), move || {
						history
							.set(History { schedule: Some(task.key.clone()), cursors: Vec::new() });
					})
					.child(body(title))
					.child(note(subtitle)),
				);
			}
		}
		contents = contents.child(
			group().child(
				actions()
					.child(heading("Run history"))
					.child(action("Refresh", move || runs.refetch()))
					.when(!scope.cursors.is_empty(), |v| {
						v.child(action("Newer runs", move || {
							history.update(|h| {
								h.cursors.pop();
							})
						}))
					}),
			),
		);
		if session.get().is_none() {
			return contents.child(note("Connect to read delivery history."));
		}
		if runs.loading() {
			return contents.child(note("Reading recorded deliveries…"));
		}
		if runs.error().is_some() {
			return contents.child(note("Delivery history is unavailable. Refresh to try again."));
		}
		runs.with(|data| {
			let Some((page, next)) = data else { return contents };
			contents
				.when(page.is_empty(), |v| v.child(note("No recorded deliveries.")))
				.children(page.iter().map(|run| run_row(client, &snapshot, run, expanded)))
				.when_some(*next, |v, cursor| {
					v.child(actions().child(action("Older runs", move || {
						history.update(|h| h.cursors.push(cursor));
					})))
				})
		})
	})))
}

fn schedule_detail(
	client: Client,
	snapshot: &AgentSnapshotDto,
	task: &Upcoming<'_>,
	confirm: Signal<Option<Schedule>>,
) -> View {
	let chat = task.key.origin.owner_id().as_str().to_owned();
	let mut panel = group()
		.child(heading(name(task.key.task_id.as_ref())))
		.child(note(format!(
			"Owner: {}\nNext run: {}\nFrequency: {}",
			owner(snapshot, &task.key.origin),
			timestamp(task.due),
			frequency(task.interval)
		)))
		.when_some(
			task.instruction.filter(|s| !contains_credential_material(s)),
			|v, instruction| v.child(body(instruction).selectable(true)),
		);
	let mut buttons = actions().child(action("Open chat", move || client.open(chat.clone())));
	if let Some(cancel) = cancel_action(&task.key) {
		if confirm.get().as_ref() == Some(&task.key) {
			panel = panel
				.child(note("Cancelling stops future runs. Actions already underway continue."));
			buttons = buttons.child(action("Keep schedule", move || confirm.set(None))).child(
				action("Confirm cancellation", move || {
					confirm.set(None);
					client.action(cancel.clone());
				}),
			);
		} else {
			let key = task.key.clone();
			buttons =
				buttons.child(action("Cancel schedule", move || confirm.set(Some(key.clone()))));
		}
	}
	panel.child(buttons)
}

fn cancel_action(key: &Schedule) -> Option<AgentActionDto> {
	let wake_id = key.task_id.as_ref()?.as_str();
	match &key.origin {
		Origin::Assistant { owner_id } => Some(AgentActionDto::ManageAssistant {
			agent_id: owner_id.clone(),
			command: AssistantCommand::CancelWake { wake_id: wake_id.to_owned() },
		}),
		Origin::Agent { owner_id } => Some(AgentActionDto::CancelWake {
			agent_id: owner_id.clone(),
			wake_id: EntityId::new(wake_id).ok()?,
		}),
		Origin::WorkCheck { .. } => None,
	}
}

fn run_row(
	client: Client,
	snapshot: &AgentSnapshotDto,
	run: &AgentAutomationRun,
	expanded: Signal<Option<i64>>,
) -> View {
	let status = match run.status {
		AgentAutomationRunStatus::Delivered => "Delivered",
		AgentAutomationRunStatus::Completed => "Completed",
		AgentAutomationRunStatus::Failed => "Failed",
		AgentAutomationRunStatus::Interrupted => "Interrupted",
	};
	let receipt = &run.occurrence;
	let name = name(receipt.task_id.as_ref());
	let chat = run.work_id.as_str().to_owned();
	let can_open = snapshot.work_items.iter().any(|w| w.id == chat);
	let receipt_id = format!(
		"Receipt: {}\nThread: {}\nTurn: {}",
		receipt.occurrence_id,
		run.thread_id.as_str(),
		run.turn_id.as_str()
	);
	let instruction = receipt
		.instruction
		.as_ref()
		.filter(|s| !contains_credential_material(s.as_str()))
		.map(|v| v.as_str().to_owned());
	let truncated = receipt.instruction_truncated;
	let id = receipt.occurrence_id;
	view()
		.child(
			control(format!("{name} ({status})"), move || {
				expanded.update(|open| *open = (*open != Some(id)).then_some(id))
			})
			.expanded(move || Some(expanded.get() == Some(id)))
			.child(body(format!("{name} ({status})")))
			.child(note(format!(
				"Owner: {}\nScheduled for: {}",
				owner(snapshot, &receipt.origin),
				timestamp(receipt.due_at_micros)
			))),
		)
		.child(when(
			move || expanded.get() == Some(id),
			move || {
				let chat = chat.clone();
				view()
					.gap(px(4.))
					.child(note(receipt_id.clone()).selectable(true))
					.when_some(instruction.as_ref(), |v, instruction| {
						v.child(body(instruction).selectable(true))
					})
					.when(truncated, |v| v.child(note("The instruction preview is incomplete.")))
					.when(can_open, |v| {
						v.child(actions().child(action("Open receiving chat", move || {
							client.open(chat.clone())
						})))
					})
			},
		))
}

#[cfg(test)]
mod tests {
	use super::frequency;

	#[test]
	fn frequencies_keep_exact_intervals() {
		assert_eq!(frequency(None), "Once");
		assert_eq!(frequency(Some(86_400)), "Every day");
		assert_eq!(frequency(Some(5_400)), "Every 90 minutes");
		assert_eq!(frequency(Some(61)), "Every 61 seconds");
	}
}
