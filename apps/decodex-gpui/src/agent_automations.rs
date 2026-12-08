//! The scheduled tasks saved by Decodex and the recorded deliveries opened from its chats.
use decodex_protocol::{
	AgentScheduledFollowupOccurrence, AgentScheduledFollowupOrigin, AgentScheduledFollowupResult,
	AgentSnapshotDto, AgentWorkStatusDto, AssistantWake, ClientProfile, EntityId,
	contains_credential_material,
};
use gpui::{AnyElement, Div, SharedString, Stateful, Task, Window, prelude::*};

use super::{AgentClient, AgentSurface, Context, catalog_action, catalog_browser, muted};
use crate::{ui_loading, ui_theme, ui_time};

#[derive(Default)]
pub(super) struct Panel {
	selected: Option<ScheduleKey>,
	run: Option<Run>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
struct ScheduleKey {
	origin: AgentScheduledFollowupOrigin,
	task_id: Option<String>,
}

impl ScheduleKey {
	fn recorded(receipt: &AgentScheduledFollowupOccurrence) -> Option<Self> {
		let task_id = match &receipt.origin {
			AgentScheduledFollowupOrigin::WorkCheck { .. } => None,
			_ => Some(receipt.task_id.as_ref()?.as_str().to_owned()),
		};
		Some(Self { origin: receipt.origin.clone(), task_id })
	}
}

#[derive(Clone, PartialEq, Eq)]
struct RunSource {
	work: EntityId,
	thread: EntityId,
	turn: EntityId,
	profile: ClientProfile,
	runtime_source: Option<EntityId>,
}

impl RunSource {
	fn current(&self, surface: &AgentSurface) -> bool {
		surface.profile.as_ref() == Some(&self.profile)
			&& surface
				.snapshot
				.as_ref()
				.is_some_and(|snapshot| snapshot.runtime_source == self.runtime_source)
	}
}

struct Run {
	source: RunSource,
	request: Option<Task<()>>,
	receipts: Vec<AgentScheduledFollowupOccurrence>,
	next_after: Option<i64>,
	failed: bool,
}

struct Schedule<'a> {
	key: ScheduleKey,
	owner: &'a str,
	next: i64,
	interval: Option<u32>,
	instruction: Option<&'a str>,
}

impl AgentSurface {
	pub(super) fn open_automations(&mut self, cx: &mut Context<Self>) {
		self.automations = Panel::default();
		self.show_automations(cx);
	}

	pub(super) fn open_automation_run(
		&mut self,
		work: EntityId,
		thread: EntityId,
		turn: EntityId,
		cx: &mut Context<Self>,
	) {
		let (Some(profile), Some(snapshot)) = (&self.profile, &self.snapshot) else { return };
		self.automations = Panel {
			selected: None,
			run: Some(Run {
				source: RunSource {
					work,
					thread,
					turn,
					profile: profile.clone(),
					runtime_source: snapshot.runtime_source.clone(),
				},
				request: None,
				receipts: Vec::new(),
				next_after: None,
				failed: false,
			}),
		};
		self.show_automations(cx);
		self.read_automation_run(cx);
	}

	fn read_automation_run(&mut self, cx: &mut Context<Self>) {
		let Some(run) = &self.automations.run else { return };
		if run.request.is_some() || !run.source.current(self) {
			return;
		}
		let after = run.next_after;
		let source = run.source.clone();
		let request = source.clone();
		let read = cx.background_executor().spawn(async move {
			let runtime =
				tokio::runtime::Builder::new_current_thread().enable_all().build().ok()?;
			runtime.block_on(async move {
				AgentClient::new(request.profile)
					.scheduled_followup(request.work, request.thread, request.turn, after)
					.await
					.ok()
			})
		});
		let Some(run) = &mut self.automations.run else { return };
		run.failed = false;
		run.request = Some(cx.spawn(async move |surface, cx| {
			let result = read.await;
			let _ = surface.update(cx, |surface, cx| {
				if source.current(surface)
					&& let Some(run) = surface
						.automations
						.run
						.as_mut()
						.filter(|run| run.source == source && run.next_after == after)
				{
					run.request = None;
					if let Some(AgentScheduledFollowupResult::Available {
						occurrences,
						next_after,
						..
					}) = result
					{
						run.receipts.extend(occurrences);
						run.next_after = next_after;
					} else {
						run.failed = true;
					}
					cx.notify();
				}
			});
		}));
		cx.notify();
	}

	pub(super) fn render_automations(
		&mut self,
		window: &mut Window,
		cx: &mut Context<Self>,
	) -> AnyElement {
		if self.automations.run.as_ref().is_some_and(|run| !run.source.current(self)) {
			self.automations.run = None;
		}
		let tasks = self.snapshot.as_ref().map(scheduled_tasks).unwrap_or_default();
		let selected_key = if let Some(run) = &self.automations.run {
			run.receipts.iter().find_map(ScheduleKey::recorded)
		} else {
			self.automations
				.selected
				.as_ref()
				.filter(|selected| tasks.iter().any(|task| task.key == **selected))
				.cloned()
				.or_else(|| tasks.first().map(|task| task.key.clone()))
		};
		let selected =
			selected_key.as_ref().and_then(|key| tasks.iter().find(|task| task.key == *key));
		let list = gpui::div()
			.id("automation-list")
			.debug_selector(|| "automations-list".into())
			.flex_1()
			.min_h_0()
			.min_w_0()
			.overflow_y_scroll()
			.flex()
			.flex_col()
			.gap_2()
			.child(ui_theme::settings_section_title("Scheduled tasks"))
			.when(tasks.is_empty(), |list| {
				list.child(muted("No Decodex tasks are scheduled."))
					.child(muted("Open Codex to view tasks scheduled there."))
			})
			.children(
				tasks
					.iter()
					.map(|task| schedule_row(task, Some(&task.key) == selected_key.as_ref(), cx)),
			);
		let detail = if let Some(run) = &self.automations.run {
			Some(run_details(run, self.snapshot.as_ref(), cx).into_any_element())
		} else {
			selected.map(|task| schedule_details(task).into_any_element())
		};
		let wide = window.viewport_size().width
			- gpui::px(self.workspace_sidebar_display_width(window))
			>= gpui::px(720.);
		let content =
			if wide {
				catalog_browser::panes(Some(list.into_any_element()), detail).into_any_element()
			} else {
				gpui::div()
					.flex_1()
					.min_h_0()
					.min_w_0()
					.flex()
					.flex_col()
					.gap_3()
					.child(list.when(detail.is_some(), |list| {
						list.flex_none().max_h(gpui::relative(0.35))
					}))
					.children(detail.map(|detail| {
						gpui::div().flex_1().min_h_0().min_w_0().flex().child(detail)
					}))
					.into_any_element()
			};
		gpui::div()
			.id("automations-page")
			.debug_selector(|| "automations-page".into())
			.flex_1()
			.min_h_0()
			.min_w_0()
			.flex()
			.flex_col()
			.px(gpui::px(ui_theme::CONVERSATION_INSET))
			.py_4()
			.gap_4()
			.child(
				gpui::div()
					.flex_none()
					.flex()
					.items_center()
					.justify_between()
					.child(ui_theme::settings_title("Automations"))
					.child(catalog_action(
						ui_theme::settings_button("automations-back-to-chat", "Back to chat")
							.debug_selector(|| "automations-back-to-chat".into()),
						cx,
						|surface, _, cx| surface.close_automations(cx),
					)),
			)
			.child(content)
			.into_any_element()
	}
}

fn scheduled_tasks(snapshot: &AgentSnapshotDto) -> Vec<Schedule<'_>> {
	let mut tasks = Vec::new();
	if let Some(owner_id) =
		snapshot.assistant.agent_id.as_deref().and_then(|id| EntityId::new(id).ok())
	{
		append_wakes(
			&mut tasks,
			AgentScheduledFollowupOrigin::Assistant { owner_id },
			"Assistant",
			&snapshot.assistant.wakes,
		);
	}
	for agent in snapshot.agents.iter() {
		if let Ok(owner_id) = EntityId::new(agent.id.as_str()) {
			append_wakes(
				&mut tasks,
				AgentScheduledFollowupOrigin::Agent { owner_id },
				&agent.name,
				&agent.scheduled_wakes,
			);
		}
	}
	for work in &snapshot.work_items {
		if work.status == AgentWorkStatusDto::Wait
			&& !snapshot.archived_work_ids.contains(&work.id)
			&& let Some(next) = work.next_check_at_micros
			&& let Ok(owner_id) = EntityId::new(work.id.as_str())
		{
			tasks.push(Schedule {
				key: ScheduleKey {
					origin: AgentScheduledFollowupOrigin::WorkCheck { owner_id },
					task_id: None,
				},
				owner: &work.title,
				next,
				interval: None,
				instruction: None,
			});
		}
	}
	tasks.sort_by_key(|task| (task.next, task.owner));
	tasks
}

fn append_wakes<'a>(
	tasks: &mut Vec<Schedule<'a>>,
	origin: AgentScheduledFollowupOrigin,
	owner: &'a str,
	wakes: &'a [AssistantWake],
) {
	tasks.extend(wakes.iter().filter_map(|wake| {
		Some(Schedule {
			key: ScheduleKey { origin: origin.clone(), task_id: Some(wake.id.clone()) },
			owner,
			next: wake.due_at_micros?,
			interval: wake.interval_seconds,
			instruction: Some(&wake.instruction),
		})
	}));
}

fn schedule_row(task: &Schedule<'_>, selected: bool, cx: &mut Context<AgentSurface>) -> AnyElement {
	let key = task.key.clone();
	let stable = serde_json::json!([key.origin, key.task_id]).to_string();
	let task_label = display(task.key.task_id.as_deref())
		.unwrap_or(if task.key.task_id.is_some() { "Scheduled task" } else { "Scheduled check" });
	let label = format!("View schedule for {} ({task_label})", task.owner);
	let row = gpui::div()
		.id(SharedString::from(format!("automation-{stable}")))
		.debug_selector(|| "automations-task-row".into())
		.aria_label(label)
		.role(gpui::Role::Button)
		.tab_index(0)
		.cursor_pointer()
		.flex_none()
		.min_w_0()
		.flex()
		.flex_col()
		.gap_1()
		.p_2()
		.rounded(gpui::px(5.))
		.hover(|row| row.bg(ui_theme::rgba(ui_theme::HOVER_FILL)))
		.focus(|row| row.bg(ui_theme::rgba(ui_theme::HOVER_FILL)))
		.when(selected, |row| row.bg(ui_theme::rgba(ui_theme::SELECTED_FILL)))
		.child(
			gpui::div()
				.truncate()
				.font_weight(gpui::FontWeight::MEDIUM)
				.child(task.owner.to_owned()),
		)
		.children([task_label.to_owned(), ui_time::timestamp(task.next)].map(|text| {
			ui_theme::metric_text()
				.text_color(ui_theme::rgb(ui_theme::TEXT_MUTED))
				.truncate()
				.child(text)
		}));
	catalog_action(row, cx, move |surface, _, cx| {
		surface.automations.run = None;
		surface.automations.selected = Some(key.clone());
		cx.notify();
	})
}

fn details_pane(id: &'static str, title: &'static str) -> Stateful<Div> {
	gpui::div()
		.id(id)
		.debug_selector(move || id.into())
		.flex_1()
		.min_h_0()
		.min_w_0()
		.overflow_y_scroll()
		.flex()
		.flex_col()
		.gap_3()
		.child(ui_theme::settings_section_title(title))
}

fn schedule_details(task: &Schedule<'_>) -> Stateful<Div> {
	details_pane("automations-task-details", "Task details")
		.child(detail(owner_label(&task.key.origin), task.owner.to_owned()))
		.child(detail("Next run (local time)", ui_time::timestamp(task.next)))
		.children(task.interval.map(|seconds| detail("Repeat interval", interval(seconds))))
		.children(display(task.key.task_id.as_deref()).map(|id| detail("Task ID", id.to_owned())))
		.children(display(task.instruction).map(|text| detail("Instruction", text.to_owned())))
}

fn run_details(
	run: &Run,
	snapshot: Option<&AgentSnapshotDto>,
	cx: &mut Context<AgentSurface>,
) -> Stateful<Div> {
	let button = if run.failed { "Retry" } else { "Show more" };
	details_pane("automations-run-details", "Scheduled run")
		.children(run.receipts.iter().map(|receipt| receipt_details(receipt, snapshot)))
		.when(run.request.is_some(), |pane| {
			pane.child(ui_loading::loading("Loading scheduled run"))
		})
		.when(run.failed, |pane| pane.child(muted("Could not load the scheduled run.")))
		.when(run.request.is_none() && (run.failed || run.next_after.is_some()), |pane| {
			pane.child(
				gpui::div().flex().child(catalog_action(
					ui_theme::settings_button("automations-runs-more", button)
						.debug_selector(|| "automations-runs-more".into()),
					cx,
					|surface, _, cx| surface.read_automation_run(cx),
				)),
			)
		})
}

fn receipt_details(
	receipt: &AgentScheduledFollowupOccurrence,
	snapshot: Option<&AgentSnapshotDto>,
) -> Div {
	gpui::div()
		.debug_selector(|| "automations-occurrence".into())
		.flex_none()
		.flex()
		.flex_col()
		.gap_3()
		.children(
			snapshot
				.and_then(|snapshot| origin_name(snapshot, &receipt.origin))
				.map(|owner| detail(owner_label(&receipt.origin), owner.to_owned())),
		)
		.child(detail("Scheduled for (local time)", ui_time::timestamp(receipt.due_at_micros)))
		.children(
			receipt.interval_seconds.map(|seconds| detail("Repeat interval", interval(seconds))),
		)
		.children(receipt.task_id.as_ref().map(|id| detail("Task ID", id.as_str().to_owned())))
		.children(
			receipt
				.instruction
				.as_ref()
				.map(|text| detail("Instruction", text.as_str().to_owned())),
		)
		.when(receipt.instruction_truncated, |pane| {
			pane.child(muted("Instruction preview shortened."))
		})
}

fn origin_name<'a>(
	snapshot: &'a AgentSnapshotDto,
	origin: &AgentScheduledFollowupOrigin,
) -> Option<&'a str> {
	match origin {
		AgentScheduledFollowupOrigin::Assistant { .. } => Some("Assistant"),
		AgentScheduledFollowupOrigin::Agent { owner_id } => snapshot
			.agents
			.iter()
			.find(|agent| agent.id == owner_id.as_str())
			.map(|agent| agent.name.as_str()),
		AgentScheduledFollowupOrigin::WorkCheck { owner_id } => snapshot
			.work_items
			.iter()
			.find(|work| work.id == owner_id.as_str())
			.map(|work| work.title.as_str()),
	}
}

fn owner_label(origin: &AgentScheduledFollowupOrigin) -> &'static str {
	match origin {
		AgentScheduledFollowupOrigin::WorkCheck { .. } => "Work",
		_ => "Owner",
	}
}

fn display(text: Option<&str>) -> Option<&str> {
	text.filter(|text| !text.trim().is_empty() && !contains_credential_material(text))
}

fn detail(label: &'static str, value: String) -> Div {
	gpui::div().min_w_0().flex().flex_col().gap_1().child(muted(label)).child(value)
}

fn interval(seconds: u32) -> String {
	let (unit, label) = [(3_600, "hour"), (60, "minute"), (1, "second")]
		.into_iter()
		.find(|(unit, _)| seconds.is_multiple_of(*unit))
		.unwrap_or((1, "second"));
	let count = seconds / unit;
	format!("{count} {label}{}", if count == 1 { "" } else { "s" })
}

#[cfg(test)]
mod tests {
	use decodex_protocol::{WireText, work::Agent};

	use super::*;

	#[gpui::test]
	fn inventory_uses_exact_owner_and_keeps_completed_runs_out_of_the_schedule(
		cx: &mut gpui::TestAppContext,
	) {
		let (surface, visual) = cx.add_window_view(|_, cx| AgentSurface::new(cx));
		surface.update(visual, |surface, cx| {
			surface.visual_workspace_fixture(cx);
			let snapshot = surface.snapshot.as_mut().unwrap();
			let wake = |id: &str, due| AssistantWake {
				id: id.into(),
				instruction: "Check the review queue.".into(),
				authority_event_id: 1,
				due_at_micros: due,
				interval_seconds: Some(86_400),
			};
			snapshot.assistant.agent_id = Some("agent".into());
			snapshot.assistant.wakes = vec![wake("same-id", Some(30)), wake("past", None)];
			*snapshot.agents = vec![Agent {
				id: "agent".into(),
				name: "Maintainer".into(),
				native_thread_id: None,
				managed_conversation_ids: Vec::new(),
				assistant: true,
				scheduled_wakes: vec![wake("same-id", Some(20))],
			}];
			let work = &mut snapshot.work_items[0];
			work.status = AgentWorkStatusDto::Wait;
			work.next_check_at_micros = Some(10);
			let tasks = scheduled_tasks(snapshot);
			assert_eq!(tasks.iter().map(|task| task.next).collect::<Vec<_>>(), [10, 20, 30]);
			assert!(matches!(tasks[0].key.origin, AgentScheduledFollowupOrigin::WorkCheck { .. }));
			let historical = |origin| AgentScheduledFollowupOccurrence {
				occurrence_id: 1,
				task_id: Some(WireText::new("same-id").unwrap()),
				origin,
				due_at_micros: 5,
				interval_seconds: Some(86_400),
				instruction: None,
				instruction_truncated: false,
			};
			let receipt = historical(AgentScheduledFollowupOrigin::Agent {
				owner_id: EntityId::new("agent").unwrap(),
			});
			let key = ScheduleKey::recorded(&receipt).unwrap();
			assert_eq!(
				tasks
					.iter()
					.filter(|task| task.key == key)
					.map(|task| task.next)
					.collect::<Vec<_>>(),
				[20]
			);
			let removed = historical(AgentScheduledFollowupOrigin::Agent {
				owner_id: EntityId::new("removed").unwrap(),
			});
			assert!(
				!tasks
					.iter()
					.any(|task| Some(&task.key) == ScheduleKey::recorded(&removed).as_ref())
			);
		});
	}
}
