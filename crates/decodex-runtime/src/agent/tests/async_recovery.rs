use std::time::Duration;

use tokio::{
	sync::{mpsc, oneshot},
	time,
};

use crate::agent::tests::{self, AppServerClient, EnqueueAgentEvent, ServerEvent};

#[tokio::test]
async fn delegated_instruction_retires_only_older_questions() {
	for live in [true, false] {
		let question = |id| serde_json::json!({"id":id,"type":"agentMessage","delivery":"async","questions":[{"title":"Choose a title"}]});
		let instruction = serde_json::json!({"id":"delegated-answer","type":"functionCallOutput","namespace":"decodex","name":"work_instruction","output":"The user selected Maple."});
		let history = serde_json::json!({"opaque thread/1":{"thread":{"id":"opaque thread/1","historyMode":"legacy","turns":[
			{"id":"old","status":"completed","items":[question("old-question")]},
			{"id":"new","status":"completed","items":[instruction,question("new-question")]}
		]}}});
		let (mut agent, mut sent, _directory) = tests::fixture_with_history(history).await;

		agent.start_agent("agent", "Coordinate").await.unwrap();
		agent
			.observe_async_question_item("opaque thread/1", "old", &question("old-question"))
			.await
			.unwrap();

		while sent.try_recv().is_ok() {}

		// Wakes, retries and output from other namespaces do not answer a question.
		for (namespace, name) in
			[("decodex", "work_wake"), ("decodex", "capacity_retry"), ("other", "work_instruction")]
		{
			let mut unrelated = instruction.clone();

			unrelated["namespace"] = serde_json::json!(namespace);
			unrelated["name"] = serde_json::json!(name);

			agent
				.handle_event(ServerEvent::Notification {
					method: "item/completed".into(),
					params: serde_json::json!({"threadId":"opaque thread/1","turnId":"new","item":unrelated}),
				})
				.await
				.unwrap();
		}

		assert_eq!(agent.store.read_agent_async_questions("agent".into()).await.unwrap().len(), 1);
		assert!(sent.try_recv().is_err());

		if live {
			agent
				.handle_event(ServerEvent::Notification {
					method: "item/completed".into(),
					params: serde_json::json!({"threadId":"opaque thread/1","turnId":"new","item":instruction}),
				})
				.await
				.unwrap();
		} else {
			agent.store.queue_agent_async_reconnection().await.unwrap();
			agent.recover_async_questions().await.unwrap();
		}

		assert!(!agent.store.agent_async_questions_recovering("agent".into()).await.unwrap());

		let remaining = agent.store.read_agent_async_questions("agent".into()).await.unwrap();

		assert_eq!(remaining.len(), 1);
		assert_eq!(remaining[0].item_id, "new-question");

		let projected =
			agent.store.read_agent_collaboration_questions(vec!["agent".into()]).await.unwrap();

		assert_eq!(projected.len(), 2);
		assert!(
			!projected.iter().find(|row| row.question.item_id == "old-question").unwrap().pending
		);
		assert!(
			projected.iter().find(|row| row.question.item_id == "new-question").unwrap().pending
		);
	}
}

#[tokio::test]
async fn native_changes_during_question_rebuild_preserve_recovery_until_fresh_read() {
	for change in ["revert", "input", "disconnect"] {
		let (mut agent, mut sent, _directory) = tests::fixture().await;

		agent.start_agent("agent", "Coordinate").await.unwrap();

		let question = serde_json::json!({"id":"retained-question","type":"agentMessage","delivery":"async","questions":[{"title":"Continue?"}]});

		agent.observe_async_question_item("opaque thread/1", "old", &question).await.unwrap();

		let queued = agent.store.enqueue_agent_event(EnqueueAgentEvent {
			source_event_id: "pending-answer".into(),
			work_item_id: "agent".into(),
			event_kind: "async_question_answer".into(),
			payload: serde_json::json!({"text":"Yes","asyncQuestionId":decodex_protocol::agent_async_question_id("retained-question",0)}).to_string(),
		}).await.unwrap();

		agent.store.queue_agent_async_reconnection().await.unwrap();

		while sent.try_recv().is_ok() {}

		let (incoming, frames) = mpsc::channel(8);
		let (outgoing, mut writes) = mpsc::channel(8);
		let (client, _events) = AppServerClient::from_framed(1, frames, outgoing).unwrap();

		agent.client = client.clone();

		let (release, finished) = oneshot::channel();
		let server = tokio::spawn(async move {
			for index in 0..2 {
				let request = writes.recv().await.unwrap();

				assert_eq!(request["method"], "thread/read");
				assert_eq!(request["params"]["threadId"], "opaque thread/1");

				if index == 1 {
					if change == "disconnect" {
						return;
					}

					let notification = if change == "revert" {
						serde_json::json!({"method":"thread/reverted","params":{"threadId":"opaque thread/1"}})
					} else {
						serde_json::json!({"method":"item/completed","params":{"threadId":"opaque thread/1","turnId":"new","item":{"id":"new-prompt","type":"userMessage","content":[{"type":"text","text":"A new task"}]}}})
					};

					incoming.send(Ok(notification)).await.unwrap();
				}

				// A stale complete read with no questions would delete the retained card and
				// answer.
				incoming.send(Ok(serde_json::json!({"id":request["id"],"result":{"thread":{"id":"opaque thread/1","historyMode":"legacy","turns":[{"id":"old","status":"completed","items":[]}]}}}))).await.unwrap();
			}

			let _ = finished.await;
		});

		time::timeout(Duration::from_secs(3), agent.recover_async_questions())
			.await
			.unwrap()
			.unwrap();

		let _ = release.send(());

		server.await.unwrap();

		assert_eq!(client.question_revision(), u64::from(change != "disconnect"));
		assert!(agent.store.agent_async_questions_recovering("agent".into()).await.unwrap());
		assert!(agent.store.read_agent_async_questions("agent".into()).await.unwrap().is_empty());
		assert!(agent.store.get_agent_inbox_event(queued.id).await.unwrap().disposition.is_none());
		assert!(sent.try_recv().is_err());

		let history = serde_json::json!({"opaque thread/1":{"thread":{"id":"opaque thread/1","turns":[{"id":"old","status":"completed","items":[question]}]}}});
		let (mut fresh, mut reads, _other_directory) = tests::fixture_with_history(history).await;

		fresh.store = agent.store.clone();

		fresh.recover_async_questions().await.unwrap();

		assert!(!fresh.store.agent_async_questions_recovering("agent".into()).await.unwrap());

		let questions = fresh.store.read_agent_async_questions("agent".into()).await.unwrap();

		assert_eq!(questions.len(), 1);
		assert_eq!(questions[0].item_id, "retained-question");
		assert!(fresh.store.get_agent_inbox_event(queued.id).await.unwrap().disposition.is_none());

		while let Ok(request) = reads.try_recv() {
			assert_eq!(request["method"], "thread/read");
		}
	}
}

#[tokio::test]
async fn only_live_item_events_mark_question_arrivals() {
	let (mut agent, mut sent, _directory) = tests::fixture().await;

	agent.start_agent("agent", "Coordinate").await.unwrap();

	while sent.try_recv().is_ok() {}

	let question = |id: &str| serde_json::json!({"id":id,"type":"agentMessage","delivery":"async","questions":[{"title":"Continue?"}]});

	agent
		.observe_async_question_item("opaque thread/1", "old", &question("history"))
		.await
		.unwrap();

	for id in ["history", "live", "live"] {
		agent
			.handle_event(ServerEvent::Notification {
				method: "item/completed".into(),
				params: serde_json::json!({"threadId":"opaque thread/1","turnId":"old","item":question(id)}),
			})
			.await
			.unwrap();
	}

	let questions = agent.store.read_agent_async_questions("agent".into()).await.unwrap();

	assert_eq!(questions.len(), 2);
	assert!(!questions[0].arrived_live);
	assert!(questions[1].arrived_live);
	assert!(sent.try_recv().is_err(), "arrival observation cannot submit a turn");
}

#[tokio::test]
async fn complete_legacy_question_recovery_reads_history_once_for_many_turns() {
	let turns: Vec<_> = (0..24)
		.map(|n| {
			serde_json::json!({
				"id":format!("turn-{n}"),"status":"completed","items":[{
					"id":format!("question-{n}"),"type":"agentMessage","delivery":"async",
					"questions":[{"title":"Continue?"}]
				}]
			})
		})
		.collect();
	let (mut agent, mut sent, _directory) = tests::fixture_with_history(serde_json::json!({
		"opaque thread/1":{"thread":{"id":"opaque thread/1","historyMode":"legacy","turns":turns}}
	}))
	.await;

	agent.start_agent("agent", "Coordinate").await.unwrap();
	agent.store.queue_agent_async_reconnection().await.unwrap();

	while sent.try_recv().is_ok() {}

	agent.recover_async_questions().await.unwrap();

	let mut reads = 0;

	while let Ok(request) = sent.try_recv() {
		assert_eq!(request["method"], "thread/read");

		reads += 1;
	}

	assert_eq!(
		reads, 2,
		"one metadata read and one complete history read, independent of turn count"
	);
	assert!(!agent.store.agent_async_questions_recovering("agent".into()).await.unwrap());
	assert_eq!(agent.store.read_agent_async_questions("agent".into()).await.unwrap().len(), 24);
}

#[tokio::test]
async fn incomplete_question_projection_keeps_positive_steer_receipts_without_replay() {
	let question = serde_json::json!({"id":"duplicate-question","type":"agentMessage","delivery":"async","questions":[{"title":"Continue?"}]});
	let receipt = serde_json::json!({"id":"native-receipt","type":"userMessage","clientId":"exact-submission","content":[]});

	for (mode, turns, expected) in [
		(
			"legacy",
			serde_json::json!([{"id":"opaque turn/1","status":"inProgress","items":[receipt, question, question]}]),
			vec!["thread/read", "thread/read"],
		),
		(
			"paginated",
			serde_json::json!([
				{"id":"later","status":"completed","items":[question, question]},
				{"id":"opaque turn/1","status":"completed","items":[receipt]}
			]),
			vec!["thread/read", "thread/turns/list", "thread/items/list"],
		),
	] {
		let history = serde_json::json!({"opaque thread/1":{"thread":{"id":"opaque thread/1","historyMode":mode,"turns":turns}}});
		let (mut agent, mut sent, _directory) = tests::fixture_with_history(history).await;

		agent.start_agent("agent", "Coordinate").await.unwrap();

		let pending = agent
			.store
			.begin_agent_steer(
				"agent".into(),
				"opaque turn/1".into(),
				"exact-submission".into(),
				serde_json::json!({"text":"Keep my reservation.","source":"user"}).to_string(),
			)
			.await
			.unwrap();

		agent.store.queue_agent_async_reconnection().await.unwrap();

		while sent.try_recv().is_ok() {}

		agent.recover_async_questions().await.unwrap();

		assert!(agent.store.get_agent_inbox_event(pending).await.unwrap().disposition.is_some());
		assert!(agent.store.agent_async_questions_recovering("agent".into()).await.unwrap());

		for method in expected {
			assert_eq!(sent.try_recv().unwrap()["method"], method);
		}

		assert!(sent.try_recv().is_err(), "recovery must not resubmit input");
	}
}

#[tokio::test]
async fn complete_question_reads_overlap_across_threads_without_unordered_writes() {
	let (mut agent, _sent, _directory) = tests::fixture().await;

	agent.start_agent("agent", "Coordinate").await.unwrap();

	for index in 1..4 {
		agent.create_worker("agent", &format!("worker-{index}"), "Research").await.unwrap();
	}

	agent.store.queue_agent_async_reconnection().await.unwrap();

	let (incoming, frames) = mpsc::channel(32);
	let (outgoing, mut writes) = mpsc::channel(32);
	let (client, _events) = AppServerClient::from_framed(1, frames, outgoing).unwrap();

	agent.client = client;

	let (release, finished) = oneshot::channel();
	let server = tokio::spawn(async move {
		let mut items = Vec::new();

		while items.len() < 4 {
			let request = writes.recv().await.unwrap();
			let result = match request["method"].as_str().unwrap() {
				"thread/read" =>
					serde_json::json!({"thread":{"id":request["params"]["threadId"],"historyMode":"paginated","turns":[]}}),
				"thread/turns/list" =>
					serde_json::json!({"data":[{"id":"turn","status":"completed","itemsView":"notLoaded","items":[]}],"nextCursor":null}),
				"thread/items/list" => {
					items.push(request);

					continue;
				},
				other => panic!("unexpected recovery method: {other}"),
			};

			incoming
				.send(Ok(serde_json::json!({"id":request["id"],"result":result})))
				.await
				.unwrap();
		}

		// Hold the first item's response until every thread has requested its full
		// item page. Header-only read-ahead deadlocks here and cannot pass this test.
		for request in items.into_iter().rev() {
			let item = serde_json::json!({"id":"question","type":"agentMessage","delivery":"async","questions":[{"title":"Continue?"}]});

			incoming.send(Ok(serde_json::json!({"id":request["id"],"result":{"data":[{"turnId":"turn","item":item}],"nextCursor":null}}))).await.unwrap();
		}

		let _ = finished.await;

		assert!(writes.try_recv().is_err(), "recovery cannot submit native input");
	});

	time::timeout(Duration::from_secs(3), agent.recover_async_questions()).await.unwrap().unwrap();

	assert!(agent.store.pending_agent_async_recovery().await.unwrap().is_empty());

	for work in agent.store.list_agent_work_items().await.unwrap() {
		assert_eq!(agent.store.read_agent_async_questions(work.id).await.unwrap().len(), 1);
	}

	let _ = release.send(());

	server.await.unwrap();
}

#[tokio::test]
async fn independent_question_headers_are_prefetched_without_submitting_turns() {
	let (mut agent, _sent, _directory) = tests::fixture().await;

	agent.start_agent("agent", "Coordinate").await.unwrap();

	for index in 1..4 {
		agent.create_worker("agent", &format!("worker-{index}"), "Research").await.unwrap();
	}

	agent.store.queue_agent_async_reconnection().await.unwrap();

	let (incoming, frames) = mpsc::channel(16);
	let (outgoing, mut writes) = mpsc::channel(16);
	let (client, _events) = AppServerClient::from_framed(1, frames, outgoing).unwrap();

	agent.client = client;

	let (release, finished) = oneshot::channel();
	let server = tokio::spawn(async move {
		let mut requests = Vec::new();

		for _ in 0..4 {
			let request = writes.recv().await.unwrap();

			assert_eq!(request["method"], "thread/read");

			requests.push(request);
		}
		// No first response is available until all four independent reads arrive.
		for request in requests.into_iter().rev() {
			let thread = request["params"]["threadId"].clone();

			incoming.send(Ok(serde_json::json!({"id":request["id"],"result":{"thread":{"id":thread,"historyMode":"paginated","turns":[]}}}))).await.unwrap();
		}
		for _ in 0..4 {
			let request = writes.recv().await.unwrap();

			assert_eq!(request["method"], "thread/turns/list");

			incoming
				.send(Ok(
					serde_json::json!({"id":request["id"],"result":{"data":[],"nextCursor":null}}),
				))
				.await
				.unwrap();
		}

		let _ = finished.await;

		assert!(writes.try_recv().is_err(), "recovery cannot submit native input");
	});

	time::timeout(Duration::from_secs(3), agent.recover_async_questions()).await.unwrap().unwrap();

	assert!(agent.store.pending_agent_async_recovery().await.unwrap().is_empty());

	let _ = release.send(());

	server.await.unwrap();
}

#[tokio::test]
async fn paginated_question_recovery_reads_twelve_turns_in_four_requests() {
	let mut turns = Vec::new();

	for n in (0..12).rev() {
		let mut items = vec![
			serde_json::json!({"id":format!("tool-{n}"),"type":"commandExecution","aggregatedOutput":"OK"}),
		];

		if n == 8 {
			// This correction retires only questions from before the steering message.
			items.push(
				serde_json::json!({"id":"steer","type":"userMessage","clientId":"native-steer",
				"content":[{"type":"text","text":"Use the new venue."}]}),
			);
		}

		items.push(serde_json::json!({"id":format!("question-{n}"),"type":"agentMessage","delivery":"async","questions":[{"title":"Continue?"}]}));
		turns
			.push(serde_json::json!({"id":format!("turn-{n}"),"status":"completed","items":items}));
	}

	let history = serde_json::json!({"opaque thread/1":{"thread":{
		"id":"opaque thread/1","historyMode":"paginated","turns":turns
	}}});
	let (mut agent, mut sent, _directory) = tests::fixture_with_history(history).await;

	agent.start_agent("agent", "Coordinate").await.unwrap();
	agent
		.store
		.request_agent_async_recovery("opaque thread/1".into(), "steer".into())
		.await
		.unwrap();

	while sent.try_recv().is_ok() {}

	agent.recover_async_questions().await.unwrap();

	assert_eq!(sent.try_recv().unwrap()["method"], "thread/read");

	let headers = sent.try_recv().unwrap();
	let items = sent.try_recv().unwrap();

	assert_eq!(headers["method"], "thread/turns/list");
	assert_eq!(headers["params"]["itemsView"], "notLoaded");
	assert_eq!(headers["params"]["sortDirection"], "desc");
	assert_eq!(items["method"], "thread/items/list");
	assert_eq!(
		items["params"],
		serde_json::json!({
			"threadId":"opaque thread/1","cursor":null,"limit":16,"sortDirection":"asc","deferImages":true
		})
	);

	let next = sent.try_recv().unwrap();

	assert_eq!(next["method"], "thread/items/list");
	assert_eq!(next["params"]["cursor"], "16");
	assert!(sent.try_recv().is_err());
	assert!(!agent.store.agent_async_questions_recovering("agent".into()).await.unwrap());

	let questions = agent.store.read_agent_async_questions("agent".into()).await.unwrap();
	let all = agent.store.read_agent_collaboration_questions(vec!["agent".into()]).await.unwrap();

	assert_eq!(
		questions.iter().map(|q| q.turn_id.as_str()).collect::<Vec<_>>(),
		vec!["turn-8", "turn-9", "turn-10", "turn-11"]
	);
	assert_eq!(all.len(), 12);
	assert_eq!(all.iter().filter(|row| row.pending).count(), 4);
}

#[tokio::test]
async fn paginated_recovery_reaches_a_question_and_receipt_after_nine_mib_of_tool_output() {
	let (mut agent, _sent, _directory) = tests::fixture().await;

	agent.start_agent("agent", "Coordinate").await.unwrap();

	let pending = agent
		.store
		.begin_agent_steer(
			"agent".into(),
			"opaque turn/1".into(),
			"client-id".into(),
			serde_json::json!({"text":"Keep my reservation.","source":"user"}).to_string(),
		)
		.await
		.unwrap();

	agent
		.store
		.request_agent_async_recovery("opaque thread/1".into(), "receipt".into())
		.await
		.unwrap();

	let (incoming, frames) = mpsc::channel(8);
	let (outgoing, mut writes) = mpsc::channel(8);
	let (client, _events) = AppServerClient::from_framed(1, frames, outgoing).unwrap();

	agent.client = client;

	let server = tokio::spawn(async move {
		let mut headers = vec![
			serde_json::json!({"id":"opaque turn/1","status":"inProgress","itemsView":"notLoaded"}),
		];

		headers.extend((0..64).rev().map(
			|n| serde_json::json!({"id":format!("turn-{n}"),"status":"completed","itemsView":"notLoaded"}),
		));

		for (method, result) in [
			(
				"thread/read",
				serde_json::json!({"thread":{"id":"opaque thread/1","historyMode":"paginated"}}),
			),
			("thread/turns/list", serde_json::json!({"data":headers,"nextCursor":null})),
		] {
			let request = writes.recv().await.unwrap();

			assert_eq!(request["method"], method);

			incoming
				.send(Ok(serde_json::json!({"id":request["id"],"result":result})))
				.await
				.unwrap();
		}

		// Every turn and page fits comfortably. Together these 128 pages exceed one frame.
		let text = "x".repeat(72 * 1_024);

		for n in 0..128 {
			let request = writes.recv().await.unwrap();

			assert_eq!(request["method"], "thread/items/list");
			assert_eq!(
				request["params"]["cursor"],
				serde_json::json!((n > 0).then(|| n.to_string()))
			);

			incoming.send(Ok(serde_json::json!({"id":request["id"],"result":{
				"data":[{"turnId":format!("turn-{}", n / 2),"item":{
					"id":format!("call-{n}"),"type":"mcpToolCall","result":{"content":[{"type":"text","text":text}]}
				}}],
				"nextCursor":(n+1).to_string()
			}}))).await.unwrap();
		}

		let request = writes.recv().await.unwrap();

		assert_eq!(request["params"]["cursor"], "128");

		incoming.send(Ok(serde_json::json!({"id":request["id"],"result":{"data":[
			{"turnId":"opaque turn/1","item":{"id":"receipt","type":"userMessage","clientId":"client-id","content":[{"type":"text","text":"Keep my reservation."}]}},
			{"turnId":"opaque turn/1","item":{"id":"question","type":"agentMessage","delivery":"async","questions":[{"title":"Which table?"}]}}
		],"nextCursor":null}}))).await.unwrap();
	});

	agent.recover_async_questions().await.unwrap();

	assert!(!agent.store.agent_async_questions_recovering("agent".into()).await.unwrap());
	assert!(agent.store.get_agent_inbox_event(pending).await.unwrap().disposition.is_some());

	let questions = agent.store.read_agent_async_questions("agent".into()).await.unwrap();

	assert_eq!(questions.len(), 1);
	assert_eq!(questions[0].item_id, "question");

	server.await.unwrap();
}

#[tokio::test]
async fn an_empty_latest_turn_preserves_the_native_failure_after_paginated_recovery() {
	let history = serde_json::json!({"opaque thread/1":{"thread":{
		"id":"opaque thread/1","historyMode":"paginated","turns":[
			{"id":"opaque turn/1","status":"failed","items":[],"error":{"codexErrorInfo":"misalignmentPolicyViolation"}},
			{"id":"earlier","status":"completed","items":[
				{"id":"input","type":"userMessage","content":[{"type":"text","text":"Plan a trip."}]}
			]}
		]
	}}});
	let (mut agent, _sent, _directory) = tests::fixture_with_history(history).await;

	agent.start_agent("agent", "Coordinate").await.unwrap();
	agent.store.queue_agent_async_reconnection().await.unwrap();
	agent.recover_async_questions().await.unwrap();

	let failure = agent.store.agent_misalignment("agent".into()).await.unwrap().unwrap();

	assert_eq!(failure.turn_id, "opaque turn/1");
	assert!(!agent.store.agent_async_questions_recovering("agent".into()).await.unwrap());
}
