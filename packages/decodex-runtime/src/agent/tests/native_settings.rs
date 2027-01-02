use std::iter;

use crate::agent::tests::{
	self, AgentConfig, AgentCoordinator, AgentDisposition, AgentError, ClientError,
	EnqueueAgentEvent, ServerEvent, SqliteStore,
};
use decodex_core::DecodexRoot;

#[tokio::test]
async fn board_default_respects_native_selection_at_start_and_cold_resume() {
	for (version, selection, enabled, supply_default) in [
		("v2", serde_json::json!({"message_board_in_memory":false}), true, true),
		("v2", serde_json::json!({}), false, false),
		("v1", serde_json::json!({}), true, false),
		("disabled", serde_json::json!({}), true, false),
		("v2", serde_json::json!(false), true, false),
		("v2", serde_json::json!({"enabled":false}), true, false),
		("v2", serde_json::json!(true), true, false),
	] {
		let (mut agent, mut sent, _directory) = tests::fixture_with_history(serde_json::json!({
			"_features":{"agent_message_board":true,"multi_agent_v2":selection}, "_agents":{"enabled":enabled},
			"_models":[{"model":"selected-model","displayName":"Test","multiAgentVersion":version,
				"supportedReasoningEfforts":[{"reasoningEffort":"high"}]}]
		}))
		.await;
		let thread = "opaque thread/1";

		agent.start_agent("agent", "Start").await.unwrap();

		tests::complete(&mut agent, "agent").await;

		agent.loaded_threads.clear();

		let resume = agent.resume_observer_params(thread, true).await.unwrap();
		let start =
			iter::from_fn(|| sent.try_recv().ok()).find(|r| r["method"] == "thread/start").unwrap();

		for params in [&start["params"], &resume] {
			assert!(
				params["config"]
					.get("features.multi_agent_v2.multi_agent_mode_hint_text")
					.is_none()
			);
			assert_eq!(
				params["config"]["features.multi_agent_v2.enabled"].as_bool(),
				supply_default.then_some(true)
			);
		}
	}
}

#[tokio::test]
async fn personal_delegation_uses_native_policy_at_start_and_resume_without_changing_effort() {
	for (version, features, enabled, proactive) in [
		("v2", serde_json::json!({"multi_agent_v2":{"message_board_in_memory":false}}), true, true),
		("v2", serde_json::json!({"multi_agent_v2":{"enabled":true}}), true, true),
		(
			"v2",
			serde_json::json!({"multi_agent_v2":{"multi_agent_mode_hint_text":""}}),
			true,
			false,
		),
		(
			"v2",
			serde_json::json!({"multi_agent_v2":{"multi_agent_mode_hint_text":"Custom"}}),
			true,
			false,
		),
		("v2", serde_json::json!({"multi_agent_v2":{"disable_native_tools":true}}), true, false),
		("v2", serde_json::json!({"multi_agent_v2":{"enabled":false}}), true, false),
		("v2", serde_json::json!({"multi_agent_v2":false}), true, false),
		("v2", serde_json::json!({"multi_agent":false}), true, false),
		("v2", serde_json::json!({"wake_on_agent_messages":false}), true, false),
		("v2", serde_json::json!({}), false, false),
		("v1", serde_json::json!({}), true, false),
	] {
		let mut features = features;

		features["agent_message_board"] = true.into();

		let (mut agent, mut sent, _dir) = tests::fixture_with_history(serde_json::json!({
			"_features":features, "_agents":{"enabled":enabled},
			"_models":[{"model":"selected-model","displayName":"Test","multiAgentVersion":version,
				"supportedReasoningEfforts":[{"reasoningEffort":"high"}]}]
		}))
		.await;

		agent
			.store
			.create_assistant(AgentCoordinator::new_conversation_work("personal").unwrap())
			.await
			.unwrap();
		agent.send_fixture_input("personal", "Plan a tour and research tides.").await.unwrap();

		tests::complete(&mut agent, "personal").await;

		agent.loaded_threads.clear();

		let resume = agent.resume_observer_params("opaque thread/1", true).await.unwrap();
		let start =
			iter::from_fn(|| sent.try_recv().ok()).find(|r| r["method"] == "thread/start").unwrap();
		let work = agent.store.get_agent_work_item("personal".into()).await.unwrap();
		let renewed = agent.work_thread_params(&work).await.unwrap();

		assert_eq!(
			start["params"]["config"]["model_reasoning_effort"],
			renewed["config"]["model_reasoning_effort"]
		);

		for params in [&start["params"], &resume] {
			assert_eq!(
				params["config"]["features.multi_agent_v2.multi_agent_mode_hint_text"].is_string(),
				proactive,
				"{version} {features} {enabled}"
			);

			let role = params["developerInstructions"].as_str().unwrap();

			assert!(role.contains("ask_grok"));
			assert!(role.contains("Never send that request through a Subagent"));

			if proactive {
				let hint = params["config"]["features.multi_agent_v2.multi_agent_mode_hint_text"]
					.as_str()
					.unwrap();

				assert!(hint.contains("Call dedicated background tools directly"));
				assert!(hint.contains("spawn_agent"));
			}

			assert!(params.get("multiAgentMode").is_none());
		}
	}
}

#[tokio::test]
async fn cold_resume_preserves_task_selection_and_partial_user_changes() {
	let (mut agent, mut sent, _directory) = tests::fixture().await;

	agent.start_agent("agent", "Start").await.unwrap();

	tests::complete(&mut agent, "agent").await;

	agent.store.enqueue_agent_event(EnqueueAgentEvent {
		source_event_id:"changed-model".into(),work_item_id:"agent".into(),event_kind:"user_message".into(),
		payload:serde_json::json!({"text":"Use the selected model","options":{"attachments":[],"execution":{"model":"chosen-model","reasoning_effort":"future-effort"}}}).to_string(),
	}).await.unwrap();
	agent.wake_pending().await.unwrap();

	tests::complete(&mut agent, "agent").await;

	let config = AgentConfig::new("new-startup-model".into(), "low".into(), "/tmp".into());
	let mut agent =
		AgentCoordinator::new(agent.store.clone(), agent.client.clone(), config).unwrap();

	while sent.try_recv().is_ok() {}

	agent.send_fixture_input("agent", "Continue").await.unwrap();

	let requests: Vec<_> = iter::from_fn(|| sent.try_recv().ok()).collect();
	let resume = requests.iter().find(|r| r["method"] == "thread/resume").unwrap();

	tests::assert_agent_resume(&resume["params"], "opaque thread/1", true);

	let turn = requests.iter().find(|r| r["method"] == "turn/start").unwrap();

	assert_eq!(turn["params"]["model"], "chosen-model");
	assert_eq!(turn["params"]["effort"], "future-effort");

	tests::complete(&mut agent, "agent").await;

	agent.store.enqueue_agent_event(EnqueueAgentEvent {
		source_event_id:"effort-only".into(),work_item_id:"agent".into(),event_kind:"user_message".into(),
		payload:serde_json::json!({"text":"Only change effort","options":{"attachments":[],"execution":{"reasoning_effort":"high"}}}).to_string(),
	}).await.unwrap();
	agent.wake_pending().await.unwrap();

	let turn =
		iter::from_fn(|| sent.try_recv().ok()).find(|r| r["method"] == "turn/start").unwrap();

	assert_eq!(turn["params"]["model"], "chosen-model");
	assert_eq!(turn["params"]["effort"], "high");
}

#[tokio::test]
async fn a_changed_native_selection_cancels_capacity_retry_without_a_new_turn() {
	let failure = serde_json::json!({"id":"opaque turn/1","status":"failed","error":{"message":"At capacity","codexErrorInfo":"serverOverloaded"},"items":[]});
	let (mut agent, mut sent, _directory) = tests::fixture_with_history(
		serde_json::json!({"opaque thread/1":{"thread":{"id":"opaque thread/1","turns":[failure]}}}),
	)
	.await;

	agent.start_agent("agent", "Start").await.unwrap();
	agent
		.handle_event(ServerEvent::Notification {
			method: "turn/completed".into(),
			params: serde_json::json!({"threadId":"opaque thread/1","turn":failure}),
		})
		.await
		.unwrap();

	assert!(agent.store.pending_agent_capacity_retry("agent".into()).await.unwrap().is_some());

	while sent.try_recv().is_ok() {}

	for (thread, model) in [("foreign", "different"), ("opaque thread/1", "selected-model")] {
		agent
			.handle_event(ServerEvent::Notification {
				method: "thread/settings/updated".into(),
				params: serde_json::json!({"threadId":thread,"threadSettings":{"model":model,"effort":"high"}}),
			})
			.await
			.unwrap();

		assert!(agent.store.pending_agent_capacity_retry("agent".into()).await.unwrap().is_some());
	}

	agent.handle_event(ServerEvent::Notification {method:"thread/settings/updated".into(),params:serde_json::json!({"threadId":"opaque thread/1","threadSettings":{"model":"new-model","effort":"high"}})}).await.unwrap();

	assert!(agent.store.pending_agent_capacity_retry("agent".into()).await.unwrap().is_none());

	agent.check_due_followups(i64::MAX).await.unwrap();

	assert!(iter::from_fn(|| sent.try_recv().ok()).all(|r| r["method"] != "turn/start"));
}

#[tokio::test]
async fn known_settings_refusal_preserves_unsent_input_for_user_decision() {
	let (mut agent, mut sent, _directory) = tests::fixture().await;

	agent.start_agent("agent", "Start").await.unwrap();

	tests::complete(&mut agent, "agent").await;

	let previous = agent.store.get_agent_work_item("agent".into()).await.unwrap();

	agent.enqueue_user_message("agent", "pending", "Keep this input").await.unwrap();

	let event = agent
		.store
		.list_pending_agent_events(100)
		.await
		.unwrap()
		.into_iter()
		.find(|e| e.event_kind == "user_message")
		.unwrap();

	agent.store.begin_agent_dispatch_with_events("agent".into(), vec![event.id]).await.unwrap();

	while sent.try_recv().is_ok() {}

	let result = agent
		.finish_dispatch_attempt(
			&previous,
			None,
			Err(ClientError::StaleHistory.into()),
			None,
			true,
			None,
		)
		.await;

	assert!(matches!(
		result,
		Err(AgentError::InputNotSent(decodex_database::AgentDispatchRefusal::SettingsChanged))
	));

	let event = agent.store.get_agent_inbox_event(event.id).await.unwrap();

	assert_eq!(event.disposition, Some(AgentDisposition::UserDecision));
	assert!(event.payload.contains("Keep this input"));
	assert!(event.delivered_turn_id.is_none());
	assert_eq!(
		agent.store.get_agent_work_item("agent".into()).await.unwrap().dispatch_state,
		decodex_database::AgentDispatchState::Idle
	);
	assert!(sent.try_recv().is_err());
}

#[tokio::test]
async fn capacity_retry_keeps_the_acknowledged_selection_after_store_reopen() {
	let failure = serde_json::json!({"id":"opaque turn/1","status":"failed","error":{"message":"At capacity","codexErrorInfo":"serverOverloaded"},"items":[]});
	let (mut agent, mut sent, directory) = tests::fixture_with_history(
		serde_json::json!({"opaque thread/1":{"thread":{"id":"opaque thread/1","turns":[failure]}}}),
	)
	.await;

	agent.start_agent("agent", "Start").await.unwrap();
	agent
		.handle_event(ServerEvent::Notification {
			method: "turn/completed".into(),
			params: serde_json::json!({"threadId":"opaque thread/1","turn":failure}),
		})
		.await
		.unwrap();

	let retry = agent.store.pending_agent_capacity_retry("agent".into()).await.unwrap().unwrap();
	let client = agent.client.clone();

	drop(agent);

	let root = DecodexRoot::new(directory.path().canonicalize().unwrap().join("root")).unwrap();
	let reopened = SqliteStore::open(&root.paths()).unwrap();
	let config = AgentConfig::new("different-default-model".into(), "low".into(), "/tmp".into());
	let mut agent = AgentCoordinator::new(reopened, client, config).unwrap();

	while sent.try_recv().is_ok() {}

	agent.check_due_followups(retry.due_at_micros).await.unwrap();

	let starts: Vec<_> =
		iter::from_fn(|| sent.try_recv().ok()).filter(|r| r["method"] == "turn/start").collect();

	assert_eq!(starts.len(), 1);
	assert_eq!(starts[0]["params"]["model"], "selected-model");
	assert_eq!(starts[0]["params"]["effort"], "high");
	assert_eq!(starts[0]["params"]["toolOutput"]["name"], "capacity_retry");
}

#[tokio::test]
async fn resume_bootstrap_avoids_a_second_history_read_and_does_not_replay_input() {
	let (mut agent, mut sent, _home) = tests::fixture_with_history(
		serde_json::json!({"thread":{"thread":{"id":"thread","turns":[{"id":"latest","items":[]}]}}}),
	)
	.await;

	for page in [
		serde_json::json!({"data":[{"id":"latest","items":[],"itemsView":"summary"}],"nextCursor":"older"}),
		serde_json::json!({"data":[],"nextCursor":null}),
	] {
		let response =
			serde_json::json!({"thread":{"id":"thread","turns":[]},"initialTurnsPage":page});
		let latest =
			agent.expect_usage_replay("thread", &response, agent.client.history_revision()).await;

		assert_eq!(latest.as_deref(), page["data"][0]["id"].as_str());
		assert!(sent.try_recv().is_err(), "bootstrap data must not cause another RPC or input");
	}

	let legacy = serde_json::json!({"thread":{"id":"thread","turns":[]}});

	assert_eq!(
		agent
			.expect_usage_replay("thread", &legacy, agent.client.history_revision())
			.await
			.as_deref(),
		Some("latest")
	);

	let requests: Vec<_> = iter::from_fn(|| sent.try_recv().ok()).collect();

	assert!(!requests.is_empty());
	assert!(requests.iter().all(|request| request["method"] == "thread/read"));

	let stale =
		serde_json::json!({"thread":{"id":"thread"},"initialTurnsPage":{"data":[{"id":"stale"}]}});

	assert!(
		agent
			.expect_usage_replay("thread", &stale, agent.client.history_revision() + 1)
			.await
			.is_none()
	);
	assert!(!agent.usage_replays.contains("thread"));
	assert!(sent.try_recv().is_err());
}
