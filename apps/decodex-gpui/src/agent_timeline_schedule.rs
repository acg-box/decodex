//! Read the immutable schedule receipts for a scheduled turn in the transcript.
use std::{cell::Cell, rc::Rc, time::Duration};

use decodex_protocol::{
	AgentScheduledFollowupOccurrence, AgentScheduledFollowupResult, ClientProfile, EntityId,
};
use gpui::{
	Anchor, AnyElement, Bounds, Div, FocusHandle, KeyDownEvent, ParentElement as _, Pixels, Role,
	SharedString, Styled as _, Task, Window, prelude::*,
};

use super::{
	AgentClient, AgentSurface, AgentTimelineContent, AgentTimelineEntry, AgentWorkItemDto, Binding,
	Context, render,
};
use crate::{shell::workspace_symbols, ui_loading, ui_motion, ui_theme, ui_time};

type Trigger = Rc<Cell<Option<Bounds<Pixels>>>>;

#[derive(Clone, PartialEq, Eq)]
struct Source {
	binding: Binding,
	work: EntityId,
	thread: EntityId,
	turn: EntityId,
	profile: ClientProfile,
	runtime_source: Option<EntityId>,
}

impl Source {
	fn current(&self, surface: &AgentSurface) -> bool {
		let native = &surface.timeline.native;
		surface.selected.as_deref() == Some(self.work.as_str())
			&& native.binding.as_ref() == Some(&self.binding)
			&& surface.profile.as_ref() == Some(&self.profile)
			&& surface.snapshot.as_ref().and_then(|snapshot| snapshot.runtime_source.as_ref())
				== self.runtime_source.as_ref()
			&& native.scheduled_followup_turns.contains(self.turn.as_str())
			&& native.entries.iter().any(|entry| {
				matches!(&entry.content,
					AgentTimelineContent::Item { turn_id, .. }
					| AgentTimelineContent::TurnBoundary { turn_id, .. }
					if turn_id == self.turn.as_str())
					&& surface.entry_thread(entry) == Some(self.thread.as_str())
			})
	}

	fn key(&self) -> String {
		serde_json::json!([self.work, self.thread, self.turn]).to_string()
	}
}

pub(super) struct Inspection {
	source: Source,
	instance: Rc<()>,
	bounds: Trigger,
	focus: FocusHandle,
	return_focus: Option<FocusHandle>,
	task: Option<Task<()>>,
	occurrences: Vec<AgentScheduledFollowupOccurrence>,
	next_after: Option<i64>,
	failed: bool,
}

impl AgentSurface {
	fn schedule_source(
		&self,
		work: &AgentWorkItemDto,
		turn: &str,
		entry: &AgentTimelineEntry,
	) -> Option<Source> {
		let binding = self.timeline.native.binding.as_ref()?;
		if binding.work != work.id || self.selected.as_deref() != Some(work.id.as_str()) {
			return None;
		}
		Some(Source {
			binding: binding.clone(),
			work: EntityId::new(work.id.clone()).ok()?,
			thread: EntityId::new(self.entry_thread(entry)?).ok()?,
			turn: EntityId::new(turn).ok()?,
			profile: self.profile.clone()?,
			runtime_source: self
				.snapshot
				.as_ref()
				.and_then(|snapshot| snapshot.runtime_source.clone()),
		})
	}

	pub(super) fn scheduled_followup_marker(
		&self,
		work: &AgentWorkItemDto,
		turn: &str,
		entry: &AgentTimelineEntry,
		cx: &mut Context<Self>,
	) -> AnyElement {
		let label = render::scheduled_followup_source();
		let Some(source) = self.schedule_source(work, turn, entry) else {
			return label.into_any_element();
		};
		let source = Rc::new(source);
		let key = source.key();
		let inspection = self
			.timeline
			.native
			.schedule_inspection
			.as_ref()
			.filter(|inspection| inspection.source == *source);
		let measured =
			inspection.map(|inspection| Rc::clone(&inspection.bounds)).unwrap_or_default();
		let click_bounds = Rc::clone(&measured);
		let key_bounds = Rc::clone(&measured);
		let click_source = Rc::clone(&source);
		let keyboard_source = Rc::clone(&source);
		let marker = label
			.id(SharedString::from(format!("scheduled-followup-{key}")))
			.role(Role::Button)
			.tab_index(0)
			.aria_label("Scheduled follow-up")
			.aria_expanded(inspection.is_some())
			.relative()
			.cursor_pointer()
			.rounded(gpui::px(4.))
			.child(workspace_symbols::icon_sized(workspace_symbols::Symbol::ChevronDown, 9.))
			.hover(|style| style.bg(ui_theme::rgba(ui_theme::HOVER_FILL)))
			.focus(|style| style.bg(ui_theme::rgba(ui_theme::HOVER_FILL)))
			.on_click(cx.listener(move |surface, _, window, cx| {
				cx.stop_propagation();
				surface.toggle_scheduled_followup(
					&click_source,
					Rc::clone(&click_bounds),
					window,
					cx,
				);
			}))
			.on_key_down(cx.listener(move |surface, event: &KeyDownEvent, window, cx| {
				match event.keystroke.key.as_str() {
					"enter" | "space" if !event.is_held => {
						surface.toggle_scheduled_followup(
							&keyboard_source,
							Rc::clone(&key_bounds),
							window,
							cx,
						);
						cx.stop_propagation();
					},
					"escape"
						if surface.dismiss_scheduled_followup(&keyboard_source, window, cx) =>
						cx.stop_propagation(),
					_ => {},
				}
			}))
			.child(
				gpui::canvas(move |bounds, _, _| measured.set(Some(bounds)), |_, _, _, _| {})
					.absolute()
					.inset_0(),
			);
		let mut row = gpui::div().flex().items_start().child(marker);
		if let Some(inspection) = inspection
			&& let Some(bounds) = inspection.bounds.get()
		{
			row = row.child(
				gpui::deferred(
					gpui::anchored()
						.anchor(Anchor::TopLeft)
						.position(gpui::point(bounds.left(), bounds.bottom()))
						.snap_to_window_with_margin(gpui::px(8.))
						.child(gpui::div().w(gpui::px(350.)).child(ui_motion::popover(
							SharedString::from(format!("scheduled-followup-details-{key}")),
							true,
							details(inspection, cx),
						))),
				)
				.with_priority(4),
			);
		}
		row.into_any_element()
	}

	fn toggle_scheduled_followup(
		&mut self,
		source: &Source,
		bounds: Trigger,
		window: &mut Window,
		cx: &mut Context<Self>,
	) {
		if self.dismiss_scheduled_followup(source, window, cx) || !source.current(self) {
			return;
		}
		let return_focus = window.focused(cx);
		let focus = cx.focus_handle();
		window.focus(&focus, cx);
		self.timeline.native.schedule_inspection = Some(Inspection {
			source: source.clone(),
			instance: Rc::default(),
			bounds,
			focus,
			return_focus,
			task: None,
			occurrences: Vec::new(),
			next_after: None,
			failed: false,
		});
		self.read_scheduled_followup(source, None, cx);
	}

	fn close_scheduled_followup(&mut self, source: &Source, cx: &mut Context<Self>) -> bool {
		if self
			.timeline
			.native
			.schedule_inspection
			.as_ref()
			.is_none_or(|inspection| inspection.source != *source)
		{
			return false;
		}
		self.timeline.native.schedule_inspection = None;
		cx.notify();
		true
	}

	fn dismiss_scheduled_followup(
		&mut self,
		source: &Source,
		window: &mut Window,
		cx: &mut Context<Self>,
	) -> bool {
		let return_focus = self
			.timeline
			.native
			.schedule_inspection
			.as_ref()
			.and_then(|inspection| inspection.return_focus.clone());
		if !self.close_scheduled_followup(source, cx) {
			return false;
		}
		if let Some(focus) = return_focus {
			window.focus(&focus, cx);
		}
		true
	}

	fn read_scheduled_followup(
		&mut self,
		source: &Source,
		after: Option<i64>,
		cx: &mut Context<Self>,
	) {
		let Some(inspection) = self.timeline.native.schedule_inspection.as_ref() else { return };
		if inspection.source != *source
			|| inspection.task.is_some()
			|| !source.current(self)
			|| after.is_some_and(|cursor| inspection.next_after != Some(cursor))
		{
			return;
		}
		let source = inspection.source.clone();
		let instance = Rc::clone(&inspection.instance);
		let request = source.clone();
		let read = cx.background_executor().spawn(async move {
			let runtime =
				tokio::runtime::Builder::new_current_thread().enable_all().build().ok()?;
			runtime.block_on(async move {
				tokio::time::timeout(
					Duration::from_secs(20),
					AgentClient::new(request.profile).scheduled_followup(
						request.work,
						request.thread,
						request.turn,
						after,
					),
				)
				.await
				.ok()?
				.ok()
			})
		});
		let inspection = self.timeline.native.schedule_inspection.as_mut().unwrap();
		inspection.failed = false;
		inspection.task = Some(cx.spawn(async move |surface, cx| {
			let page = read.await;
			let _ = surface.update(cx, |surface, cx| {
				surface.finish_scheduled_followup(&source, &instance, page, cx);
			});
		}));
		cx.notify();
	}

	fn finish_scheduled_followup(
		&mut self,
		source: &Source,
		instance: &Rc<()>,
		page: Option<AgentScheduledFollowupResult>,
		cx: &mut Context<Self>,
	) {
		if !source.current(self) {
			return;
		}
		let Some(inspection) = self
			.timeline
			.native
			.schedule_inspection
			.as_mut()
			.filter(|inspection| Rc::ptr_eq(&inspection.instance, instance))
		else {
			return;
		};
		inspection.task = None;
		match page {
			Some(AgentScheduledFollowupResult::Available {
				work_id,
				thread_id,
				turn_id,
				occurrences,
				next_after,
			}) if work_id == source.work
				&& thread_id == source.thread
				&& turn_id == source.turn =>
			{
				inspection.occurrences.extend(occurrences);
				inspection.next_after = next_after;
			},
			_ => inspection.failed = true,
		}
		cx.notify();
	}
}

fn details(inspection: &Inspection, cx: &mut Context<AgentSurface>) -> impl IntoElement {
	let source = inspection.source.clone();
	let outside_source = source.clone();
	let more_source = source.clone();
	let keyboard_source = source.clone();
	let trigger = Rc::clone(&inspection.bounds);
	let focus = inspection.focus.clone();
	let keyboard_focus = focus.clone();
	let cursor = inspection.next_after;
	let show_more = cursor.is_some();
	gpui::div()
		.id(SharedString::from(format!("scheduled-followup-content-{}", inspection.source.key())))
		.debug_selector(|| "scheduled-followup-details".into())
		.role(Role::Dialog)
		.track_focus(&inspection.focus)
		.aria_label("Scheduled follow-up details")
		.p(gpui::px(12.))
		.flex()
		.flex_col()
		.gap(gpui::px(8.))
		.occlude()
		.on_mouse_down_out(cx.listener(move |surface, event: &gpui::MouseDownEvent, _, cx| {
			if trigger.get().is_none_or(|bounds| !bounds.contains(&event.position)) {
				surface.close_scheduled_followup(&outside_source, cx);
			}
		}))
		.on_key_down(cx.listener(move |surface, event: &KeyDownEvent, window, cx| {
			if event.keystroke.key == "escape"
				&& surface.dismiss_scheduled_followup(&source, window, cx)
			{
				cx.stop_propagation();
			}
		}))
		.child(gpui::div().font_weight(gpui::FontWeight::MEDIUM).child("Scheduled follow-up"))
		.child(
			gpui::div()
				.id("scheduled-followup-occurrences")
				.max_h(gpui::px(330.))
				.overflow_y_scroll()
				.flex()
				.flex_col()
				.gap(gpui::px(12.))
				.children(inspection.occurrences.iter().map(occurrence)),
		)
		.when(inspection.task.is_some(), |panel| {
			panel.child(ui_loading::loading("Loading schedule details"))
		})
		.when(
			inspection.failed || (inspection.task.is_none() && inspection.occurrences.is_empty()),
			|panel| {
				panel.child(crate::shell::agent_surface::muted(
					"Scheduled occurrence details are unavailable.",
				))
			},
		)
		.when(show_more, |panel| {
			panel.child(
				gpui::div()
					.id("scheduled-followup-more")
					.debug_selector(|| "scheduled-followup-more".into())
					.role(Role::Button)
					.tab_index(0)
					.cursor_pointer()
					.text_color(ui_theme::rgb(ui_theme::ACCENT))
					.child("Show more")
					.on_click(cx.listener(move |surface, _, window, cx| {
						window.focus(&focus, cx);
						surface.read_scheduled_followup(&more_source, cursor, cx);
						cx.stop_propagation();
					}))
					.on_key_down(cx.listener(move |surface, event: &KeyDownEvent, window, cx| {
						if !event.is_held
							&& matches!(event.keystroke.key.as_str(), "enter" | "space")
						{
							window.focus(&keyboard_focus, cx);
							surface.read_scheduled_followup(&keyboard_source, cursor, cx);
							cx.stop_propagation();
						}
					})),
			)
		})
}

fn occurrence(receipt: &AgentScheduledFollowupOccurrence) -> Div {
	gpui::div()
		.debug_selector(|| "scheduled-followup-occurrence".into())
		.flex()
		.flex_col()
		.gap(gpui::px(4.))
		.child(detail("Scheduled for (local time)", ui_time::timestamp(receipt.due_at_micros)))
		.children(
			receipt.interval_seconds.map(|seconds| detail("Repeat interval", interval(seconds))),
		)
		.children(receipt.task_id.as_ref().map(|id| detail("Task ID", id.as_str().to_owned())))
		.children(
			receipt
				.instruction
				.as_ref()
				.map(|message| detail("Instruction", message.as_str().to_owned())),
		)
		.when(receipt.instruction_truncated, |rows| {
			rows.child(crate::shell::agent_surface::muted("Instruction preview shortened."))
		})
}

fn detail(label: &'static str, value: String) -> Div {
	gpui::div()
		.flex()
		.flex_col()
		.child(crate::shell::agent_surface::muted(label))
		.child(gpui::div().min_w_0().child(value))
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
		AgentTimelinePage, ClientMessage, QueryPayload, QueryResultPayload, WireText,
	};
	use futures_util::{SinkExt as _, StreamExt as _};
	use gpui::TestAppContext;
	use tokio::net::UnixListener;
	use tokio_tungstenite::tungstenite::Message;

	use super::*;
	use crate::shell::agent_surface::wire_test_support;

	#[gpui::test]
	fn scheduled_followup_marker_reads_exact_archived_occurrences_without_opening_steps(
		cx: &mut TestAppContext,
	) {
		let (_root, profile, server) = wire_test_support::fixture(serve);
		let (surface, visual) = cx.add_window_view(|_, cx| AgentSurface::new(cx));
		visual.update(|window, _| window.resize(gpui::size(gpui::px(1_000.), gpui::px(700.))));
		let work = surface.update(visual, |surface, cx| {
			surface.visual_workspace_fixture(cx);
			surface.workspace.graph_visible = false;
			surface.profile = Some(profile);
			let work = surface
				.snapshot
				.as_mut()
				.unwrap()
				.work_items
				.iter_mut()
				.find(|work| Some(&work.id) == surface.selected.as_ref())
				.unwrap();
			work.codex_thread_id = Some("selected-thread".into());
			let work = work.id.clone();
			assert!(surface.timeline.native.replace(
				Binding {
					work: work.clone(),
					thread: "selected-thread".into(),
					account: "account".into()
				},
				AgentTimelinePage {
					scheduled_followup_turns: ["follow-up".into()].into(),
					terminal_turns: Default::default(),
					source_threads:
						[(1, "recorded-thread".into()), (2, "recorded-thread".into())].into(),
					thread_id: "selected-thread".into(),
					entries: vec![
						AgentTimelineEntry {
							position: 1,
							content: AgentTimelineContent::Item {
								collaboration: None,
								phase: None,
								turn_id: "follow-up".into(),
								item_id: "step".into(),
								kind: "reasoning".into(),
								text: "A recorded action".into(),
								truncated: false,
								activity: None,
								attachments: Vec::new(),
							},
						},
						AgentTimelineEntry {
							position: 2,
							content: AgentTimelineContent::TurnBoundary {
								started_at_micros: None,
								turn_id: "follow-up".into(),
								completed: true,
								status: Some("failed".into()),
								duration_ms: None,
								usage_summary: None,
								usage: None,
								timing: None,
								error: None,
							},
						},
					],
					next_cursor: None,
					weather: Default::default(),
					thread_token_total: None,
					thread_token_breakdown: None,
					thread_metrics: None,
					safety_buffering_turn_id: None,
					observed_activities: Vec::new(),
					active_realtime_session_at_page_start: None,
				},
			));
			cx.notify();
			work
		});

		visual.update(crate::ui_frame::draw_current_frame);
		let marker =
			visual.debug_bounds("native-scheduled-followup-source").expect("schedule marker");
		let steps = visual.debug_bounds("turn-process-toggle").expect("Steps disclosure");
		assert!(marker.bottom() <= steps.top());
		visual.simulate_click(marker.center(), Default::default());
		visual.run_until_parked();
		visual.update(crate::ui_frame::draw_current_frame);
		assert!(visual.debug_bounds("scheduled-followup-details").is_some());
		assert!(visual.debug_bounds("scheduled-followup-occurrence").is_some());
		surface.read_with(visual, |surface, _| {
			let native = &surface.timeline.native;
			let details = native.schedule_inspection.as_ref().unwrap();
			assert_eq!(details.occurrences.len(), 1);
			assert_eq!(
				details.occurrences[0].instruction.as_ref().unwrap().as_str(),
				"Review the queue"
			);
			assert_eq!(details.occurrences[0].interval_seconds, Some(86_400));
			assert!(native.expanded_turns.is_empty());
		});

		let more = visual.debug_bounds("scheduled-followup-more").expect("next receipt page");
		visual.simulate_click(more.center(), Default::default());
		visual.run_until_parked();
		visual.update(crate::ui_frame::draw_current_frame);
		assert!(visual.debug_bounds("scheduled-followup-more").is_none());
		surface.read_with(visual, |surface, _| {
			let native = &surface.timeline.native;
			let details = native.schedule_inspection.as_ref().unwrap();
			assert_eq!(details.occurrences.len(), 2);
			assert!(details.occurrences[1].task_id.is_none());
			assert!(details.occurrences[1].instruction.is_none());
			assert!(native.expanded_turns.is_empty());
		});

		visual.simulate_keystrokes("escape");
		visual.update(crate::ui_frame::draw_current_frame);
		assert!(visual.debug_bounds("scheduled-followup-details").is_none());
		surface.read_with(visual, |surface, _| {
			assert!(surface.timeline.native.expanded_turns.is_empty());
		});
		assert_eq!(server.join().unwrap(), [work.clone(), work]);
	}

	async fn serve(listener: UnixListener) -> Vec<String> {
		let mut requests = Vec::new();
		while requests.len() < 2 {
			let mut socket = wire_test_support::accept(&listener).await;
			let Message::Text(text) = socket.next().await.unwrap().unwrap() else {
				panic!("text query")
			};
			let ClientMessage::Query(query) = serde_json::from_str(&text).unwrap() else {
				panic!("query")
			};
			let QueryPayload::GetAgentScheduledFollowup { work_id, thread_id, turn_id, after } =
				query.payload
			else {
				socket.close(None).await.unwrap();
				continue;
			};
			assert_eq!(thread_id.as_str(), "recorded-thread");
			assert_eq!(turn_id.as_str(), "follow-up");
			let first = requests.is_empty();
			assert_eq!(after, if first { None } else { Some(101) });
			requests.push(work_id.as_str().to_owned());
			wire_test_support::answer_query(
				&mut socket,
				query.query_id,
				QueryResultPayload::AgentScheduledFollowup(
					AgentScheduledFollowupResult::Available {
						work_id,
						thread_id,
						turn_id,
						occurrences: vec![AgentScheduledFollowupOccurrence {
							occurrence_id: if first { 101 } else { 103 },
							task_id: first.then(|| WireText::new("daily-review").unwrap()),
							due_at_micros: 1_765_000_000_000_000,
							interval_seconds: first.then_some(86_400),
							instruction: first.then(|| WireText::new("Review the queue").unwrap()),
							instruction_truncated: false,
						}],
						next_after: first.then_some(101),
					},
				),
			)
			.await;
		}
		requests
	}
}
