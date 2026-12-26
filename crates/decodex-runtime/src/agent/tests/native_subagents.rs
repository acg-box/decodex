use crate::{
	agent::{
		tests,
		tests::{AgentCoordinator, AgentDisposition, RequestId, ServerEvent, SqliteStore},
		timeline::metrics,
	},
	native_agents,
};
use decodex_core::DecodexRoot;
use decodex_protocol::{AgentTimelinePage, NativeAgentsResult};

fn child(thread: &str, parent: &str) -> serde_json::Value {
	serde_json::json!({"thread":{"id":thread,"parentThreadId":parent,"source":{"subAgent":{"thread_spawn":{"parent_thread_id":parent}}},"canAcceptDirectInput":false}})
}

#[tokio::test]
async fn native_child_reconnect_and_peer_resolution_require_exact_child_request() {
	let (mut agent, mut sent, _directory) =
		tests::fixture_with_history(serde_json::json!({"child":child("child","opaque thread/1")}))
			.await;

	agent.start_agent("agent", "Coordinate").await.unwrap();

	let params = serde_json::json!({"threadId":"child","turnId":"child-turn","questions":[]});
	let request = || ServerEvent::Request {
		id: RequestId::Number(71),
		method: "item/tool/requestUserInput".into(),
		params: params.clone(),
	};

	agent.handle_event(request()).await.unwrap();

	let old = agent.pending_requests[&RequestId::Number(71)];
	let mut reconnected =
		AgentCoordinator::new(agent.store.clone(), agent.client.clone(), agent.config.clone())
			.unwrap();

	while sent.try_recv().is_ok() {}

	assert!(
		reconnected.respond_pending_event(old, serde_json::json!({"answers":{}})).await.is_err()
	);
	assert!(sent.try_recv().is_err());

	reconnected.handle_event(request()).await.unwrap();

	let new = reconnected.pending_requests[&RequestId::Number(71)];

	assert_ne!(new, old);

	for thread in ["opaque thread/1", "child"] {
		reconnected
			.handle_event(ServerEvent::Notification {
				method: "serverRequest/resolved".into(),
				params: serde_json::json!({"threadId":thread,"requestId":71}),
			})
			.await
			.unwrap();

		assert_eq!(
			reconnected.pending_requests.contains_key(&RequestId::Number(71)),
			thread != "child"
		);
	}

	assert!(
		reconnected.respond_pending_event(new, serde_json::json!({"answers":{}})).await.is_err()
	);
	assert_eq!(
		agent.store.get_agent_inbox_event(new).await.unwrap().disposition,
		Some(AgentDisposition::Resolved)
	);
}

#[tokio::test]
async fn nested_native_approval_keeps_child_identity_and_resolves_once() {
	let history = serde_json::json!({"child":child("child","opaque thread/1"),"grandchild":child("grandchild","child")});
	let (mut agent, _old_sent, directory) = tests::fixture_with_history(history.clone()).await;

	agent.start_agent("agent", "Coordinate").await.unwrap();

	let params = serde_json::json!({"threadId":"grandchild","turnId":"child-turn","itemId":"command","command":"pwd"});
	let mut sent = tests::attach_request_transport(
		&mut agent,
		history,
		serde_json::json!({"id":71,"method":"item/commandExecution/requestApproval","params":params}),
	)
	.await;
	let event_id = agent.pending_requests[&RequestId::Number(71)];
	let event = agent.store.get_agent_inbox_event(event_id).await.unwrap();

	assert_eq!(event.work_item_id, "agent");

	let payload: serde_json::Value = serde_json::from_str(&event.payload).unwrap();

	assert_eq!(payload["params"], params);
	assert_eq!(payload["ownerThreadId"], "opaque thread/1");

	while sent.try_recv().is_ok() {}

	agent.respond_pending_event(event_id, serde_json::json!({"decision":"decline"})).await.unwrap();

	let mut replies = Vec::new();

	while let Ok(request) = sent.try_recv() {
		if request.get("method").is_none() {
			replies.push(request);
		} else {
			assert_eq!(request["method"], "thread/read");
		}
	}

	assert_eq!(replies, vec![serde_json::json!({"id":71,"result":{"decision":"decline"}})]);
	assert!(
		agent
			.respond_pending_event(event_id, serde_json::json!({"decision":"accept"}))
			.await
			.is_err()
	);

	let root = DecodexRoot::new(directory.path().canonicalize().unwrap().join("root")).unwrap();
	let reopened = SqliteStore::open(&root.paths()).unwrap();

	assert!(reopened.get_agent_inbox_event(event_id).await.unwrap().disposition.is_some());
	assert_eq!(
		agent.store.get_agent_work_item("agent".into()).await.unwrap().active_turn_id.as_deref(),
		Some("opaque turn/1")
	);
}

#[tokio::test]
async fn unowned_fork_mismatched_readback_and_cyclic_children_do_not_gain_authority() {
	for native in [
		child("child", "unowned"),
		child("other", "opaque thread/1"),
		child("child", "child"),
		serde_json::json!({"thread":{"id":"child","parentThreadId":"opaque thread/1","source":"appServer"}}),
		serde_json::json!({"thread":{"id":"child","parentThreadId":"opaque thread/1","source":{"subAgent":{"thread_spawn":{"parent_thread_id":"different"}}}}}),
	] {
		let (mut agent, mut sent, _directory) =
			tests::fixture_with_history(serde_json::json!({"child":native})).await;

		agent.start_agent("agent", "Coordinate").await.unwrap();

		while sent.try_recv().is_ok() {}

		assert!(
			agent
				.handle_event(ServerEvent::Request {
					id: RequestId::Number(71),
					method: "item/commandExecution/requestApproval".into(),
					params: serde_json::json!({"threadId":"child","turnId":"turn"})
				})
				.await
				.is_err()
		);
		assert!(agent.pending_requests.is_empty());

		while let Ok(request) = sent.try_recv() {
			assert_eq!(request["method"], "thread/read");
		}
	}
}

#[tokio::test]
async fn native_children_do_not_inherit_agent_management_tools() {
	let history = serde_json::json!({"child":child("child","opaque thread/1")});
	let (mut agent, _sent, _directory) = tests::fixture_with_history(history.clone()).await;

	agent.start_agent("agent", "Coordinate").await.unwrap();

	let mut sent = tests::attach_request_transport(
		&mut agent,
		history,
		serde_json::json!({
			"id": 71,
			"method": "item/tool/call",
			"params": {
				"threadId": "child",
				"turnId": "opaque turn/1",
				"tool": "agent_list_work",
				"arguments": {}
			}
		}),
	)
	.await;

	assert!(agent.pending_requests.is_empty());
	assert_eq!(agent.store.list_agent_work_items().await.unwrap().len(), 1);

	let mut refused = false;

	while let Ok(request) = sent.try_recv() {
		if request.get("method").is_none() {
			assert_eq!(request["id"], 71);
			assert_eq!(request["result"]["success"], false);
			assert_eq!(
				request["result"]["contentItems"][0]["text"],
				"Agent management tools are available only to the owning manager thread."
			);

			refused = true;
		} else {
			assert_eq!(request["method"], "thread/read");
		}
	}

	assert!(refused);
}

#[tokio::test]
async fn native_agent_inspection_requires_exact_ancestry_and_never_starts_work() {
	let mut native = child("child", "opaque thread/1");

	native["thread"]["turns"] = serde_json::json!([]);

	let (mut agent, mut sent, _directory) = tests::fixture_with_history(
		serde_json::json!({"child":native,"foreign":child("foreign","unrelated")}),
	)
	.await;

	agent.start_agent("agent", "Coordinate").await.unwrap();

	while sent.try_recv().is_ok() {}

	let result =
		native_agents::read(&agent.store, &agent.client, "agent", Some("child"), None).await;

	assert!(matches!(result, NativeAgentsResult::Conversation { can_input: Some(false), .. }));
	assert!(matches!(
		native_agents::read(&agent.store, &agent.client, "agent", Some("foreign"), None).await,
		decodex_protocol::NativeAgentsResult::Unavailable
	));

	while let Ok(request) = sent.try_recv() {
		assert_eq!(request["method"], "thread/read");
	}

	assert_eq!(agent.store.list_agent_work_items().await.unwrap().len(), 1);
}

#[tokio::test]
async fn direct_input_uses_the_verified_child_metadata_and_one_header_only_while_active() {
	for (state, latest, allowed) in [
		("idle", "completed", true),
		("active", "inProgress", true),
		("active", "completed", false),
	] {
		let mut native = child("child", "opaque thread/1");

		native["thread"]["canAcceptDirectInput"] = true.into();
		native["thread"]["status"] = serde_json::json!({"type":state});
		native["thread"]["historyMode"] = "paginated".into();
		native["thread"]["turns"] = serde_json::json!([{"id":"newest","status":latest,"items":[]}]);

		let (mut agent, mut sent, _directory) =
			tests::fixture_with_history(serde_json::json!({"child":native})).await;

		agent.start_agent("agent", "Coordinate").await.unwrap();

		while sent.try_recv().is_ok() {}

		let result =
			native_agents::read(&agent.store, &agent.client, "agent", Some("child"), None).await;

		if allowed {
			let NativeAgentsResult::Conversation { active_turn, can_input: Some(true), .. } =
				result
			else {
				panic!("expected input availability")
			};

			assert_eq!(active_turn.as_deref(), (state == "active").then_some("newest"));
		} else {
			assert_eq!(result, NativeAgentsResult::Unavailable);
		}

		let metadata = sent.try_recv().expect("one membership and metadata read");

		assert_eq!(metadata["method"], "thread/read");
		assert_ne!(metadata["params"]["includeTurns"], true);

		if state == "active" {
			let page = sent.try_recv().expect("active turn header");

			assert_eq!(page["method"], "thread/turns/list");
			assert_eq!(page["params"]["limit"], 1);
			assert_eq!(page["params"]["itemsView"], "notLoaded");
			assert_eq!(page["params"]["sortDirection"], "desc");
		}

		assert!(sent.try_recv().is_err());
	}
}

#[tokio::test]
async fn native_prepare_resumes_only_owned_unknown_capability_without_sending_input() {
	let mut history = serde_json::json!({});

	for (id, capability) in [
		("cold", serde_json::Value::Null),
		("ready", true.into()),
		("managed", false.into()),
		("foreign", serde_json::Value::Null),
	] {
		let mut value = child(id, if id == "foreign" { "unrelated" } else { "opaque thread/1" });

		value["thread"]["turns"] = serde_json::json!([]);
		value["thread"]["canAcceptDirectInput"] = capability;
		value["thread"]["status"] = serde_json::json!({"type":"idle"});
		history[id] = value;
	}

	let (mut agent, mut sent, _directory) = tests::fixture_with_history(history).await;

	agent.start_agent("agent", "Coordinate").await.unwrap();

	while sent.try_recv().is_ok() {}

	for id in ["cold", "ready", "managed"] {
		native_agents::prepare(&agent.store, &agent.client, "agent", id, "fixture-generation")
			.await
			.unwrap();
	}

	assert!(
		native_agents::prepare(
			&agent.store,
			&agent.client,
			"agent",
			"foreign",
			"fixture-generation"
		)
		.await
		.is_err()
	);

	let mut resumed = 0;

	while let Ok(request) = sent.try_recv() {
		match request["method"].as_str().unwrap() {
			"thread/read" => {},
			"thread/resume" => {
				resumed += 1;

				assert_eq!(
					request["params"],
					serde_json::json!({"threadId":"cold", "excludeTurns":true})
				);
			},
			other => panic!("preparation must not start a turn or change settings: {other}"),
		}
	}

	assert_eq!(resumed, 1);
	assert_eq!(agent.store.list_agent_work_items().await.unwrap().len(), 1);
}

#[tokio::test]
async fn child_usage_is_live_durable_and_keeps_exact_thread_ownership() {
	let history = serde_json::json!({
		"child":child("child","opaque thread/1"),
		"foreign":child("foreign","unowned")
	});
	let (mut agent, _sent, _directory) = tests::fixture_with_history(history).await;

	agent.start_agent("agent", "Coordinate").await.unwrap();

	for (thread, turn, total) in
		[("child", "first", 1_234), ("child", "second", 2_468), ("foreign", "other", 9_999)]
	{
		let counts = serde_json::json!({"totalTokens":total,"inputTokens":total-34,"cachedInputTokens":100,"outputTokens":34,"reasoningOutputTokens":10});

		agent.handle_event(ServerEvent::Notification {
			method: "thread/tokenUsage/updated".into(),
			params: serde_json::json!({"threadId":thread,"turnId":turn,"tokenUsage":{"total":counts,"last":counts,"modelContextWindow":128_000}}),
		}).await.unwrap();
	}

	let mut page: AgentTimelinePage = serde_json::from_value(serde_json::json!({
		"thread_id":"child","entries":[],"next_cursor":null,"weather":{},"active_realtime_session_at_page_start":null
	}))
	.unwrap();

	metrics::enrich(&agent.store, "agent", &mut page).await.unwrap();

	assert_eq!(
		page.thread_token_total,
		Some(2_468),
		"the latest native total is not a sum of samples"
	);
	assert_eq!(
		page.thread_token_breakdown,
		Some(decodex_protocol::AgentThreadTokenBreakdown {
			input_tokens: 2_434,
			cached_input_tokens: 100,
			output_tokens: 34,
			reasoning_output_tokens: 10,
		})
	);

	let encoded = serde_json::to_vec(&page).unwrap();
	let received: AgentTimelinePage = serde_json::from_slice(&encoded).unwrap();

	assert_eq!(received.thread_token_breakdown, page.thread_token_breakdown);
	assert!(
		agent
			.store
			.read_agent_thread_usage_observation("agent".into(), "foreign".into())
			.await
			.unwrap()
			.is_none()
	);
	assert!(
		agent
			.store
			.read_agent_thread_usage_observation("another-owner".into(), "child".into())
			.await
			.unwrap()
			.is_none()
	);

	let restored =
		AgentCoordinator::new(agent.store.clone(), agent.client.clone(), agent.config.clone())
			.unwrap();

	metrics::enrich(&restored.store, "agent", &mut page).await.unwrap();

	assert_eq!(page.thread_token_total, Some(2_468));
	assert_eq!(page.thread_token_breakdown.unwrap().cached_input_tokens, 100);
	assert_eq!(
		agent.store.get_agent_work_item("agent".into()).await.unwrap().active_turn_id.as_deref(),
		Some("opaque turn/1")
	);
	assert!(agent.store.list_pending_agent_events(10).await.unwrap().is_empty());
}
