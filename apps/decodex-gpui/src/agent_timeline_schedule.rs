//! Inspect the exact scheduled run from the transcript in Automations.
use gpui::{
	AnyElement, Role, SharedString, Task,
	prelude::{
		InteractiveElement as _, IntoElement as _, ParentElement as _,
		StatefulInteractiveElement as _, Styled as _,
	},
};

use crate::{
	shell::{
		agent_surface,
		agent_surface::{
			automations::RunSource,
			native_timeline::{
				AgentSurface, AgentTimelineContent, AgentTimelineEntry, AgentWorkItemDto, Binding,
				Context, render,
			},
		},
		workspace_symbols,
		workspace_symbols::Symbol,
	},
	ui_motion::HoverHint as _,
	ui_theme::{self, HOVER_FILL},
};
use decodex_protocol::EntityId;

#[derive(Default)]
pub(super) struct Markers {
	pending: Option<(Source, Task<()>)>,
	unavailable: Vec<Source>,
}

#[derive(Clone, Eq, PartialEq)]
struct Source {
	binding: Binding,
	conversation: Option<String>,
	run: RunSource,
}
impl Source {
	fn current(&self, surface: &AgentSurface) -> bool {
		let native = &surface.timeline.native;

		!surface.workspace.browsing
			&& surface.conversation_page() == self.conversation
			&& surface.selected.as_deref() == Some(self.run.work.as_str())
			&& native.binding.as_ref() == Some(&self.binding)
			&& self.run.current(surface)
			&& native.scheduled_followup_turns.contains(self.run.turn.as_str())
			&& native.entries.iter().any(|entry| {
				matches!(&entry.content,
					AgentTimelineContent::Item { turn_id, .. }
					| AgentTimelineContent::TurnBoundary { turn_id, .. }
					if turn_id == self.run.turn.as_str())
					&& surface.entry_thread(entry) == Some(self.run.thread.as_str())
			})
	}
}

impl AgentSurface {
	pub(in crate::shell) fn cancel_automation_jump(&mut self) {
		self.timeline.native.schedule_markers.pending = None;
	}

	fn verify_automation_jump(&mut self, source: Source, cx: &mut Context<Self>) {
		let markers = &self.timeline.native.schedule_markers;

		if !source.current(self)
			|| markers.unavailable.contains(&source)
			|| markers.pending.as_ref().is_some_and(|(pending, _)| pending == &source)
		{
			return;
		}

		let read = source.run.read(None, cx);
		let requested = source.clone();
		let task = cx.spawn(async move |surface, cx| {
			let result = read.await;
			let _ = surface.update(cx, |surface, cx| {
				if surface
					.timeline
					.native
					.schedule_markers
					.pending
					.as_ref()
					.is_none_or(|(source, _)| source != &requested)
				{
					return;
				}

				surface.cancel_automation_jump();

				if requested.current(surface)
					&& let Some(result) = result
				{
					if let Some((receipts, next_after)) =
						requested.run.page(result).filter(|(receipts, _)| !receipts.is_empty())
					{
						surface.open_automation_run(requested.run, receipts, next_after, cx);
					} else {
						surface.timeline.native.schedule_markers.unavailable.push(requested);
					}
				}

				cx.notify();
			});
		});

		self.timeline.native.schedule_markers.pending = Some((source, task));

		cx.notify();
	}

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
			conversation: self.conversation_page(),
			run: RunSource::new(
				self,
				EntityId::new(work.id.clone()).ok()?,
				EntityId::new(self.entry_thread(entry)?).ok()?,
				EntityId::new(turn).ok()?,
			)?,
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
		let markers = &self.timeline.native.schedule_markers;

		if markers.unavailable.contains(&source) {
			return gpui::div().flex().items_start().child(label).into_any_element();
		}

		let key = serde_json::json!([source.run.work, source.run.thread, source.run.turn]);
		let verifying = markers.pending.as_ref().is_some_and(|(pending, _)| pending == &source);
		let marker = label
			.id(SharedString::from(format!("scheduled-followup-{key}")))
			.role(Role::Button)
			.tab_index(0)
			.aria_label(if verifying {
				"Checking scheduled run"
			} else {
				"Open scheduled follow-up in Automations"
			})
			.relative()
			.cursor_pointer()
			.rounded(gpui::px(4.))
			.child(workspace_symbols::icon_sized(Symbol::Forward, 9.))
			.hover(|style| style.bg(ui_theme::rgba(HOVER_FILL)))
			.focus(|style| style.bg(ui_theme::rgba(HOVER_FILL)))
			.hover_hint(if verifying { "Checking scheduled run" } else { "Open in Automations" });

		gpui::div()
			.debug_selector(|| "native-scheduled-followup-link".into())
			.flex()
			.items_start()
			.child(agent_surface::catalog_action(marker, cx, move |surface, _, cx| {
				surface.verify_automation_jump(source.clone(), cx);
			}))
			.into_any_element()
	}
}

#[cfg(test)]
mod tests {
	use futures_util::StreamExt as _;
	use gpui::{InputEvent as _, MouseButton, MouseUpEvent, TestAppContext};
	use tokio::{net::UnixListener, sync::oneshot};
	use tokio_tungstenite::tungstenite::Message;

	use crate::{
		shell::{
			agent_surface::{
				AgentLocation,
				native_timeline::schedule::{
					AgentTimelineContent, AgentTimelineEntry, Binding, EntityId,
				},
				wire_test_support,
			},
			tests,
		},
		ui_frame,
	};
	use decodex_protocol::{
		AgentAutomationHistoryResult, AgentScheduledFollowupOccurrence,
		AgentScheduledFollowupOrigin, AgentScheduledFollowupResult, AgentTimelinePage,
		ClientMessage, QueryPayload, QueryResultPayload, WireText,
	};

	#[derive(Clone, Copy, Eq, PartialEq)]
	enum Lookup {
		Found,
		Missing,
		Stale,
	}

	#[gpui::test]
	fn scheduled_followup_marker_opens_the_exact_archived_run_in_automations(
		cx: &mut TestAppContext,
	) {
		exercise_scheduled_followup_marker(cx, Lookup::Found);
	}

	#[gpui::test]
	fn scheduled_followup_marker_with_no_receipt_stays_in_the_source_chat(cx: &mut TestAppContext) {
		exercise_scheduled_followup_marker(cx, Lookup::Missing);
	}

	#[gpui::test]
	fn scheduled_followup_marker_cannot_open_after_the_runtime_source_changes(
		cx: &mut TestAppContext,
	) {
		exercise_scheduled_followup_marker(cx, Lookup::Stale);
	}

	fn scheduled_followup_page() -> AgentTimelinePage {
		AgentTimelinePage {
			scheduled_followup_turns: ["follow-up".into()].into(),
			terminal_turns: Default::default(),
			source_threads: [(1, "recorded-thread".into()), (2, "recorded-thread".into())].into(),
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
		}
	}

	fn exercise_scheduled_followup_marker(cx: &mut TestAppContext, lookup: Lookup) {
		let (release, response) = oneshot::channel();
		let (_root, profile, server) =
			wire_test_support::fixture(move |listener| serve(listener, response, lookup));
		let (shell, visual) = tests::open_shell(cx);
		let surface = shell.read_with(visual, |shell, _| shell.agent.clone());

		visual.update(|window, _| window.resize(gpui::size(gpui::px(1_000.), gpui::px(700.))));

		let (work, source_chat) = surface.update(visual, |surface, cx| {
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
				scheduled_followup_page(),
			));

			cx.notify();

			(work, surface.navigation_location())
		});

		visual.update(crate::ui_frame::draw_current_frame);

		verify_scheduled_fold_expansion(visual, &surface, &source_chat);

		if lookup == Lookup::Stale {
			surface.update(visual, |surface, cx| {
				surface.snapshot.as_mut().unwrap().runtime_source =
					Some(EntityId::new("another-runtime").unwrap());

				cx.notify();
			});
		}

		release.send(()).unwrap();
		visual.run_until_parked();
		visual.update(crate::ui_frame::draw_current_frame);

		if lookup != Lookup::Found {
			shell.read_with(visual, |shell, cx| {
				assert!(shell.overlay.is_none());
				assert_eq!(shell.agent.read(cx).navigation_location(), source_chat);
			});

			assert!(visual.debug_bounds("automations-page").is_none());
			assert!(visual.debug_bounds("native-scheduled-followup-source").is_some());
			assert_eq!(
				visual.debug_bounds("native-scheduled-followup-link").is_some(),
				lookup == Lookup::Stale
			);
			assert_eq!(server.join().unwrap(), [work]);

			return;
		}

		shell.read_with(visual, |shell, cx| {
			assert!(shell.overlay.is_none());
			assert_eq!(shell.agent.read(cx).navigation_location(), AgentLocation::Automations);
		});

		assert!(visual.debug_bounds("automations-page").is_some());
		assert!(visual.debug_bounds("automations-run-details").is_some());
		assert!(visual.debug_bounds("loading-feedback-Loading scheduled run").is_none());
		assert!(visual.debug_bounds("automations-occurrence").is_some());

		let more = visual.debug_bounds("automations-runs-more").expect("next receipt page");

		visual.simulate_click(more.center(), Default::default());
		visual.run_until_parked();
		visual.update(crate::ui_frame::draw_current_frame);

		assert!(visual.debug_bounds("automations-runs-more").is_none());

		visual.simulate_keystrokes("cmd-[");
		visual.update(crate::ui_frame::draw_current_frame);

		assert!(visual.debug_bounds("automations-page").is_none());
		assert!(visual.debug_bounds("native-scheduled-followup-source").is_some());

		surface.read_with(visual, |surface, _| {
			assert_eq!(surface.navigation_location(), source_chat);
			assert!(surface.timeline.native.expanded_turns.is_empty());
		});
		visual.simulate_keystrokes("cmd-]");
		visual.update(crate::ui_frame::draw_current_frame);

		assert!(visual.debug_bounds("automations-run-details").is_some());
		assert_eq!(server.join().unwrap(), [work.clone(), work]);
	}

	fn verify_scheduled_fold_expansion(
		visual: &mut gpui::VisualTestContext,
		surface: &gpui::Entity<crate::shell::agent_surface::AgentSurface>,
		source_chat: &AgentLocation,
	) {
		let marker =
			visual.debug_bounds("native-scheduled-followup-source").expect("schedule marker");
		let steps = visual.debug_bounds("turn-process-toggle").expect("Steps disclosure");

		assert!(marker.bottom() <= steps.top());

		visual.simulate_mouse_move(marker.center(), None, Default::default());
		visual.update(crate::ui_frame::draw_current_frame);

		assert!(visual.debug_bounds("automations-page").is_none());

		visual.simulate_mouse_down(marker.center(), MouseButton::Left, Default::default());
		// Draw while the preflight lookup is held. The source chat must still be visible.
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

			ui_frame::draw_current_frame(window, cx);
		});

		assert!(visual.debug_bounds("automations-page").is_none());
		assert!(visual.debug_bounds("native-scheduled-followup-link").is_some());
		assert!(visual.debug_bounds("scheduled-followup-details").is_none());

		surface.read_with(visual, |surface, _| {
			assert_eq!(surface.navigation_location(), *source_chat);
			assert!(surface.timeline.native.expanded_turns.is_empty());
		});
	}

	async fn serve(
		listener: UnixListener,
		response: oneshot::Receiver<()>,
		lookup: Lookup,
	) -> Vec<String> {
		let mut response = Some(response);
		let mut requested = Vec::new();

		while requested.len() < if lookup == Lookup::Found { 2 } else { 1 } {
			let mut socket = wire_test_support::accept(&listener).await;
			let Message::Text(text) = socket.next().await.unwrap().unwrap() else {
				panic!("text query")
			};
			let ClientMessage::Query(query) = serde_json::from_str(&text).unwrap() else {
				panic!("query")
			};
			let (work_id, thread_id, turn_id, after) = match query.payload {
				QueryPayload::GetAgentAutomationHistory { before: None } => {
					wire_test_support::answer_query(
						&mut socket,
						query.query_id,
						QueryResultPayload::AgentAutomationHistory(
							AgentAutomationHistoryResult::Available {
								runs: Vec::new(),
								next_before: None,
							},
						),
					)
					.await;

					continue;
				},
				QueryPayload::GetAgentScheduledFollowup { work_id, thread_id, turn_id, after } =>
					(work_id, thread_id, turn_id, after),
				_ => {
					socket.close(None).await.unwrap();

					continue;
				},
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
				QueryResultPayload::AgentScheduledFollowup(if lookup != Lookup::Missing {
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
					}
				} else {
					AgentScheduledFollowupResult::Unavailable
				}),
			)
			.await;
		}

		requested
	}
}
