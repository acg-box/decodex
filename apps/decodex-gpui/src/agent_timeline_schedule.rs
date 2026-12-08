//! Open the Automations workspace for the exact recorded turn in the transcript.
use decodex_protocol::{ClientProfile, EntityId};
use gpui::{AnyElement, Role, SharedString, prelude::*};

use super::{
	AgentSurface, AgentTimelineContent, AgentTimelineEntry, AgentWorkItemDto, Binding, Context,
	render,
};
use crate::{shell::workspace_symbols, ui_motion::HoverHint as _, ui_theme};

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

	fn open(&self, surface: &mut AgentSurface, cx: &mut Context<AgentSurface>) {
		if self.current(surface) {
			surface.open_automation_run(
				self.work.clone(),
				self.thread.clone(),
				self.turn.clone(),
				cx,
			);
		}
	}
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
			return gpui::div().flex().items_start().child(label).into_any_element();
		};
		let key = serde_json::json!([source.work, source.thread, source.turn]);
		let marker = label
			.id(SharedString::from(format!("scheduled-followup-{key}")))
			.role(Role::Button)
			.tab_index(0)
			.aria_label("Open scheduled follow-up in Automations")
			.relative()
			.cursor_pointer()
			.rounded(gpui::px(4.))
			.child(workspace_symbols::icon_sized(workspace_symbols::Symbol::Forward, 9.))
			.hover(|style| style.bg(ui_theme::rgba(ui_theme::HOVER_FILL)))
			.focus(|style| style.bg(ui_theme::rgba(ui_theme::HOVER_FILL)))
			.hover_hint("Open in Automations")
			.on_click(cx.listener(move |surface, _, _, cx| {
				source.open(surface, cx);
				cx.stop_propagation();
			}));
		gpui::div().flex().items_start().child(marker).into_any_element()
	}
}

#[cfg(test)]
mod tests {
	use decodex_protocol::{
		AgentScheduledFollowupOccurrence, AgentScheduledFollowupOrigin,
		AgentScheduledFollowupResult, AgentTimelinePage, ClientMessage, QueryPayload,
		QueryResultPayload, WireText,
	};
	use futures_util::StreamExt as _;
	use gpui::{InputEvent as _, MouseButton, MouseUpEvent, TestAppContext};
	use tokio::{net::UnixListener, sync::oneshot};
	use tokio_tungstenite::tungstenite::Message;

	use super::*;
	use crate::shell::agent_surface::{navigation::AgentLocation, wire_test_support};

	#[gpui::test]
	fn scheduled_followup_marker_opens_the_exact_archived_run_in_automations(
		cx: &mut TestAppContext,
	) {
		let (release, response) = oneshot::channel();
		let (_root, profile, server) =
			wire_test_support::fixture(move |listener| serve(listener, response));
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
		visual.simulate_mouse_move(marker.center(), None, Default::default());
		visual.update(crate::ui_frame::draw_current_frame);
		assert!(visual.debug_bounds("automations-page").is_none());

		visual.simulate_mouse_down(marker.center(), MouseButton::Left, Default::default());
		// Mouse-up opens the workspace. Draw before the test executor drains the pending read.
		visual.update(|window, cx| {
			window.dispatch_event(
				MouseUpEvent {
					position: marker.center(),
					button: MouseButton::Left,
					modifiers: Default::default(),
					click_count: 1,
				}
				.to_platform_input(),
				cx,
			);
			crate::ui_frame::draw_current_frame(window, cx);
		});
		assert!(visual.debug_bounds("automations-page").is_some());
		assert!(visual.debug_bounds("automations-run-details").is_some());
		let loading = visual
			.debug_bounds("loading-feedback-Loading scheduled run")
			.expect("scheduled run loading row");
		assert!(loading.size.height > gpui::px(0.));
		assert!(visual.debug_bounds("scheduled-followup-details").is_none());
		surface.read_with(visual, |surface, _| {
			assert_eq!(surface.navigation_location(), AgentLocation::Automations);
			assert!(surface.timeline.native.expanded_turns.is_empty());
		});

		release.send(()).unwrap();
		visual.run_until_parked();
		visual.update(crate::ui_frame::draw_current_frame);
		assert!(visual.debug_bounds("automations-run-details").is_some());
		assert!(visual.debug_bounds("loading-feedback-Loading scheduled run").is_none());
		assert!(visual.debug_bounds("automations-occurrence").is_some());
		let more = visual.debug_bounds("automations-runs-more").expect("next receipt page");
		visual.simulate_click(more.center(), Default::default());
		visual.run_until_parked();
		visual.update(crate::ui_frame::draw_current_frame);
		assert!(visual.debug_bounds("automations-runs-more").is_none());

		let back = visual.debug_bounds("automations-back-to-chat").expect("back to source chat");
		visual.simulate_click(back.center(), Default::default());
		visual.update(crate::ui_frame::draw_current_frame);
		assert!(visual.debug_bounds("automations-page").is_none());
		surface.read_with(visual, |surface, _| {
			assert_ne!(surface.navigation_location(), AgentLocation::Automations);
			assert!(surface.timeline.native.expanded_turns.is_empty());
		});
		assert_eq!(server.join().unwrap(), [work.clone(), work]);
	}

	async fn serve(listener: UnixListener, response: oneshot::Receiver<()>) -> Vec<String> {
		let mut response = Some(response);
		let mut requested = Vec::new();
		while requested.len() < 2 {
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
			let first = requested.is_empty();
			assert_eq!(after, if first { None } else { Some(101) });
			requested.push(work_id.as_str().to_owned());
			if let Some(response) = response.take() {
				response.await.unwrap();
			}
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
							origin: AgentScheduledFollowupOrigin::Agent {
								owner_id: EntityId::new("scheduled-agent").unwrap(),
							},
							task_id: Some(WireText::new("daily-review").unwrap()),
							due_at_micros: 1_765_000_000_000_000,
							interval_seconds: Some(86_400),
							instruction: Some(WireText::new("Review the queue").unwrap()),
							instruction_truncated: false,
						}],
						next_after: first.then_some(101),
					},
				),
			)
			.await;
		}
		requested
	}
}
