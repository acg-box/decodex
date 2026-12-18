//! The scheduled tasks saved by Decodex and the recorded deliveries opened from its chats.
use std::collections::{HashMap, HashSet};

use gpui::{
	AnyElement, Div, FontWeight, Pixels, Role, ScrollHandle, Stateful, Task,
	prelude::{
		FluentBuilder as _, InteractiveElement as _, IntoElement as _, ParentElement as _,
		StatefulInteractiveElement as _, Styled as _,
	},
};
use tokio::runtime::Builder;

use crate::{
	shell::{
		agent_surface::{
			self, AgentClient, AgentSurface, Context,
			catalog_browser::{self, ROW_INSET, Section, Sections},
			workspace::{self},
		},
		workspace_symbols::{self, Symbol},
	},
	ui_empty, ui_loading, ui_motion,
	ui_theme::{
		self, BODY_LINE_HEIGHT, BODY_SIZE, CAPTION_LINE_HEIGHT, CAPTION_SIZE, CHROME_CONTROL_SIZE,
		CONTROL_SIZE, PANEL_DIVIDER, SELECTED_FILL, TEXT_MUTED, typography,
	},
	ui_time,
};
use decodex_protocol::{
	AgentAutomationHistoryResult, AgentAutomationRun, AgentAutomationRunStatus,
	AgentAutomationSchedule, AgentScheduledFollowupOccurrence, AgentScheduledFollowupOrigin,
	AgentScheduledFollowupResult, AgentSnapshotDto, AgentWorkStatusDto, AssistantWake,
	ClientProfile, EntityId, WireText,
};

#[derive(Default)]
pub(super) struct Panel {
	selected: Option<ScheduleKey>,
	run: Option<Run>,
	linked_schedule: Option<(HistorySource, AgentScheduledFollowupOccurrence)>,
	history_source: Option<HistorySource>,
	history: History,
	details: HashMap<ScheduleKey, ScheduleDetail>,
	compact_reader: bool,
	list_scroll: ScrollHandle,
}
impl Panel {
	fn history_mut(&mut self, schedule: Option<&ScheduleKey>) -> Option<&mut History> {
		match schedule {
			Some(key) => self.details.get_mut(key).map(|detail| &mut detail.history),
			None => Some(&mut self.history),
		}
	}
}

#[derive(Clone, Eq, PartialEq)]
pub(super) struct RunSource {
	pub(super) work: EntityId,
	pub(super) thread: EntityId,
	pub(super) turn: EntityId,
	scope: HistorySource,
}
impl RunSource {
	pub(super) fn new(
		surface: &AgentSurface,
		work: EntityId,
		thread: EntityId,
		turn: EntityId,
	) -> Option<Self> {
		Some(Self { work, thread, turn, scope: HistorySource::from_surface(surface)? })
	}

	pub(super) fn current(&self, surface: &AgentSurface) -> bool {
		self.scope.current(surface)
	}

	pub(super) fn read(
		&self,
		after: Option<i64>,
		cx: &Context<AgentSurface>,
	) -> Task<Option<AgentScheduledFollowupResult>> {
		let request = self.clone();

		cx.background_executor().spawn(async move {
			let runtime = Builder::new_current_thread().enable_all().build().ok()?;

			runtime.block_on(async move {
				AgentClient::new(request.scope.profile)
					.scheduled_followup(request.work, request.thread, request.turn, after)
					.await
					.ok()
			})
		})
	}

	pub(super) fn page(
		&self,
		result: AgentScheduledFollowupResult,
	) -> Option<(Vec<AgentScheduledFollowupOccurrence>, Option<i64>)> {
		match result {
			AgentScheduledFollowupResult::Available {
				work_id,
				thread_id,
				turn_id,
				occurrences,
				next_after,
			} if work_id == self.work && thread_id == self.thread && turn_id == self.turn =>
				Some((occurrences, next_after)),
			_ => None,
		}
	}
}

#[derive(Clone, Eq, PartialEq)]
struct HistorySource {
	profile: ClientProfile,
	runtime_source: Option<EntityId>,
}
impl HistorySource {
	fn from_surface(surface: &AgentSurface) -> Option<Self> {
		Some(Self {
			profile: surface.profile.clone()?,
			runtime_source: surface.snapshot.as_ref()?.runtime_source.clone(),
		})
	}

	fn current(&self, surface: &AgentSurface) -> bool {
		surface.profile.as_ref() == Some(&self.profile)
			&& surface
				.snapshot
				.as_ref()
				.is_some_and(|snapshot| snapshot.runtime_source == self.runtime_source)
	}
}

#[derive(Default)]
struct History {
	request: Option<Task<()>>,
	runs: Vec<AgentAutomationRun>,
	next_before: Option<i64>,
	loaded: bool,
	failed: bool,
}

#[derive(Default)]
struct ScheduleDetail {
	history: History,
	selected_run: Option<i64>,
	instruction_expanded: bool,
	scroll: ScrollHandle,
}

#[derive(Clone, Debug, Eq, Hash, PartialEq)]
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

	fn query(&self) -> Option<AgentAutomationSchedule> {
		let task_id = match &self.task_id {
			Some(task_id) => Some(WireText::new(task_id.clone()).ok()?),
			None => None,
		};

		Some(AgentAutomationSchedule { origin: self.origin.clone(), task_id })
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
	owner: Option<&'a str>,
	next: Option<i64>,
	interval: Option<u32>,
	instruction: Option<&'a str>,
	instruction_truncated: bool,
}

impl AgentSurface {
	pub(super) fn open_automations(&mut self, cx: &mut Context<Self>) {
		self.automations.run = None;

		self.prepare_automation_history(None, cx);
		self.show_automations_view(cx);
	}

	pub(super) fn open_automation_run(
		&mut self,
		source: RunSource,
		receipts: Vec<AgentScheduledFollowupOccurrence>,
		next_after: Option<i64>,
		cx: &mut Context<Self>,
	) {
		self.automations.selected = None;
		self.automations.linked_schedule =
			receipts.first().map(|receipt| (source.scope.clone(), receipt.clone()));
		self.automations.run =
			Some(Run { source, request: None, receipts, next_after, failed: false });
		self.automations.compact_reader = true;

		self.prepare_automation_history(None, cx);
		self.show_automations_view(cx);
	}

	pub(crate) fn dismiss_automation_detail(&mut self, cx: &mut Context<Self>) {
		let panel = &mut self.automations;

		if panel
			.selected
			.as_ref()
			.and_then(|key| panel.details.get_mut(key))
			.and_then(|detail| detail.selected_run.take())
			.is_some()
		{
			cx.notify();
		} else if self.automations.compact_reader {
			self.automations.compact_reader = false;

			cx.notify();
		}
	}

	fn read_automation_run(&mut self, cx: &mut Context<Self>) {
		let Some(run) = &self.automations.run else { return };

		if run.request.is_some() || !run.source.current(self) {
			return;
		}

		let after = run.next_after;
		let source = run.source.clone();
		let read = source.read(after, cx);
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

					if let Some((occurrences, next_after)) =
						result.and_then(|result| source.page(result))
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

	fn open_schedule(&mut self, key: ScheduleKey, cx: &mut Context<Self>) {
		self.automations.run = None;
		self.automations.selected = Some(key);
		self.automations.compact_reader = true;

		cx.notify();
	}

	fn prepare_automation_history(
		&mut self,
		schedule: Option<ScheduleKey>,
		cx: &mut Context<Self>,
	) {
		let source = HistorySource::from_surface(self);
		let panel = &mut self.automations;

		if panel.history_source != source {
			panel.history_source = source;
			panel.history = History::default();

			panel.details.clear();
		}

		let history = match &schedule {
			Some(key) => &panel.details.entry(key.clone()).or_default().history,
			None => &panel.history,
		};

		if !history.loaded && !history.failed {
			self.read_automation_history(schedule, cx);
		}
	}

	fn read_automation_history(&mut self, schedule: Option<ScheduleKey>, cx: &mut Context<Self>) {
		let Some(source) = self.automations.history_source.clone() else { return };
		let Some(history) = self.automations.history_mut(schedule.as_ref()) else { return };

		if history.request.is_some() {
			return;
		}

		let before = history.next_before;
		let scope = match &schedule {
			Some(key) => match key.query() {
				Some(scope) => Some(scope),
				None => {
					history.failed = true;

					return;
				},
			},
			None => None,
		};
		let profile = source.profile.clone();
		let read = cx.background_executor().spawn(async move {
			let runtime = Builder::new_current_thread().enable_all().build().ok()?;

			runtime
				.block_on(async {
					let client = AgentClient::new(profile);

					match scope {
						Some(scope) => client.automation_schedule_history(scope, before).await,
						None => client.automation_history(before).await,
					}
				})
				.ok()
		});

		history.failed = false;
		history.request = Some(cx.spawn(async move |surface, cx| {
			let result = read.await;
			let _ = surface.update(cx, |surface, cx| {
				if !source.current(surface)
					|| surface.automations.history_source.as_ref() != Some(&source)
				{
					return;
				}

				let Some(history) = surface.automations.history_mut(schedule.as_ref()) else {
					return;
				};

				if history.next_before != before {
					return;
				}

				history.request = None;

				if let Some(AgentAutomationHistoryResult::Available { runs, next_before }) = result
				{
					history.loaded = true;

					history.runs.extend(runs);

					history.next_before = next_before;
				} else {
					history.failed = true;
				}

				cx.notify();
			});
		}));

		cx.notify();
	}

	pub(super) fn render_automations(
		&mut self,
		width: Pixels,
		cx: &mut Context<Self>,
	) -> AnyElement {
		if self.automations.run.as_ref().is_some_and(|run| !run.source.current(self)) {
			self.automations.run = None;
		}
		if self
			.automations
			.linked_schedule
			.as_ref()
			.is_some_and(|(source, _)| !source.current(self))
		{
			self.automations.linked_schedule = None;
		}

		self.prepare_automation_history(None, cx);

		let wide = catalog_browser::wide(width);
		let viewport = catalog_browser::Viewport::default();
		let selected_key = if let Some(run) = self.automations.run.as_ref() {
			run.receipts.iter().find_map(ScheduleKey::recorded)
		} else {
			let tasks = schedule_catalog(
				self.snapshot.as_ref(),
				&self.automations.history,
				self.automations.linked_schedule.as_ref().map(|(_, receipt)| receipt),
			);

			self.automations
				.selected
				.as_ref()
				.cloned()
				.filter(|selected| tasks.iter().any(|task| &task.key == selected))
				.or_else(|| tasks.first().filter(|_| wide).map(|task| task.key.clone()))
		};

		if self.automations.run.is_none()
			&& (wide || self.automations.compact_reader)
			&& let Some(key) = selected_key.clone()
		{
			self.prepare_automation_history(Some(key), cx);
		}

		let exact = self.automations.run.as_ref();
		let tasks = schedule_catalog(
			self.snapshot.as_ref(),
			&self.automations.history,
			self.automations.linked_schedule.as_ref().map(|(_, receipt)| receipt),
		);
		let selected =
			selected_key.as_ref().and_then(|key| tasks.iter().find(|task| task.key == *key));
		let detail = if !wide && !self.automations.compact_reader {
			None
		} else if let Some(run) = exact {
			let recorded =
				run.receipts.first().and_then(|receipt| {
					self.automations.history.runs.iter().find(|candidate| {
						candidate.occurrence.occurrence_id == receipt.occurrence_id
					})
				});

			Some(run_details(run, recorded, self.snapshot.as_ref(), wide, &viewport, cx))
		} else {
			selected.and_then(|task| {
				self.automations.details.get(&task.key).map(|detail| {
					schedule_details(
						task,
						detail,
						self.automations.history_source.is_some(),
						self.snapshot.as_ref(),
						wide,
						cx,
					)
				})
			})
		};
		let listing = wide || detail.is_none();
		let list = listing.then(|| self.automation_list(&tasks, selected_key.as_ref(), cx));
		let catalog = catalog_browser::frame("automations-page", &viewport)
			.p_4()
			.gap_3()
			.when(listing, |catalog| {
				catalog.child(
					gpui::div()
						.flex_none()
						.h(gpui::px(CHROME_CONTROL_SIZE))
						.child(ui_empty::catalog_heading(Symbol::Clock, "Automations")),
				)
			})
			.when(!listing, |catalog| {
				catalog.child(gpui::div().flex().child(agent_surface::catalog_action(
					ui_theme::settings_button("automations-back-to-list", "‹ Back to schedules"),
					cx,
					|surface, window, cx| {
						surface.automations.compact_reader = false;

						workspace::restore_shell_focus(window, cx);

						cx.notify();
					},
				)))
			})
			.child(catalog_browser::panes(list, detail))
			.children(
				exact.filter(|_| wide || !listing).and_then(|run| run_footer(run, width, cx)),
			);

		ui_motion::arrival(
			if listing { "automation-listing" } else { "automation-detail" },
			catalog,
		)
		.starting_opacity(0.55)
		.into_any_element()
	}

	fn automation_list(
		&self,
		tasks: &[Schedule<'_>],
		selected: Option<&ScheduleKey>,
		cx: &mut Context<Self>,
	) -> AnyElement {
		let mut sections = Sections::default();
		let mut list = gpui::div()
			.id("automation-list-rows")
			.size_full()
			.min_h_0()
			.overflow_y_scroll()
			.flex()
			.flex_col()
			.children(tasks.iter().map(|task| {
				let group = if task.next.is_some() { "Scheduled" } else { "Past schedules" };

				sections.row(
					&schedule_key(&task.key),
					Some(Section::Named(group)),
					schedule_row(task, selected == Some(&task.key), cx),
				)
			}));
		let history = &self.automations.history;

		if history.request.is_some() {
			list = list.child(ui_loading::loading("Loading schedules"));
		} else if history.failed {
			list = list.child(list_note("Could not load past schedules."));
		} else if tasks.is_empty() {
			list = list.child(list_note(if self.automations.history_source.is_none() {
				"Connect to Decodex to view schedules."
			} else {
				"No schedules yet."
			}));
		}
		if history.request.is_none() && (history.failed || history.next_before.is_some()) {
			list = list.child(history_button(
				"automations-older-schedules",
				if history.failed { "Retry" } else { "Find older schedules" },
				None,
				cx,
			));
		}

		catalog_browser::scrollable_list(
			"automations-list",
			"automations-scrollbar",
			"Scroll automations",
			list,
			&self.automations.list_scroll,
		)
	}
}

fn schedule_catalog<'a>(
	snapshot: Option<&'a AgentSnapshotDto>,
	history: &'a History,
	linked_schedule: Option<&'a AgentScheduledFollowupOccurrence>,
) -> Vec<Schedule<'a>> {
	let mut tasks = snapshot.map(scheduled_tasks).unwrap_or_default();
	let mut known = tasks.iter().map(|task| task.key.clone()).collect::<HashSet<_>>();
	let receipts = history.runs.iter().map(|run| &run.occurrence).chain(linked_schedule);

	for receipt in receipts {
		if let Some(key) = ScheduleKey::recorded(receipt)
			&& known.insert(key.clone())
		{
			tasks.push(Schedule {
				key,
				owner: snapshot.and_then(|snapshot| origin_name(snapshot, &receipt.origin)),
				next: None,
				interval: receipt.interval_seconds,
				instruction: receipt.instruction.as_ref().map(WireText::as_str),
				instruction_truncated: receipt.instruction_truncated,
			});
		}
	}

	tasks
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
				owner: Some(&work.title),
				next: Some(next),
				interval: None,
				instruction: None,
				instruction_truncated: false,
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
			owner: Some(owner),
			next: Some(wake.due_at_micros?),
			interval: wake.interval_seconds,
			instruction: Some(&wake.instruction),
			instruction_truncated: false,
		})
	}));
}

fn schedule_row(task: &Schedule<'_>, selected: bool, cx: &mut Context<AgentSurface>) -> AnyElement {
	let key = task.key.clone();
	let id = schedule_key(&key);
	let title = schedule_title(task);
	let owner = task.owner.filter(|owner| *owner != title);
	let mut label = title.to_owned();

	if let Some(owner) = owner {
		label.push_str(&format!(", {owner}"));
	}
	if let Some(next) = task.next {
		label.push_str(&format!(", next run {}", ui_time::timestamp(next)));
	}

	let row = catalog_browser::conversation_row(format!("automation-{id}"), selected)
		.debug_selector(move || format!("automation-schedule-{id}"))
		.aria_label(label)
		.aria_selected(selected)
		.role(Role::Button)
		.h_auto()
		.min_h(gpui::px(38.))
		.py_1()
		.when(selected, |row| row.bg(ui_theme::rgba(SELECTED_FILL)))
		.child(
			gpui::div()
				.flex_1()
				.min_w_0()
				.flex()
				.flex_col()
				.child(catalog_browser::row_title().flex_none().truncate().child(title.to_owned()))
				.children(owner.map(|owner| caption(owner.to_owned()).truncate())),
		);

	agent_surface::catalog_action(row, cx, move |surface, window, cx| {
		surface.open_schedule(key.clone(), cx);

		workspace::restore_shell_focus(window, cx);
	})
}

fn schedule_key(key: &ScheduleKey) -> String {
	serde_json::json!([key.origin, key.task_id]).to_string()
}

fn schedule_title<'a>(task: &'a Schedule<'_>) -> &'a str {
	display(task.key.task_id.as_deref()).or(task.owner).unwrap_or(match &task.key.origin {
		AgentScheduledFollowupOrigin::WorkCheck { .. } => "Scheduled check",
		_ => "Scheduled task",
	})
}

fn catalog_row(
	id: String,
	label: String,
	title: &str,
	metadata: impl Into<gpui::SharedString>,
	selected: bool,
) -> Stateful<Div> {
	catalog_browser::conversation_row(id, selected)
		.aria_label(label)
		.aria_selected(selected)
		.role(Role::Button)
		.when(selected, |row| row.bg(ui_theme::rgba(SELECTED_FILL)))
		.child(catalog_browser::row_title().truncate().child(title.to_owned()))
		.child(
			ui_theme::metric_text()
				.flex_none()
				.text_color(ui_theme::rgb(TEXT_MUTED))
				.child(metadata.into()),
		)
}

fn list_note(text: &'static str) -> Div {
	gpui::div().px(gpui::px(ROW_INSET)).child(agent_surface::muted(text))
}

fn caption(text: impl Into<gpui::SharedString>) -> Div {
	gpui::div()
		.min_w_0()
		.text_size(typography::text_size(CAPTION_SIZE))
		.line_height(typography::text_size(CAPTION_LINE_HEIGHT))
		.text_color(ui_theme::rgb(TEXT_MUTED))
		.child(text.into())
}

fn history_button(
	id: &'static str,
	label: &'static str,
	schedule: Option<ScheduleKey>,
	cx: &mut Context<AgentSurface>,
) -> Div {
	gpui::div().flex().px(gpui::px(ROW_INSET)).py_1().child(agent_surface::catalog_action(
		ui_theme::settings_button(id, label).debug_selector(move || id.into()),
		cx,
		move |surface, window, cx| {
			surface.read_automation_history(schedule.clone(), cx);

			workspace::restore_shell_focus(window, cx);
		},
	))
}

fn schedule_runs(
	key: &ScheduleKey,
	detail: &ScheduleDetail,
	connected: bool,
	snapshot: Option<&AgentSnapshotDto>,
	cx: &mut Context<AgentSurface>,
) -> Div {
	let history = &detail.history;
	let mut list = gpui::div()
		.debug_selector(|| "automations-history".into())
		.flex_none()
		.min_w_0()
		.flex()
		.flex_col()
		.gap_1()
		.child(
			gpui::div()
				.id("automation-runs-heading")
				.role(Role::Heading)
				.aria_label("Runs")
				.font_weight(FontWeight::SEMIBOLD)
				.child("Runs"),
		)
		.children(history.runs.iter().map(|run| {
			let expanded = detail.selected_run == Some(run.occurrence.occurrence_id);

			gpui::div().min_w_0().flex().flex_col().child(history_row(key, run, expanded, cx)).when(
				expanded,
				|run_row| {
					run_row.child(
						gpui::div()
							.mx_2()
							.px_2()
							.py_2()
							.child(receipt_details(&run.occurrence, snapshot)),
					)
				},
			)
		}));

	if history.request.is_some() {
		list = list.child(ui_loading::loading("Loading runs"));
	} else if history.failed {
		list = list.child(agent_surface::muted("Could not load runs for this schedule."));
	} else if !connected {
		list = list.child(agent_surface::muted("Connect to Decodex to view runs."));
	} else if history.loaded && history.runs.is_empty() {
		let message = "No runs recorded for this schedule.";

		list = list.child(
			gpui::div()
				.id("automation-no-runs")
				.role(Role::Label)
				.aria_label(message)
				.child(agent_surface::muted(message)),
		);
	}

	list.when(
		history.request.is_none() && (history.failed || history.next_before.is_some()),
		|list| {
			list.child(history_button(
				"automations-history-more",
				if history.failed { "Retry" } else { "Show older runs" },
				Some(key.clone()),
				cx,
			))
		},
	)
}

fn history_row(
	key: &ScheduleKey,
	run: &AgentAutomationRun,
	expanded: bool,
	cx: &mut Context<AgentSurface>,
) -> AnyElement {
	let receipt = &run.occurrence;
	let id = receipt.occurrence_id;
	let status = run_status(&run.status);
	let time = ui_time::timestamp(receipt.due_at_micros);
	let label = format!("Run scheduled for {time}, {status}");
	let row = catalog_row(format!("automation-run-{id}"), label, &time, status, expanded)
		.debug_selector(move || format!("automations-history-run-{id}"))
		.aria_expanded(expanded)
		.aria_description(if expanded { "Run details expanded" } else { "Run details collapsed" })
		.child(workspace_symbols::disclosure_chevron(
			format!("automation-run-chevron-{id}"),
			expanded,
		));
	let key = key.clone();

	agent_surface::catalog_action(row, cx, move |surface, _, cx| {
		let panel = &mut surface.automations;

		if let Some(detail) = panel.details.get_mut(&key) {
			panel.selected = Some(key.clone());
			panel.compact_reader = true;
			detail.selected_run = (!expanded).then_some(id);

			cx.notify();
		}
	})
}

fn run_status(status: &AgentAutomationRunStatus) -> &'static str {
	match status {
		AgentAutomationRunStatus::Delivered => "Delivered",
		AgentAutomationRunStatus::Completed => "Completed",
		AgentAutomationRunStatus::Failed => "Failed",
		AgentAutomationRunStatus::Interrupted => "Interrupted",
	}
}

fn receipt_title<'a>(
	receipt: &'a AgentScheduledFollowupOccurrence,
	owner: Option<&'a str>,
) -> &'a str {
	display(receipt.task_id.as_ref().map(|id| id.as_str())).or(owner).unwrap_or(
		match receipt.origin {
			AgentScheduledFollowupOrigin::WorkCheck { .. } => "Scheduled check",
			_ => "Scheduled task",
		},
	)
}

fn schedule_details(
	task: &Schedule<'_>,
	state: &ScheduleDetail,
	connected: bool,
	snapshot: Option<&AgentSnapshotDto>,
	wide: bool,
	cx: &mut Context<AgentSurface>,
) -> AnyElement {
	let cadence = task
		.interval
		.map_or_else(|| "Once".to_owned(), |seconds| format!("Every {}", interval(seconds)));
	let next = task.next.map_or_else(|| "No upcoming run".to_owned(), ui_time::timestamp);
	let title = catalog_browser::article(wide, schedule_title(task), None).my_0().pb_1();
	let article = gpui::div()
		.w_full()
		.min_w_0()
		.flex_none()
		.flex()
		.flex_col()
		.gap_4()
		.pb_3()
		.when(wide, |pane| pane.pl_2().pr(gpui::px(CONTROL_SIZE)))
		.child(schedule_instruction(task, state.instruction_expanded, cx))
		.child(
			gpui::div()
				.id("automation-schedule-metadata")
				.flex()
				.flex_wrap()
				.gap_x_4()
				.gap_y_2()
				.children(
					task.owner.map(|owner| detail(owner_label(&task.key.origin), owner.to_owned())),
				)
				.child(detail("Frequency", cadence))
				.child(detail("Next run", next)),
		)
		.child(
			gpui::div()
				.border_t_1()
				.border_color(ui_theme::rgba(PANEL_DIVIDER))
				.pt_3()
				.child(schedule_runs(&task.key, state, connected, snapshot, cx)),
		);

	gpui::div()
		.min_h_0()
		.min_w_0()
		.flex_1()
		.flex()
		.flex_col()
		.child(title)
		.child(catalog_browser::top_reader(
			"automations-task-details",
			"Scroll schedule and runs",
			format!("schedule-{}", schedule_key(&task.key)),
			article,
			&state.scroll,
		))
		.into_any_element()
}

fn schedule_instruction(
	task: &Schedule<'_>,
	expanded: bool,
	cx: &mut Context<AgentSurface>,
) -> Div {
	let recorded = task.next.is_none() && task.instruction.is_some();
	let text = display(task.instruction).unwrap_or(match task.key.origin {
		AgentScheduledFollowupOrigin::WorkCheck { .. } =>
			"Check in on this work at the scheduled time.",
		_ => "No instructions available.",
	});
	let text = text.trim();
	let preview_end = text
		.char_indices()
		.nth(320)
		.map(|(index, _)| index)
		.into_iter()
		.chain(text.match_indices('\n').nth(3).map(|(index, _)| index))
		.min();
	let visible = match preview_end {
		Some(end) if !expanded => format!("{}…", text[..end].trim_end()),
		_ => text.to_owned(),
	};
	let label = if recorded { "Last recorded instructions" } else { "Instructions" };

	gpui::div()
		.debug_selector(|| "automation-instructions".into())
		.min_w_0()
		.flex()
		.flex_col()
		.gap_1()
		.child(caption(label))
		.child(
			gpui::div()
				.id("automation-visible-instruction")
				.role(Role::Label)
				.aria_label(format!("{label}: {visible}"))
				.min_w_0()
				.text_size(typography::text_size(BODY_SIZE))
				.line_height(typography::text_size(BODY_LINE_HEIGHT))
				.child(visible),
		)
		.when(preview_end.is_some(), |block| {
			let key = task.key.clone();

			block.child(
				gpui::div().flex().child(agent_surface::catalog_action(
					ui_theme::settings_button(
						"automation-instruction-toggle",
						if expanded { "Show less" } else { "Show full instructions" },
					)
					.aria_expanded(expanded),
					cx,
					move |surface, _, cx| {
						if let Some(detail) = surface.automations.details.get_mut(&key) {
							detail.instruction_expanded = !expanded;

							cx.notify();
						}
					},
				)),
			)
		})
		.when(task.instruction_truncated && (expanded || preview_end.is_none()), |block| {
			block.child(caption("The saved run includes only part of these instructions."))
		})
}

fn run_details(
	run: &Run,
	history: Option<&AgentAutomationRun>,
	snapshot: Option<&AgentSnapshotDto>,
	wide: bool,
	viewport: &catalog_browser::Viewport,
	cx: &mut Context<AgentSurface>,
) -> AnyElement {
	let title = run.receipts.first().map_or("Scheduled run", |receipt| {
		let owner = snapshot.and_then(|snapshot| origin_name(snapshot, &receipt.origin));

		receipt_title(receipt, owner)
	});
	let metadata = history.map_or_else(
		|| "Scheduled run".to_owned(),
		|run| format!("Scheduled run ({})", run_status(&run.status)),
	);
	let schedule = run.receipts.iter().find_map(ScheduleKey::recorded);
	let article = catalog_browser::article(wide, title, Some(metadata))
		.children(schedule.map(|key| {
			gpui::div().flex().child(agent_surface::catalog_action(
				ui_theme::settings_button("automations-open-schedule", "View schedule"),
				cx,
				move |surface, window, cx| {
					surface.open_schedule(key.clone(), cx);

					workspace::restore_shell_focus(window, cx);
				},
			))
		}))
		.children(run.receipts.iter().map(|receipt| receipt_details(receipt, snapshot)))
		.when(run.request.is_some(), |pane| {
			pane.child(ui_loading::loading("Loading scheduled run"))
		})
		.when(run.failed, |pane| {
			pane.child(agent_surface::muted("Could not load the scheduled run."))
		});

	catalog_browser::reader(
		"automations-run-details",
		"Scroll automation details",
		format!("scheduled-run-{}-{}", run.source.thread.as_str(), run.source.turn.as_str()),
		article,
		viewport,
	)
}

fn run_footer(run: &Run, width: Pixels, cx: &mut Context<AgentSurface>) -> Option<Div> {
	(run.request.is_none() && (run.failed || run.next_after.is_some())).then(|| {
		let label = if run.failed { "Retry" } else { "Show more" };

		catalog_browser::footer(width).child(agent_surface::catalog_action(
			ui_theme::settings_button("automations-runs-more", label),
			cx,
			|surface, window, cx| {
				surface.read_automation_run(cx);

				workspace::restore_shell_focus(window, cx);
			},
		))
	})
}

fn receipt_details(
	receipt: &AgentScheduledFollowupOccurrence,
	snapshot: Option<&AgentSnapshotDto>,
) -> Stateful<Div> {
	gpui::div()
		.id(gpui::SharedString::from(format!("automation-receipt-{}", receipt.occurrence_id)))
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
			pane.child(agent_surface::muted("Instruction preview shortened."))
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
	text.filter(|text| {
		!text.trim().is_empty() && !decodex_protocol::contains_credential_material(text)
	})
}

fn detail(label: &'static str, value: String) -> Stateful<Div> {
	gpui::div()
		.id(label)
		.role(Role::Label)
		.aria_label(format!("{label}: {value}"))
		.min_w_0()
		.flex()
		.flex_col()
		.gap_1()
		.child(agent_surface::muted(label))
		.child(value)
}

fn interval(seconds: u32) -> String {
	let (unit, label) = [(86_400, "day"), (3_600, "hour"), (60, "minute"), (1, "second")]
		.into_iter()
		.find(|(unit, _)| seconds.is_multiple_of(*unit))
		.unwrap_or((1, "second"));
	let count = seconds / unit;

	format!("{count} {label}{}", if count == 1 { "" } else { "s" })
}

#[cfg(test)]
mod tests {
	use futures_util::StreamExt as _;
	use tokio_tungstenite::tungstenite::Message;

	use crate::{
		shell::{
			agent_surface::{
				automations::{
					AgentAutomationHistoryResult, AgentAutomationRun, AgentAutomationRunStatus,
					AgentScheduledFollowupOccurrence, AgentScheduledFollowupOrigin, AgentSurface,
					AgentWorkStatusDto, AssistantWake, EntityId, ScheduleKey,
				},
				wire_test_support,
			},
			tests,
		},
		ui_frame,
	};
	use decodex_protocol::{
		ClientMessage, QueryPayload, QueryResultPayload, WireText, work::Agent,
	};

	#[gpui::test]
	fn automations_groups_and_pages_runs_by_their_exact_schedule(cx: &mut gpui::TestAppContext) {
		let (_root, profile, server) = wire_test_support::fixture(serve_automation_history);
		let (shell, visual) = tests::open_shell(cx);
		let surface = shell.read_with(visual, |shell, _| shell.agent.clone());

		visual.simulate_resize(gpui::size(gpui::px(1_280.), gpui::px(820.)));

		surface.update(visual, |surface, cx| {
			surface.visual_workspace_fixture(cx);

			surface.profile = Some(profile);
			*surface.snapshot.as_mut().unwrap().agents = vec![Agent {
				id: "known-agent".into(),
				name: "Maintainer".into(),
				native_thread_id: None,
				managed_conversation_ids: Vec::new(),
				assistant: false,
				scheduled_wakes: Vec::new(),
			}];

			assert!(super::scheduled_tasks(surface.snapshot.as_ref().unwrap()).is_empty());

			surface.open_automations(cx);
		});

		verify_automation_run_pages(visual);

		let recent = visual.debug_bounds("automations-history-run-105").expect("scoped run");
		let list = visual.debug_bounds("automations-list").unwrap();
		let instruction =
			visual.debug_bounds("automation-instructions").expect("plan instructions");

		assert!(list.right() <= recent.left());
		assert!(instruction.bottom() <= recent.top());
		assert!(visual.debug_bounds("workspace-overlay-panel").is_none());
		assert!(visual.debug_bounds("automations-history-run-104").is_none());

		visual.simulate_click(recent.center(), Default::default());
		visual.update(crate::ui_frame::draw_current_frame);

		assert!(visual.debug_bounds("automations-occurrence").is_some());

		visual.simulate_click(recent.center(), Default::default());
		visual.update(crate::ui_frame::draw_current_frame);

		assert!(visual.debug_bounds("automations-occurrence").is_none());

		let more =
			visual.debug_bounds("automations-history-more").expect("older runs in this schedule");

		visual.simulate_click(more.center(), Default::default());
		visual.run_until_parked();
		visual.update(crate::ui_frame::draw_current_frame);

		let recent = visual.debug_bounds("automations-history-run-105").unwrap();
		let older = visual.debug_bounds("automations-history-run-101").unwrap();

		assert!(recent.top() < older.top());
		assert!(visual.debug_bounds("automations-history-more").is_none());

		visual.simulate_click(recent.center(), Default::default());
		visual.update(crate::ui_frame::draw_current_frame);
		visual.simulate_resize(gpui::size(gpui::px(740.), gpui::px(820.)));
		visual.update(crate::ui_frame::draw_current_frame);

		assert!(visual.debug_bounds("automations-list").is_none());
		assert!(visual.debug_bounds("automations-occurrence").is_some());

		let back = visual.debug_bounds("automations-back-to-list").expect("compact Back to list");

		visual.simulate_click(back.center(), Default::default());
		visual.update(crate::ui_frame::draw_current_frame);

		assert!(visual.debug_bounds("automations-history-run-105").is_none());

		let different = visual
			.debug_bounds(
				r#"automation-schedule-[{"kind":"agent","owner_id":"removed-agent"},"Review queue"]"#,
			)
			.expect("the same schedule name belongs to a different owner");

		visual.simulate_click(different.center(), Default::default());
		visual.run_until_parked();
		visual.update(crate::ui_frame::draw_current_frame);

		assert!(visual.debug_bounds("automations-history-run-104").is_some());
		assert!(visual.debug_bounds("automations-history-run-105").is_none());
		assert!(visual.debug_bounds("automations-history-run-101").is_none());

		visual.simulate_keystrokes("escape");
		visual.update(crate::ui_frame::draw_current_frame);

		assert!(visual.debug_bounds("workspace-overlay-panel").is_none());
		assert!(visual.debug_bounds("automations-page").is_some());
		assert!(visual.debug_bounds("automations-list").is_some());

		let original = visual
			.debug_bounds(
				r#"automation-schedule-[{"kind":"agent","owner_id":"known-agent"},"Review queue"]"#,
			)
			.expect("original schedule");

		visual.simulate_click(original.center(), Default::default());
		visual.update(crate::ui_frame::draw_current_frame);

		assert!(visual.debug_bounds("automations-history-run-105").is_some());
		assert!(visual.debug_bounds("automations-history-run-101").is_some());
		assert!(visual.debug_bounds("automations-history-run-104").is_none());
		assert!(visual.debug_bounds("automations-occurrence").is_some());

		server.join().unwrap();
	}

	fn verify_automation_run_pages(visual: &mut gpui::VisualTestContext) {
		visual.simulate_accessibility_activation();
		visual.update(crate::ui_frame::draw_current_frame);
		visual.run_until_parked();

		visual.update(|window, cx| {
			ui_frame::draw_current_frame(window, cx);

			let tree = window.debug_a11y_tree_json().expect("accessible grouped schedule");
			let tree: serde_json::Value = serde_json::from_str(&tree).unwrap();
			let nodes = tree["nodes"].as_object().unwrap();

			for label in [
				"Automations",
				"Past schedules",
				"Review queue, Maintainer",
				"Runs",
				"Last recorded instructions: Review the queue",
				"Frequency: Every 1 minute",
			] {
				assert!(nodes.values().any(|node| node["aria"]["label"] == label), "{label}");
			}
		});
	}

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

			let tasks = super::scheduled_tasks(snapshot);

			assert_eq!(
				tasks.iter().map(|task| task.next).collect::<Vec<_>>(),
				[Some(10), Some(20), Some(30)]
			);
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
				[Some(20)]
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

	async fn serve_automation_history(listener: tokio::net::UnixListener) {
		let run = |occurrence_id, owner, status| AgentAutomationRun {
			work_id: EntityId::new("preserved-work").unwrap(),
			thread_id: EntityId::new("preserved-thread").unwrap(),
			turn_id: EntityId::new(format!("turn-{occurrence_id}")).unwrap(),
			occurrence: AgentScheduledFollowupOccurrence {
				occurrence_id,
				origin: AgentScheduledFollowupOrigin::Agent {
					owner_id: EntityId::new(owner).unwrap(),
				},
				task_id: Some(WireText::new("Review queue").unwrap()),
				due_at_micros: 1_765_000_000_000_000 + occurrence_id * 60_000_000,
				interval_seconds: Some(60),
				instruction: Some(WireText::new("Review the queue").unwrap()),
				instruction_truncated: false,
			},
			status,
		};
		let recent = run(105, "known-agent", AgentAutomationRunStatus::Completed);
		let other = run(104, "removed-agent", AgentAutomationRunStatus::Interrupted);
		let older = run(101, "known-agent", AgentAutomationRunStatus::Failed);

		for (scope, before, runs, next_before) in [
			(None, None, vec![recent.clone(), other.clone()], None),
			(Some("known-agent"), None, vec![recent], Some(105)),
			(Some("known-agent"), Some(105), vec![older], None),
			(Some("removed-agent"), None, vec![other], None),
		] {
			loop {
				let mut socket = wire_test_support::accept(&listener).await;
				let Message::Text(text) = socket.next().await.unwrap().unwrap() else {
					panic!("text query")
				};
				let ClientMessage::Query(query) = serde_json::from_str(&text).unwrap() else {
					panic!("query")
				};

				match query.payload {
					QueryPayload::GetAgentAutomationHistory { before: requested } => {
						assert!(scope.is_none());
						assert_eq!(requested, before);
					},
					QueryPayload::GetAgentAutomationScheduleHistory {
						schedule,
						before: requested,
					} => {
						assert_eq!(Some(schedule.origin.owner_id().as_str()), scope);
						assert!(matches!(
							schedule.origin,
							AgentScheduledFollowupOrigin::Agent { .. }
						));
						assert_eq!(schedule.task_id.as_ref().unwrap().as_str(), "Review queue");
						assert_eq!(requested, before);
					},
					_ => {
						socket.close(None).await.unwrap();

						continue;
					},
				}

				wire_test_support::answer_query(
					&mut socket,
					query.query_id,
					QueryResultPayload::AgentAutomationHistory(
						AgentAutomationHistoryResult::Available { runs, next_before },
					),
				)
				.await;

				break;
			}
		}
	}
}
