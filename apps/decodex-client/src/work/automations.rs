//! Upcoming schedules and recorded native deliveries use separate identities.
pub(crate) mod link;

use nsh_core::prelude::{
	self, AccessibilityState, Accessible, Element, FluentBuilder, FontWeight, Interactive, Memo,
	Owner, Painter, ParentElement, Points, Signal, Styled, Text, View, rgba,
};

use crate::{
	Client, catalog,
	motion::{self, scroll},
	overlay, settings, sidebar, timeline,
	work::{self, ButtonElement},
};
use decodex_protocol::{
	AgentActionDto, AgentAutomationHistoryResult, AgentAutomationRun, AgentAutomationRunStatus,
	AgentAutomationSchedule, AgentClient, AgentScheduledFollowupOccurrence,
	AgentScheduledFollowupOrigin, AgentSnapshotDto, AgentTimelineContent, AgentTimelinePage,
	AgentWorkStatusDto, AssistantCommand, AssistantWake, ClientProfile, EntityId, WireText,
};
use link::Linked;

#[derive(Clone, PartialEq)]
struct Task {
	key: AgentAutomationSchedule,
	due: Option<i64>,
	interval: Option<u32>,
	watch_work_id: Option<String>,
	on_chat_change: Option<&'static str>,
	instruction: Option<String>,
	truncated: bool,
}
impl Task {
	fn recorded(key: AgentAutomationSchedule, receipt: &AgentScheduledFollowupOccurrence) -> Self {
		Self {
			key,
			due: None,
			interval: receipt.interval_seconds,
			watch_work_id: None,
			on_chat_change: None,
			instruction: receipt.instruction.as_ref().and_then(|s| display(s.as_str())),
			truncated: receipt.instruction_truncated,
		}
	}

	fn next_label(&self) -> &'static str {
		if self.on_chat_change.is_some()
			|| self.watch_work_id.is_some()
			|| matches!(self.key.origin, AgentScheduledFollowupOrigin::WorkCheck { .. })
		{
			"Next check"
		} else {
			"Next run"
		}
	}

	fn schedule(&self) -> (&'static str, String) {
		match self.due {
			Some(due) => (self.next_label(), catalog::timestamp(due)),
			None => ("Schedule", "No upcoming run".into()),
		}
	}

	fn for_details(self, latest: Option<&AgentAutomationRun>) -> Self {
		// A link can point to an older turn. Only a live schedule supersedes its latest receipt.
		if self.due.is_none()
			&& let Some(run) = latest
		{
			Self::recorded(self.key, &run.occurrence)
		} else {
			self
		}
	}
}

#[derive(Clone, Default, PartialEq)]
struct History {
	runs: Vec<AgentAutomationRun>,
	next: Option<i64>,
	failed: bool,
	loading: bool,
}
impl History {
	// The native history cursor orders receipts newest first. A turn can contain
	// multiple deliveries and different owners can schedule the same task name.
	fn latest_by_schedule(
		&self,
	) -> std::collections::HashMap<AgentAutomationSchedule, (AgentAutomationRunStatus, i64)> {
		let mut latest = std::collections::HashMap::new();

		for run in &self.runs {
			let receipt = &run.occurrence;
			let key = AgentAutomationSchedule {
				origin: receipt.origin.clone(),
				task_id: receipt.task_id.clone(),
			};

			latest.entry(key).or_insert((run.status, receipt.due_at_micros));
		}

		latest
	}

	fn earlier(&self) -> Option<&[AgentAutomationRun]> {
		let (_, rows) = self.runs.split_first()?;

		(!rows.is_empty() || self.next.is_some() || self.loading || self.failed).then_some(rows)
	}
}

/// Each schedule keeps its own cursor and reading position for this service session.
/// Switching schedules does not discard an in-flight page.
#[derive(Clone, Copy, PartialEq)]
struct RunDetails {
	reader: Reader,
	open: Signal<Option<i64>>,
	expanded: Signal<bool>,
	saved_expanded: Signal<bool>,
	confirm: Signal<bool>,
	position: Signal<Points>,
}

#[derive(Clone, Copy, PartialEq)]
struct Reader {
	history: Signal<History>,
	request: Signal<usize>,
}
impl Reader {
	fn new(profile: ClientProfile, schedule: Option<AgentAutomationSchedule>) -> Self {
		let history = prelude::signal(History::default());
		let request = prelude::signal(0_usize);

		prelude::effect(move || {
			request.get();

			let profile = profile.clone();
			let schedule = schedule.clone();
			let before = history.with_untracked(|h| h.next);

			history.update(|h| {
				h.loading = true;
				h.failed = false;
			});
			prelude::spawn(async move {
				let result = crate::background(async move {
					let service = AgentClient::new(profile);
					let page = match schedule {
						Some(key) => service.automation_schedule_history(key, before).await,
						None => service.automation_history(before).await,
					};

					page.map_err(|_| "Could not load schedules.".to_string())
				})
				.await;

				history.update(move |h| {
					h.loading = false;

					if let Ok(Ok(AgentAutomationHistoryResult::Available { runs, next_before })) =
						result
					{
						h.runs.extend(runs);

						h.next = next_before;
					} else {
						h.failed = true;
					}
				});
			});
		});

		Self { history, request }
	}

	fn footer(self, listing: bool, empty: bool) -> View {
		let mut v = prelude::view().gap(prelude::px(4.));
		let (loading, failed, more) =
			self.history.with(|h| (h.loading, h.failed, h.next.is_some()));

		if loading {
			return v.child(work::note(if listing {
				"Loading schedules…"
			} else {
				"Loading runs…"
			}));
		}
		if failed {
			v = v.child(
				work::note(if listing {
					"Could not load past schedules."
				} else {
					"Could not load runs for this schedule."
				})
				.selectable(true),
			);
		} else if empty {
			v = v.child(work::note(if listing {
				"No schedules yet."
			} else {
				"No runs recorded for this schedule."
			}));
		}
		if failed || more {
			let label = if failed {
				"Retry"
			} else if listing {
				"Find older schedules"
			} else {
				"Show older runs"
			};

			v = v.child(
				work::actions()
					.child(work::action(label, move || self.request.update(|n| *n += 1))),
			);
		}

		v
	}
}

pub(super) fn panel(client: Client) -> View {
	let session = work::source(client);

	prelude::view().flex_1().min_w_0().min_h_0().child(prelude::dynamic(move || {
		let Some((profile, _)) = session.get() else {
			return prelude::view()
				.p(prelude::px(16.))
				.child(work::note("Connect to Decodex to view schedules."));
		};

		prelude::untracked(move || browser(client, profile))
	}))
}

fn upcoming(snapshot: &AgentSnapshotDto) -> Vec<Task> {
	let mut items = Vec::new();

	if let Some(owner_id) =
		snapshot.assistant.agent_id.as_ref().and_then(|id| EntityId::new(id).ok())
	{
		append(
			&mut items,
			AgentScheduledFollowupOrigin::Assistant { owner_id },
			&snapshot.assistant.wakes,
		);
	}

	for agent in snapshot.agents.iter() {
		if let Ok(owner_id) = EntityId::new(&agent.id) {
			append(
				&mut items,
				AgentScheduledFollowupOrigin::Agent { owner_id },
				&agent.scheduled_wakes,
			);
		}
	}
	for item in &snapshot.work_items {
		if item.status == AgentWorkStatusDto::Wait
			&& !snapshot.archived_work_ids.contains(&item.id)
			&& let Some(due) = item.next_check_at_micros
			&& let Ok(owner_id) = EntityId::new(&item.id)
		{
			items.push(Task {
				key: AgentAutomationSchedule {
					origin: AgentScheduledFollowupOrigin::WorkCheck { owner_id },
					task_id: None,
				},
				due: Some(due),
				truncated: false,
				interval: None,
				watch_work_id: None,
				on_chat_change: None,
				instruction: None,
			});
		}
	}

	items.sort_by_key(|task| task.due);

	items
}

fn append(items: &mut Vec<Task>, origin: AgentScheduledFollowupOrigin, wakes: &[AssistantWake]) {
	for wake in wakes {
		if let Some(due) = wake.due_at_micros
			&& let Ok(task_id) = WireText::new(&wake.id)
		{
			items.push(Task {
				key: AgentAutomationSchedule { origin: origin.clone(), task_id: Some(task_id) },
				due: Some(due),
				truncated: false,
				interval: wake.interval_seconds,
				watch_work_id: wake.watch_work_id.clone(),
				on_chat_change: (!wake.watch_thread_ids.is_empty()).then_some(
					if wake.review_criteria.is_some() {
						"Review drafts and request corrections"
					} else {
						"Report changes"
					},
				),
				instruction: display(&wake.instruction),
			});
		}
	}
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

fn owner<'a>(snapshot: &'a AgentSnapshotDto, origin: &'a AgentScheduledFollowupOrigin) -> &'a str {
	let id = origin.owner_id().as_str();

	match origin {
		AgentScheduledFollowupOrigin::Assistant { .. } => "Assistant",
		AgentScheduledFollowupOrigin::Agent { .. } => work::agent_name(snapshot, id),
		AgentScheduledFollowupOrigin::WorkCheck { .. } => snapshot
			.work_items
			.iter()
			.find(|item| item.id == id)
			.map_or(id, |item| item.title.as_str()),
	}
}

fn display(value: &str) -> Option<String> {
	let text = value.trim();

	(!text.is_empty() && !decodex_protocol::contains_credential_material(text))
		.then(|| text.to_owned())
}

fn catalog_entries(
	snapshot: &AgentSnapshotDto,
	runs: &[AgentAutomationRun],
	linked: &[AgentScheduledFollowupOccurrence],
) -> Vec<Task> {
	let mut tasks = upcoming(snapshot);

	for receipt in linked.iter().chain(runs.iter().map(|run| &run.occurrence)) {
		let key = AgentAutomationSchedule {
			origin: receipt.origin.clone(),
			task_id: receipt.task_id.clone(),
		};

		if !key.is_valid() || tasks.iter().any(|t| t.key == key) {
			continue;
		}

		tasks.push(Task::recorded(key, receipt));
	}

	tasks
}

fn title(snapshot: &AgentSnapshotDto, key: &AgentAutomationSchedule) -> String {
	key.task_id
		.as_ref()
		.and_then(|v| display(v.as_str()))
		.unwrap_or_else(|| owner(snapshot, &key.origin).to_owned())
}

fn schedule_pages(
	picked: Signal<Option<AgentAutomationSchedule>>,
	selected: Memo<Option<AgentAutomationSchedule>>,
	exact: Signal<bool>,
	load: impl Fn(&AgentAutomationSchedule) -> Reader + 'static,
) -> Signal<Option<RunDetails>> {
	let owner_scope = Owner::current();
	let pages =
		prelude::stored(std::collections::HashMap::<AgentAutomationSchedule, RunDetails>::new());
	let pane = prelude::signal(None::<RunDetails>);

	prelude::effect(move || {
		let key = selected.get();

		if let Some(previous) = pane.get_untracked() {
			// A pending cancellation must never follow a navigation.
			previous.confirm.set(false);
		}

		if exact.get() {
			pane.set(None);

			return;
		}
		// The initial wide preview becomes the current schedule too. Otherwise shrinking
		// the window forgets its loaded history before the user has clicked the title.
		if key.is_some() && picked.get_untracked() != key {
			picked.set(key.clone());
		}

		pane.set(key.map(|key| {
			pages.with(|pages| {
				*pages.entry(key).or_insert_with_key(|key| {
					owner_scope.run(|| RunDetails {
						reader: load(key),
						open: prelude::signal(None),
						expanded: prelude::signal(false),
						saved_expanded: prelude::signal(false),
						confirm: prelude::signal(false),
						position: prelude::signal(prelude::px(0.)),
					})
				})
			})
		}));
	});

	pane
}

fn schedule_row(
	snapshot: &AgentSnapshotDto,
	task: Task,
	current: bool,
	past: Option<(AgentAutomationRunStatus, i64)>,
	open: impl Fn(AgentAutomationSchedule) + 'static,
) -> View {
	let next_label = task.next_label();
	let key = task.key;
	let title = title(snapshot, &key);
	let owner = owner(snapshot, &key.origin).to_string();
	let label = if owner == title { title.clone() } else { format!("{title}, {owner}") };
	let scheduled = task.due.or_else(|| past.map(|(_, time)| time));
	let description = scheduled.map(|time| {
		let moment = catalog::timestamp(time);

		match past {
			Some((status, _)) => format!("{} (scheduled for {moment})", run_status(&status)),
			None => format!("{next_label} {moment}"),
		}
	});

	catalog::row(label, current, move || open(key.clone()))
		.when_some(description, |row, detail| {
			row.accessibility_description(detail.clone()).tooltip(overlay::hint(detail))
		})
		.min_h(prelude::px(38.))
		.py(prelude::px(6.))
		.gap(prelude::px(2.))
		.child(
			prelude::view()
				.flex_row()
				.items_center()
				.gap(prelude::px(8.))
				.child(work::body(title.clone()).flex_1().min_w_0().number_of_lines(2))
				.when_some(past, |v, (status, _)| {
					v.child(
						outcome(status).text_size(prelude::px(11.)).line_height(prelude::px(16.)),
					)
				}),
		)
		.when(title != owner || scheduled.is_some(), |v| {
			v.child(
				prelude::view()
					.flex_row()
					.items_center()
					.justify_between()
					.gap(prelude::px(6.))
					.when(title != owner, |v| {
						v.child(work::note(owner).flex_1().min_w_0().number_of_lines(1))
					})
					.when_some(
						scheduled.and_then(|time| catalog::reply_end(time, false)),
						|v, date| v.child(work::note(date).number_of_lines(1)),
					),
			)
		})
}

fn browser(client: Client, profile: ClientProfile) -> View {
	let wide = prelude::signal(false);
	let linked = Linked::new(client, profile.clone());
	let picked = prelude::signal(linked.key());
	let list = Reader::new(profile.clone(), None);
	let latest = prelude::computed(move || list.history.with(History::latest_by_schedule));
	let tasks = prelude::computed(move || {
		let Some(snapshot) = client.snapshot.get() else { return Vec::new() };

		linked.with_items(|items| list.history.with(|h| catalog_entries(&snapshot, &h.runs, items)))
	});
	let selected = prelude::computed(move || {
		let choice = picked.get();

		tasks.with(|items| {
			items
				.iter()
				.find(|v| Some(&v.key) == choice.as_ref())
				.or_else(|| items.first().filter(|_| wide.get()))
				.map(|t| t.key.clone())
		})
	});
	let list_position = prelude::signal(prelude::px(0.));
	let pane = schedule_pages(picked, selected, linked.visible, move |key| {
		Reader::new(profile.clone(), Some(key.clone()))
	});
	let split =
		prelude::computed(move || (wide.get(), selected.get().is_some(), linked.visible.get()));

	catalog::frame(wide).test_id("automations-page").child(prelude::dynamic(move || {
		let (wide, has_detail, exact) = split.get();
		let has_detail = has_detail || exact;
		let show_list = wide || !has_detail;
		let header = if show_list {
			let clock = prelude::canvas(|| {
				Painter::new()
					.stroke_color(prelude::rgb(work::muted()))
					.stroke_svg("M7 1.5a5.5 5.5 0 1 1 0 11a5.5 5.5 0 1 1 0-11M7 3v4l2 1")
			})
			.size(prelude::px(14.));

			catalog::heading(clock, "Automations")
		} else {
			work::actions().child(work::action("‹ Back to schedules", move || {
				linked.visible.set(false);

				picked.set(None)
			}))
		};
		let listing = show_list.then(|| {
			prelude::view().flex_1().min_h_0().child(
				motion::reading_scroll(list_position).flex_1().min_h_0().child(prelude::dynamic(
					move || {
						let selected = selected.get();
						let mut group = None;
						let mut rows = prelude::view().min_w_0();
						let Some(snapshot) = client.snapshot.get() else { return rows };

						for task in tasks.get() {
							let upcoming = task.due.is_some();

							if group != Some(upcoming) {
								group = Some(upcoming);
								rows = rows.child(catalog::section(if upcoming {
									"Scheduled"
								} else {
									"Past schedules"
								}));
							}

							let current = selected.as_ref() == Some(&task.key);
							let past = latest
								.with(|runs| runs.get(&task.key).copied())
								.filter(|_| !upcoming);

							rows = rows.child(schedule_row(
								&snapshot,
								task,
								current,
								past,
								move |key| {
									linked.visible.set(false);

									picked.set(Some(key))
								},
							));
						}

						rows.child(
							list.footer(true, group.is_none())
								.px(prelude::px(8.))
								.mt(prelude::px(4.)),
						)
					},
				)),
			)
		});
		let detail = has_detail.then(|| {
			if exact {
				return linked.panel(client, list, picked, wide);
			}

			prelude::view().flex_1().min_h_0().child(prelude::dynamic(move || {
				let Some(key) = selected.get() else { return prelude::view() };
				let Some(pane) = pane.get() else { return prelude::view() };

				prelude::untracked(move || details(client, pane, tasks, key, wide))
			}))
		});

		prelude::view()
			.flex_1()
			.min_h_0()
			.gap(prelude::px(12.))
			.child(header)
			.child(catalog::panes(listing, detail))
	}))
}

fn caption(label: impl Into<String>) -> Text {
	work::note(label).text_size(prelude::px(10.5)).line_height(prelude::px(15.))
}

fn field(label: &'static str, value: String) -> View {
	prelude::view()
		.min_w_0()
		.gap(prelude::px(4.))
		.child(caption(label))
		.child(work::body(value).selectable(true))
}

fn instruction(title: &'static str, text: String, truncated: bool, expanded: Signal<bool>) -> View {
	super::disclosure_with(title, expanded, move || {
		prelude::view()
			.min_w_0()
			.gap(prelude::px(4.))
			.pt(prelude::px(4.))
			.child(work::body(text.clone()).selectable(true))
			.when(truncated, |v| {
				v.child(caption("The saved run includes only part of these instructions."))
			})
	})
}

fn schedule_fields(task: &Task, snapshot: &AgentSnapshotDto) -> View {
	let (label, next) = task.schedule();
	let owner = owner(snapshot, &task.key.origin);

	work::actions()
		.items_start()
		.gap_x(prelude::px(20.))
		.gap_y(prelude::px(8.))
		.child(field(label, next))
		.child(field(
			if task.due.is_some() { "Frequency" } else { "Previous frequency" },
			frequency(task.interval),
		))
		.when_some(task.on_chat_change, |v, action| {
			v.child(field("On chat changes", action.into()))
		})
		.when(task.watch_work_id.is_some(), |v| {
			v.child(field("Run when", "The task changes".into()))
		})
		.when(owner != title(snapshot, &task.key), |v| v.child(field("Owner", owner.to_owned())))
}

fn receiver(client: Client, id: String, active: bool) -> ButtonElement {
	if active {
		work::action("Open receiving chat", move || client.open(id.clone()))
	} else {
		work::action("Find chat in Archived", move || sidebar::preview_archived(client, id.clone()))
	}
}

fn latest_run(
	client: Client,
	snapshot: &AgentSnapshotDto,
	task: &Task,
	run: &AgentAutomationRun,
	saved_expanded: Signal<bool>,
) -> View {
	let receipt = &run.occurrence;
	let chat = run.work_id.as_str().to_string();
	let can_open = Client::chat_available(snapshot, &chat);
	let result = work::actions()
		.gap(prelude::px(8.))
		.child(work::heading("Latest run").font_weight(FontWeight::SEMIBOLD))
		.child(outcome(run.status));
	let summary = prelude::view().min_w_0().gap(prelude::px(2.)).child(result).child(
		work::note(format!("Scheduled for {}", catalog::timestamp(receipt.due_at_micros)))
			.selectable(true),
	);
	let header =
		work::actions().justify_between().child(summary).child(receiver(client, chat, can_open));
	let mut section = super::group().child(header).child(run_message(client, run));

	// A changed live schedule must not replace the settings saved with this delivery.
	if task.due.is_some() {
		let saved = Task::recorded(task.key.clone(), receipt);

		if saved.interval != task.interval {
			section = section.child(field("Previous frequency", frequency(saved.interval)));
		}
		if (saved.instruction != task.instruction || saved.truncated != task.truncated)
			&& let Some(text) = saved.instruction
		{
			section = section.child(instruction(
				"Instructions for this run",
				text,
				saved.truncated,
				saved_expanded,
			));
		}
	}

	section
}

fn details(
	client: Client,
	pane: RunDetails,
	tasks: Memo<Vec<Task>>,
	key: AgentAutomationSchedule,
	wide: bool,
) -> View {
	let RunDetails { reader, open, expanded, saved_expanded, confirm, position } = pane;
	let latest = prelude::computed(move || reader.history.with(|h| h.runs.first().cloned()));
	let task = prelude::computed(move || {
		let task = tasks.with(|items| items.iter().find(|t| t.key == key).cloned())?;

		Some(latest.with(|run| task.for_details(run.as_ref())))
	});

	prelude::view()
		.flex_1()
		.min_h_0()
		.child(prelude::dynamic(move || {
			let task = task.get()?;
			let snapshot = client.snapshot.get()?;

			Some(catalog::article(wide, title(&snapshot, &task.key)))
		}))
		.child(
			motion::reading_scroll(position).flex_1().min_h_0().child(
				prelude::view()
					.gap(prelude::px(12.))
					.pb(prelude::px(12.))
					.when(wide, |v| v.pl(prelude::px(8.)).pr(prelude::px(28.)))
					.child(prelude::dynamic(move || {
						let task = task.get()?;
						let snapshot = client.snapshot.get()?;

						Some(schedule_fields(&task, &snapshot))
					}))
					.child(prelude::dynamic(move || {
						let task = task.get()?;
						let snapshot = client.snapshot.get()?;

						Some(match latest.get() {
							Some(run) => latest_run(client, &snapshot, &task, &run, saved_expanded),
							None => super::group()
								.min_h(prelude::px(56.))
								.justify_center()
								.child(reader.footer(false, true)),
						})
					}))
					.child(prelude::dynamic(move || {
						let task = task.get()?;
						let Some(text) = task.instruction else {
							return Some(prelude::view().child(work::note(
								if matches!(
									task.key.origin,
									AgentScheduledFollowupOrigin::WorkCheck { .. }
								) {
									"Check in on this task at the scheduled time."
								} else {
									"No instructions available."
								},
							)));
						};
						let label = if task.due.is_some() {
							"Instructions"
						} else {
							"Last recorded instructions"
						};

						Some(instruction(label, text, task.truncated, expanded))
					}))
					.child(prelude::dynamic(move || {
						let snapshot = client.snapshot.get()?;

						reader.history.with(|h| {
							let older = h.earlier()?;

							Some(
								super::group()
									.child(
										work::heading("Earlier runs")
											.font_weight(FontWeight::SEMIBOLD),
									)
									.children(
										older.iter().map(|r| run_row(client, &snapshot, r, open)),
									)
									.child(reader.footer(false, false)),
							)
						})
					}))
					.child(prelude::dynamic(move || {
						let task = task.get()?;

						schedule_actions(client, task, confirm)
					})),
			),
		)
}

fn schedule_actions(client: Client, task: Task, confirm: Signal<bool>) -> Option<View> {
	let cancel = task.due.and_then(|_| cancel_action(&task.key))?;

	Some(if confirm.get() {
		prelude::view()
			.gap(prelude::px(6.))
			.child(work::note("Cancelling stops future runs. Actions already underway continue."))
			.child(
				work::actions()
					.child(work::action("Keep schedule", move || confirm.set(false)))
					.child(
						work::action("Confirm cancellation", move || {
							confirm.set(false);
							client.action(cancel.clone());
						})
						.disabled(client.busy.get()),
					),
			)
	} else {
		work::actions()
			.when_some(task.watch_work_id, |v, id| {
				v.child(work::action("Open task", move || super::open_work(client, id.clone())))
			})
			.child(work::action("Cancel schedule", move || confirm.set(true)))
	})
}

fn cancel_action(key: &AgentAutomationSchedule) -> Option<AgentActionDto> {
	let wake_id = key.task_id.as_ref()?.as_str();

	match &key.origin {
		AgentScheduledFollowupOrigin::Assistant { owner_id } =>
			Some(AgentActionDto::ManageAssistant {
				agent_id: owner_id.clone(),
				command: AssistantCommand::CancelWake { wake_id: wake_id.to_owned() },
			}),
		AgentScheduledFollowupOrigin::Agent { owner_id } => Some(AgentActionDto::CancelWake {
			agent_id: owner_id.clone(),
			wake_id: EntityId::new(wake_id).ok()?,
		}),
		AgentScheduledFollowupOrigin::WorkCheck { .. } => None,
	}
}

fn run_status(status: &AgentAutomationRunStatus) -> &'static str {
	match status {
		AgentAutomationRunStatus::Delivered => "Delivered",
		AgentAutomationRunStatus::Completed => "Completed",
		AgentAutomationRunStatus::Failed => "Failed",
		AgentAutomationRunStatus::Interrupted => "Interrupted",
	}
}

fn outcome(status: AgentAutomationRunStatus) -> Text {
	work::heading(run_status(&status)).text_color(move || {
		let colors = settings::palette();

		prelude::rgb(match status {
			AgentAutomationRunStatus::Completed => colors.status_success,
			AgentAutomationRunStatus::Delivered => colors.status_info,
			AgentAutomationRunStatus::Interrupted => colors.status_warning,
			AgentAutomationRunStatus::Failed => colors.status_error,
		})
	})
}

fn recovery(status: Option<AgentAutomationRunStatus>) -> Option<&'static str> {
	match status? {
		AgentAutomationRunStatus::Failed =>
			Some("Check the receiving chat for partial results before retrying."),
		AgentAutomationRunStatus::Interrupted =>
			Some("Check the receiving chat for partial results before you resume this task."),
		AgentAutomationRunStatus::Delivered | AgentAutomationRunStatus::Completed => None,
	}
}

// The delivery receipt has no error field. Only reuse a public failure from the
// matching native turn already loaded for this Work, including a retained thread.
fn recorded_error(pages: &[AgentTimelinePage], thread: &str, turn: &str) -> Option<String> {
	pages.iter().rev().find_map(|page| {
		if page.turn_source(turn) != Some(thread) {
			return None;
		}

		let error = page
			.terminal_turns
			.get(turn)
			.filter(|result| result.status == "failed")
			.and_then(|result| result.error.as_ref())
			.or_else(|| {
				page.entries.iter().rev().find_map(|entry| match &entry.content {
					AgentTimelineContent::TurnBoundary {
						turn_id,
						completed: true,
						status,
						error,
						..
					} if turn_id == turn && status.as_deref() == Some("failed") => error.as_ref(),
					_ => None,
				})
			})?;

		display(&error.message)
	})
}

fn error_details(message: String) -> View {
	if message.chars().nth(200).is_none() && message.lines().nth(3).is_none() {
		return prelude::view().child(work::body(message).selectable(true));
	}

	let expanded = prelude::signal(false);
	let preview = message.clone();

	prelude::view()
		.child(super::disclosure_with("Error details", expanded, move || {
			prelude::view().child(work::body(message.clone()).selectable(true))
		}))
		.child(prelude::when(
			move || !expanded.get(),
			move || work::body(preview.clone()).number_of_lines(3).selectable(true),
		))
}

fn run_message(client: Client, run: &AgentAutomationRun) -> Option<View> {
	let advice = recovery(Some(run.status))?;
	let mut result = prelude::view().gap(prelude::px(4.));

	if run.status == AgentAutomationRunStatus::Failed {
		let message = client.selected.with(|id| {
			if id.as_deref() != Some(run.work_id.as_str()) {
				return None;
			}

			client
				.timeline
				.with(|pages| recorded_error(pages, run.thread_id.as_str(), run.turn_id.as_str()))
		});
		let Some(message) = message else {
			return Some(
				result.child(
					work::note(format!("The run record has no error details. {advice}"))
						.selectable(true),
				),
			);
		};

		result = result.child(error_details(message));
	}

	Some(result.child(work::note(advice).selectable(true)))
}

fn receipt_details(
	owner: String,
	receipt: &AgentScheduledFollowupOccurrence,
	message: Option<View>,
) -> View {
	let scheduled = catalog::timestamp(receipt.due_at_micros);
	let instruction = receipt.instruction.as_ref().and_then(|s| display(s.as_str()));
	let truncated = receipt.instruction_truncated;
	let cadence = receipt.interval_seconds;

	prelude::view()
		.gap(prelude::px(12.))
		.child(field("Owner", owner))
		.child(field("Scheduled for", scheduled))
		.child(message)
		.when_some(cadence, |v, interval| {
			v.child(field("Repeat interval", frequency(Some(interval))))
		})
		.when_some(instruction, |v, value| v.child(field("Instructions", value)))
		.when(truncated, |v| {
			v.child(work::note("The saved run includes only part of these instructions."))
		})
}

fn run_row(
	client: Client,
	snapshot: &AgentSnapshotDto,
	run: &AgentAutomationRun,
	expanded: Signal<Option<i64>>,
) -> View {
	let status = run_status(&run.status);
	let receipt = &run.occurrence;
	let scheduled = catalog::timestamp(receipt.due_at_micros);
	let owner = owner(snapshot, &receipt.origin).to_owned();
	let id = receipt.occurrence_id;
	let open = prelude::computed(move || expanded.get() == Some(id));
	let chat = run.work_id.as_str().to_owned();
	let can_open = Client::chat_available(snapshot, &chat);
	let header =
		catalog::row(format!("Run scheduled for {scheduled}, {status}"), false, move || {
			expanded.update(|value| *value = (*value != Some(id)).then_some(id));
		})
		.accessibility_state(move || AccessibilityState {
			expanded: Some(open.get()),
			..Default::default()
		})
		.flex_row()
		.items_center()
		.min_h(|| prelude::px(settings::control_size(28.)))
		.child(work::body(scheduled).flex_1().min_w_0().number_of_lines(1))
		.child(outcome(run.status))
		.child(timeline::arrow(open));
	let run = run.clone();

	prelude::view().key(format!("delivery-{id}")).child(header).child(motion::disclosure(
		open,
		None,
		move || {
			let chat = chat.clone();

			receipt_details(owner.clone(), &run.occurrence, run_message(client, &run))
				.px(prelude::px(16.))
				.py(prelude::px(8.))
				.child(work::actions().child(receiver(client, chat, can_open)))
		},
	))
}
#[cfg(test)]
mod tests {
	use nsh_core::{element, prelude};

	use crate::{
		catalog,
		work::automations::{
			self, AgentAutomationRun, AgentAutomationRunStatus, AgentAutomationSchedule,
			AgentScheduledFollowupOccurrence, AgentScheduledFollowupOrigin, AgentTimelinePage,
			EntityId, History, Reader, Task, WireText,
		},
	};

	fn delivery(id: i64, instructions: &str) -> AgentAutomationRun {
		AgentAutomationRun {
			work_id: EntityId::new("museum").unwrap(),
			thread_id: EntityId::new("chat").unwrap(),
			turn_id: EntityId::new("forecast").unwrap(),
			occurrence: AgentScheduledFollowupOccurrence {
				occurrence_id: id,
				origin: AgentScheduledFollowupOrigin::Agent {
					owner_id: EntityId::new("coast").unwrap(),
				},
				task_id: Some(WireText::new("tides").unwrap()),
				due_at_micros: 100,
				interval_seconds: Some(86_400),
				instruction: Some(WireText::new(instructions).unwrap()),
				instruction_truncated: false,
			},
			status: AgentAutomationRunStatus::Failed,
		}
	}

	#[test]
	fn history_rows_use_the_latest_receipt_per_owner_and_task() {
		let mut newest = delivery(35, "New");

		newest.status = AgentAutomationRunStatus::Failed;
		newest.occurrence.due_at_micros = 930;

		let mut separate = delivery(34, "Other");

		separate.occurrence.origin =
			AgentScheduledFollowupOrigin::Assistant { owner_id: EntityId::new("other").unwrap() };

		let key = AgentAutomationSchedule {
			origin: newest.occurrence.origin.clone(),
			task_id: newest.occurrence.task_id.clone(),
		};
		let page =
			History { runs: vec![newest, separate, delivery(33, "Older")], ..Default::default() };
		let rows = page.latest_by_schedule();

		assert_eq!(rows.len(), 2);
		assert_eq!(rows.get(&key), Some(&(AgentAutomationRunStatus::Failed, 930)));
	}

	#[test]
	fn an_old_link_shows_the_latest_receipt_without_reviving_the_schedule() {
		let prior = delivery(1, "Check the morning tides.");
		let mut latest = delivery(2, "Check the evening tides.");

		latest.occurrence.instruction_truncated = true;

		let key = AgentAutomationSchedule {
			origin: prior.occurrence.origin.clone(),
			task_id: prior.occurrence.task_id.clone(),
		};
		let mut task = Task::recorded(key, &prior.occurrence);
		let past = task.clone().for_details(Some(&latest));

		assert_eq!(past.schedule(), ("Schedule", "No upcoming run".into()));
		assert_eq!(past.instruction.as_deref(), Some("Check the evening tides."));
		assert!(past.truncated);

		task.due = Some(200);
		task.instruction = Some("Check both tides.".into());

		let live = task.clone().for_details(Some(&latest));

		assert_eq!(live.schedule(), ("Next run", catalog::timestamp(200)));
		assert_eq!(live.instruction, task.instruction);
		assert!(!live.truncated);

		task.watch_work_id = Some("museum".into());

		assert_eq!(task.schedule().0, "Next check");
	}

	#[test]
	fn the_latest_run_appears_once_and_pagination_stays_reachable() {
		let mut history = History::default();

		assert!(history.earlier().is_none());

		history.runs.push(delivery(2, "New instructions"));

		assert!(history.earlier().is_none());

		history.next = Some(2);

		assert_eq!(history.earlier().unwrap().len(), 0);

		history.next = None;

		history.runs.push(delivery(1, "Old instructions"));

		assert_eq!(history.earlier().unwrap(), &history.runs[1..]);
		assert_eq!(history.runs.first().unwrap().occurrence.occurrence_id, 2);
	}

	#[test]
	fn a_failure_needs_the_exact_thread_and_turn_including_a_split_page() {
		let mut pages: Vec<AgentTimelinePage> = serde_json::from_value(serde_json::json!([{
			"thread_id": "chat", "weather": {}, "entries": [
				{"position": 1, "content": {
					"type":"turn_boundary", "turn_id":"forecast", "completed":true, "status":"failed",
					"error":{"message":"The station did not respond.", "truncated":false}
				}}
			]
		}]))
		.unwrap();

		assert_eq!(
			automations::recorded_error(&pages, "chat", "forecast").as_deref(),
			Some("The station did not respond.")
		);
		assert!(automations::recorded_error(&pages, "chat", "other").is_none());

		pages[0].source_threads.insert(1, "retired".into());

		assert!(automations::recorded_error(&pages, "chat", "forecast").is_none());
		assert!(automations::recorded_error(&pages, "retired", "forecast").is_some());

		pages[0] = serde_json::from_value(serde_json::json!({
			"thread_id":"chat", "weather":{}, "entries":[],
			"terminal_turns": {"forecast": {"status":"failed","error":{"message":"No data.", "truncated":false}}}
		})).unwrap();

		assert_eq!(
			automations::recorded_error(&pages, "chat", "forecast").as_deref(),
			Some("No data.")
		);

		pages[0].terminal_turns.get_mut("forecast").unwrap().status = "completed".into();

		assert!(automations::recorded_error(&pages, "chat", "forecast").is_none());
	}

	#[test]
	fn only_confirmed_failures_and_interruptions_offer_recovery() {
		assert!(
			automations::recovery(Some(AgentAutomationRunStatus::Failed))
				.unwrap()
				.contains("receiving chat")
		);
		assert!(
			automations::recovery(Some(AgentAutomationRunStatus::Interrupted))
				.unwrap()
				.contains("partial results")
		);

		for status in [
			None,
			Some(AgentAutomationRunStatus::Completed),
			Some(AgentAutomationRunStatus::Delivered),
		] {
			assert_eq!(automations::recovery(status), None);
		}
	}

	#[test]
	fn revisiting_a_schedule_restores_the_page_and_run_but_never_a_cancellation() {
		let runtime = nsh_core::element::Runtime::default();
		let _entered = runtime.enter();
		let schedule = |name| {
			Some(AgentAutomationSchedule {
				origin: AgentScheduledFollowupOrigin::Agent {
					owner_id: super::EntityId::new("coast").unwrap(),
				},
				task_id: Some(WireText::new(name).unwrap()),
			})
		};
		let (scope, (page, picked, exact)) = element::create_root(|| {
			let picked = prelude::signal(schedule("tides"));
			let exact = prelude::signal(false);
			let page = automations::schedule_pages(
				picked,
				prelude::computed(move || picked.get()),
				exact,
				|_| Reader {
					history: prelude::signal(History::default()),
					request: prelude::signal(0),
				},
			);

			(page, picked, exact)
		});
		let current = page.get().unwrap();

		current.reader.history.update(|h| h.next = Some(19));

		current.position.set(prelude::px(83.));
		current.open.set(Some(23));
		current.expanded.set(true);
		current.saved_expanded.set(true);
		current.confirm.set(true);
		picked.set(schedule("weather"));

		let other = page.get().unwrap();

		assert!(other.open.get().is_none());
		assert!(!other.saved_expanded.get());
		assert_eq!(other.position.get(), prelude::px(0.));
		assert!(other.reader.history.get().next.is_none());

		// A page that finishes in the background belongs to the original schedule.
		current.reader.history.update(|h| h.next = Some(5));

		picked.set(schedule("tides"));

		let restored = page.get().unwrap();

		assert_eq!(restored.open.get(), Some(23));
		assert_eq!(restored.position.get(), prelude::px(83.));
		assert_eq!(restored.reader.history.get().next, Some(5));
		assert!(
			restored.expanded.get() && restored.saved_expanded.get() && !restored.confirm.get()
		);

		restored.confirm.set(true);
		exact.set(true);

		assert!(page.get().is_none());

		exact.set(false);

		assert!(!page.get().unwrap().confirm.get());

		scope.dispose();
	}

	#[test]
	fn frequencies_keep_exact_intervals() {
		assert_eq!(automations::frequency(None), "Once");
		assert_eq!(automations::frequency(Some(86_400)), "Every day");
		assert_eq!(automations::frequency(Some(3_600)), "Every hour");
		assert_eq!(automations::frequency(Some(5_400)), "Every 90 minutes");
		assert_eq!(automations::frequency(Some(61)), "Every 61 seconds");
	}
}
