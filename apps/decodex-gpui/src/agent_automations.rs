//! The scheduled tasks saved by Decodex and the recorded deliveries opened from its chats.
use decodex_protocol::{
	AgentAutomationHistoryResult, AgentAutomationRun, AgentAutomationRunStatus,
	AgentScheduledFollowupOccurrence, AgentScheduledFollowupOrigin, AgentScheduledFollowupResult,
	AgentSnapshotDto, AgentWorkStatusDto, AssistantWake, ClientProfile, EntityId,
	contains_credential_material,
};
use gpui::{AnyElement, Div, Pixels, ScrollHandle, Stateful, Task, prelude::*};

use super::{
	AgentClient, AgentSurface, Catalog, CatalogEvent, Context, catalog_action, catalog_browser,
	muted,
};
use crate::{shell::workspace_symbols::Symbol, ui_loading, ui_motion, ui_theme, ui_time};

#[derive(Default)]
pub(super) struct Panel {
	selected: Option<ScheduleKey>,
	run: Option<Run>,
	history: History,
	selected_run: Option<i64>,
	compact_reader: bool,
	list_scroll: ScrollHandle,
}

#[derive(Clone, PartialEq, Eq)]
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
	source: Option<HistorySource>,
	request: Option<Task<()>>,
	runs: Vec<AgentAutomationRun>,
	next_before: Option<i64>,
	loaded: bool,
	failed: bool,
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
			let runtime =
				tokio::runtime::Builder::new_current_thread().enable_all().build().ok()?;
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
		crate::frame_trace::popup_event("open_requested", Some("automations"), true);
		self.automations = Panel::default();
		self.prepare_automation_history(cx);
		cx.emit(CatalogEvent::Open(Catalog::Automations));
		cx.notify();
	}

	pub(crate) fn close_automation_catalog(&mut self, cx: &mut Context<Self>) {
		self.automations = Panel::default();
		cx.notify();
	}

	pub(super) fn open_automation_run(
		&mut self,
		source: RunSource,
		receipts: Vec<AgentScheduledFollowupOccurrence>,
		next_after: Option<i64>,
		cx: &mut Context<Self>,
	) {
		self.automations.selected = None;
		self.automations.selected_run = None;
		self.automations.run =
			Some(Run { source, request: None, receipts, next_after, failed: false });
		self.automations.compact_reader = true;
		self.prepare_automation_history(cx);
		cx.emit(CatalogEvent::Open(Catalog::Automations));
		cx.notify();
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

	fn prepare_automation_history(&mut self, cx: &mut Context<Self>) {
		let source = HistorySource::from_surface(self);
		if self.automations.history.source != source {
			self.automations.history = History { source, ..History::default() };
			self.automations.selected_run = None;
		}
		let history = &self.automations.history;
		if !history.loaded && !history.failed {
			self.read_automation_history(cx);
		}
	}

	fn read_automation_history(&mut self, cx: &mut Context<Self>) {
		let history = &mut self.automations.history;
		let Some(source) = history.source.clone().filter(|_| history.request.is_none()) else {
			return;
		};
		let before = history.next_before;
		let profile = source.profile.clone();
		let read = cx.background_executor().spawn(async move {
			let runtime =
				tokio::runtime::Builder::new_current_thread().enable_all().build().ok()?;
			runtime.block_on(AgentClient::new(profile).automation_history(before)).ok()
		});
		history.failed = false;
		history.request = Some(cx.spawn(async move |surface, cx| {
			let result = read.await;
			let _ = surface.update(cx, |surface, cx| {
				if !source.current(surface) {
					return;
				}
				let history = &mut surface.automations.history;
				if history.source.as_ref() != Some(&source) || history.next_before != before {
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
		self.prepare_automation_history(cx);
		let wide = catalog_browser::wide(width);
		let viewport = catalog_browser::Viewport::default();
		let tasks = self.snapshot.as_ref().map(scheduled_tasks).unwrap_or_default();
		let history = &self.automations.history;
		let exact = self.automations.run.as_ref();
		let selected_run = exact
			.and_then(|run| run.receipts.first().map(|receipt| receipt.occurrence_id))
			.or(self.automations.selected_run)
			.and_then(|id| history.runs.iter().find(|run| run.occurrence.occurrence_id == id));
		let selected_key = if selected_run.is_some() {
			None
		} else if let Some(run) = exact {
			run.receipts.iter().find_map(ScheduleKey::recorded)
		} else {
			self.automations
				.selected
				.as_ref()
				.filter(|selected| tasks.iter().any(|task| task.key == **selected))
				.cloned()
				.or_else(|| tasks.first().filter(|_| wide).map(|task| task.key.clone()))
		};
		let selected =
			selected_key.as_ref().and_then(|key| tasks.iter().find(|task| task.key == *key));
		let selected_run = selected_run.or_else(|| {
			history.runs.first().filter(|_| wide && selected.is_none() && exact.is_none())
		});
		let detail = if !wide && !self.automations.compact_reader {
			None
		} else if let Some(run) = exact {
			Some(run_details(run, selected_run, self.snapshot.as_ref(), wide, &viewport))
		} else if let Some(run) = selected_run {
			Some(history_details(run, self.snapshot.as_ref(), wide, &viewport))
		} else {
			selected.map(|task| schedule_details(task, wide, &viewport))
		};
		let listing = wide || detail.is_none();
		let list =
			listing.then(|| self.automation_list(&tasks, selected_key.as_ref(), selected_run, cx));
		let catalog = catalog_browser::frame("automations-page", &viewport)
			.when(listing, |catalog| {
				catalog.child(
					gpui::div()
						.flex_none()
						.h(gpui::px(ui_theme::CHROME_CONTROL_SIZE))
						.when(wide, |row| row.w(gpui::relative(catalog_browser::LIST_FRACTION)))
						.child(crate::ui_empty::catalog_heading(Symbol::Clock, "Automations")),
				)
			})
			.when(!listing, |catalog| {
				catalog.child(catalog_browser::back(
					"automations-back-to-list",
					"Back to automations list",
					cx,
					|surface, _, cx| {
						surface.automations.compact_reader = false;
						cx.notify();
					},
				))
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
		selected_run: Option<&AgentAutomationRun>,
		cx: &mut Context<Self>,
	) -> AnyElement {
		let mut sections = catalog_browser::Sections::default();
		let scheduled = Some(catalog_browser::Section::Named("Scheduled tasks"));
		let list = gpui::div()
			.id("automation-list-rows")
			.size_full()
			.min_h_0()
			.overflow_y_scroll()
			.flex()
			.flex_col()
			.children(tasks.iter().enumerate().map(|(index, task)| {
				sections.row(
					&format!("schedule-{index}"),
					scheduled,
					schedule_row(task, selected == Some(&task.key), cx),
				)
			}));
		let list = if tasks.is_empty() {
			list.child(sections.row(
				"schedule-empty",
				scheduled,
				list_note("No Decodex tasks are scheduled."),
			))
		} else {
			list
		};
		catalog_browser::scrollable_list(
			"automations-list",
			"automations-scrollbar",
			"Scroll automations",
			list.child(history_list(
				&mut sections,
				&self.automations.history,
				self.snapshot.as_ref(),
				selected_run.map(|run| run.occurrence.occurrence_id),
				cx,
			)),
			&self.automations.list_scroll,
		)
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
	let title = schedule_title(task);
	let time = ui_time::timestamp(task.next);
	let label = if title == task.owner {
		format!("{title}, next run {time}")
	} else {
		format!("{title}, {}, next run {time}", task.owner)
	};
	let row =
		catalog_row(format!("automation-{}", schedule_key(&key)), label, title, time, selected)
			.debug_selector(|| "automations-task-row".into());
	catalog_action(row, cx, move |surface, _, cx| {
		surface.automations.run = None;
		surface.automations.selected_run = None;
		surface.automations.selected = Some(key.clone());
		surface.automations.compact_reader = true;
		cx.notify();
	})
}

fn schedule_key(key: &ScheduleKey) -> String {
	serde_json::json!([key.origin, key.task_id]).to_string()
}

fn schedule_title<'a>(task: &'a Schedule<'_>) -> &'a str {
	display(task.key.task_id.as_deref()).unwrap_or(task.owner)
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
		.role(gpui::Role::Button)
		.when(selected, |row| row.bg(ui_theme::rgba(ui_theme::SELECTED_FILL)))
		.child(catalog_browser::row_title().truncate().child(title.to_owned()))
		.child(
			ui_theme::metric_text()
				.flex_none()
				.text_color(ui_theme::rgb(ui_theme::TEXT_MUTED))
				.child(metadata.into()),
		)
}

fn list_note(text: &'static str) -> Div {
	gpui::div().px(gpui::px(catalog_browser::ROW_INSET)).child(muted(text))
}

fn history_list(
	sections: &mut catalog_browser::Sections,
	history: &History,
	snapshot: Option<&AgentSnapshotDto>,
	selected: Option<i64>,
	cx: &mut Context<AgentSurface>,
) -> Div {
	let section = Some(catalog_browser::Section::Named("Run history"));
	let mut list = gpui::div()
		.debug_selector(|| "automations-history".into())
		.flex_none()
		.min_w_0()
		.flex()
		.flex_col()
		.children(history.runs.iter().map(|run| {
			let id = run.occurrence.occurrence_id;
			sections.row(&format!("run-{id}"), section, history_row(run, snapshot, selected, cx))
		}));
	let state = if history.request.is_some() {
		Some(ui_loading::loading("Loading run history").into_any_element())
	} else if history.failed {
		Some(list_note("Could not load run history.").into_any_element())
	} else if history.source.is_none() {
		Some(list_note("Connect to Decodex to view run history.").into_any_element())
	} else if history.loaded && history.runs.is_empty() {
		Some(list_note("No scheduled runs have been recorded.").into_any_element())
	} else {
		None
	};
	if let Some(state) = state {
		list = list.child(sections.row("run-state", section, state));
	}
	list.when(
		history.request.is_none() && (history.failed || history.next_before.is_some()),
		|list| {
			let button = if history.failed { "Retry" } else { "Show older runs" };
			list.child(
				gpui::div().flex().child(catalog_action(
					ui_theme::settings_button("automations-history-more", button)
						.debug_selector(|| "automations-history-more".into()),
					cx,
					|surface, _, cx| surface.read_automation_history(cx),
				)),
			)
		},
	)
}

fn history_row(
	run: &AgentAutomationRun,
	snapshot: Option<&AgentSnapshotDto>,
	selected: Option<i64>,
	cx: &mut Context<AgentSurface>,
) -> AnyElement {
	let receipt = &run.occurrence;
	let id = receipt.occurrence_id;
	let owner = snapshot.and_then(|snapshot| origin_name(snapshot, &receipt.origin));
	let title = receipt_title(receipt, owner);
	let status = run_status(&run.status);
	let time = ui_time::timestamp(receipt.due_at_micros);
	let label = if let Some(owner) = owner.filter(|owner| *owner != title) {
		format!("{title}, {owner}, {status}, scheduled for {time}")
	} else {
		format!("{title}, {status}, scheduled for {time}")
	};
	let row =
		catalog_row(format!("automation-run-{id}"), label, title, status, selected == Some(id))
			.debug_selector(move || format!("automations-history-run-{id}"));
	catalog_action(row, cx, move |surface, _, cx| {
		surface.automations.run = None;
		surface.automations.selected_run = Some(id);
		surface.automations.compact_reader = true;
		cx.notify();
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
	wide: bool,
	viewport: &catalog_browser::Viewport,
) -> AnyElement {
	let article =
		catalog_browser::article(wide, schedule_title(task), Some("Scheduled task".into()))
			.child(detail(owner_label(&task.key.origin), task.owner.to_owned()))
			.child(detail("Next run (local time)", ui_time::timestamp(task.next)))
			.children(task.interval.map(|seconds| detail("Repeat interval", interval(seconds))))
			.children(
				display(task.key.task_id.as_deref()).map(|id| detail("Task ID", id.to_owned())),
			)
			.children(display(task.instruction).map(|text| detail("Instruction", text.to_owned())));
	catalog_browser::reader(
		"automations-task-details",
		"Scroll automation details",
		format!("schedule-{}", schedule_key(&task.key)),
		article,
		viewport,
	)
}

fn history_details(
	run: &AgentAutomationRun,
	snapshot: Option<&AgentSnapshotDto>,
	wide: bool,
	viewport: &catalog_browser::Viewport,
) -> AnyElement {
	let receipt = &run.occurrence;
	let owner = snapshot.and_then(|snapshot| origin_name(snapshot, &receipt.origin));
	let article = catalog_browser::article(
		wide,
		receipt_title(receipt, owner),
		Some(format!("Scheduled run ({})", run_status(&run.status))),
	)
	.child(receipt_details(receipt, snapshot));
	catalog_browser::reader(
		"automations-run-details",
		"Scroll automation details",
		format!("history-{}", receipt.occurrence_id),
		article,
		viewport,
	)
}

fn run_details(
	run: &Run,
	history: Option<&AgentAutomationRun>,
	snapshot: Option<&AgentSnapshotDto>,
	wide: bool,
	viewport: &catalog_browser::Viewport,
) -> AnyElement {
	let title = run.receipts.first().map_or("Scheduled run", |receipt| {
		let owner = snapshot.and_then(|snapshot| origin_name(snapshot, &receipt.origin));
		receipt_title(receipt, owner)
	});
	let metadata = history.map_or_else(
		|| "Scheduled run".to_owned(),
		|run| format!("Scheduled run ({})", run_status(&run.status)),
	);
	let article = catalog_browser::article(wide, title, Some(metadata))
		.children(run.receipts.iter().map(|receipt| receipt_details(receipt, snapshot)))
		.when(run.request.is_some(), |pane| {
			pane.child(ui_loading::loading("Loading scheduled run"))
		})
		.when(run.failed, |pane| pane.child(muted("Could not load the scheduled run.")));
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
		catalog_browser::footer(width).child(catalog_action(
			ui_theme::settings_button("automations-runs-more", label),
			cx,
			|surface, _, cx| surface.read_automation_run(cx),
		))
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
	use decodex_protocol::{
		ClientMessage, QueryPayload, QueryResultPayload, WireText, work::Agent,
	};
	use futures_util::StreamExt as _;
	use tokio_tungstenite::tungstenite::Message;

	use super::*;
	use crate::shell::agent_surface::wire_test_support;

	#[gpui::test]
	fn automations_shows_retained_runs_without_active_schedules(cx: &mut gpui::TestAppContext) {
		let (_root, profile, server) = wire_test_support::fixture(|listener| async move {
			for (receipt_id, before, more) in [(105, None, Some(105)), (101, Some(105), None)] {
				loop {
					let mut socket = wire_test_support::accept(&listener).await;
					let Message::Text(text) = socket.next().await.unwrap().unwrap() else {
						panic!("text query")
					};
					let ClientMessage::Query(query) = serde_json::from_str(&text).unwrap() else {
						panic!("query")
					};
					let QueryPayload::GetAgentAutomationHistory { before: requested } =
						query.payload
					else {
						socket.close(None).await.unwrap();
						continue;
					};
					assert_eq!(requested, before);
					wire_test_support::answer_query(
						&mut socket,
						query.query_id,
						QueryResultPayload::AgentAutomationHistory(
							AgentAutomationHistoryResult::Available {
								runs: vec![AgentAutomationRun {
									work_id: EntityId::new("preserved-work").unwrap(),
									thread_id: EntityId::new("preserved-thread").unwrap(),
									turn_id: EntityId::new("preserved-turn").unwrap(),
									occurrence: AgentScheduledFollowupOccurrence {
										occurrence_id: receipt_id,
										origin: AgentScheduledFollowupOrigin::Agent {
											owner_id: EntityId::new(if receipt_id == 105 {
												"known-agent"
											} else {
												"removed-agent"
											})
											.unwrap(),
										},
										task_id: Some(
											WireText::new(format!("retired-task-{receipt_id}"))
												.unwrap(),
										),
										due_at_micros: 1_765_000_000_000_000,
										interval_seconds: None,
										instruction: Some(
											WireText::new("Review the queue").unwrap(),
										),
										instruction_truncated: false,
									},
									status: AgentAutomationRunStatus::Completed,
								}],
								next_before: more,
							},
						),
					)
					.await;
					break;
				}
			}
		});
		let (shell, visual) = crate::shell::tests::open_shell(cx);
		let surface = shell.read_with(visual, |shell, _| shell.agent.clone());
		visual.simulate_resize(gpui::size(gpui::px(1_280.), gpui::px(820.)));
		surface.update(visual, |surface, cx| {
			surface.visual_workspace_fixture(cx);
			surface.profile = Some(profile);
			*surface.snapshot.as_mut().unwrap().agents = vec![Agent {
				id: "known-agent".into(),
				name: "New Agent".into(),
				native_thread_id: None,
				managed_conversation_ids: Vec::new(),
				assistant: false,
				scheduled_wakes: Vec::new(),
			}];
			assert!(scheduled_tasks(surface.snapshot.as_ref().unwrap()).is_empty());
			surface.open_automations(cx);
		});
		visual.simulate_accessibility_activation();
		visual.update(crate::ui_frame::draw_current_frame);
		visual.run_until_parked();
		visual.update(|window, cx| {
			crate::ui_frame::draw_current_frame(window, cx);
			let tree = window.debug_a11y_tree_json().expect("accessible run history");
			let tree: serde_json::Value = serde_json::from_str(&tree).unwrap();
			let nodes = tree["nodes"].as_object().unwrap();
			assert!(nodes.values().any(|node| {
				node["aria"]["role"] == "Dialog" && node["aria"]["label"] == "Automations"
			}));
			assert!(nodes.values().any(|node| {
				node["aria"]["label"].as_str().is_some_and(|label| {
					label.starts_with("retired-task-105, New Agent, Completed, scheduled for ")
				})
			}));
		});
		assert!(visual.debug_bounds("automations-task-row").is_none());
		let recent = visual.debug_bounds("automations-history-run-105").expect("retained run");
		let group = visual.debug_bounds("catalog-section-run-105").expect("catalog group heading");
		let preview = visual.debug_bounds("catalog-preview-title").expect("shared preview title");
		assert_eq!(recent.size.height, gpui::px(ui_theme::CONTROL_SIZE));
		assert!(group.bottom() <= recent.top());
		assert!(recent.right() <= preview.left());
		visual.simulate_click(recent.center(), Default::default());
		visual.update(crate::ui_frame::draw_current_frame);
		assert!(visual.debug_bounds("automations-occurrence").is_some());

		let more = visual.debug_bounds("automations-history-more").expect("older runs");
		visual.simulate_click(more.center(), Default::default());
		visual.run_until_parked();
		visual.update(crate::ui_frame::draw_current_frame);
		let recent = visual.debug_bounds("automations-history-run-105").expect("recent run");
		let older = visual.debug_bounds("automations-history-run-101").expect("older run");
		assert!(recent.top() < older.top());
		assert!(visual.debug_bounds("automations-occurrence").is_some());
		surface.read_with(visual, |surface, _| {
			assert_eq!(surface.automations.selected_run, Some(105));
		});
		assert!(visual.debug_bounds("automations-history-more").is_none());

		visual.simulate_resize(gpui::size(gpui::px(740.), gpui::px(820.)));
		visual.update(crate::ui_frame::draw_current_frame);
		assert!(visual.debug_bounds("automations-list").is_none());
		assert!(visual.debug_bounds("automations-occurrence").is_some());
		let back = visual.debug_bounds("automations-back-to-list").expect("compact Back to list");
		visual.simulate_click(back.center(), Default::default());
		visual.update(crate::ui_frame::draw_current_frame);
		assert!(visual.debug_bounds("workspace-overlay-panel").is_some());
		assert!(visual.debug_bounds("automations-history-run-105").is_some());
		assert!(visual.debug_bounds("automations-history-run-101").is_some());
		assert!(visual.debug_bounds("automations-occurrence").is_none());
		visual.simulate_keystrokes("escape");
		visual.update(crate::ui_frame::draw_current_frame);
		assert!(visual.debug_bounds("workspace-overlay-panel").is_none());
		server.join().unwrap();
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
