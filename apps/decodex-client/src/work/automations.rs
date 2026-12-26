//! Upcoming schedules and recorded native deliveries use separate identities.
pub(crate) mod link;
use crate::catalog::timestamp;
use decodex_protocol::{
	AgentActionDto, AgentAutomationHistoryResult, AgentAutomationRun, AgentAutomationRunStatus,
	AgentAutomationSchedule as Schedule, AgentClient,
	AgentScheduledFollowupOccurrence as Occurrence, AgentScheduledFollowupOrigin as Origin,
	AgentSnapshotDto, AgentWorkStatusDto, AssistantCommand, AssistantWake, ClientProfile, EntityId,
	WireText, contains_credential_material,
};
use nsh_core::prelude::{
	AccessibilityState, Accessible, Element, FluentBuilder, FontWeight, Interactive, Memo, Owner,
	Painter, ParentElement, Points, Scroll, ScrollEvent, Scrollable, Signal, Styled, Text, View,
	canvas, computed, dynamic, effect, point, px, rgb, rgba, signal, spawn, stored, untracked,
	view,
};

use super::{action, actions, agent_name, body, heading, muted, note, source, tint};
use crate::{Client, catalog, motion::scroll};

#[derive(Clone, PartialEq)]
struct Task {
	key: Schedule,
	due: Option<i64>,
	interval: Option<u32>,
	watch_work_id: Option<String>,
	instruction: Option<String>,
	truncated: bool,
}

impl Task {
	fn next_label(&self) -> &'static str {
		if self.watch_work_id.is_some() { "Next check" } else { "Next run" }
	}
}

fn upcoming(snapshot: &AgentSnapshotDto) -> Vec<Task> {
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
			items.push(Task {
				key: Schedule { origin: Origin::WorkCheck { owner_id }, task_id: None },
				due: Some(due),
				truncated: false,
				interval: None,
				watch_work_id: None,
				instruction: None,
			});
		}
	}
	items.sort_by_key(|task| task.due);
	items
}

fn append(items: &mut Vec<Task>, origin: Origin, wakes: &[AssistantWake]) {
	for wake in wakes {
		if let Some(due) = wake.due_at_micros
			&& let Ok(task_id) = WireText::new(&wake.id)
		{
			items.push(Task {
				key: Schedule { origin: origin.clone(), task_id: Some(task_id) },
				due: Some(due),
				truncated: false,
				interval: wake.interval_seconds,
				watch_work_id: wake.watch_work_id.clone(),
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

fn display(value: &str) -> Option<String> {
	let text = value.trim();
	(!text.is_empty() && !contains_credential_material(text)).then(|| text.to_owned())
}

fn catalog_entries(
	snapshot: &AgentSnapshotDto,
	runs: &[AgentAutomationRun],
	linked: &[Occurrence],
) -> Vec<Task> {
	let mut tasks = upcoming(snapshot);
	for receipt in linked.iter().chain(runs.iter().map(|run| &run.occurrence)) {
		let key = Schedule { origin: receipt.origin.clone(), task_id: receipt.task_id.clone() };
		if !key.is_valid() || tasks.iter().any(|t| t.key == key) {
			continue;
		}
		tasks.push(Task {
			key,
			due: None,
			interval: receipt.interval_seconds,
			watch_work_id: None,
			instruction: receipt.instruction.as_ref().and_then(|s| display(s.as_str())),
			truncated: receipt.instruction_truncated,
		});
	}
	tasks
}

fn title(snapshot: &AgentSnapshotDto, key: &Schedule) -> String {
	key.task_id
		.as_ref()
		.and_then(|v| display(v.as_str()))
		.unwrap_or_else(|| owner(snapshot, &key.origin).to_owned())
}

#[derive(Clone, Default, PartialEq)]
struct History {
	runs: Vec<AgentAutomationRun>,
	next: Option<i64>,
	failed: bool,
	loading: bool,
}

/// Each schedule keeps its own cursor and reading position for this service session.
/// Switching schedules does not discard an in-flight page.
#[derive(Clone, Copy, PartialEq)]
struct RunDetails {
	reader: Reader,
	open: Signal<Option<i64>>,
	expanded: Signal<bool>,
	confirm: Signal<bool>,
	position: Signal<Points>,
}

fn reading_scroll(position: Signal<Points>) -> Scroll {
	scroll()
		.content_offset(point(px(0.), position.get_untracked()))
		.on_scroll(move |event: &ScrollEvent| position.set(event.offset.y))
}

#[derive(Clone, Copy, PartialEq)]
struct Reader {
	history: Signal<History>,
	request: Signal<usize>,
}

impl Reader {
	fn new(profile: ClientProfile, schedule: Option<Schedule>) -> Self {
		let history = signal(History::default());
		let request = signal(0_usize);
		effect(move || {
			request.get();
			let profile = profile.clone();
			let schedule = schedule.clone();
			let before = history.with_untracked(|h| h.next);
			history.update(|h| {
				h.loading = true;
				h.failed = false;
			});
			spawn(async move {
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
		let mut v = view().gap(px(4.));
		let (loading, failed, more) =
			self.history.with(|h| (h.loading, h.failed, h.next.is_some()));
		if loading {
			return v.child(note(if listing { "Loading schedules…" } else { "Loading runs…" }));
		}
		if failed {
			v = v.child(
				note(if listing {
					"Could not load past schedules."
				} else {
					"Could not load runs for this schedule."
				})
				.selectable(true),
			);
		} else if empty {
			v = v.child(note(if listing {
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
			v = v.child(actions().child(action(label, move || self.request.update(|n| *n += 1))));
		}
		v
	}
}

pub(super) fn panel(client: Client) -> View {
	let session = source(client);
	view().flex_1().min_w_0().min_h_0().child(dynamic(move || {
		let Some((profile, _)) = session.get() else {
			return view().p(px(16.)).child(note("Connect to Decodex to view schedules."));
		};
		nsh_core::prelude::untracked(move || browser(client, profile))
	}))
}

fn schedule_pages(
	picked: Signal<Option<Schedule>>,
	selected: Memo<Option<Schedule>>,
	exact: Signal<bool>,
	load: impl Fn(&Schedule) -> Reader + 'static,
) -> Signal<Option<RunDetails>> {
	let owner_scope = Owner::current();
	let pages = stored(std::collections::HashMap::<Schedule, RunDetails>::new());
	let pane = signal(None::<RunDetails>);
	effect(move || {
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
						open: signal(None),
						expanded: signal(false),
						confirm: signal(false),
						position: signal(px(0.)),
					})
				})
			})
		}));
	});
	pane
}

fn browser(client: Client, profile: ClientProfile) -> View {
	let wide = signal(false);
	let linked = link::Linked::new(client, profile.clone());
	let picked = signal(linked.key());
	let list = Reader::new(profile.clone(), None);
	let tasks = computed(move || {
		let Some(snapshot) = client.snapshot.get() else { return Vec::new() };
		linked.with_items(|items| list.history.with(|h| catalog_entries(&snapshot, &h.runs, items)))
	});
	let selected = computed(move || {
		let choice = picked.get();
		tasks.with(|items| {
			items
				.iter()
				.find(|v| Some(&v.key) == choice.as_ref())
				.or_else(|| items.first().filter(|_| wide.get()))
				.map(|t| t.key.clone())
		})
	});
	let list_position = signal(px(0.));
	let pane = schedule_pages(picked, selected, linked.visible, move |key| {
		Reader::new(profile.clone(), Some(key.clone()))
	});
	let split = computed(move || (wide.get(), selected.get().is_some(), linked.visible.get()));
	catalog::frame(wide).test_id("automations-page").child(dynamic(move || {
		let (wide, has_detail, exact) = split.get();
		let has_detail = has_detail || exact;
		let show_list = wide || !has_detail;
		let header = if show_list {
			let clock = canvas(|| {
				Painter::new()
					.stroke_color(rgb(muted()))
					.stroke_svg("M7 1.5a5.5 5.5 0 1 1 0 11a5.5 5.5 0 1 1 0-11M7 3v4l2 1")
			})
			.size(px(14.));
			catalog::heading(clock, "Automations")
		} else {
			actions().child(action("‹ Back to schedules", move || {
				linked.visible.set(false);
				picked.set(None)
			}))
		};
		let listing = show_list.then(|| {
			view().flex_1().min_h_0().child(reading_scroll(list_position).flex_1().min_h_0().child(
				dynamic(move || {
					let selected = selected.get();
					let mut group = None;
					let mut rows = view().min_w_0();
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
						let next_label = task.next_label();
						let key = task.key;
						let title = title(&snapshot, &key);
						let owner = owner(&snapshot, &key.origin).to_string();
						let label = if owner == title {
							title.clone()
						} else {
							format!("{title}, {owner}")
						};
						let current = selected.as_ref() == Some(&key);
						rows = rows.child(
							catalog::row(label, current, move || {
								linked.visible.set(false);
								picked.set(Some(key.clone()))
							})
							.when_some(task.due, |row, next| {
								row.accessibility_description(format!(
									"{next_label} {}",
									timestamp(next)
								))
							})
							.min_h(px(38.))
							.py(px(4.))
							.gap(px(0.))
							.child(body(title.clone()).number_of_lines(1))
							.when(title != owner, |v| v.child(caption(owner).number_of_lines(1))),
						);
					}
					rows.child(list.footer(true, group.is_none()).px(px(8.)).mt(px(4.)))
				}),
			))
		});
		let detail = has_detail.then(|| {
			if exact {
				return linked.panel(client, list, picked, wide);
			}
			view().flex_1().min_h_0().child(dynamic(move || {
				let Some(key) = selected.get() else { return view() };
				let Some(pane) = pane.get() else { return view() };
				untracked(move || details(client, pane, tasks, key, wide))
			}))
		});
		view().flex_1().min_h_0().gap(px(12.)).child(header).child(catalog::panes(listing, detail))
	}))
}

fn caption(label: impl Into<String>) -> Text {
	note(label).text_size(px(10.5)).line_height(px(15.))
}

fn field(label: &'static str, value: String) -> View {
	view().min_w_0().gap(px(4.)).child(caption(label)).child(body(value).selectable(true))
}

fn excerpt(value: &str) -> Option<usize> {
	value
		.char_indices()
		.nth(320)
		.map(|(i, _)| i)
		.into_iter()
		.chain(value.match_indices('\n').nth(3).map(|(i, _)| i))
		.min()
}

fn instruction(task: &Task, expanded: Signal<bool>) -> View {
	let title = if task.due.is_none() && task.instruction.is_some() {
		"Last recorded instructions"
	} else {
		"Instructions"
	};
	let text = task.instruction.as_deref().unwrap_or(
		if matches!(task.key.origin, Origin::WorkCheck { .. }) {
			"Check in on this work at the scheduled time."
		} else {
			"No instructions available."
		},
	);
	let end = excerpt(text);
	let short = !expanded.get() && end.is_some();
	let shown = match end {
		Some(index) if short => format!("{}…", text[..index].trim_end()),
		_ => text.to_string(),
	};
	field(title, shown)
		.when(end.is_some(), |v| {
			v.child(actions().child(action(
				if short { "Show full instructions" } else { "Show less" },
				move || expanded.set(short),
			)))
		})
		.when(!short && task.truncated, |v| {
			v.child(caption("The saved run includes only part of these instructions."))
		})
}

fn details(
	client: Client,
	pane: RunDetails,
	tasks: Memo<Vec<Task>>,
	key: Schedule,
	wide: bool,
) -> View {
	let RunDetails { reader, open, expanded, confirm, position } = pane;
	let task = computed(move || tasks.with(|items| items.iter().find(|t| t.key == key).cloned()));
	view()
		.flex_1()
		.min_h_0()
		.child(dynamic(move || {
			let task = task.get()?;
			let snapshot = client.snapshot.get()?;
			Some(catalog::article(wide, title(&snapshot, &task.key)))
		}))
		.child(
			reading_scroll(position).flex_1().min_h_0().child(
				view()
					.gap(px(16.))
					.pb(px(12.))
					.when(wide, |v| v.pl(px(8.)).pr(px(28.)))
					.child(dynamic(move || {
						let task = task.get()?;
						let snapshot = client.snapshot.get()?;
						let next = task.due.map_or_else(|| "No upcoming run".into(), timestamp);
						let fields = actions()
							.gap_x(px(16.))
							.gap_y(px(8.))
							.child(field(
								if matches!(task.key.origin, Origin::WorkCheck { .. }) {
									"Work"
								} else {
									"Owner"
								},
								owner(&snapshot, &task.key.origin).to_string(),
							))
							.child(field("Frequency", frequency(task.interval)))
							.child(field(task.next_label(), next))
							.when(task.watch_work_id.is_some(), |v| {
								v.child(field("Run when", "Work changes".into()))
							});
						Some(view().gap(px(16.)).child(instruction(&task, expanded)).child(fields))
					}))
					.child(
						view()
							.border_t_1()
							.border_color(rgba(tint()))
							.pt(px(12.))
							.gap(px(4.))
							.child(heading("Runs").font_weight(FontWeight::SEMIBOLD))
							.child(dynamic(move || {
								let Some(snapshot) = client.snapshot.get() else { return view() };
								reader.history.with(|h| {
									view()
										.gap(px(4.))
										.children(
											h.runs
												.iter()
												.map(|r| run_row(client, &snapshot, r, open)),
										)
										.child(reader.footer(false, h.runs.is_empty()))
								})
							})),
					)
					.child(dynamic(move || {
						let task = task.get()?;
						let cancel = task.due.and_then(|_| cancel_action(&task.key))?;
						Some(if confirm.get() {
							view()
								.gap(px(6.))
								.child(note(
									"Cancelling stops future runs. Actions already underway continue.",
								))
								.child(
									actions()
										.child(action("Keep schedule", move || confirm.set(false)))
										.child(
											action("Confirm cancellation", move || {
												confirm.set(false);
												client.action(cancel.clone());
											})
											.disabled(client.busy.get()),
										),
								)
						} else {
							actions()
								.when_some(task.watch_work_id, |v, id| {
									v.child(action("Open Work", move || {
										super::open_work(client, id.clone())
									}))
								})
								.child(action("Cancel schedule", move || confirm.set(true)))
						})
					})),
			),
		)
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

fn run_status(status: &AgentAutomationRunStatus) -> &'static str {
	match status {
		AgentAutomationRunStatus::Delivered => "Delivered",
		AgentAutomationRunStatus::Completed => "Completed",
		AgentAutomationRunStatus::Failed => "Failed",
		AgentAutomationRunStatus::Interrupted => "Interrupted",
	}
}
fn recovery(status: Option<AgentAutomationRunStatus>) -> Option<&'static str> {
	match status? {
		AgentAutomationRunStatus::Failed => Some(
			"The run record does not include an error message. Check the receiving chat for partial results before you try again.",
		),
		AgentAutomationRunStatus::Interrupted =>
			Some("Check the receiving chat for partial results before you resume this task."),
		AgentAutomationRunStatus::Delivered | AgentAutomationRunStatus::Completed => None,
	}
}

fn receipt_details(
	owner: String,
	receipt: &Occurrence,
	status: Option<AgentAutomationRunStatus>,
) -> View {
	let scheduled = timestamp(receipt.due_at_micros);
	let instruction = receipt.instruction.as_ref().and_then(|s| display(s.as_str()));
	let truncated = receipt.instruction_truncated;
	let cadence = receipt.interval_seconds;

	view()
		.gap(px(12.))
		.child(field("Owner", owner))
		.child(field("Scheduled for", scheduled))
		.when_some(recovery(status), |v, message| v.child(note(message)))
		.when_some(cadence, |v, interval| {
			v.child(field("Repeat interval", frequency(Some(interval))))
		})
		.when_some(instruction, |v, value| v.child(field("Instructions", value)))
		.when(truncated, |v| {
			v.child(note("The saved run includes only part of these instructions."))
		})
}
fn run_row(
	client: Client,
	snapshot: &AgentSnapshotDto,
	run: &AgentAutomationRun,
	expanded: Signal<Option<i64>>,
) -> View {
	let outcome = run.status;
	let status = run_status(&outcome);
	let receipt = &run.occurrence;
	let scheduled = timestamp(receipt.due_at_micros);
	let owner = owner(snapshot, &receipt.origin).to_owned();
	let receipt = receipt.clone();
	let id = receipt.occurrence_id;
	let chat = run.work_id.as_str().to_owned();
	let can_open = snapshot.work_items.iter().any(|w| w.id == chat);
	let header =
		catalog::row(format!("Run scheduled for {scheduled}, {status}"), false, move || {
			expanded.update(|value| *value = (*value != Some(id)).then_some(id));
		})
		.accessibility_state(move || AccessibilityState {
			expanded: Some(expanded.get() == Some(id)),
			..Default::default()
		})
		.flex_row()
		.items_center()
		.min_h(|| px(crate::settings::control_size(28.)))
		.child(body(scheduled.clone()).flex_1().min_w_0().number_of_lines(1))
		.child(caption(status))
		.child(
			view()
				.transition_transform()
				.duration(|| if crate::settings::reduced_motion() { 0. } else { 180_f32 })
				.rotate(move || {
					nsh_core::prelude::deg(if expanded.get() == Some(id) { 180. } else { 0. })
				})
				.child(crate::icon("chevron-down", 10., muted)),
		);
	view().key(format!("delivery-{id}")).child(header).child(crate::motion::disclosure(
		computed(move || expanded.get() == Some(id)),
		None,
		move || {
			let chat = chat.clone();
			receipt_details(owner.clone(), &receipt, Some(outcome)).px(px(16.)).py(px(8.)).when(
				can_open,
				|v| {
					v.child(
						actions().child(action("Open receiving chat", move || {
							client.open(chat.clone())
						})),
					)
				},
			)
		},
	))
}
#[cfg(test)]
mod tests {
	use super::{AgentAutomationRunStatus as Status, frequency, recovery};

	#[test]
	fn only_confirmed_failures_and_interruptions_offer_recovery() {
		assert!(recovery(Some(Status::Failed)).unwrap().contains("receiving chat"));
		assert!(recovery(Some(Status::Interrupted)).unwrap().contains("partial results"));
		for status in [None, Some(Status::Completed), Some(Status::Delivered)] {
			assert_eq!(recovery(status), None);
		}
	}

	#[test]
	fn revisiting_a_schedule_restores_the_page_and_run_but_never_a_cancellation() {
		use super::{
			History, Origin, Reader, Schedule, WireText, computed, px, schedule_pages, signal,
		};
		let runtime = nsh_core::element::Runtime::default();
		let _entered = runtime.enter();
		let schedule = |name| {
			Some(Schedule {
				origin: Origin::Agent { owner_id: super::EntityId::new("coast").unwrap() },
				task_id: Some(WireText::new(name).unwrap()),
			})
		};
		let (scope, (page, picked, exact)) = nsh_core::element::create_root(|| {
			let picked = signal(schedule("tides"));
			let exact = signal(false);
			let page = schedule_pages(picked, computed(move || picked.get()), exact, |_| Reader {
				history: signal(History::default()),
				request: signal(0),
			});
			(page, picked, exact)
		});
		let current = page.get().unwrap();
		current.reader.history.update(|h| h.next = Some(19));
		current.position.set(px(83.));
		current.open.set(Some(23));
		current.expanded.set(true);
		current.confirm.set(true);
		picked.set(schedule("weather"));
		let other = page.get().unwrap();
		assert!(other.open.get().is_none());
		assert_eq!(other.position.get(), px(0.));
		assert!(other.reader.history.get().next.is_none());
		// A page that finishes in the background belongs to the original schedule.
		current.reader.history.update(|h| h.next = Some(5));
		picked.set(schedule("tides"));
		let restored = page.get().unwrap();
		assert_eq!(restored.open.get(), Some(23));
		assert_eq!(restored.position.get(), px(83.));
		assert_eq!(restored.reader.history.get().next, Some(5));
		assert!(restored.expanded.get() && !restored.confirm.get());
		restored.confirm.set(true);
		exact.set(true);
		assert!(page.get().is_none());
		exact.set(false);
		assert!(!page.get().unwrap().confirm.get());
		scope.dispose();
	}

	#[test]
	fn frequencies_keep_exact_intervals() {
		assert_eq!(frequency(None), "Once");
		assert_eq!(frequency(Some(86_400)), "Every day");
		assert_eq!(frequency(Some(3600)), "Every hour");
		assert_eq!(frequency(Some(5_400)), "Every 90 minutes");
		assert_eq!(frequency(Some(61)), "Every 61 seconds");
	}
}
