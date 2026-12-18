//! Model clicks cross the public socket; lost replies trigger reads, not retries.
use std::thread::JoinHandle;

use futures_util::{SinkExt as _, StreamExt as _};
#[cfg(test)] use gpui::AppContext as _;
use gpui::{ParentElement, Styled, TestAppContext};
use tempfile::TempDir;
use tokio::net::UnixListener;
use tokio_tungstenite::tungstenite::Message;

#[cfg(test)]
use crate::shell::agent_surface::models::{
	AgentDispatchStateDto, AgentSnapshotResult, ClientProfile, Entity, Render, Window, WireText,
};
use crate::shell::agent_surface::{
	models::{
		self, AgentActionDto, AgentModelOutcome, AgentModelSelectionState, AgentSnapshotDto,
		AgentSurface, AgentWorkItemDto, AgentWorkStatusDto, Context, ConversationModel,
		ConversationReasoningEffort, EntityId, IntoElement,
	},
	wire_test_support::{self, SERVER},
};
use decodex_protocol::{
	AgentModelResponse, AgentModelSettingsResult, AgentPermissionState, AgentWorkKindDto,
	CURRENT_VERSION, ClientMessage, CommandPayload, QueryPayload, QueryResultEnvelope,
	QueryResultPayload, ServerId, ServerMessage,
};

const EFFORT: &str = "future-provider-reasoning-effort-over-32-bytes";

struct ModelView {
	surface: Entity<AgentSurface>,
}
impl Render for ModelView {
	fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
		self.surface.update(cx, |s, cx| {
			gpui::div()
				.flex()
				.flex_col()
				.child(s.model_settings_panel(&work(), cx))
				.child(s.task_models_panel(&work(), cx))
		})
	}
}

fn fixture(
	preserve: bool,
	confirmed: bool,
) -> (TempDir, ClientProfile, JoinHandle<Vec<AgentActionDto>>) {
	wire_test_support::fixture(move |listener| serve(listener, preserve, confirmed))
}

fn receipt(preserve: bool, confirmed: bool) -> decodex_protocol::AgentModelSelectionReceipt {
	decodex_protocol::AgentModelSelectionReceipt {
		model: ConversationModel::new(if preserve { "plain-model" } else { "future-model" })
			.unwrap(),
		effort: if preserve {
			None
		} else {
			Some(ConversationReasoningEffort::new(EFFORT).unwrap())
		},
		manual: true,
		response: AgentModelResponse::Unknown,
		target_observed: confirmed,
		reconciled: false,
	}
}

fn available() -> AgentModelSelectionState {
	AgentModelSelectionState::Available {
		work_id: EntityId::new("root").unwrap(),
		thread_id: EntityId::new("thread").unwrap(),
		review_token: WireText::new("a".repeat(64)).unwrap(),
		model: ConversationModel::new("current-model").unwrap(),
		model_provider: WireText::new("provider").unwrap(),
		effort: None,
		models: vec![
			model("future-model", vec![ConversationReasoningEffort::new(EFFORT).unwrap()]),
			model("plain-model", vec![]),
		],
		can_update: true,
		last_outcome: None,
		last_receipt: None,
	}
}

fn model(id: &str, efforts: Vec<ConversationReasoningEffort>) -> decodex_protocol::AgentModelDto {
	decodex_protocol::AgentModelDto {
		model: ConversationModel::new(id).unwrap(),
		name: id.into(),
		efforts,
		default_effort: None,
		supports_fast: false,
		service_tiers: vec![],
		default_service_tier: None,
		available_cyber_programs: None,
		specialty: None,
		supports_images: false,
		availability: None,
		upgrade: None,
	}
}

fn work() -> AgentWorkItemDto {
	AgentWorkItemDto {
		id: "root".into(),
		parent_goal_id: None,
		kind: AgentWorkKindDto::Goal,
		title: "Root".into(),
		codex_thread_id: Some("thread".into()),
		active_turn_id: None,
		dispatch_state: AgentDispatchStateDto::Idle,
		status: AgentWorkStatusDto::Open,
		next_check_at_micros: None,
		created_at_micros: 1,
		updated_at_micros: 1,
	}
}

fn snapshot() -> AgentSnapshotDto {
	AgentSnapshotDto {
		agents: Default::default(),
		assistant: Default::default(),
		guardian: Default::default(),
		portfolio: Default::default(),
		archived_work_ids: Default::default(),
		side_chat_sources: Default::default(),
		agent_slots: Default::default(),
		conversation_titles: Default::default(),
		assignment_previews: Default::default(),
		context_references: vec![],
		connection_initializing: false,
		runtime_source: Some(EntityId::new("source").unwrap()),
		projects: vec![],
		work_items: vec![work()],
		dependencies: vec![],
		pending_events: vec![],
	}
}

#[gpui::test]
fn model_click_sends_once_and_retains_unknown_after_lost_reply(cx: &mut TestAppContext) {
	for (preserve, confirmed) in [(false, false), (true, false), (false, true), (true, true)] {
		let (_dir, profile, server) = fixture(preserve, confirmed);
		let (view, visual) = cx.add_window_view(|_, cx| {
			let surface = cx.new(AgentSurface::new);

			cx.observe(&surface, |_, _, cx| cx.notify()).detach();

			surface.update(cx, |s, cx| {
				s.composer.update(cx, |input, cx| input.set_content("Keep this draft", cx));
				s.apply_result(Ok(AgentSnapshotResult::Available(snapshot())));

				s.profile = Some(profile);
			});

			ModelView { surface }
		});

		visual.update(|w, cx| {
			w.resize(gpui::size(gpui::px(900.), gpui::px(700.)));
			w.draw(cx).clear(cx);
		});

		let button = visual.debug_bounds("native-model-settings-read").unwrap();

		visual.simulate_click(button.center(), Default::default());
		visual.run_until_parked();

		let surface = view.read_with(visual, |v, _| v.surface.clone());

		surface.update(visual, |s, cx| {
			assert_eq!(s.composer_model_value(cx).as_deref(), Some("previous-model"));
			assert_eq!(s.composer_effort_value(cx).as_deref(), Some("high"));
		});
		visual.update(crate::ui_frame::draw_current_frame);

		let button = visual.debug_bounds("task-models-read").unwrap();

		visual.simulate_click(button.center(), Default::default());
		visual.run_until_parked();
		visual.update(crate::ui_frame::draw_current_frame);

		assert!(
			visual.debug_bounds("task-model-effort-0").is_none(),
			"choose a model before exposing its efforts"
		);

		let button =
			visual.debug_bounds(if preserve { "task-model-1" } else { "task-model-0" }).unwrap();

		visual.simulate_click(button.center(), Default::default());
		visual.run_until_parked();
		visual.update(crate::ui_frame::draw_current_frame);

		if preserve {
			assert!(visual.debug_bounds("task-model-effort-0").is_none());
		}

		let button = visual
			.debug_bounds(if preserve { "task-model-preserve" } else { "task-model-effort-0" })
			.unwrap();

		visual.simulate_click(button.center(), Default::default());
		visual.run_until_parked();

		assert_eq!(server.join().unwrap().len(), 1);

		let surface = view.read_with(visual, |v, _| v.surface.clone());

		surface.update(visual, |s, cx| {
			assert_eq!(s.composer.read(cx).content(), "Keep this draft");
			assert_eq!(s.composer_model_value(cx), None, "do not retain the pre-edit model");
			assert_eq!(s.composer_effort_value(cx).as_deref(), None);
			assert!(s.task_models.task.is_none());
			assert!(!s.task_models.reviewed);
			assert!(s.task_models.feedback.contains("Change unconfirmed"));

			if confirmed {
				assert!(matches!(
					s.task_models.state,
					Some(AgentModelSelectionState::Available {
						last_outcome: Some(AgentModelOutcome::TargetObserved),
						..
					})
				));
			} else {
				assert!(matches!(
					s.task_models.state,
					Some(AgentModelSelectionState::Pending {
						state: AgentModelOutcome::Unknown,
						..
					})
				));
			}
		});
		visual.update(crate::ui_frame::draw_current_frame);

		assert!(visual.debug_bounds("task-model-0").is_none());
		assert!(
			visual.debug_bounds("task-model-receipt").is_some(),
			"render the durable receipt after a lost reply"
		);

		surface.update(visual, |s, _| s.apply_result(Ok(AgentSnapshotResult::Unavailable)));
		surface.read_with(visual, |s, _| {
			assert!(s.task_models.state.is_none());
			assert!(s.task_models.work.is_none());
		});
	}
}

#[gpui::test]
fn model_review_is_invalidated_on_task_or_source_transition(cx: &mut TestAppContext) {
	let surface = cx.new(AgentSurface::new);

	for change in ["thread", "turn", "running", "removed", "source", "resolved"] {
		surface.update(cx, |s, _| {
			let original = snapshot();

			s.apply_result(Ok(AgentSnapshotResult::Available(original.clone())));

			s.task_models.work = Some("root".into());
			s.task_models.state = Some(available());
			s.task_models.reviewed = true;
			s.task_models.selected_model = Some(ConversationModel::new("future-model").unwrap());

			let epoch = s.task_models.epoch;
			let mut next = original.clone();

			match change {
				"thread" => next.work_items[0].codex_thread_id = Some("other".into()),
				"turn" => next.work_items[0].active_turn_id = Some("other".into()),
				"running" => next.work_items[0].dispatch_state = AgentDispatchStateDto::Running,
				"removed" => next.work_items.clear(),
				"resolved" => next.work_items[0].status = AgentWorkStatusDto::Resolved,
				_ => next.runtime_source = Some(EntityId::new("other-source").unwrap()),
			}

			s.apply_result(Ok(AgentSnapshotResult::Available(next)));

			assert_ne!(s.task_models.epoch, epoch, "{change}");

			s.apply_result(Ok(AgentSnapshotResult::Available(original)));

			assert!(s.task_models.state.is_none());
			assert!(!s.task_models.reviewed);
			assert!(s.task_models.selected_model.is_none());
		});
	}
}

#[gpui::test]
fn child_navigation_and_disconnect_cannot_edit_parent_models(cx: &mut TestAppContext) {
	let (_root, profile, server) = wire_test_support::fixture(|_| async {});

	server.join().unwrap();

	let surface = cx.new(AgentSurface::new);

	surface.update(cx, |s, cx| {
		s.apply_result(Ok(AgentSnapshotResult::Available(snapshot())));

		s.task_models.work = Some("root".into());
		s.task_models.state = Some(available());
		s.task_models.reviewed = true;
		s.profile = Some(profile);

		s.open_native_agent("root", "child", cx);

		assert_eq!(s.native_agents.selected, Some(("root".into(), "child".into())));
		assert!(!s.task_models.reviewed);
		assert!(s.task_models.state.is_none());

		s.update_task_models(
			"root".into(),
			Some((ConversationModel::new("future-model").unwrap(), None)),
			cx,
		);

		assert!(s.task_models.task.is_none());

		s.open_page("root", cx);
		s.apply_result(Ok(AgentSnapshotResult::Unavailable));
		s.update_task_models("root".into(), None, cx);

		assert!(s.task_models.task.is_none());
	});
}

#[gpui::test]
fn running_task_model_controls_follow_current_service_eligibility(cx: &mut TestAppContext) {
	let (view, visual) = cx.add_window_view(|_, cx| {
		let surface = cx.new(AgentSurface::new);

		surface.update(cx, |s, _| {
			let mut next = snapshot();

			next.work_items[0].dispatch_state = AgentDispatchStateDto::Running;
			next.work_items[0].active_turn_id = Some("active".into());

			s.apply_result(Ok(AgentSnapshotResult::Available(next)));

			s.task_models.work = Some("root".into());
			s.task_models.state = Some(available());
			s.task_models.reviewed = true;
		});

		ModelView { surface }
	});

	visual.update(|w, cx| {
		w.resize(gpui::size(gpui::px(900.), gpui::px(700.)));
		w.draw(cx).clear(cx);
	});

	assert!(visual.debug_bounds("task-model-0").is_some());

	let surface = view.read_with(visual, |v, _| v.surface.clone());

	surface.update(visual, |s, cx| {
		if let Some(AgentModelSelectionState::Available { can_update, .. }) =
			&mut s.task_models.state
		{
			*can_update = false;
		}

		cx.notify();
	});

	visual.update(crate::ui_frame::draw_current_frame);

	assert!(visual.debug_bounds("task-model-0").is_none());
}

#[gpui::test]
fn late_model_read_cannot_attach_to_a_changed_task(cx: &mut TestAppContext) {
	let surface = cx.new(AgentSurface::new);

	for changed_source in [false, true] {
		surface.update(cx, |s, cx| {
			let original = snapshot();

			s.apply_result(Ok(AgentSnapshotResult::Available(original.clone())));

			s.task_models.work = Some("root".into());

			let epoch = s.task_models.epoch;
			let mut next = original.clone();

			if changed_source {
				next.runtime_source = Some(EntityId::new("changed").unwrap());
			} else {
				next.work_items[0].codex_thread_id = Some("changed".into());
			}

			s.apply_result(Ok(AgentSnapshotResult::Available(next)));
			s.finish_task_models(
				epoch,
				("root", "thread", original.runtime_source.as_ref().unwrap()),
				false,
				Some((None, available())),
				cx,
			);

			assert!(s.task_models.state.is_none());
			assert!(!s.task_models.reviewed);
		});
	}
}

#[gpui::test]
fn model_history_renders_automatic_reconciliation_without_claiming_delivery(
	cx: &mut TestAppContext,
) {
	let (view, visual) = cx.add_window_view(|_, cx| {
		let surface = cx.new(AgentSurface::new);

		surface.update(cx, |s, _| {
			s.apply_result(Ok(AgentSnapshotResult::Available(snapshot())));

			s.task_models.work = Some("root".into());

			let mut state = available();
			let mut historical = receipt(false, false);

			historical.manual = false;
			historical.reconciled = true;

			let text = models::history_label(&historical);

			assert!(text.contains("automatic fallback"));
			assert!(text.contains("delivery unconfirmed"));
			assert!(text.contains("settings checked after restart"));
			assert!(!text.contains("matching native settings observed"));

			if let AgentModelSelectionState::Available { last_receipt, .. } = &mut state {
				*last_receipt = Some(historical);
			}

			s.task_models.state = Some(state);
		});

		ModelView { surface }
	});

	visual.update(|w, cx| {
		w.resize(gpui::size(gpui::px(900.), gpui::px(700.)));
		w.draw(cx).clear(cx);
	});

	assert!(visual.debug_bounds("task-model-receipt").is_some());

	let surface = view.read_with(visual, |view, _| view.surface.clone());

	surface.read_with(visual, |surface, _| {
		assert!(surface.task_models.task.is_none());
		assert!(!surface.task_models.reviewed);
	});
}

#[gpui::test]
fn ordinary_refresh_keeps_task_model_read_and_selection_receipt(cx: &mut TestAppContext) {
	for (preserve, confirmed) in [(false, false), (true, false), (false, true), (true, true)] {
		let (_dir, profile, server) = fixture(preserve, confirmed);
		let surface = cx.new(AgentSurface::new);

		surface.update(cx, |s, cx| {
			s.apply_result(Ok(AgentSnapshotResult::Available(snapshot())));

			s.profile = Some(profile);

			s.refresh_composer_model_settings(cx);
		});

		cx.run_until_parked();

		let selection = (
			ConversationModel::new(if preserve { "plain-model" } else { "future-model" }).unwrap(),
			if preserve { None } else { Some(ConversationReasoningEffort::new(EFFORT).unwrap()) },
		);

		for selection in [None, Some(selection)] {
			let saving = selection.is_some();

			surface.update(cx, |s, cx| {
				s.update_task_models("root".into(), selection, cx);

				assert!(s.task_models.task.is_some());

				// Advance the snapshot generation before this operation can complete.
				s.generation += 1;

				s.apply_result(Ok(AgentSnapshotResult::Available(snapshot())));
			});

			cx.run_until_parked();
			surface.update(cx, |s, cx| {
				assert!(
					s.task_models.task.is_none(),
					"refresh must not strand a completed operation"
				);
				assert_eq!(s.task_models.reviewed, !saving);

				if saving {
					assert!(s.task_models.feedback.contains("Change unconfirmed"));
					assert_eq!(
						s.composer_model_value(cx),
						None,
						"invalidate the pre-edit model observation"
					);

					if confirmed {
						assert!(matches!(
							s.task_models.state,
							Some(AgentModelSelectionState::Available {
								last_outcome: Some(AgentModelOutcome::TargetObserved),
								..
							})
						));
					} else {
						assert!(matches!(
							s.task_models.state,
							Some(AgentModelSelectionState::Pending {
								state: AgentModelOutcome::Unknown,
								..
							})
						));
					}
				} else {
					assert!(matches!(
						s.task_models.state,
						Some(AgentModelSelectionState::Available { .. })
					));
				}
			});
		}

		assert_eq!(
			server.join().unwrap().len(),
			1,
			"an uncertain model selection must not be retried"
		);
	}
}

#[gpui::test]
fn disconnect_invalidates_task_model_review_before_same_source_reconnect(cx: &mut TestAppContext) {
	let surface = cx.new(AgentSurface::new);

	surface.update(cx, |s, cx| {
		s.apply_result(Ok(AgentSnapshotResult::Available(snapshot())));

		s.task_models.work = Some("root".into());
		s.task_models.state = Some(available());
		s.task_models.reviewed = true;
		s.task_models.selected_model = Some(ConversationModel::new("future-model").unwrap());

		let epoch = s.task_models.epoch;

		s.mark_stale(cx);

		assert_ne!(s.task_models.epoch, epoch);

		s.apply_result(Ok(AgentSnapshotResult::Available(snapshot())));

		assert!(s.task_models.state.is_none());
		assert!(!s.task_models.reviewed);
		assert!(s.task_models.selected_model.is_none());
	});
}

fn model_selection_after_dispatch(
	index: usize,
	preserve: bool,
	confirmed: bool,
) -> AgentModelSelectionState {
	if index == 1 {
		available()
	} else if confirmed {
		let mut state = available();

		if let AgentModelSelectionState::Available {
			model,
			effort,
			last_outcome,
			last_receipt,
			..
		} = &mut state
		{
			*model = ConversationModel::new(if preserve { "plain-model" } else { "future-model" })
				.unwrap();
			*effort = if preserve {
				None
			} else {
				Some(ConversationReasoningEffort::new(EFFORT).unwrap())
			};
			*last_outcome = Some(AgentModelOutcome::TargetObserved);
			*last_receipt = Some(receipt(preserve, true));
		}

		state
	} else {
		AgentModelSelectionState::Pending {
			model: ConversationModel::new(if preserve { "plain-model" } else { "future-model" })
				.unwrap(),
			effort: None,
			state: AgentModelOutcome::Unknown,
			last_receipt: Some(receipt(preserve, false)),
		}
	}
}

async fn serve(listener: UnixListener, preserve: bool, confirmed: bool) -> Vec<AgentActionDto> {
	let mut actions = Vec::new();

	for index in 0..4 {
		let (mut socket, request) = loop {
			let mut socket = wire_test_support::accept(&listener).await;
			let Message::Text(text) = socket.next().await.unwrap().unwrap() else {
				panic!("text request")
			};
			let request: ClientMessage = serde_json::from_str(&text).unwrap();

			// The shared toolbar refresh also reads permissions. This fixture
			// keeps that read separate from the four model-selection operations.
			if let ClientMessage::Query(query) = &request
				&& let QueryPayload::GetAgentPermissionProfiles { work_id } = &query.payload
			{
				assert_eq!(work_id.as_str(), "root");

				socket
					.send(Message::Text(
						serde_json::to_string(&ServerMessage::QueryResult(QueryResultEnvelope {
							version: CURRENT_VERSION,
							server_id: ServerId::new(SERVER).unwrap(),
							query_id: query.query_id.clone(),
							payload: QueryResultPayload::AgentPermissionProfiles(
								AgentPermissionState::Unavailable,
							),
						}))
						.unwrap()
						.into(),
					))
					.await
					.unwrap();

				continue;
			}

			break (socket, request);
		};

		if index == 2 {
			let ClientMessage::Command(command) = request else { panic!("setting command") };
			let CommandPayload::Agent { action } = command.payload else { panic!("Agent command") };
			let AgentActionDto::SetTaskModel { work_id, thread_id, review_token, model, effort } =
				&*action
			else {
				panic!("model action")
			};

			assert_eq!(work_id.as_str(), "root");
			assert_eq!(thread_id.as_str(), "thread");
			assert_eq!(review_token.as_str(), "a".repeat(64));
			assert_eq!(model.as_str(), if preserve { "plain-model" } else { "future-model" });
			assert_eq!(
				effort.as_ref().map(|e| e.as_str()),
				if preserve { None } else { Some(EFFORT) }
			);

			actions.push(*action);
			// Lose the response after dispatch. The client must read, never resend.
			socket.close(None).await.unwrap();

			continue;
		}

		let ClientMessage::Query(query) = request else { panic!("settings read") };

		if index == 0 {
			let QueryPayload::GetAgentModelSettings { work_id } = query.payload else {
				panic!("native observation read")
			};

			assert_eq!(work_id.as_str(), "root");

			let state = AgentModelSettingsResult::Available {
				service_tier: None,
				work_id,
				thread_id: EntityId::new("thread").unwrap(),
				account_id: EntityId::new("account").unwrap(),
				model_provider: Some(WireText::new("provider").unwrap()),
				model: Some(WireText::new("previous-model").unwrap()),
				reasoning_effort: Some(WireText::new("high").unwrap()),
			};
			let result = ServerMessage::QueryResult(QueryResultEnvelope {
				version: CURRENT_VERSION,
				server_id: ServerId::new(SERVER).unwrap(),
				query_id: query.query_id,
				payload: QueryResultPayload::AgentModelSettings(state),
			});

			socket
				.send(Message::Text(serde_json::to_string(&result).unwrap().into()))
				.await
				.unwrap();

			continue;
		}

		let QueryPayload::GetAgentModelSelection { work_id } = query.payload else {
			panic!("account query")
		};

		assert_eq!(work_id.as_str(), "root");

		let state = model_selection_after_dispatch(index, preserve, confirmed);
		let result = ServerMessage::QueryResult(QueryResultEnvelope {
			version: CURRENT_VERSION,
			server_id: ServerId::new(SERVER).unwrap(),
			query_id: query.query_id,
			payload: QueryResultPayload::AgentModelSelection(state),
		});

		socket.send(Message::Text(serde_json::to_string(&result).unwrap().into())).await.unwrap();
	}

	actions
}
