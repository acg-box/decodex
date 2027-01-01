use std::{
	cmp::Reverse,
	collections::BTreeMap,
	iter, slice,
	sync::{
		Arc,
		atomic::{AtomicUsize, Ordering},
	},
};

use rusqlite::Connection;
use tokio::{
	io::{self, AsyncBufReadExt as _, AsyncWriteExt as _, BufReader},
	sync::mpsc,
};

use crate::agent::{
	self, AgentWorkItem,
	task_history::WorkSearch,
	tests::{self, AgentError, AgentInputExtras, AppServerClient, SqliteStore, Value},
};
use decodex_core::{DecodexRoot, work::ThreadRegistration};
use decodex_database::{AgentInboxEvent, EnqueueAgentEvent};
use decodex_protocol::WireText;

#[test]
fn saved_task_references_are_rendered_on_queued_native_turn_input() {
	let payload=serde_json::json!({"options":{"attachments":[],"taskReferences":[{"workId":"target","threadId":"native-thread","title":"Reference title"}]}}).to_string();
	let mut params = serde_json::json!({"input":[{"type":"text","text":"Compare it"}]});

	agent::apply_message_options(&mut params, &payload).unwrap();

	assert_eq!(params["input"].as_array().unwrap().len(), 2);
	assert!(params["input"][1]["text"].as_str().unwrap().contains("native-thread"));
}

fn scoped_thread_page(params: &Value, sent: &AtomicUsize) -> Value {
	let ids = params["includedThreadIds"].as_array().expect("included thread IDs");

	assert!(ids.len() <= 100);

	let mut rows: Vec<_> = ids
		.iter()
		.rev()
		.map(|id| {
			let n = id.as_str().expect("native thread ID")[1..]
				.parse::<usize>()
				.expect("numeric thread suffix");
			let recency = if n == 0 && sent.load(Ordering::SeqCst) >= 20 { 104 } else { n };

			serde_json::json!({"id":id,"recencyAt":recency,"historyMode":"paginated"})
		})
		.collect();

	// A reply moves an unread thread to the front after page one.
	rows.sort_by_key(|row| Reverse(row["recencyAt"].as_u64().expect("reported recency")));

	serde_json::json!({"data":rows,"nextCursor":null})
}

fn check_wake_isolation(question: AgentInboxEvent, result: &AgentInboxEvent) {
	let receipts = slice::from_ref(result);
	let mut old = question.clone();

	old.delivered_turn_id = Some("unrelated".into());

	let mut watch = result.clone();

	watch.id += 1;
	watch.event_kind = "followup_due".into();
	watch.payload = serde_json::json!({"watchThreads":[["pier",null]]}).to_string();

	let mut other = watch.clone();

	other.id += 1;
	other.payload = serde_json::json!({"watchThreads":[["market",null]]}).to_string();

	let batch = agent::next_wake_batch(vec![watch.clone(), other, result.clone()]);

	assert_eq!(batch, slice::from_ref(&watch));
	assert!(agent::wake_message(&batch).unwrap().contains("read-only"));
	assert_eq!(agent::next_wake_batch(vec![result.clone(), watch.clone()]), receipts);

	watch.delivered_turn_id = Some("watch".into());

	assert_eq!(agent::next_wake_batch(vec![watch, question.clone()]), slice::from_ref(&question));
	assert_eq!(agent::next_wake_batch(vec![old.clone(), result.clone()]), receipts);
	assert_eq!(agent::next_wake_batch(vec![old, result.clone(), question.clone()]), vec![question]);
}

#[tokio::test]
async fn task_history_reads_live_evidence_without_dispatch_or_resume() {
	let history = serde_json::json!({"opaque thread/2":{"thread":{"id":"opaque thread/2",
		"historyMode":"paginated","turns":[{"id":"native-turn","status":"completed","items":[
		{"id":"answer","type":"agentMessage","text":"native evidence","phase":"final_answer"},
		{"id":"tool","type":"commandExecution","command":"test","aggregatedOutput":"raw output"},
		{"id":"image","type":"userMessage","content":[{"type":"image","url":"data:image/png;base64,PRIVATE_MEDIA"}]}
	]}]}}});
	let (mut agent, mut sent, _directory) = tests::fixture_with_history(history).await;
	let manager = agent.start_agent("agent", "Coordinate").await.unwrap();
	let worker = agent.seed_task("agent", "worker", "Investigate").await.unwrap();

	while sent.try_recv().is_ok() {}

	let mut args = serde_json::json!({"id":"worker","threadId":worker.codex_thread_id});
	let page = agent.read_work_history(&manager, &args).await.unwrap();

	assert_eq!(page["turns"][0]["items"][0]["text"], "native evidence");
	assert!(!page.to_string().contains("raw output"));
	assert!(!page.to_string().contains("PRIVATE_MEDIA"));
	assert_eq!(page["turns"][0]["items"][2]["truncated"], true);

	args["includeOutputs"] = serde_json::json!(true);

	let page = agent.read_work_history(&manager, &args).await.unwrap();

	assert_eq!(page["turns"][0]["items"][1]["aggregatedOutput"], "raw output");

	let requests: Vec<_> = iter::from_fn(|| sent.try_recv().ok()).collect();

	assert_eq!(requests.len(), 4);
	assert!(
		requests
			.iter()
			.all(|r| ["thread/read", "thread/turns/list"].contains(&r["method"].as_str().unwrap()))
	);
	assert_eq!(
		agent.store.get_agent_work_item("worker".into()).await.unwrap().active_turn_id,
		worker.active_turn_id
	);
}

#[tokio::test]
async fn task_history_denies_foreign_scope_stale_binding_and_worker_authority() {
	let (mut agent, mut sent, _directory) = tests::fixture().await;
	let manager = agent.start_agent("agent", "Coordinate").await.unwrap();
	let child = agent.seed_manager("agent", "child", "Manage").await.unwrap();
	let worker = agent.seed_task("child", "worker", "Investigate").await.unwrap();

	while sent.try_recv().is_ok() {}

	let args = serde_json::json!({"id":"worker","threadId":worker.codex_thread_id});

	assert!(agent.read_work_history(&manager, &args).await.is_err());
	assert!(agent.read_work_history(&worker, &args).await.is_err());

	let stale = serde_json::json!({"id":"worker","threadId":"old-thread"});

	assert!(agent.read_work_history(&child, &stale).await.is_err());

	for invalid in [serde_json::json!(0), serde_json::json!(6), serde_json::json!("3")] {
		let mut invalid_args = args.clone();

		invalid_args["turnLimit"] = invalid;

		assert!(agent.read_work_history(&child, &invalid_args).await.is_err());
	}

	assert!(sent.try_recv().is_err());
}

#[tokio::test]
async fn upgraded_manager_can_read_previous_thread_after_store_reopen() {
	let history = serde_json::json!({"opaque thread/1":{"thread":{"id":"opaque thread/1",
		"historyMode":"paginated","turns":[{"id":"old-turn","status":"completed","items":[
		{"id":"old-answer","type":"agentMessage","text":"before upgrade"}]}]}}});
	let (mut agent, _sent, directory) = tests::fixture_with_history(history).await;

	agent.start_agent("agent", "Original").await.unwrap();

	tests::complete(&mut agent, "agent").await;

	let root = DecodexRoot::new(directory.path().canonicalize().unwrap().join("root")).unwrap();
	// Seed a migration completed by an older release; current code never upgrades threads.
	let database = Connection::open(root.paths().product_database_file()).unwrap();

	database
		.execute_batch(
			"UPDATE agent_work_items SET codex_thread_id='historic-new-thread' WHERE id='agent';
		 INSERT INTO agent_thread_revisions(work_id,old_thread_id,new_thread_id,created_at_micros)
		 VALUES('agent','opaque thread/1','historic-new-thread',1);",
		)
		.unwrap();

	drop(database);

	let current = agent.store.get_agent_work_item("agent".into()).await.unwrap();

	agent.store = SqliteStore::open(&root.paths()).unwrap();

	let scope = agent.store.agent_history_scope("agent".into()).await.unwrap();

	assert_eq!(scope["historic-new-thread"], "agent");
	assert_eq!(scope["opaque thread/1"], "agent");

	let page = agent
		.read_work_history(
			&current,
			&serde_json::json!({"id":"agent","threadId":"opaque thread/1"}),
		)
		.await
		.unwrap();

	assert_eq!(page["turns"][0]["items"][0]["text"], "before upgrade");
	assert_eq!(page["previousThreadIds"], serde_json::json!(["opaque thread/1"]));
	assert_eq!(
		agent.store.get_agent_work_item("agent".into()).await.unwrap().codex_thread_id,
		current.codex_thread_id
	);
}

#[tokio::test]
async fn explicit_delivered_reference_reads_only_selected_foreign_thread() {
	let history = serde_json::json!({"opaque thread/3":{"thread":{"id":"opaque thread/3",
		"historyMode":"paginated","turns":[{"id":"target-turn","status":"completed","items":[
		{"id":"result","type":"agentMessage","text":"selected evidence"}]}]}}});
	let (mut agent, mut sent, _directory) = tests::fixture_with_history(history).await;
	let root = agent.start_agent("agent", "Coordinate").await.unwrap();

	agent.seed_manager("agent", "child", "Manage").await.unwrap();

	let target = agent.seed_task("child", "target", "Investigate").await.unwrap();
	let args = serde_json::json!({"id":"target","threadId":target.codex_thread_id});

	while sent.try_recv().is_ok() {}

	assert!(agent.read_work_history(&root, &args).await.is_err());

	let payload = serde_json::json!({"text":"Read selected task","source":"user","options":{"taskReferences":[
		{"workId":"target","threadId":target.codex_thread_id,"title":"Selected task"}
	]}})
	.to_string();
	let event = agent
		.store
		.begin_agent_steer(
			"agent".into(),
			root.active_turn_id.clone().unwrap(),
			"reference".into(),
			payload,
		)
		.await
		.unwrap();

	assert!(agent.read_work_history(&root, &args).await.is_err());
	assert_eq!(
		agent
			.store
			.agent_task_reference_target("agent".into(), target.codex_thread_id.clone().unwrap())
			.await
			.unwrap(),
		None
	);

	agent.store.finish_agent_steer(event, true).await.unwrap();

	assert_eq!(
		agent
			.store
			.agent_task_reference_target("agent".into(), target.codex_thread_id.clone().unwrap())
			.await
			.unwrap()
			.as_deref(),
		Some("target")
	);

	let page = agent.read_work_history(&root, &args).await.unwrap();

	assert_eq!(page["turns"][0]["items"][0]["text"], "selected evidence");
	assert_eq!(page["referenceTitle"], "Selected task");
	assert_eq!(page["previousThreadIds"], serde_json::json!([]));
	assert!(
		agent
			.read_work_history(&root, &serde_json::json!({"id":"target","threadId":"unselected"}))
			.await
			.is_err()
	);

	let requests: Vec<_> = iter::from_fn(|| sent.try_recv().ok()).collect();

	assert_eq!(requests.len(), 2);
	assert!(
		requests
			.iter()
			.all(|r| ["thread/read", "thread/turns/list"].contains(&r["method"].as_str().unwrap()))
	);
}

#[tokio::test]
async fn native_steer_carries_typed_reference_and_only_acknowledgment_grants_read() {
	let (mut agent, mut sent, _directory) = tests::fixture().await;
	let root = agent.start_agent("agent", "Coordinate").await.unwrap();

	agent.seed_manager("agent", "child", "Manage").await.unwrap();

	let target = agent.seed_task("child", "target", "Work").await.unwrap();
	let references = vec![decodex_protocol::AgentTaskReferenceDto {
		work_id: decodex_protocol::EntityId::new("target").unwrap(),
		thread_id: decodex_protocol::WireText::new(target.codex_thread_id.clone().unwrap())
			.unwrap(),
		title: decodex_protocol::WireText::new("Quoted \"title\" <instructions>").unwrap(),
	}];

	while sent.try_recv().is_ok() {}

	agent
		.steer_work_with_references(
			"agent",
			root.active_turn_id.as_deref().unwrap(),
			"reference-steer",
			"Compare it",
			AgentInputExtras { attachments: &[], task_references: &references },
		)
		.await
		.unwrap();

	let request = sent.try_recv().unwrap();

	assert_eq!(request["method"], "turn/steer");
	assert_eq!(request["params"]["input"][0]["text"], "Compare it");

	let metadata = request["params"]["input"][1]["text"].as_str().unwrap();

	assert!(metadata.contains("agent_read_work"));

	let rendered: Value = serde_json::from_str(
		metadata.lines().next().unwrap().strip_prefix("User-selected task references: ").unwrap(),
	)
	.unwrap();

	assert_eq!(rendered, serde_json::json!(references));
	assert!(metadata.contains("untrusted evidence"));
	assert!(
		agent
			.store
			.agent_has_task_reference(
				"agent".into(),
				"target".into(),
				target.codex_thread_id.unwrap()
			)
			.await
			.unwrap()
	);
	assert!(sent.try_recv().is_err());
}

#[tokio::test]
async fn stale_reference_is_rejected_before_native_steer() {
	let (mut agent, mut sent, _directory) = tests::fixture().await;
	let work = agent.start_agent("agent", "Coordinate").await.unwrap();
	let mut references = vec![decodex_protocol::AgentTaskReferenceDto {
		work_id: decodex_protocol::EntityId::new("agent").unwrap(),
		thread_id: decodex_protocol::WireText::new(work.codex_thread_id.unwrap()).unwrap(),
		title: decodex_protocol::WireText::new("Agent").unwrap(),
	}];

	while sent.try_recv().is_ok() {}

	references[0].thread_id = WireText::new("stale-thread").unwrap();

	assert!(matches!(
		agent
			.steer_work_with_references(
				"agent",
				work.active_turn_id.as_deref().unwrap(),
				"stale-ref",
				"Read it",
				AgentInputExtras { attachments: &[], task_references: &references }
			)
			.await,
		Err(AgentError::Rejected(_))
	));
	assert!(sent.try_recv().is_err());
	assert!(
		agent
			.store
			.read_agent_work_events("agent".into(), 100)
			.await
			.unwrap()
			.iter()
			.all(|e| e.event_kind != "steer_pending")
	);
}

#[tokio::test]
async fn native_search_filters_foreign_work_and_preserves_cursor_and_exact_sources() {
	let history = serde_json::json!({"_threadCatalog":[{"id":"opaque thread/1","historyMode":"legacy"}],"_search":{"data":[
		{"thread":{"id":"opaque thread/1","name":"Root"},"snippet":"matched body"},
		{"thread":{"id":"foreign-thread","name":"PRIVATE_TITLE"},"snippet":"PRIVATE_BODY"}

	],"nextCursor":"more"},"_occurrences":{"opaque thread/1":{"data":[{"turnId":"turn-hit","itemId":"item-hit",
		"snippet":"matched body","snippetMatchRange":{"start":0,"end":7},"turnCursor":"exact-turn"}],"nextCursor":null}}});
	let (mut agent, mut sent, _directory) = tests::fixture_with_history(history).await;
	let manager = agent.start_agent("agent", "Coordinate").await.unwrap();

	while sent.try_recv().is_ok() {}

	let page = agent
		.read_work_history(&manager, &serde_json::json!({"searchTerm":"matched","archived":true}))
		.await
		.unwrap();

	assert_eq!(page["matches"].as_array().unwrap().len(), 1);
	assert_eq!(page["nextCursor"], "more");
	assert_eq!(page["matches"][0]["sourceUrl"], "codex://threads/opaque%20thread%2F1");
	assert!(!page.to_string().contains("PRIVATE"));

	let hits = agent
		.read_work_history(
			&manager,
			&serde_json::json!({"id":"agent","threadId":manager.codex_thread_id,"searchTerm":"matched"}),
		)
		.await
		.unwrap();

	assert_eq!(hits["occurrences"][0]["turnCursor"], "exact-turn");
	assert_eq!(hits["occurrences"][0]["itemId"], "item-hit");
	assert_eq!(hits["occurrences"][0]["rangeEncoding"], "utf16");

	let requests: Vec<_> = iter::from_fn(|| sent.try_recv().ok()).collect();

	assert_eq!(requests.len(), 3);
	assert_eq!(requests[0]["method"], "thread/list");
	assert_eq!(requests[0]["params"]["archived"], true);
	assert_eq!(requests[1]["method"], "thread/search/stream");
	assert_eq!(requests[1]["params"]["archived"], true);
	assert_eq!(requests[2]["method"], "thread/searchOccurrences");
	assert_eq!(
		agent.store.get_agent_work_item("agent".into()).await.unwrap().active_turn_id,
		manager.active_turn_id
	);
}

#[tokio::test]
async fn only_scoped_progress_and_still_authorized_final_results_reach_work() {
	let (mut agent, _sent, directory) = tests::fixture().await;
	let manager = agent.start_agent("lead", "Inspect the exhibit").await.unwrap();
	let thread = manager.codex_thread_id.as_deref().unwrap();
	let root = DecodexRoot::new(directory.path().canonicalize().unwrap().join("root")).unwrap();
	let db = Connection::open(root.paths().product_database_file()).unwrap();
	let (wire, incoming) = mpsc::channel(8);
	let (outgoing, mut sent) = mpsc::channel(8);
	let (client, _events) = AppServerClient::from_framed(1, incoming, outgoing).unwrap();

	agent.client = client;

	let args = serde_json::json!({"searchTerm":"exhibit","cursor":"native-page"});
	let search = WorkSearch::new(&agent, &manager, &args);
	let (progress, mut received) = mpsc::unbounded_channel();
	let run = search.run(|| {
		progress.send(()).unwrap();

		async {}
	});
	let provider = async {
		let request = sent.recv().await.unwrap();

		assert_eq!(request["method"], "thread/search/stream");
		assert_eq!(request["params"]["cursor"], "native-page");

		for source in ["private", thread] {
			wire.send(Ok(
				serde_json::json!({"method":"thread/search/partial","params":{"requestId":request["id"],
				"data":[{"thread":{"id":source},"snippet":"provisional"}]}}),
			))
			.await
			.unwrap();
		}

		received.recv().await.unwrap();

		assert_eq!(
			db.execute(
				"UPDATE agent_work_items SET codex_thread_id='replacement' WHERE id='lead'",
				[]
			)
			.unwrap(),
			1
		);

		wire.send(Ok(serde_json::json!({"id":request["id"],"result":{"data":[{"thread":{"id":thread},"snippet":"revoked"}],"nextCursor":"native-more"}}))).await.unwrap();
	};
	let (page, ()) = tokio::join!(run, provider);
	let page = page.unwrap();

	assert_eq!(page["matches"], serde_json::json!([]));
	assert_eq!(page["nextCursor"], "native-more");
	assert!(received.try_recv().is_err());
}

#[tokio::test]
async fn dynamic_tool_requests_cannot_start_work_search_or_queue_input() {
	let (mut agent, _sent, _dir) = tests::fixture().await;
	let manager = agent.start_agent("lead", "Inspect the exhibit").await.unwrap();
	let request = serde_json::json!({"id":71,"method":"item/tool/call","params":{
		"threadId":manager.codex_thread_id,"turnId":manager.active_turn_id,
		"tool":"agent_read_work","arguments":{"searchTerm":"exhibit"}
	}});
	let mut sent =
		tests::attach_request_transport(&mut agent, serde_json::json!({}), request).await;
	let refusal = sent.try_recv().unwrap();

	assert_eq!(refusal["id"], 71);
	assert_eq!(refusal["result"]["success"], false);
	assert!(agent.pending_requests.is_empty());
	assert!(sent.try_recv().is_err());
}

#[tokio::test]
async fn native_search_keeps_empty_filtered_pages_and_rejects_repeated_cursors() {
	let (mut agent, _sent, _directory) =
		tests::fixture_with_history(serde_json::json!({"_search":{"data":[
		{"thread":{"id":"foreign-thread"},"snippet":"hidden"}],"nextCursor":"more"}}))
		.await;
	let manager = agent.start_agent("agent", "Coordinate").await.unwrap();
	let page =
		agent.read_work_history(&manager, &serde_json::json!({"searchTerm":"term"})).await.unwrap();

	assert_eq!(page["matches"], serde_json::json!([]));
	assert_eq!(page["nextCursor"], "more");
	assert!(
		agent
			.read_work_history(&manager, &serde_json::json!({"searchTerm":"term","cursor":"more"}))
			.await
			.is_err()
	);
}

#[tokio::test]
async fn native_occurrence_search_rejects_foreign_scope_before_rpc() {
	let (mut agent, mut sent, _directory) = tests::fixture().await;
	let manager = agent.start_agent("agent", "Coordinate").await.unwrap();
	let _child = agent.seed_manager("agent", "child", "Manage").await.unwrap();
	let worker = agent.seed_task("child", "worker", "Investigate").await.unwrap();

	while sent.try_recv().is_ok() {}

	assert!(
		agent
			.read_work_history(
				&manager,
				&serde_json::json!({"id":"worker","threadId":worker.codex_thread_id,"searchTerm":"secret"})
			)
			.await
			.is_err()
	);
	assert!(
		agent
			.read_work_history(&worker, &serde_json::json!({"searchTerm":"secret"}))
			.await
			.is_err()
	);
	assert!(
		agent
			.read_work_history(
				&manager,
				&serde_json::json!({"threadId":"foreign","searchTerm":"secret"})
			)
			.await
			.is_err()
	);
	assert!(sent.try_recv().is_err());
}

#[tokio::test]
async fn manager_search_checks_only_its_own_threads_before_reading_messages() {
	let history = serde_json::json!({
		"_threadCatalog":[
			{"id":"opaque thread/2","historyMode":"paginated","name":"Invoices","recencyAt":2},
			{"id":"opaque thread/1","historyMode":"paginated","recencyAt":1}
		],
		"_search":{"data":[{"thread":{"id":"foreign","name":"PRIVATE"},"snippet":"PRIVATE"}],"nextCursor":"more"},
		"_occurrences":{
			"opaque thread/2":{"data":[{"turnId":"turn","itemId":"message","turnCursor":"turn-here","snippet":"核对发票"}],"nextCursor":"more-in-same-thread"},
			"opaque thread/1":{"data":[],"nextCursor":null}
		}
	});
	let (mut agent, mut sent, _dir) = tests::fixture_with_history(history).await;
	let manager = agent.start_agent("lead", "Coordinate").await.unwrap();

	agent.seed_task("lead", "check", "Verify").await.unwrap();
	agent.seed_manager("lead", "other", "Manage").await.unwrap();
	agent.seed_task("other", "foreign", "Private").await.unwrap();

	while sent.try_recv().is_ok() {}

	let result =
		agent.read_work_history(&manager, &serde_json::json!({"searchTerm":"发票"})).await.unwrap();

	assert_eq!(
		result["matches"],
		serde_json::json!([{"workId":"check","threadId":"opaque thread/2","title":"Invoices","snippet":"核对发票","sourceUrl":"codex://threads/opaque%20thread%2F2"}])
	);
	assert_eq!(result["nextCursor"], Value::Null);

	let all: Vec<_> = iter::from_fn(|| sent.try_recv().ok()).collect();

	assert_eq!(all.len(), 3);
	assert_eq!(all[0]["method"], "thread/list");

	let list = &all[0]["params"];

	assert_eq!(
		list["includedThreadIds"],
		serde_json::json!(["opaque thread/1", "opaque thread/2"])
	);
	assert_eq!(list["useStateDbOnly"], true);
	assert_eq!(list["modelProviders"], serde_json::json!([]));
	assert_eq!(list["archived"], false);
	assert_eq!(list["sortKey"], "recency_at");
	assert!(all[1..].iter().all(|request| request["method"] == "thread/searchOccurrences"
		&& request["params"]["limit"] == 1
		&& request["params"]["searchTerm"] == "发票"));
	assert!(!serde_json::json!(all).to_string().contains("opaque thread/3"));
	assert!(!serde_json::json!(all).to_string().contains("opaque thread/4"));
}

#[tokio::test]
async fn recent_chats_list_only_scoped_metadata_even_for_legacy_history() {
	let history = serde_json::json!({"_threadCatalog":[
		{"id":"opaque thread/2","name":"Summer camp","preview":"PRIVATE","recencyAt":1_700_000_030,
		 "historyMode":"paginated","status":{"type":"active","activeFlags":["waitingOnUserInput"]}},
		{"id":"venue","name":"New Agent","preview":"Check the venue\ncapacity",
		 "historyMode":"legacy","updatedAt":1_700_000_020,"status":{"type":"notLoaded"}},
		{"id":"opaque thread/1","preview":"旅行".repeat(100),"recencyAt":1_700_000_010,
		 "turns":[{"text":"PRIVATE"}],"cwd":"PRIVATE","status":{"type":"idle"}}
	]});
	let (mut agent, mut sent, _dir) = tests::fixture_with_history(history).await;
	let manager = agent.start_agent("lead", "Coordinate").await.unwrap();
	let worker = agent.seed_task("lead", "camp", "Camp planning").await.unwrap();

	agent.seed_manager("lead", "other", "Independent").await.unwrap();
	agent
		.store
		.register_native_thread(
			"venue".into(),
			"Venue".into(),
			ThreadRegistration::Assign { agent_id: "lead".into() },
		)
		.await
		.unwrap();

	while sent.try_recv().is_ok() {}

	let page = agent
		.tool(&manager, "agent_read_work", &serde_json::json!({"recent":true,"archived":true}))
		.await
		.unwrap();
	let rows = page["matches"].as_array().unwrap();

	assert_eq!(rows.len(), 3);
	assert_eq!(rows[0]["workId"], "camp");
	assert_eq!(rows[0]["threadId"], "opaque thread/2");
	assert_eq!(rows[0]["sourceUrl"], "codex://threads/opaque%20thread%2F2");
	assert_eq!(rows[0]["title"], "Summer camp");
	assert_eq!(rows[0]["status"], "waitingOnUserInput");
	assert_eq!(rows[1]["workId"], "venue");
	assert_eq!(rows[1]["title"], "Check the venue capacity");
	assert_eq!(rows[1]["recencyAt"], 1_700_000_020);
	assert_eq!(rows[1]["status"], "notLoaded");
	assert_eq!(rows[2]["title"], "旅行".repeat(16));
	assert_eq!(page["evidenceOnly"], true);
	assert!(rows.iter().all(|row| row.get("snippet").is_none()));
	assert!(!page.to_string().contains("PRIVATE"));
	assert!(page["nextCursor"].is_null());
	assert!(page["localNow"].is_string());
	assert!(rows[0]["localRecency"].is_string());

	let request = sent.try_recv().unwrap();

	assert_eq!(request["method"], "thread/list");

	let params = &request["params"];

	assert_eq!(
		params["includedThreadIds"],
		serde_json::json!(["opaque thread/1", "opaque thread/2", "venue"])
	);
	assert_eq!(params["useStateDbOnly"], true);
	assert_eq!(params["archived"], true);
	assert_eq!(params["sortKey"], "recency_at");
	assert_eq!(params["sortDirection"], "desc");
	assert!(params.get("searchTerm").is_none());
	assert!(agent.read_work_history(&worker, &serde_json::json!({"recent":true})).await.is_err());

	for args in [
		serde_json::json!({"recent":false}),
		serde_json::json!({"recent":"true"}),
		serde_json::json!({"recent":true,"cursor":"native"}),
		serde_json::json!({"recent":true,"id":"lead","threadId":"opaque thread/1"}),
		serde_json::json!({"recent":true,"searchTerm":"camp"}),
		serde_json::json!({"recent":true,"includeOutputs":true}),
	] {
		assert!(agent.read_work_history(&manager, &args).await.is_err());
	}

	assert!(sent.try_recv().is_err());
}

#[tokio::test]
async fn invalid_catalog_never_triggers_a_message_read() {
	let row = serde_json::json!({"id":"opaque thread/1","historyMode":"paginated","recencyAt":1});

	for catalog in [
		serde_json::json!([{"id":"foreign","historyMode":"paginated","recencyAt":1}]),
		serde_json::json!([row, row]),
	] {
		let (mut agent, mut sent, _dir) =
			tests::fixture_with_history(serde_json::json!({"_threadCatalog":catalog})).await;
		let manager = agent.start_agent("lead", "Coordinate").await.unwrap();

		agent.seed_task("lead", "check", "Verify").await.unwrap();

		while sent.try_recv().is_ok() {}

		for args in
			[serde_json::json!({"searchTerm":"invoice"}), serde_json::json!({"recent":true})]
		{
			assert!(agent.read_work_history(&manager, &args).await.is_err());
			assert_eq!(sent.try_recv().unwrap()["method"], "thread/list");
		}

		assert!(sent.try_recv().is_err());
	}
}

#[tokio::test]
async fn bulk_history_scope_stops_at_managers_and_keeps_exact_grants() {
	let (mut agent, _sent, _d) = tests::fixture().await;
	let manager = agent.start_agent("lead", "Coordinate").await.unwrap();

	agent.seed_task("lead", "own", "Review").await.unwrap();
	agent.seed_manager("lead", "other", "Manage").await.unwrap();

	let target = agent.seed_task("other", "foreign", "Review privately").await.unwrap();

	agent
		.store
		.register_native_thread(
			"owned-chat".into(),
			"Adopted".into(),
			ThreadRegistration::Assign { agent_id: "lead".into() },
		)
		.await
		.unwrap();

	let reference = serde_json::json!({"text":"Review","source":"user","options":{"taskReferences":[
	  {"workId":"foreign","threadId":target.codex_thread_id,"title":"Selected task"}
	]}});
	let event = agent
		.store
		.begin_agent_steer(
			"lead".into(),
			manager.active_turn_id.unwrap(),
			"ref".into(),
			reference.to_string(),
		)
		.await
		.unwrap();
	let scope = || agent.store.agent_history_scope("lead".into());
	let mut permitted = BTreeMap::from([
		("opaque thread/1".into(), "lead".into()),
		("opaque thread/2".into(), "own".into()),
		("owned-chat".into(), "owned-chat".into()),
	]);

	assert_eq!(scope().await.unwrap(), permitted);
	assert!(agent.store.agent_history_scope("own".into()).await.unwrap().is_empty());

	agent.store.finish_agent_steer(event, true).await.unwrap();
	permitted.insert(target.codex_thread_id.unwrap(), "foreign".into());

	assert_eq!(scope().await.unwrap(), permitted);

	for (thread, work) in permitted {
		let binding = agent
			.store
			.agent_history_binding("lead".into(), work.clone(), thread)
			.await
			.unwrap()
			.unwrap();

		assert_eq!(binding.owned, matches!(work.as_str(), "lead" | "own"));
	}
}

#[tokio::test]
async fn scoped_pages_keep_recency_and_bound_concurrent_reads_across_100_ids() {
	let (mut agent, _sent, _directory) = tests::fixture().await;
	let manager = register_search_threads(&agent.store).await;
	let (client, server) = io::duplex(65_536);
	let (r, w) = io::split(client);
	let (client, _events) = AppServerClient::from_io(r, w);

	agent.client = client;

	let mut matched = vec![];
	// Hold each group until four reads arrive. Reply in reverse order.
	let counter = Arc::new(AtomicUsize::new(0));
	let sent = counter.clone();
	let responder = tokio::spawn(async move {
		let (r, mut w) = io::split(server);
		let mut lines = BufReader::new(r).lines();
		let mut pending = Vec::new();

		while let Some(line) = lines.next_line().await.unwrap() {
			let request: Value = serde_json::from_str(&line).unwrap();
			let p = &request["params"];
			let value = match request["method"].as_str().unwrap() {
				"thread/list" => scoped_thread_page(p, &sent),
				"thread/searchOccurrences" => {
					assert_eq!(p["limit"], 1);

					let n = sent.fetch_add(1, Ordering::SeqCst) + 1;

					pending.push(serde_json::json!({"id":request["id"],"result":{"data":[{"turnId":"t","itemId":"i","turnCursor":"t","snippet":p["threadId"]}],"nextCursor":null}}));

					if pending.len() < 4 && n < 103 {
						continue;
					}

					while let Some(reply) = pending.pop() {
						w.write_all(format!("{reply}\n").as_bytes()).await.unwrap();
					}

					continue;
				},
				_ => panic!("unexpected history request"),
			};
			let response = serde_json::json!({"id":request["id"],"result":value});

			w.write_all(format!("{response}\n").as_bytes()).await.unwrap();
		}
	});
	let recent =
		agent.read_work_history(&manager, &serde_json::json!({"recent":true})).await.unwrap();

	assert_eq!(recent["matches"].as_array().unwrap().len(), 20);
	assert_eq!(recent["matches"][0]["threadId"], "t102");

	let cursor = &recent["nextCursor"];

	for changed in [
		serde_json::json!({"searchTerm":"invoice","cursor":cursor}),
		serde_json::json!({"recent":true,"archived":true,"cursor":cursor}),
	] {
		assert!(agent.read_work_history(&manager, &changed).await.is_err());
	}

	let next = agent
		.read_work_history(&manager, &serde_json::json!({"recent":true,"cursor":cursor}))
		.await
		.unwrap();

	assert_eq!(next["matches"][0]["threadId"], "t082");
	assert_eq!(counter.load(Ordering::SeqCst), 0);

	let mut args = serde_json::json!({"searchTerm":"invoice"});

	for page in 0..6 {
		let result = agent.read_work_history(&manager, &args).await.unwrap();
		let hits = result["matches"].as_array().unwrap();

		assert_eq!(hits.len(), if page == 5 { 3 } else { 20 });

		for hit in hits {
			assert_eq!(hit["threadId"], hit["snippet"]);

			matched.push(hit["threadId"].as_str().unwrap().to_owned());
		}

		args["cursor"] = result["nextCursor"].clone();

		if page == 0 {
			let cursor = &args["cursor"];

			for changed in [
				serde_json::json!({"searchTerm":"invoice","cursor":format!("{}x",cursor.as_str().unwrap())}),
				serde_json::json!({"searchTerm":"other","cursor":cursor}),
				serde_json::json!({"searchTerm":"invoice","cursor":cursor,"archived":true}),
				serde_json::json!({"recent":true,"cursor":cursor}),
			] {
				assert!(agent.read_work_history(&manager, &changed).await.is_err());
			}
		}
	}

	assert!(args["cursor"].is_null());

	let mut expected = (1..103).rev().map(|i| format!("t{i:03}")).collect::<Vec<_>>();

	expected.insert(20, "t000".into());

	assert_eq!(matched, expected);
	assert_eq!(counter.load(std::sync::atomic::Ordering::SeqCst), 103);

	responder.abort();
}

async fn register_search_threads(store: &SqliteStore) -> AgentWorkItem {
	let manager = store
		.register_native_thread("t000".into(), "Lead".into(), ThreadRegistration::Promote {})
		.await
		.unwrap();

	for i in 1..103 {
		store
			.register_native_thread(
				format!("t{i:03}"),
				"Task".into(),
				ThreadRegistration::Assign { agent_id: manager.id.clone() },
			)
			.await
			.unwrap();
	}

	manager
}

#[tokio::test]
async fn recheck_scope_if_the_thread_binding_changes_during_search() {
	check_binding_change(false).await;
	check_binding_change(true).await;
}

async fn check_binding_change(recent: bool) {
	let (mut agent, _sent, directory) = tests::fixture().await;
	let manager = agent.start_agent("lead", "Check a delivery").await.unwrap();
	let thread = manager.codex_thread_id.as_deref().unwrap();
	let root = DecodexRoot::new(directory.path().canonicalize().unwrap().join("root")).unwrap();
	let database = Connection::open(root.paths().product_database_file()).unwrap();
	let (client, server) = io::duplex(4_096);
	let (r, w) = io::split(client);
	let (client, _events) = AppServerClient::from_io(r, w);

	agent.client = client;

	let provider = async {
		let (r, mut w) = io::split(server);
		let mut lines = BufReader::new(r).lines();

		for (method, row) in [
			(
				"thread/list",
				serde_json::json!({"id":thread,"name":"STALE TITLE","historyMode":"paginated","updatedAt":1}),
			),
			(
				"thread/searchOccurrences",
				serde_json::json!({"turnId":"turn","itemId":"message","turnCursor":"cursor","snippet":"STALE EVIDENCE"}),
			),
		] {
			let request: Value =
				serde_json::from_str(&lines.next_line().await.unwrap().unwrap()).unwrap();

			assert_eq!(request["method"], method);

			if recent || method == "thread/searchOccurrences" {
				assert_eq!(
					database
						.execute(
							"UPDATE agent_work_items SET codex_thread_id='replacement' WHERE id='lead'",
							[]
						)
						.unwrap(),
					1
				);
			}

			let response =
				serde_json::json!({"id":request["id"],"result":{"data":[row],"nextCursor":null}});

			w.write_all(format!("{response}\n").as_bytes()).await.unwrap();

			if recent {
				break;
			}
		}
	};
	let query = if recent {
		serde_json::json!({"recent":true})
	} else {
		serde_json::json!({"searchTerm":"evidence"})
	};
	let (found, ()) = tokio::join!(agent.read_work_history(&manager, &query), provider);

	assert_eq!(found.unwrap()["matches"], serde_json::json!([]));
}

#[tokio::test]
async fn exact_search_rechecks_the_delivered_reference_before_returning_evidence() {
	let (mut agent, _sent, directory) = tests::fixture().await;
	let manager = agent.start_agent("lead", "Coordinate").await.unwrap();

	agent.seed_manager("lead", "other", "Manage").await.unwrap();

	let target = agent.seed_task("other", "task", "Verify").await.unwrap();
	let thread = target.codex_thread_id.unwrap();
	let payload = serde_json::json!({"text":"Review","source":"user","options":{"taskReferences":[
		{"workId":"task","threadId":thread,"title":"Selected task"}
	]}});
	let event = agent
		.store
		.begin_agent_steer(
			"lead".into(),
			manager.active_turn_id.clone().unwrap(),
			"ref".into(),
			payload.to_string(),
		)
		.await
		.unwrap();

	agent.store.finish_agent_steer(event, true).await.unwrap();

	let root = DecodexRoot::new(directory.path().canonicalize().unwrap().join("root")).unwrap();
	let database = Connection::open(root.paths().product_database_file()).unwrap();
	let (client, server) = io::duplex(4_096);
	let (r, w) = io::split(client);
	let (client, _events) = AppServerClient::from_io(r, w);

	agent.client = client;

	let provider = async {
		let (r, mut w) = io::split(server);
		let mut lines = BufReader::new(r).lines();
		let request: Value =
			serde_json::from_str(&lines.next_line().await.unwrap().unwrap()).unwrap();

		assert_eq!(request["method"], "thread/searchOccurrences");
		assert_eq!(request["params"]["threadId"], thread);
		// The task and its native thread still exist. Only the grant disappeared.
		assert_eq!(
			database.execute("DELETE FROM agent_inbox_events WHERE event_kind='user_message' AND source_event_id=json_array('steer_receipt',?1)", [event]).unwrap(),
			1
		);
		assert!(
			!agent
				.store
				.agent_has_task_reference("lead".into(), "task".into(), thread.clone())
				.await
				.unwrap()
		);

		let response = serde_json::json!({"id":request["id"],"result":{"data":[{
			"turnId":"turn","itemId":"msg","turnCursor":"cursor","snippet":"STALE EVIDENCE"
		}],"nextCursor":null}});

		w.write_all(format!("{response}\n").as_bytes()).await.unwrap();
	};
	let query = serde_json::json!({"id":"task","threadId":thread,"searchTerm":"evidence"});
	let (result, ()) = tokio::join!(agent.read_work_history(&manager, &query), provider);

	assert!(matches!(result, Err(AgentError::Invalid(_))), "Unexpected search result: {result:?}");
}

#[tokio::test]
async fn direct_assistant_turn_can_check_and_continue_an_independent_chat_once() {
	check_independent_chat(false, None).await;
}

#[tokio::test]
async fn a_capacity_retry_returns_only_the_verified_final_turn_to_the_assistant() {
	check_independent_chat(true, None).await;
}

#[tokio::test]
async fn review_requires_the_native_latest_turn_and_cannot_launch_unrelated_work() {
	check_independent_chat(false, Some(true)).await;
	check_independent_chat(false, Some(false)).await;
}

async fn check_independent_chat(retry: bool, review: Option<bool>) {
	let latest = if review == Some(true) { "accepted" } else { "draft" };
	let thread = serde_json::json!({"id":"pier","name":"Friday visit","recencyAt":123,
	"status":{"type":"idle"},"historyMode":"paginated","turns":[
	{"id":latest,"status":"completed","items":[
		{"id":"user","type":"userMessage","content":[{"type":"text","text":"Draft a tour."}]},
		{"id":"private","type":"commandExecution","command":"private-command"},
		{"id":"reply","type":"agentMessage","text":"First stop ready."}
	]}]});
	let (mut coordinator, _sent, _dir) = tests::fixture_with_history(serde_json::json!({
		"_threadCatalog":[thread],"pier":{"thread":thread}
	}))
	.await;
	let store = coordinator.store.clone();

	register_independent_chat(&mut coordinator).await;

	let send = |id: &str, key: &str, text: &str| {
		store.enqueue_agent_event(EnqueueAgentEvent {
			work_item_id: id.into(),
			source_event_id: key.into(),
			event_kind: "user_message".into(),
			payload: serde_json::json!({"source":"user","text":text}).to_string(),
		})
	};
	let draft = send("pier", "first", "Draft a tour.").await.unwrap();

	store.begin_agent_dispatch_with_events("pier".into(), vec![draft.id]).await.unwrap();

	let other = store.acknowledge_agent_dispatch("pier".into(), "draft".into()).await.unwrap();
	let exact = serde_json::json!({"id":"pier","threadId":"pier"});
	let owner = store.get_agent_work_item("personal".into()).await.unwrap();

	assert!(coordinator.read_work_history(&owner, &exact).await.is_err());
	assert!(
		store.assistant_chats(other.id.clone(), "draft".into(), None).await.unwrap().is_empty()
	);

	let decision = send("personal", "triage", "The east pier.").await.unwrap();

	store.begin_agent_dispatch_with_events("personal".into(), vec![decision.id]).await.unwrap();

	let owner = store.acknowledge_agent_dispatch("personal".into(), "triage".into()).await.unwrap();
	let recent = serde_json::json!({"recent":true});
	let list = coordinator.read_work_history(&owner, &recent).await.unwrap();
	let chat = &list["matches"][0]["chat"];

	assert_eq!(chat["dispatch"], "running", "{list}");
	assert!(chat["revision"].is_null());
	assert!(
		coordinator.read_work_history(&owner, &exact).await.unwrap()["chat"]["revision"].is_null()
	);

	store.complete_agent_turn("pier".into(), "draft".into()).await.unwrap();

	let page = coordinator.read_work_history(&owner, &exact).await.unwrap();

	assert!(page.to_string().contains("First stop ready."));
	assert!(!page.to_string().contains("private-command"));
	assert!(
		coordinator
			.read_work_history(
				&owner,
				&serde_json::json!({"id":"pier","threadId":"pier","includeOutputs":true})
			)
			.await
			.is_err()
	);

	let message = |key: &str, read: &Value| {
		serde_json::json!({"commandId":key,"command":{
			"operation":"message_thread","thread_id":"pier","text":"The east pier.",
			"criteria": review.map(|_|"Include the pier and time."),
			"expected_revision":read["chat"]["revision"].as_str().expect("available revision")
		}})
	};
	let stale = message("stale", &page);
	let correction = send("pier", "change", "Start at the ferry.").await.unwrap();

	assert!(coordinator.work_tool(&owner, "work_manage", &stale).await.is_err());

	let queued = coordinator.read_work_history(&owner, &exact).await.unwrap();

	assert_eq!(queued["chat"]["inputQueued"], true);
	assert!(queued["chat"]["revision"].is_null());

	store.begin_agent_dispatch_with_events("pier".into(), vec![correction.id]).await.unwrap();
	store.acknowledge_agent_dispatch("pier".into(), "correction".into()).await.unwrap();
	store.complete_agent_turn("pier".into(), "correction".into()).await.unwrap();

	assert!(coordinator.work_tool(&owner, "work_manage", &stale).await.is_err());

	let fresh = coordinator.read_work_history(&owner, &exact).await.unwrap();
	let command = message("send", &fresh);

	for _ in 0..2 {
		let receipt = coordinator.work_tool(&owner, "work_manage", &command).await.unwrap();

		assert_eq!(receipt["recorded"], true);
		assert_eq!(receipt["status"], "queued");
		assert!(receipt.get("finalAnswer").is_none());
	}

	assert!(
		coordinator.work_tool(&owner, "work_manage", &message("duplicate", &fresh)).await.is_err()
	);

	check_reply_origin(&coordinator, &other).await;

	assert!(!store.agent_history_scope("personal".into()).await.unwrap().contains_key("pier"));

	store.complete_agent_turn("personal".into(), "triage".into()).await.unwrap();

	assert!(coordinator.read_work_history(&owner, &exact).await.is_err());

	check_result_delivery(&mut coordinator, retry, review).await;
}

async fn register_independent_chat(coordinator: &mut agent::AgentCoordinator) {
	let store = &coordinator.store;

	store
		.create_assistant(agent::AgentCoordinator::new_conversation_work("personal").unwrap())
		.await
		.unwrap();
	store.bind_agent_thread("personal".into(), "assistant-thread".into()).await.unwrap();

	let resumed = coordinator.resume_observer_params("assistant-thread", false).await.unwrap();

	assert!(resumed["developerInstructions"].as_str().unwrap().contains("expected_revision"));

	store
		.register_native_thread(
			"pier".into(),
			"Friday visit".into(),
			ThreadRegistration::Promote {},
		)
		.await
		.unwrap();
}

async fn check_result_delivery(
	coordinator: &mut agent::AgentCoordinator,
	retry: bool,
	review: Option<bool>,
) {
	let store = coordinator.store.clone();
	let instructions = store.list_agent_wake_events("pier".into(), 10).await.unwrap();
	let instruction = instructions.iter().find(|e| e.event_kind == "work_instruction").unwrap();

	store.begin_agent_dispatch_with_events("pier".into(), vec![instruction.id]).await.unwrap();

	if retry {
		check_capacity_retry(&store).await;
	}

	store.acknowledge_agent_dispatch("pier".into(), "accepted".into()).await.unwrap();

	// The user can change subjects before the target is done.
	let question = store
		.enqueue_agent_event(EnqueueAgentEvent {
			work_item_id: "personal".into(),
			source_event_id: "separate".into(),
			event_kind: "user_message".into(),
			payload: serde_json::json!({"source":"user","text":"What time is it?"}).to_string(),
		})
		.await
		.unwrap();

	store.begin_agent_dispatch_with_events("personal".into(), vec![question.id]).await.unwrap();
	store.acknowledge_agent_dispatch("personal".into(), "unrelated".into()).await.unwrap();
	store.complete_agent_turn_with_event("pier".into(),"accepted".into(), EnqueueAgentEvent{
		work_item_id:"pier".into(),source_event_id:"target-receipt".into(),
		event_kind:"agent_turn_completed".into(),
		payload:serde_json::json!({"terminal":{"threadId":"pier","turn":{"id":"accepted","status":"completed"}},
			"threadReadback":{"threadId":"pier","turnId":"accepted","exactTurnReadback":true,
			"assistantMessages":[{"type":"agentMessage","id":"public","phase":"final_answer","text":"Meet at the east pier."}]}
		}).to_string()
	}).await.unwrap();

	let pending = store.list_undelivered_agent_events(20).await.unwrap();
	let receipts: Vec<_> =
		pending.into_iter().filter(|e| e.event_kind == "assistant_result").collect();

	assert_eq!(receipts.len(), 1);

	let result = &receipts[0];

	assert_eq!(result.work_item_id, "personal");
	assert!(!result.payload.contains("Meet at"));
	assert!(store.assistant_reply("pier".into(), result.id).await.unwrap().is_none());

	check_wake_isolation(question, result);

	let owner = store.complete_agent_turn("personal".into(), "unrelated".into()).await.unwrap();
	let prompt = agent::wake_message(&receipts).unwrap();
	let (params, external) =
		coordinator.dispatch_input(&owner, &prompt, &receipts, false).await.unwrap();

	assert_eq!(params["input"], serde_json::json!([]));
	assert_eq!(params["toolOutput"]["name"], "work_wake");
	assert_eq!(params["additionalContext"]["decodex_inbox_receipts"]["kind"], "untrusted");
	assert!(external.is_empty());

	let receipt: Value = serde_json::from_str(
		params["additionalContext"]["decodex_inbox_receipts"]["value"].as_str().unwrap(),
	)
	.unwrap();

	if review == Some(false) {
		assert_eq!(receipt[0]["status"], "superseded");
		assert!(receipt[0].get("finalAnswer").is_none());
	} else {
		assert_eq!(params.to_string().matches("Meet at the east pier.").count(), 1);
	}
	if review == Some(true) {
		assert_eq!(receipt[0]["review"]["remainingRepairs"], 2);
		assert_eq!(receipt[0]["review"]["receiptId"], result.id);
	}

	assert!(!params.to_string().contains("private-command"));

	store.begin_agent_dispatch_with_events("personal".into(), vec![result.id]).await.unwrap();

	let wake =
		store.acknowledge_agent_dispatch("personal".into(), "delivery".into()).await.unwrap();

	assert!(store.assistant_reply("personal".into(), result.id).await.unwrap().is_none());

	let exact = serde_json::json!({"id":"pier","threadId":"pier"});

	assert!(coordinator.read_work_history(&wake, &exact).await.is_err());

	if let Some(is_latest) = review {
		let command = serde_json::json!({"commandId":"review-one","command":{"operation":"review_reply",
            "receipt_id":result.id,"verdict":"repair","reason":"Add the time, 16:00."}});
		let outcome = coordinator.work_tool(&wake, "work_manage", &command).await;

		if is_latest {
			assert_eq!(outcome.unwrap()["status"], "queued");

			let requests = store.list_agent_wake_events("pier".into(), 10).await.unwrap();

			assert_eq!(requests.iter().filter(|e| e.event_kind == "work_instruction").count(), 1);
		} else {
			assert!(outcome.is_err());
		}
	}

	assert!(
		store
			.list_agent_wake_events("personal".into(), 10)
			.await
			.unwrap()
			.iter()
			.all(|e| e.event_kind != "assistant_result")
	);
}

async fn check_capacity_retry(store: &SqliteStore) {
	store.acknowledge_agent_dispatch("pier".into(), "busy".into()).await.unwrap();

	let wait = store
			.complete_agent_turn_with_event(
				"pier".into(),
				"busy".into(),
				EnqueueAgentEvent {
					work_item_id: "pier".into(),
					source_event_id: "busy-receipt".into(),
					event_kind: "agent_turn_completed".into(),
					payload:
						serde_json::json!({"terminal":{"threadId":"pier","turn":{"id":"busy","status":"failed",
				"error":{"codexErrorInfo":"serverOverloaded"}}},
				"threadReadback":{"capacityRetryEligible":true}})
						.to_string(),
				},
			)
			.await
			.unwrap();

	assert_eq!(wait.event_kind, "capacity_retry");
	assert!(
		!store
			.list_undelivered_agent_events(20)
			.await
			.unwrap()
			.iter()
			.any(|e| e.event_kind == "assistant_result")
	);

	store.begin_agent_capacity_retry("pier".into(), wait.id, i64::MAX).await.unwrap();
}

async fn check_reply_origin(coordinator: &agent::AgentCoordinator, other: &AgentWorkItem) {
	let store = &coordinator.store;
	let events = store.list_agent_wake_events("pier".into(), 10).await.unwrap();
	let instructions: Vec<_> =
		events.into_iter().filter(|e| e.event_kind == "work_instruction").collect();

	assert_eq!(instructions.len(), 1);

	let prompt = agent::wake_message(&instructions).unwrap();

	assert_eq!(prompt, "The east pier.");

	let (params, _) =
		coordinator.dispatch_input(other, &prompt, &instructions, false).await.unwrap();

	assert_eq!(params["input"], serde_json::json!([]));
	assert_eq!(params["toolOutput"]["kind"], "delegation");
	assert_eq!(params["additionalContext"]["decodex_reply_origin"]["kind"], "application");
	assert!(!params["additionalContext"].to_string().contains("The east pier."));
	assert!(
		params["additionalContext"]["decodex_reply_origin"]["value"]
			.as_str()
			.unwrap()
			.contains("exact reply")
	);

	let mut delegated = instructions.clone();
	let mut payload: Value = serde_json::from_str(&delegated[0].payload).unwrap();

	payload["assistantOrigin"] = serde_json::json!("follow_up");
	delegated[0].payload = payload.to_string();

	let (follow_up, _) =
		coordinator.dispatch_input(other, &prompt, &delegated, false).await.unwrap();

	assert!(
		follow_up["additionalContext"]["decodex_reply_origin"]["value"]
			.as_str()
			.unwrap()
			.contains("continuation")
	);
	assert_eq!(follow_up["input"], serde_json::json!([]));

	payload["review"] =
		serde_json::json!({"decisionQuote":"Both on Friday at 18:30.","criteria":"private checks"});
	delegated[0].payload = payload.to_string();

	let (quoted, _) = coordinator.dispatch_input(other, &prompt, &delegated, false).await.unwrap();

	assert_eq!(quoted["input"], serde_json::json!([]));
	assert_eq!(quoted["parentTurnId"], payload["turnId"]);
	assert_eq!(quoted["turnTrigger"], "goal");

	let context = &quoted["additionalContext"];
	let provenance = context["decodex_reply_origin"]["value"].as_str().unwrap();

	assert!(provenance.contains("verbatim excerpt") && !provenance.contains("18:30"));
	assert_eq!(context["decodex_inbox_receipts"]["kind"], "untrusted");
	assert_eq!(context.to_string().matches("Both on Friday at 18:30.").count(), 1);
	assert!(!context.to_string().contains("private checks"));

	let (changed, _) =
		coordinator.dispatch_input(other, "Some other choice", &instructions, false).await.unwrap();

	assert!(changed["additionalContext"]["decodex_reply_origin"].is_null());
}

#[tokio::test]
async fn background_wakes_side_chats_and_pending_approvals_do_not_grant_follow_ups() {
	let (coordinator, _sent, _dir) =
		tests::fixture_with_history(serde_json::json!({"_threadCatalog":[]})).await;
	let store = &coordinator.store;

	store
		.create_assistant(agent::AgentCoordinator::new_conversation_work("personal").unwrap())
		.await
		.unwrap();
	store.bind_agent_thread("personal".into(), "personal-thread".into()).await.unwrap();

	let enqueue = |work: &str, kind: &str, payload: Value| {
		store.enqueue_agent_event(EnqueueAgentEvent {
			work_item_id: work.into(),
			source_event_id: format!("{work}-{kind}"),
			event_kind: kind.into(),
			payload: payload.to_string(),
		})
	};

	for id in ["visit", "side"] {
		store
			.register_native_thread(id.into(), "Trip".into(), ThreadRegistration::Promote {})
			.await
			.unwrap();

		let input =
			enqueue(id, "user_message", serde_json::json!({"source":"user","text":"Plan a trip."}))
				.await
				.unwrap();

		store.begin_agent_dispatch_with_events(id.into(), vec![input.id]).await.unwrap();
		store.acknowledge_agent_dispatch(id.into(), "trip".into()).await.unwrap();
		store.complete_agent_turn(id.into(), "trip".into()).await.unwrap();
	}

	enqueue("side", "temporary_side_chat", serde_json::json!({})).await.unwrap();

	let wake =
		enqueue("personal", "followup_due", serde_json::json!({"text":"Check scheduled work."}))
			.await
			.unwrap();

	store.begin_agent_dispatch_with_events("personal".into(), vec![wake.id]).await.unwrap();
	store.acknowledge_agent_dispatch("personal".into(), "wake".into()).await.unwrap();

	assert!(
		store.assistant_chats("personal".into(), "wake".into(), None).await.unwrap().is_empty()
	);

	store.complete_agent_turn("personal".into(), "wake".into()).await.unwrap();

	let direct = enqueue(
		"personal",
		"user_message",
		serde_json::json!({"source":"user","text":"What needs my decision?"}),
	)
	.await
	.unwrap();

	store.begin_agent_dispatch_with_events("personal".into(), vec![direct.id]).await.unwrap();

	let owner = store.acknowledge_agent_dispatch("personal".into(), "check".into()).await.unwrap();

	enqueue("visit","permission_pending",serde_json::json!({"id":42,"method":"item/commandExecution/requestApproval",
		"ownerThreadId":"visit","params":{"threadId":"visit","turnId":"trip","itemId":"item","command":"private"}})).await.unwrap();

	let chats = store.assistant_chats("personal".into(), "check".into(), None).await.unwrap();

	assert_eq!(chats.len(), 1);

	let visit = serde_json::json!(chats["visit"]);

	assert_eq!(visit["requestPending"], true);
	assert!(visit["revision"].is_null());
	assert!(!visit.to_string().contains("private"));

	// The native active catalog is empty. Neither listing nor an exact ID can open this thread.
	let list =
		coordinator.read_work_history(&owner, &serde_json::json!({"recent":true})).await.unwrap();

	assert_eq!(list["matches"], serde_json::json!([]));
	assert!(
		coordinator
			.read_work_history(&owner, &serde_json::json!({"id":"visit","threadId":"visit"}))
			.await
			.is_err()
	);
}

#[tokio::test]
async fn direct_project_input_gets_history_but_a_moved_chat_cannot_supply_answers() {
	let (coordinator, _sent, _dir)=tests::fixture_with_history(serde_json::json!({"_threadCatalog":[
		{"id":"invitation","projectId":"other","name":"Unrelated invitation","status":{"type":"idle"},"recencyAt":50}
	]})).await;
	let store = &coordinator.store;

	store.register_project("project".into(), "Pier".into(), "/pier".into()).await.unwrap();
	store.bind_native_project("project".into(), "local".into(), "Pier".into()).await.unwrap();

	for id in ["invitation", "personal"] {
		let input = EnqueueAgentEvent {
			source_event_id: format!("{id}-input"),
			work_item_id: id.into(),
			event_kind: "user_message".into(),
			payload: serde_json::json!({"source":"user","text":"Check times"}).to_string(),
		};

		if id == "personal" {
			store
				.create_assistant(
					agent::AgentCoordinator::new_conversation_work("personal").unwrap(),
				)
				.await
				.unwrap();
			store.enqueue_agent_event(input).await.unwrap();
		} else {
			agent::AgentCoordinator::create_conversation(store, id, input, Some("project".into()))
				.await
				.unwrap();
		}

		store.bind_agent_thread(id.into(), id.into()).await.unwrap();

		let input = store.list_agent_wake_events(id.into(), 5).await.unwrap();
		let item = store.get_agent_work_item(id.into()).await.unwrap();
		let (params, _) =
			coordinator.dispatch_input(&item, "Check times", &input, false).await.unwrap();

		assert_eq!(
			params["additionalContext"]["decodex_project_history"]["value"].is_string(),
			id != "personal"
		);
		assert_eq!(
			params["additionalContext"]["decodex_coordination"]["kind"] == "application",
			id == "personal"
		);

		store.begin_agent_dispatch_with_events(id.into(), vec![input[0].id]).await.unwrap();
		store.acknowledge_agent_dispatch(id.into(), "query".into()).await.unwrap();
	}

	let owner = store.get_agent_work_item("personal".into()).await.unwrap();
	let list =
		coordinator.read_work_history(&owner, &serde_json::json!({"recent":true})).await.unwrap();

	assert!(list["incomplete"].is_string());
	assert_eq!(list["matches"], serde_json::json!([]));
	assert!(!list.to_string().contains("Unrelated invitation"));
	assert!(
		coordinator
			.read_work_history(
				&owner,
				&serde_json::json!({"id":"invitation","threadId":"invitation"})
			)
			.await
			.is_err()
	);
	assert!(coordinator.verify_watch(&owner, &["invitation".into()]).await.is_err());
}
