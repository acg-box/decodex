use serde_json::Value;

use crate::{
	AgentOutputUpdate, SqliteStore,
	agent::{AgentDisposition, EnqueueAgentEvent, tests},
};

#[tokio::test]
async fn terminal_partial_output_survives_restart_and_next_turn_without_waking() {
	let directory = tempfile::tempdir().unwrap();
	let path = directory.path().join("partial.sqlite3");
	let store = SqliteStore::open_test(&path).unwrap();

	store.create_agent_work_item(tests::item("agent", None)).await.unwrap();
	store.bind_agent_thread("agent".into(), "thread".into()).await.unwrap();
	store.begin_agent_dispatch("agent".into()).await.unwrap();
	store.acknowledge_agent_dispatch("agent".into(), "turn".into()).await.unwrap();

	let source = "Intro.\n\n$$\n\\frac{a+b}{c}";

	for (id, kind, completed) in [
		("answer", "agentMessage", false),
		("plan", "plan", false),
		("final", "agentMessage", true),
	] {
		store
			.update_agent_output_record(AgentOutputUpdate {
				thread_id: "thread".into(),
				turn_id: "turn".into(),
				item_id: id.into(),
				kind: kind.into(),
				text: source.into(),
				completed,
			})
			.await
			.unwrap();
	}

	store.complete_agent_turn_with_event("agent".into(),"turn".into(),EnqueueAgentEvent {
        source_event_id:serde_json::json!(["turn/completed","thread","turn"]).to_string(),work_item_id:"agent".into(),event_kind:"agent_turn_completed".into(),payload:r#"{"terminal":{"threadId":"thread","turn":{"id":"turn","status":"interrupted"}}}"#.into()
    }).await.unwrap();

	assert!(store.read_agent_output("agent".into()).await.unwrap().is_empty());

	drop(store);

	let store = SqliteStore::open_test(&path).unwrap();

	store.begin_agent_dispatch("agent".into()).await.unwrap();
	store.acknowledge_agent_dispatch("agent".into(), "next".into()).await.unwrap();
	store
		.update_agent_output(
			"thread".into(),
			"next".into(),
			"new".into(),
			"New answer".into(),
			false,
		)
		.await
		.unwrap();

	let (events, live) = store.read_agent_transcript("agent".into(), None, 10).await.unwrap();
	let retained: Vec<_> = events.iter().filter(|e| e.event_kind == "partial_output").collect();

	assert_eq!(retained.len(), 2);

	for event in retained {
		let value: Value = serde_json::from_str(&event.payload).unwrap();

		assert_eq!(value["text"], source);
		assert_ne!(value["itemId"], "final");
		assert_eq!(event.disposition, Some(AgentDisposition::Resolved));

		let (page, _) =
			store.read_agent_transcript("agent".into(), Some(event.id + 1), 1).await.unwrap();

		assert_eq!(page[0].id, event.id);
	}

	assert_eq!(live[0].text, "New answer");
	assert!(store.list_pending_agent_events(10).await.unwrap().is_empty());

	store
		.update_agent_output(
			"thread".into(),
			"turn".into(),
			"answer".into(),
			"Authoritative final".into(),
			true,
		)
		.await
		.unwrap();

	let (events, _) = store.read_agent_transcript("agent".into(), None, 10).await.unwrap();

	assert_eq!(
		events.iter().filter(|e| e.event_kind == "partial_output").count(),
		2,
		"late completion cannot erase fallback text before native history is available"
	);

	store
		.invalidate_agent_output("thread".into(), Some("foreign-generation".into()))
		.await
		.unwrap();

	let (events, _) = store.read_agent_transcript("agent".into(), None, 10).await.unwrap();

	assert_eq!(events.iter().filter(|event| event.event_kind == "partial_output").count(), 2);

	// Old native pages must not depend on the recent local event window.
	check_evicted_fragments(&store, source).await;
}

async fn check_evicted_fragments(store: &SqliteStore, source: &str) {
	for n in 0..40 {
		store
			.enqueue_agent_event(EnqueueAgentEvent {
				source_event_id: format!("later-{n}"),
				work_item_id: "agent".into(),
				event_kind: "assistant_message".into(),
				payload: "{}".into(),
			})
			.await
			.unwrap();
	}

	let (recent, _) = store.read_agent_transcript("agent".into(), None, 33).await.unwrap();

	assert!(recent.iter().all(|e| e.event_kind != "partial_output"));

	let metrics = store
		.read_agent_turn_metrics("agent".into(), "thread".into(), vec!["turn".into()])
		.await
		.unwrap();
	let fragments: Vec<Value> =
		serde_json::from_str(metrics[0].unfinished_json.as_deref().unwrap()).unwrap();

	assert_eq!(fragments.len(), 2);
	assert_eq!(fragments[0]["itemId"], "answer");
	assert_eq!(fragments[1]["itemId"], "plan");
	assert_eq!(fragments[0]["text"], source);
	assert!(
		store
			.read_agent_turn_metrics("agent".into(), "other".into(), vec!["turn".into()])
			.await
			.unwrap()
			.is_empty()
	);

	store.invalidate_agent_output("thread".into(), None).await.unwrap();

	let (events, live) = store.read_agent_transcript("agent".into(), None, 10).await.unwrap();

	assert!(!events.iter().any(|event| event.event_kind == "partial_output"));
	assert!(live.is_empty());

	let metrics = store
		.read_agent_turn_metrics("agent".into(), "thread".into(), vec!["turn".into()])
		.await
		.unwrap();

	assert_eq!(metrics[0].unfinished_json.as_deref(), Some("[]"));
}

#[tokio::test]
async fn partial_output_bounds_escaped_text_for_each_terminal_status() {
	for status in ["completed", "failed", "interrupted"] {
		let directory = tempfile::tempdir().unwrap();
		let store = SqliteStore::open_test(&directory.path().join("bounded.sqlite3")).unwrap();

		store.create_agent_work_item(tests::item("agent", None)).await.unwrap();
		store.bind_agent_thread("agent".into(), "thread".into()).await.unwrap();
		store.begin_agent_dispatch("agent".into()).await.unwrap();
		store.acknowledge_agent_dispatch("agent".into(), "turn".into()).await.unwrap();

		let text = "🦀\u{0001}".repeat(13_000);

		store
			.update_agent_output(
				"thread".into(),
				"turn".into(),
				"answer".into(),
				text.clone(),
				false,
			)
			.await
			.unwrap();
		store
			.complete_agent_turn_with_event(
				"agent".into(),
				"turn".into(),
				EnqueueAgentEvent {
					source_event_id: "terminal".into(),
					work_item_id: "agent".into(),
					event_kind: "agent_turn_completed".into(),
					payload: serde_json::json!({"terminal":{"turn":{"status":status}}}).to_string(),
				},
			)
			.await
			.unwrap();

		let (events, _) = store.read_agent_transcript("agent".into(), None, 10).await.unwrap();
		let event = events.iter().find(|e| e.event_kind == "partial_output").unwrap();

		assert!(event.payload.len() <= 65_536);

		let value: Value = serde_json::from_str(&event.payload).unwrap();

		assert_eq!(value["truncated"], true);

		let saved = value["text"].as_str().unwrap();

		assert!(!saved.is_empty());
		assert!(text.starts_with(saved));
	}
}
