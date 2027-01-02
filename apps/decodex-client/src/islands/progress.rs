//! Scoped task progress above the composer. The transcript already shows the owner's turn.
use std::{
	collections::{HashMap, HashSet},
	time::Duration,
};

use nsh_base::ButtonElement;
use nsh_core::{
	element::{LayoutAnimation, LayoutCurve, LayoutTransition},
	prelude::{
		self, ComponentBuilder as _, FontWeight, IntoElement, Memo, ParentElement as _, ReadSignal,
		Signal, Styled as _, view,
	},
};

use crate::{
	Client, Section,
	attention::Request,
	islands::{self, Expansion, HEIGHT},
	motion, requests,
	settings::{self, accent},
	timeline, work, workspace,
};
use decodex_protocol::{
	AgentDispatchStateDto, AgentSnapshotDto, AgentTimelineContent, AgentWorkItemDto,
	AgentWorkKindDto, AgentWorkStatusDto, EntityId, NativeAgentDto,
};

#[derive(Clone, Copy, Eq, Ord, PartialEq, PartialOrd)]
pub(crate) enum Group {
	Attention,
	Active,
	Waiting,
}

#[derive(Clone, PartialEq)]
pub(crate) struct Row {
	pub id: String,
	pub title: String,
	pub status: &'static str,
	pub group: Group,
	pub native: bool,
}

#[derive(Clone, PartialEq)]
pub(crate) struct Children {
	pub owner: String,
	pub agents: Vec<NativeAgentDto>,
	pub partial: bool,
}

#[derive(Clone, Copy)]
pub(crate) struct Roster(pub Memo<Option<Children>>, Signal<Option<String>>);
impl Roster {
	pub(crate) fn request(self, owner: String) {
		if self.1.get_untracked().as_ref() != Some(&owner) {
			self.1.set(Some(owner));
		}
	}
}

#[derive(Clone, Copy)]
pub(crate) struct Tasks(Memo<Vec<Row>>);
impl Tasks {
	pub(super) fn new(client: Client) -> Self {
		Self(progress_rows(client))
	}

	pub(crate) fn running(self) -> bool {
		self.0.with(|rows| rows.iter().any(|row| row.group == Group::Active))
	}
}

pub(crate) fn task_state(
	snapshot: &AgentSnapshotDto,
	item: &AgentWorkItemDto,
) -> Option<(Group, &'static str)> {
	let mut pending =
		snapshot.pending_events.iter().filter(|e| e.work_item_id == item.id).peekable();
	let has_update = pending.peek().is_some();

	if pending.any(|e| Request::event(e).is_some_and(|r| !r.optional())) {
		return Some((Group::Attention, "Needs you"));
	}

	match item.dispatch_state {
		AgentDispatchStateDto::Unknown => return Some((Group::Attention, "Status unavailable")),
		AgentDispatchStateDto::Running => return Some((Group::Active, "Running")),
		AgentDispatchStateDto::Dispatching => return Some((Group::Active, "Starting")),
		AgentDispatchStateDto::Idle => {},
	}

	if item.status == AgentWorkStatusDto::UserDecision {
		return Some((Group::Attention, "Needs you"));
	}
	if snapshot.assistant.awaiting_grok(item.codex_thread_id.as_deref()) {
		return Some((Group::Active, "Waiting for Grok"));
	}
	if item.status == AgentWorkStatusDto::Resolved || item.kind != AgentWorkKindDto::Task {
		return None;
	}

	let status = match item.status {
		_ if has_update => "Update pending",
		AgentWorkStatusDto::FollowUp => "Follow-up pending",
		AgentWorkStatusDto::Wait if item.next_check_at_micros.is_some() => "Scheduled check",
		_ => "Not running",
	};

	Some((Group::Waiting, status))
}

pub(crate) fn rows(
	snapshot: &AgentSnapshotDto,
	current: &str,
	native: &[NativeAgentDto],
) -> Vec<Row> {
	if snapshot.archived_work_ids.contains(current)
		|| !snapshot.work_items.iter().any(|w| w.id == current)
	{
		return Vec::new();
	}

	let mut tasks = rows_from(snapshot, native, |item| item.id == current);

	tasks.retain(|row| row.native || row.id != current);

	tasks
}

/// Collect each selected root and its descendants once, even if several
/// project members are also part of the same task tree.
pub(crate) fn rows_from(
	snapshot: &AgentSnapshotDto,
	native: &[NativeAgentDto],
	include: impl Fn(&AgentWorkItemDto) -> bool,
) -> Vec<Row> {
	let mut children = HashMap::<&str, Vec<&AgentWorkItemDto>>::new();
	let mut threads = HashSet::new();
	let mut stack = Vec::new();

	for item in &snapshot.work_items {
		if include(item) && !snapshot.archived_work_ids.contains(&item.id) {
			stack.push(item);
		}

		if let Some(parent) = &item.parent_goal_id {
			children.entry(parent).or_default().push(item);
		}
		if let Some(thread) = &item.codex_thread_id {
			threads.insert(thread.as_str());
		}
	}

	let mut seen = HashSet::new();
	let mut result = Vec::new();

	while let Some(item) = stack.pop() {
		if !seen.insert(&item.id) {
			continue;
		}

		if let Some(items) = children.remove(item.id.as_str()) {
			stack.extend(items);
		}

		if snapshot.archived_work_ids.contains(&item.id) {
			continue;
		}

		let Some((group, status)) = task_state(snapshot, item) else { continue };
		let title = item
			.codex_thread_id
			.as_ref()
			.and_then(|t| {
				snapshot.assignment_previews.get(t).or_else(|| snapshot.conversation_titles.get(t))
			})
			.unwrap_or(&item.title);

		result.push(Row {
			id: item.id.clone(),
			title: title.clone(),
			group,
			status,
			native: false,
		});
	}

	for agent in native {
		let Some((group, status)) = native_state(&agent.status) else { continue };

		if !threads.insert(&agent.thread_id) {
			continue;
		}

		let title = if agent.task.trim().is_empty() { &agent.title } else { &agent.task };

		result.push(Row {
			id: agent.thread_id.clone(),
			title: title.split_whitespace().collect::<Vec<_>>().join(" "),
			group,
			status,
			native: true,
		});
	}

	result.sort_by(|a, b| a.group.cmp(&b.group).then(a.id.cmp(&b.id)));

	result
}

pub(crate) fn progress(client: Client, expanded: Signal<bool>) -> impl IntoElement {
	let Tasks(rows) = prelude::use_context().unwrap_or_else(|| Tasks::new(client));
	let count = prelude::computed(move || rows.with(Vec::len));
	let header = prelude::computed(move || rows.with(|r| summary(r, expanded.get())));
	let attention = prelude::computed(move || {
		rows.with(|r| r.first().is_some_and(|r| r.group == Group::Attention))
	});

	prelude::when(
		move || rows.with(|r| show_tasks(r)),
		move || {
			view()
				.flex_none()
				.w_full()
				.max_w(prelude::px(880.))
				.mb(prelude::px(4.))
				.rounded(prelude::px(10.))
				.bg(|| {
					prelude::rgb(settings::canvas())
						.blend(prelude::rgb(settings::ink()).alpha(0.02))
						.alpha(0.96)
				})
				.text_size(prelude::px(12.))
				.line_height(prelude::px(17.))
				.text_color(|| prelude::rgb(settings::ink()))
				.child(
					control()
						.px(prelude::px(12.))
						.gap(prelude::px(8.))
						.accessibility_label(move || {
							let (title, status) = header.get();

							Some(format!("{title} ({status})").into())
						})
						.expanded(move || Some(expanded.get()))
						.on_press(move || {
							let ms = motion_ms();

							if ms > 0. {
								prelude::animate_layout(LayoutAnimation::all(
									LayoutTransition::new(LayoutCurve::EaseOut, ms),
								));
							}

							expanded.update(|open| *open = !*open);
						})
						.child(crate::icon("activity-work", 14., accent))
						.child(
							prelude::text(move || header.get().0)
								.font_weight(FontWeight::MEDIUM)
								.flex_1()
								.min_w_0()
								.number_of_lines(1),
						)
						.child(motion::reading(
							move || header.get().1,
							17.,
							move |label| {
								prelude::text(label).number_of_lines(1).text_color(move || {
									prelude::rgb(if attention.get() {
										settings::palette().status_warning
									} else {
										settings::muted()
									})
								})
							},
						))
						.child(
							view()
								.size(prelude::px(12.))
								.items_center()
								.justify_center()
								.transition_transform()
								.ease_out()
								.duration(motion_ms)
								.rotate(move || {
									prelude::deg(if expanded.get() { 180. } else { 0. })
								})
								.child(crate::icon("chevron-down", 10., crate::settings::muted)),
						),
				)
				.child(prelude::when(expanded, move || {
					prelude::scroll()
						.h(move || {
							prelude::px((count.get() as f32 * HEIGHT).min(
								(prelude::window().height.0 * 0.25).clamp(HEIGHT * 2., HEIGHT * 6.),
							))
						})
						.child(view().px(prelude::px(8.)).child(prelude::each(
							rows,
							|r: &Row| (r.native, r.id.clone()),
							move |row, _| detail(client, row),
						)))
				}))
		},
	)
}

pub(super) fn observe(client: Client) -> Roster {
	let selected = prelude::computed(move || {
		(client.visible.get() && client.connected.get()).then(|| client.selected.get()).flatten()
	});
	// Each surface that shows agents can request the same roster. An ordinary
	// chat need not read descendants until a surface actually needs them.
	let collaborating = prelude::computed(move || {
		let Some(id) = selected.get() else { return false };

		if client.section.get() != Section::Chat {
			return false;
		}

		client.snapshot.with(|snapshot| {
			let Some(item) = snapshot.as_ref().and_then(|s| s.work_items.iter().find(|w| w.id == id)) else { return false };
			let (Some(thread), Some(active)) = (&item.codex_thread_id, &item.active_turn_id) else { return false };

			client.timeline.with(|pages| {
				timeline::own_entries(pages, thread).rev()
					.take_while(|e| !matches!(e, AgentTimelineContent::TurnBoundary { completed: true, .. }))
					.any(|e| matches!(e, AgentTimelineContent::Item {turn_id, collaboration: Some(call), ..}
						if turn_id == active && &call.sender_thread_id == thread && !call.receiver_thread_ids.is_empty()))
			})
		})
	});
	let inspecting = prelude::computed(move || {
		workspace::inspecting_agents(client)
			|| prelude::global::<Expansion>().get().active()
			|| collaborating.get()
	});
	let requested = requested_roster(client, selected, inspecting);
	let source = prelude::computed(move || {
		let id = requested.get()?;
		let snapshot = client.snapshot.get()?;
		let item = snapshot.work_items.iter().find(|w| w.id == id)?;

		if snapshot.connection_initializing || snapshot.archived_work_ids.contains(&id) {
			return None;
		}

		Some((
			client.profile.get()?,
			EntityId::new(id).ok()?,
			item.codex_thread_id.clone()?,
			snapshot.runtime_source.clone()?,
			item.active_turn_id.clone(),
		))
	});
	let native = prelude::resource(
		move || source.get(),
		|key, _| async move {
			let (agents, partial) =
				crate::background(work::native_descendants(key.0.clone(), key.1.clone()))
					.await
					.map_err(|_| ())??;
			let children = Children { owner: key.1.as_str().to_owned(), agents, partial };

			Ok::<_, ()>((key, children))
		},
	);

	// Poll an open inspector during a turn, or follow already visible active children.
	prelude::effect(move || {
		let Some(key) = source.get() else { return };

		if native.loading() {
			return;
		}

		let pending = native.with(|data| {
			data.is_some_and(|(owner, children)| {
				*owner == key
					&& children.agents.iter().any(|a| {
						matches!(
							a.status.as_str(),
							"running" | "active" | "waitingOnApproval" | "waitingOnUserInput"
						)
					})
			})
		});

		if (inspecting.get() && key.4.is_some()) || pending {
			prelude::spawn(async move {
				prelude::timer(Duration::from_secs(4)).await;

				native.refetch();
			});
		}
	});

	Roster(
		prelude::computed(move || {
			// Keep the native roster across foreground turns in the same
			// conversation. Never show it under a different thread or account.
			native.with(|data| {
				data.filter(|(owner, _)| {
					source.with(|key| {
						key.as_ref().is_some_and(|k| {
							k.0 == owner.0 && k.1 == owner.1 && k.2 == owner.2 && k.3 == owner.3
						})
					}) && native.error().is_none()
				})
				.map(|(_, children)| children.clone())
			})
		}),
		requested,
	)
}

fn requested_roster(
	client: Client,
	selected: Memo<Option<String>>,
	inspecting: Memo<bool>,
) -> Signal<Option<String>> {
	let requested = prelude::signal(None);

	prelude::effect(move || {
		let owner = selected.get();

		if inspecting.get() {
			requested.set(owner);
		} else if requested.get_untracked() != owner {
			// The Assistant may already be idle when we return from another
			// chat. Use history only to request the native roster, never as
			// evidence that a previously seen helper is still running.
			requested.set(owner.filter(|id| {
				client.section.get() == Section::Chat
					&& client.snapshot.with(|s| {
						let Some(s) = s.as_ref().filter(|s| s.assistant.is_conversation(id)) else {
							return false;
						};
						let Some(thread) = s
							.work_items
							.iter()
							.find(|w| &w.id == id)
							.and_then(|w| w.codex_thread_id.as_ref())
						else {
							return false;
						};

						client.timeline.with(|pages| {
							timeline::latest_discussion(pages)
								.next()
								.is_some_and(|(_, _, call)| &call.sender_thread_id == thread)
						})
					})
			}));
		}
	});

	requested
}

fn native_state(status: &str) -> Option<(Group, &'static str)> {
	Some(match status {
		"active" | "running" => (Group::Active, "Running"),
		"waitingOnApproval" => (Group::Attention, "Approval needed"),
		"waitingOnUserInput" => (Group::Attention, "Input needed"),
		"systemError" => (Group::Attention, "Error"),
		"idle" | "notLoaded" => return None,
		_ => (Group::Attention, "Status unavailable"),
	})
}

fn progress_rows(client: Client) -> Memo<Vec<Row>> {
	let Roster(children, _) = prelude::use_context().unwrap_or_else(|| observe(client));

	prelude::computed(move || {
		if !client.connected.get() || !client.visible.get() || client.section.get() != Section::Chat
		{
			return Vec::new();
		}
		if requests::selected_request(client).is_some() {
			return Vec::new();
		}

		let Some(current) = client.selected.get() else { return Vec::new() };
		let Some(snapshot) = client.snapshot.get() else { return Vec::new() };

		children.with(|data| {
			let active = data
				.as_ref()
				.filter(|c| c.owner == current)
				.map_or(&[][..], |c| c.agents.as_slice());
			let mut visible = rows(&snapshot, &current, active);

			if visible.iter().any(|r| r.native)
				&& let Some(item) = snapshot.work_items.iter().find(|w| w.id == current)
				&& let (Some(thread), Some(turn)) = (&item.codex_thread_id, &item.active_turn_id)
			{
				client.timeline.with(|pages| {
					for entry in timeline::own_entries(pages, thread).rev() {
						if matches!(
							entry,
							AgentTimelineContent::TurnBoundary { completed: true, .. }
						) {
							break;
						}

						if let AgentTimelineContent::Item {
							turn_id,
							collaboration: Some(call),
							text,
							..
						} = entry
							&& turn_id == turn
							&& !text.is_empty()
							&& call.tool == "subAgentActivity/started"
							&& call.sender_thread_id == *thread
							&& let [child] = call.receiver_thread_ids.as_slice()
							&& let Some(row) =
								visible.iter_mut().find(|r| r.native && &r.id == child)
						{
							row.title = timeline::assignment_label(text).to_owned();
						}
					}
				});
			}

			visible
		})
	})
}

fn motion_ms() -> f32 {
	if settings::reduced_motion() { 0. } else { 180. }
}

fn control() -> ButtonElement {
	nsh_base::button()
		.cursor_pointer()
		.h(prelude::px(HEIGHT))
		.rounded(prelude::px(5.))
		.flex_row()
		.items_center()
		.gap(prelude::px(6.))
		.hover(|s| s.bg(prelude::rgba(if crate::dark() { 0xffffff10 } else { 0x2619300d })))
		.focus_visible(|s| s.bg(prelude::rgba(settings::accent_fill(0x38))))
		.active(|s| s.bg(prelude::rgba(settings::accent_fill(0x48))))
}

fn detail(client: Client, row: ReadSignal<Row>) -> ButtonElement {
	control()
		.px(prelude::px(4.))
		.accessibility_label(move || {
			row.with(|r| {
				let action = if r.native { "Show in Agent graph" } else { "Open" };

				Some(format!("{action}: {} ({})", r.title, r.status).into())
			})
		})
		.on_press(move || {
			let r = row.get_untracked();

			if r.native {
				work::show_thread_in_graph(client, r.id);
			} else {
				client.open(r.id);
			}
		})
		.child(view().size(prelude::px(5.)).rounded_full().flex_none().bg(move || {
			prelude::rgb(row.with(|r| match r.group {
				Group::Attention => settings::palette().status_warning,
				Group::Active => islands::accent(),
				Group::Waiting => settings::muted(),
			}))
		}))
		.child(
			prelude::text(move || row.with(|r| r.title.clone()))
				.number_of_lines(1)
				.flex_1()
				.min_w_0(),
		)
		.child(
			prelude::text(move || row.with(|r| r.status))
				.number_of_lines(1)
				.text_color(|| prelude::rgb(settings::muted()))
				.max_w(prelude::px(180.)),
		)
}

fn show_tasks(rows: &[Row]) -> bool {
	// A native helper can outlive the foreground step that started it.
	!matches!(rows, [] | [Row { group: Group::Active, native: false, .. }])
}

fn summary(rows: &[Row], expanded: bool) -> (String, String) {
	let title = if rows.iter().all(|r| r.native) { "Background tasks" } else { "Tasks" };
	let Some(first) = rows.first() else { return (title.into(), String::new()) };

	// A native task name can be an internal path. Keep the same count when
	// only one is left. Show the affected task immediately if it needs input.
	if !expanded && (first.group == Group::Attention || (!first.native && rows.len() == 1)) {
		let label = if first.title.trim().is_empty() { title } else { first.title.trim() };

		return (label.into(), first.status.into());
	}

	let mut states = Vec::new();

	for (group, name) in [
		(Group::Attention, "need attention"),
		(Group::Active, "active"),
		(Group::Waiting, "waiting"),
	] {
		let count = rows.iter().filter(|r| r.group == group).count();

		if group == Group::Attention && count == 1 {
			states.push("1 needs attention".into());
		} else if count > 0 {
			states.push(format!("{count} {name}"));
		}
	}

	(title.into(), states.join(", "))
}

#[cfg(test)]
mod tests {
	use nsh_core::{
		ApproxTextEngine, Core, MountItem,
		element::Root,
		prelude::{
			self, AccessibilityRole, Accessible as _, Component, EventKind, EventPayload,
			Interactive as _, IntoElement, NoEvent, ParentElement as _, PressEvent, Scope, view,
		},
	};

	use crate::islands::{
		Expansion,
		fixtures::{
			item, {self},
		},
		progress::{self, AgentDispatchStateDto, AgentWorkItemDto, AgentWorkStatusDto},
	};
	use decodex_protocol::AgentPendingEventDto;

	struct SummaryFixture;
	impl Component for SummaryFixture {
		type Event = NoEvent;
		type Props = ();

		fn view(_: (), _: Scope<NoEvent>) -> impl IntoElement {
			let client = crate::Client::new();

			client.connected.set(true);
			client.selected.set(Some("route".into()));

			let roster = super::observe(client);

			view()
				.role(AccessibilityRole::Button)
				.label("Read activity")
				.on_press(move |_: &PressEvent| {
					prelude::global::<Expansion>().set(Expansion::Preview)
				})
				.child(prelude::text(move || roster.1.get().unwrap_or_default()))
		}
	}

	#[test]
	fn requesting_the_title_bar_summary_reads_children_without_opening_the_graph() {
		let mut core =
			Core::new(ApproxTextEngine, prelude::size(prelude::px(480.), prelude::px(480.)));

		core.mount_root(&Root::new::<SummaryFixture>(|| ()));

		let closed = core.commit().expect("summary");
		let requested = |batch: &nsh_core::MountBatch| {
			batch.items.iter().any(|i| matches!(i,MountItem::Text{text,..} if text.text=="route"))
		};

		assert!(!requested(&closed));

		let trigger = closed
			.items
			.iter()
			.find_map(|i| match i {
				MountItem::ViewProps { id, props }
					if props.accessibility.label.as_deref() == Some("Read activity") =>
					Some(*id),
				_ => None,
			})
			.unwrap();

		assert!(core.component_event(trigger, EventKind::Press, &EventPayload::None));
		assert!(requested(&core.commit().expect("open activity")));
	}

	#[test]
	fn progress_keeps_requested_input_first_and_excludes_unrelated_or_finished_tasks() {
		let mut data = fixtures::snapshot(vec![
			fixtures::item("event", None),
			fixtures::item("foreign", None),
			fixtures::item("room", Some("event")),
			fixtures::item("cancelled", Some("event")),
			AgentWorkItemDto {
				status: AgentWorkStatusDto::Resolved,
				..item("check", Some("event"))
			},
			AgentWorkItemDto {
				dispatch_state: AgentDispatchStateDto::Running,
				..item("venue", Some("room"))
			},
			AgentWorkItemDto {
				dispatch_state: AgentDispatchStateDto::Running,
				..item("music", Some("event"))
			},
		]);

		data.archived_work_ids.insert("cancelled".into());
		data.pending_events.push(AgentPendingEventDto {
			id: 1,
			source_event_id: "request".into(),
			work_item_id: "venue".into(),
			event_kind: "permission_pending".into(),
			created_at_micros: 1,
			is_blocking: None,
			delivery_claimed: false,
		});

		let visible = progress::rows(&data, "event", &[]);

		assert_eq!(
			visible.iter().map(|r| (r.id.as_str(), r.status)).collect::<Vec<_>>(),
			[("venue", "Needs you"), ("music", "Running"), ("room", "Not running")]
		);
		assert!(progress::rows(&data, "foreign", &[]).is_empty());
	}

	#[test]
	fn the_last_native_assignment_stays_visible_while_the_assistant_is_available() {
		let data = fixtures::snapshot(vec![fixtures::item("event", None)]);
		let visible = progress::rows(
			&data,
			"event",
			&[fixtures::child("bus", "active"), fixtures::child("train", "active")],
		);

		assert!(!super::show_tasks(&[]));
		assert!(super::show_tasks(&visible[..1]));
		assert_eq!(
			super::summary(&visible[..1], false),
			("Background tasks".into(), "1 active".into())
		);
		assert_eq!(super::summary(&visible, false), ("Background tasks".into(), "2 active".into()));
		assert_eq!(visible[0].title, "Check transit");
		assert!(!super::show_tasks(&[super::Row { native: false, ..visible[0].clone() }]));
		assert!(super::show_tasks(&visible));

		let blocked =
			progress::rows(&data, "event", &[fixtures::child("bus", "waitingOnApproval")]);

		assert!(super::show_tasks(&blocked));

		let waiting = fixtures::snapshot(vec![
			fixtures::item("event", None),
			fixtures::item("room", Some("event")),
		]);

		assert!(super::show_tasks(&progress::rows(&waiting, "event", &[])));
	}

	#[test]
	fn collapsed_tasks_surface_the_blocker_or_the_active_split() {
		let data = fixtures::snapshot(vec![
			fixtures::item("event", None),
			fixtures::item("room", Some("event")),
		]);
		let mut visible = progress::rows(&data, "event", &[fixtures::child("bus", "active")]);

		assert_eq!(super::summary(&visible, false).1, "1 active, 1 waiting");

		visible = progress::rows(&data, "event", &[fixtures::child("bus", "waitingOnApproval")]);

		assert_eq!(
			super::summary(&visible, false),
			("Check transit".into(), "Approval needed".into())
		);
		assert_eq!(
			super::summary(&visible, true),
			("Tasks".into(), "1 needs attention, 1 waiting".into())
		);
		assert_eq!(super::summary(&visible[1..], false).1, "Not running");
	}

	#[test]
	fn native_progress_ignores_idle_and_duplicate_native_or_local_threads() {
		let data = fixtures::snapshot(vec![
			fixtures::item("event", None),
			fixtures::item("room", Some("event")),
		]);
		let visible = progress::rows(
			&data,
			"event",
			&[
				fixtures::child("room-thread", "active"),
				fixtures::child("done", "idle"),
				fixtures::child("bus", "waitingOnApproval"),
				fixtures::child("bus", "active"),
			],
		);

		assert_eq!(visible.len(), 2);
		assert_eq!(
			(visible[0].title.as_str(), visible[0].status),
			("Check transit", "Approval needed")
		);
		assert!(visible[0].native && !visible[1].native);
	}
}
