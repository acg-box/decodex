//! A signed local App Server drives MCP against a loopback Responses fixture.
//! Only the opt-in positive case submits a public search to the real provider.
use std::{env, fs, iter, panic::AssertUnwindSafe, time::Duration};

use futures_util::FutureExt as _;
use serde_json::Value;
use tokio::{net::TcpListener, process::Command, sync::mpsc, time};

use crate::agent::{
	grok,
	managed_tools::ManagedTools,
	tests::{
		self, AgentConfig, AgentCoordinator, AppServerClient, ServerEvent, native_subagent_live,
	},
};
use decodex_codex::app_server_client::RequestId;
use decodex_core::assistant::GrokSelection;
use decodex_database::{AgentWorkItem, GrokBinding, GrokKind, GrokQuery, SqliteStore, StoreError};

const QUERY: &str = "Find an original @smithsonian post about museums reopening in November 2025. Include the date and the official X post URL.";

fn binding(query: &str, session: &str) -> GrokBinding {
	GrokBinding {
		kind: GrokKind::XSearch,
		query: query.into(),
		session_id: session.into(),
		scratch_id: "test".into(),
		previous: None,
		account: "account".into(),
		prompts_digest: "digest".into(),
		selection: GrokSelection { model: "grok-example".into(), effort: None, speed: None },
	}
}

fn response(_: &Value, serial: usize) -> Value {
	if serial == 1 {
		return serde_json::json!({"type":"function_call","id":"search","call_id":"search","namespace":"mcp__decodex","name":"ask_grok","arguments":serde_json::json!({"query":QUERY,"kind":"x_search"}).to_string()});
	}

	serde_json::json!({"type":"message","role":"assistant","id":format!("done-{serial}"),"content":[{"type":"output_text","text":"DONE"}]})
}

#[test]
fn stopping_a_search_only_cancels_the_matching_native_turn() {
	let mut tools = ManagedTools::default();
	let origin = tools.grok_cancel("personal", "one");
	let same = tools.grok_cancel("personal", "one");
	let other = tools.grok_cancel("personal", "two");
	let different = tools.grok_cancel("private", "one");

	tools.observe(
		"turn/completed",
		&serde_json::json!({"threadId":"personal","turn":{"id":"one","status":"completed"}}),
	);

	assert!(!origin.is_cancelled());

	tools.observe(
		"turn/completed",
		&serde_json::json!({"threadId":"personal","turn":{"id":"two","status":"interrupted"}}),
	);

	assert!(!origin.is_cancelled());
	assert!(other.is_cancelled());

	tools.observe("thread/archived", &serde_json::json!({"threadId":"personal"}));

	assert!(origin.is_cancelled() && same.is_cancelled());
	assert!(!different.is_cancelled());
}

fn check_native_event(
	event: &ServerEvent,
	prompts: usize,
	send: bool,
) -> (Option<RequestId>, bool) {
	let request = match event {
		ServerEvent::Request { id, method, params }
			if method == "mcpServer/elicitation/request" =>
		{
			assert_eq!(params["serverName"], "decodex");
			assert_eq!(params["message"], QUERY);

			let fields = decodex_protocol::mcp_request_fields(params).unwrap();

			assert_eq!(fields.len(), 1);
			assert!(fields[0].description.as_deref().unwrap().contains("Ultra"));
			assert_eq!(prompts, 0);
			assert_eq!(params["requestedSchema"]["required"], serde_json::json!(["sendToGrok"]));

			Some(id.clone())
		},
		_ => None,
	};
	let done = matches!(&event,ServerEvent::Notification{method,..} if method=="turn/completed");

	if let ServerEvent::Notification { method, params } = event
		&& method == "item/completed"
		&& params["item"]["type"] == "mcpToolCall"
	{
		eprintln!("MCP outcome {}", params["item"]["status"]);

		if send {
			assert_eq!(params["item"]["status"], "completed", "{}", params["item"]["error"]);
		}
	}

	(request, done)
}

async fn approve(
	store: &SqliteStore,
	owner: String,
	thread: String,
	turn: String,
	task: &GrokBinding,
) -> Result<i64, StoreError> {
	let message = store
		.list_agent_events_for_turn(owner.clone(), turn.clone(), 100)
		.await?
		.into_iter()
		.find(|event| event.event_kind == "user_message")
		.map_or(-1, |event| event.id);

	store
		.queue_grok_search(
			owner,
			thread,
			turn,
			message,
			GrokQuery { kind: task.kind, query: task.query.clone(), continue_from: task.previous },
		)
		.await
}

async fn start_search(
	store: &SqliteStore,
	owner: String,
	thread: String,
	turn: String,
	task: GrokBinding,
) -> Result<i64, StoreError> {
	let id = approve(store, owner, thread, turn, &task).await?;

	store.bind_grok_session(id, task).await?;

	Ok(id)
}

#[tokio::test]
#[ignore = "requires DECODEX_NATIVE_BINARY, no Grok prompt"]
async fn native_grok_requires_explicit_consent() {
	qualify("on-request", "read-only", false).await;
	qualify("never", "danger-full-access", false).await;
}

#[tokio::test]
#[ignore = "requires DECODEX_NATIVE_BINARY and sends one public query to Grok Ultra"]
async fn native_grok_live_inbox() {
	qualify("on-request", "read-only", true).await;
}

async fn ask_personal_assistant(agent: &mut AgentCoordinator) {
	agent.initialize().await.unwrap();
	agent
		.store
		.create_assistant(AgentCoordinator::new_conversation_work("personal").unwrap())
		.await
		.unwrap();
	agent
		.enqueue_user_message(
			"personal",
			"first",
			"Ask Grok to search X for the Smithsonian museum reopening.",
		)
		.await
		.unwrap();
	agent.wake_pending().await.unwrap();
}

async fn qualify(policy: &str, sandbox: &str, send: bool) {
	let directory = tempfile::tempdir().unwrap();
	let home = directory.path().canonicalize().unwrap();
	let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
	let address = listener.local_addr().unwrap();
	let (tx, mut requests) = mpsc::unbounded_channel();
	let backend = tokio::spawn(native_subagent_live::serve_with_response(listener, tx, response));

	fs::write(home.join("config.toml"),format!("model='gpt-5.6-sol'\nmodel_provider='fixture'\napprovals_reviewer='user'\n[model_providers.fixture]\nname='Local acceptance'\nbase_url='http://{address}'\nwire_api='responses'\nrequires_openai_auth=false\nsupports_websockets=false\n")).unwrap();

	let (mut agent, _, _store) = tests::fixture().await;
	let mut command = Command::new(env::var("DECODEX_NATIVE_BINARY").unwrap());

	command
		.arg("app-server")
		.current_dir(&home)
		.env_clear()
		.env("HOME", &home)
		.env("CODEX_HOME", &home)
		.env("PATH", "/usr/bin:/bin");

	let (client, mut events, mut process) = AppServerClient::spawn(&mut command).unwrap();

	agent.client = client;
	agent.config =
		AgentConfig::new("gpt-5.6-sol".into(), "medium".into(), home.display().to_string());
	agent.config.sandbox = sandbox.into();
	agent.config.approval_policy = serde_json::json!(policy);

	let result = AssertUnwindSafe(time::timeout(Duration::from_secs(390), async {
		ask_personal_assistant(&mut agent).await;

		let mut prompts = 0;
		let mut turns = 0;

		loop {
			let event = agent.next_event(&mut events).await;
			let (request, done) = check_native_event(&event, prompts, send);

			agent.handle_event(event).await.unwrap();

			if let Some(request) = request {
				prompts += 1;

				let reply = if send {
					serde_json::json!({"action":"accept","content":{"sendToGrok":true}})
				} else {
					serde_json::json!({"action":"decline","content":null})
				};

				agent.respond_pending_event(agent.pending_requests[&request], reply).await.unwrap();
			}

			if done {
				turns += 1;

				eprintln!("Assistant turn {turns} complete");

				if !send {
					break;
				}
				if turns == 1 {
					let pending = agent.store.pending_grok_searches().await.unwrap();

					assert_eq!(pending.len(), 1);

					agent
						.enqueue_user_message(
							"personal",
							"second",
							"Translate the word lighthouse into Spanish.",
						)
						.await
						.unwrap();
					agent.wake_pending().await.unwrap();
				}
				if turns == 3 {
					break;
				}
			}
		}

		let calls = iter::from_fn(|| requests.try_recv().ok()).collect::<Vec<_>>();

		verify_inbox(&agent, &calls, send).await;

		eprintln!("policy {policy}, {prompts} confirmations, {turns} turns");
		assert_eq!(prompts, 1);
		assert!(agent.store.pending_grok_searches().await.unwrap().is_empty());
	}))
	.catch_unwind()
	.await;

	for event in agent.store.read_agent_work_events("personal".into(), 100).await.unwrap() {
		if event.event_kind == "assistant_internal_grok_session" {
			let binding: GrokBinding = serde_json::from_str(&event.payload).unwrap();

			grok::remove_test_session(&binding.session_id).await;
		}
	}

	process.shutdown().await.unwrap();
	backend.abort();
	result.expect("native Grok flow").expect("Grok deadline");
}

async fn verify_inbox(agent: &AgentCoordinator, calls: &[Value], send: bool) {
	let outputs = calls
		.iter()
		.flat_map(|v| v["input"].as_array().unwrap())
		.filter(|v| v["type"] == "function_call_output" && v["call_id"] == "search")
		.collect::<Vec<_>>();

	assert!(!outputs.is_empty());
	assert_eq!(outputs.iter().any(|v| v.to_string().contains("queued")), send);

	if send {
		let events = agent.store.read_agent_work_events("personal".into(), 100).await.unwrap();
		let evidence = events.iter().filter(|e| e.event_kind == "grok_result").collect::<Vec<_>>();

		assert_eq!(evidence.len(), 1);

		let data: Value = serde_json::from_str(&evidence[0].payload).unwrap();

		assert!(evidence[0].disposition.is_some());
		eprintln!(
			"X posts {}, usage {}, error {}",
			data["result"]["posts"].as_array().map_or(0, Vec::len),
			data["result"]["usage"]["totalTokens"],
			data["result"]["error"]
		);
		assert!(data["result"]["posts"].as_array().is_some_and(|posts| !posts.is_empty()));
		assert!(calls.last().unwrap().to_string().contains("https://x.com/"));
		assert!(calls[calls.len() - 2].to_string().contains("lighthouse"));
	}
}

async fn reject_project(agent: &mut AgentCoordinator) {
	let store = agent.store.clone();

	agent.start_agent("project", "Inspect the gallery project.").await.unwrap();

	let other = store.get_agent_work_item("project".into()).await.unwrap();

	assert!(
		agent
			.ask_grok(&other, &serde_json::json!({"query":QUERY,"kind":"x_search"}))
			.await
			.is_err()
	);
	assert!(
		start_search(
			&store,
			"project".into(),
			other.codex_thread_id.unwrap(),
			other.active_turn_id.unwrap(),
			binding(QUERY, "foreign")
		)
		.await
		.is_err()
	);

	tests::complete(agent, "project").await;
}

async fn verify_delivery(store: &SqliteStore, evidence: &Value) -> i64 {
	let mut results = store.list_agent_wake_events("personal".into(), 100).await.unwrap();

	results.retain(|event| event.event_kind == "grok_result");

	assert_eq!(results.len(), 1);

	let original: Value = serde_json::from_str(&results[0].payload).unwrap();

	assert_eq!(&original["result"], evidence);
	assert!(original.get("sessionId").is_none());
	assert!(
		store
			.list_agent_wake_events("project".into(), 100)
			.await
			.unwrap()
			.iter()
			.all(|e| e.event_kind != "grok_result")
	);

	results[0].id
}

#[tokio::test]
async fn grok_evidence_stays_with_the_authorizing_message() {
	let (mut agent, mut sent, _root) = tests::fixture().await;
	let store = agent.store.clone();

	reject_project(&mut agent).await;

	store
		.create_assistant(AgentCoordinator::new_conversation_work("personal").unwrap())
		.await
		.unwrap();
	agent.enqueue_user_message("personal", "start", "Ask Grok to search X.").await.unwrap();
	agent.wake_pending().await.unwrap();

	let owner = store.get_agent_work_item("personal".into()).await.unwrap();
	let thread = owner.codex_thread_id.clone().unwrap();
	let turn = owner.active_turn_id.clone().unwrap();
	let start = |session: &str| {
		start_search(
			&store,
			owner.id.clone(),
			thread.clone(),
			turn.clone(),
			binding(QUERY, session),
		)
	};
	let id = start("first").await.unwrap();

	assert!(start("first").await.is_err());
	assert!(start("duplicate").await.is_err());
	assert_eq!(store.pending_grok_searches().await.unwrap(), [(id, Some(binding(QUERY, "first")))]);

	agent
		.assistant_tool(
			&owner,
			"assistant_manage",
			&serde_json::json!({"commandId":"renew","command":{"operation":"refresh_context"}}),
		)
		.await
		.unwrap();

	tests::complete(&mut agent, "personal").await;

	assert!(start("stale-turn").await.is_err());

	let idle = store.get_agent_work_item("personal".into()).await.unwrap();

	assert!(store.assistant_refresh_due(owner.id.clone(), thread.clone(), 0).await.unwrap());

	while sent.try_recv().is_ok() {}

	assert_eq!(
		agent.renew_assistant_context(&idle).await.unwrap().codex_thread_id,
		Some(thread.clone())
	);
	assert!(sent.try_recv().is_err(), "A pending search must defer native context renewal");
	assert!(store.grok_delivery_pending(owner.id.clone(), thread.clone()).await.unwrap());
	assert!(store.assistant_state().await.unwrap().awaiting_grok(Some(&thread)));
	assert!(!store.grok_delivery_pending(owner.id.clone(), "other".into()).await.unwrap());

	let evidence =
		serde_json::json!({"posts":["https://x.com/smithsonian/status/1989000913701274058"]});

	assert!(store.finish_grok_search(id, Some(evidence.clone())).await.unwrap());
	assert!(
		!store
			.finish_grok_search(id, Some(serde_json::json!({"error":"late receipt"})))
			.await
			.unwrap()
	);
	assert!(store.pending_grok_searches().await.unwrap().is_empty());
	assert!(store.grok_delivery_pending(owner.id.clone(), thread.clone()).await.unwrap());
	assert!(store.assistant_state().await.unwrap().awaiting_grok(Some(&thread)));

	let result_id = verify_delivery(&store, &evidence).await;

	agent.enqueue_user_message("personal", "second", "Translate lighthouse.").await.unwrap();

	while sent.try_recv().is_ok() {}

	agent.wake_pending().await.unwrap();

	let input =
		iter::from_fn(|| sent.try_recv().ok()).find(|r| r["method"] == "turn/start").unwrap();

	assert!(input["params"]["input"].to_string().contains("Translate lighthouse"));
	assert_eq!(input["params"]["threadId"], thread);
	assert!(input["params"].get("parentTurnId").is_none());
	assert!(!input.to_string().contains("1989000913701274058"));

	tests::complete(&mut agent, "personal").await;

	agent.wake_pending().await.unwrap();

	let reply =
		iter::from_fn(|| sent.try_recv().ok()).find(|r| r["method"] == "turn/start").unwrap();
	let owner = store.get_agent_work_item("personal".into()).await.unwrap();

	verify_origin(&store, &owner, &reply, &thread, &turn).await;

	assert!(
		agent
			.ask_grok(&owner, &serde_json::json!({"query":QUERY,"kind":"x_search"}))
			.await
			.is_err()
	);

	tests::complete(&mut agent, "personal").await;

	agent.wake_pending().await.unwrap();

	assert!(store.get_agent_inbox_event(result_id).await.unwrap().disposition.is_some());
	assert!(store.assistant_refresh_due(owner.id.clone(), thread.clone(), 0).await.unwrap());
	assert!(!store.grok_delivery_pending(owner.id.clone(), thread).await.unwrap());
	assert!(store.assistant_state().await.unwrap().pending_grok_threads.is_empty());
	assert!(store.get_agent_work_item("personal".into()).await.unwrap().active_turn_id.is_none());
}

#[tokio::test]
async fn grok_cancel_and_archive_prevent_recovery_and_late_wakes() {
	let (mut agent, _sent, _root) = tests::fixture().await;
	let store = agent.store.clone();

	store
		.create_assistant(AgentCoordinator::new_conversation_work("personal").unwrap())
		.await
		.unwrap();
	agent
		.enqueue_user_message("personal", "start", "Check museum reopening dates with Grok.")
		.await
		.unwrap();
	agent.wake_pending().await.unwrap();

	let owner = store.get_agent_work_item("personal".into()).await.unwrap();
	let thread = owner.codex_thread_id.unwrap();
	let turn = owner.active_turn_id.unwrap();
	let start = |key: &str| {
		start_search(
			&store,
			owner.id.clone(),
			thread.clone(),
			turn.clone(),
			binding(key, &format!("session-{key}")),
		)
	};
	let stopped = start("one").await.unwrap();
	let pending = start("two").await.unwrap();
	let delivered = start("three").await.unwrap();

	tests::complete(&mut agent, "personal").await;

	assert!(!store.finish_grok_search(stopped, None).await.unwrap());
	assert!(
		!store
			.finish_grok_search(stopped, Some(serde_json::json!({"summary":"late"})))
			.await
			.unwrap()
	);
	assert!(
		store
			.finish_grok_search(delivered, Some(serde_json::json!({"summary":"arrived"})))
			.await
			.unwrap()
	);
	assert_eq!(store.pending_grok_searches().await.unwrap().len(), 1);

	for _ in 0..2 {
		store.retire_archived_agent_threads(vec![thread.clone()]).await.unwrap();
	}

	assert!(
		!store
			.finish_grok_search(pending, Some(serde_json::json!({"summary":"late"})))
			.await
			.unwrap()
	);
	assert!(store.pending_grok_searches().await.unwrap().is_empty());
	assert!(!store.grok_delivery_pending(owner.id, thread).await.unwrap());
	assert!(store.assistant_state().await.unwrap().pending_grok_threads.is_empty());
	assert!(store.list_agent_wake_events("personal".into(), 50).await.unwrap().is_empty());

	let events = store.read_agent_work_events("personal".into(), 50).await.unwrap();
	let results = events.iter().filter(|e| e.event_kind == "grok_result").collect::<Vec<_>>();

	assert_eq!(results.len(), 1);
	assert!(results[0].payload.contains("arrived"));
	assert!(results[0].disposition.is_some());
}

async fn verify_origin(
	store: &SqliteStore,
	owner: &AgentWorkItem,
	reply: &Value,
	thread: &str,
	turn: &str,
) {
	assert_eq!(reply["params"]["parentTurnId"], turn);
	assert_eq!(reply["params"]["toolOutput"]["name"], "grok_result");
	assert_eq!(owner.codex_thread_id.as_deref(), Some(thread));
	assert!(owner.active_turn_id.is_some());
	assert_eq!(
		store
			.chat_wake_kind(owner.id.clone(), owner.active_turn_id.clone().unwrap())
			.await
			.unwrap()
			.as_deref(),
		Some("grok_result")
	);
}

#[tokio::test]
async fn only_the_latest_delivered_result_can_continue_a_grok_session() {
	let (mut agent, _sent, _root) = tests::fixture().await;
	let store = agent.store.clone();

	store
		.create_assistant(AgentCoordinator::new_conversation_work("personal").unwrap())
		.await
		.unwrap();
	agent.enqueue_user_message("personal", "request", "Consult Grok.").await.unwrap();
	agent.wake_pending().await.unwrap();

	let owner = store.get_agent_work_item("personal".into()).await.unwrap();
	let thread = owner.codex_thread_id.unwrap();
	let initial = binding(QUERY, "private");
	let id = start_search(
		&store,
		"personal".into(),
		thread.clone(),
		owner.active_turn_id.unwrap(),
		initial.clone(),
	)
	.await
	.unwrap();
	let read = |chat: &str, native: &str| store.grok_previous(chat.into(), native.into(), id);

	assert!(read("personal", &thread).await.is_err());

	tests::complete(&mut agent, "personal").await;

	assert!(
		store.finish_grok_search(id, Some(serde_json::json!({"summary":"Done"}))).await.unwrap()
	);
	assert!(read("personal", &thread).await.is_err());

	agent.wake_pending().await.unwrap();

	tests::complete(&mut agent, "personal").await;

	assert_eq!(read("personal", &thread).await.unwrap(), initial);
	assert!(read("another", &thread).await.is_err());
	assert!(read("personal", "unrelated").await.is_err());

	agent.enqueue_user_message("personal", "follow", "Continue.").await.unwrap();
	agent.wake_pending().await.unwrap();

	let turn = store.get_agent_work_item("personal".into()).await.unwrap().active_turn_id.unwrap();
	let next = GrokBinding { query: "One change".into(), previous: Some(id), ..initial };
	let pending =
		approve(&store, "personal".into(), thread.clone(), turn.clone(), &next).await.unwrap();

	assert!(read("personal", &thread).await.is_err());

	let send = |task| store.bind_grok_session(pending, task);

	assert!(send(GrokBinding { account: "other".into(), ..next.clone() }).await.is_err());
	assert!(send(GrokBinding { session_id: "other".into(), ..next.clone() }).await.is_err());

	let mut changed = next.clone();

	changed.selection.model = "grok-other".into();

	assert!(send(changed).await.is_err());
	assert!(send(next.clone()).await.is_ok());
	assert!(send(next.clone()).await.is_err());

	let conflict = GrokBinding { query: "A conflicting change".into(), ..next };

	assert!(approve(&store, "personal".into(), thread.clone(), turn, &conflict).await.is_err());
	assert!(read("personal", &thread).await.is_err());
}

#[tokio::test]
async fn an_approved_request_survives_the_next_message_before_acp_startup() {
	let (mut agent, _sent, _root) = tests::fixture().await;
	let store = agent.store.clone();

	store
		.create_assistant(AgentCoordinator::new_conversation_work("personal").unwrap())
		.await
		.unwrap();
	agent
		.enqueue_user_message("personal", "start", "Review the museum schedule with Grok.")
		.await
		.unwrap();
	agent.wake_pending().await.unwrap();

	let owner = store.get_agent_work_item("personal".into()).await.unwrap();
	let thread = owner.codex_thread_id.unwrap();
	let turn = owner.active_turn_id.unwrap();
	let review = binding(&"展馆开放时间".repeat(500), "private");
	let id =
		approve(&store, owner.id.clone(), thread.clone(), turn.clone(), &review).await.unwrap();

	assert!(
		approve(&store, owner.id.clone(), thread.clone(), turn.clone(), &review).await.is_err()
	);
	assert_eq!(store.pending_grok_searches().await.unwrap(), [(id, None)]);
	assert!(store.assistant_state().await.unwrap().awaiting_grok(Some(&thread)));

	tests::complete(&mut agent, "personal").await;

	agent.enqueue_user_message("personal", "second", "Translate cloakroom.").await.unwrap();
	agent.wake_pending().await.unwrap();

	tests::complete(&mut agent, "personal").await;

	assert!(store.bind_grok_session(id, binding("unapproved", "private")).await.is_err());
	assert!(
		store
			.finish_grok_search(id, Some(serde_json::json!({"summary":"too early"})))
			.await
			.is_err()
	);

	store.bind_grok_session(id, review.clone()).await.unwrap();

	assert!(store.bind_grok_session(id, review.clone()).await.is_err());
	assert!(
		store.finish_grok_search(id, Some(serde_json::json!({"summary":"ready"}))).await.unwrap()
	);

	let inbox = store.list_agent_wake_events("personal".into(), 10).await.unwrap();

	assert_eq!(inbox.len(), 1);

	let result: Value = serde_json::from_str(&inbox[0].payload).unwrap();

	assert_eq!(result["query"], review.query);
	assert_eq!(result["turnId"], turn);
}

#[tokio::test]
async fn recovery_before_session_start_reports_one_error_without_a_prompt() {
	let (mut agent, _sent, _root) = tests::fixture().await;
	let store = agent.store.clone();

	store
		.create_assistant(AgentCoordinator::new_conversation_work("personal").unwrap())
		.await
		.unwrap();
	agent.enqueue_user_message("personal", "start", "Review the schedule.").await.unwrap();
	agent.wake_pending().await.unwrap();

	let owner = store.get_agent_work_item("personal".into()).await.unwrap();
	let task = binding(QUERY, "not-opened");
	let id = approve(
		&store,
		owner.id,
		owner.codex_thread_id.unwrap(),
		owner.active_turn_id.unwrap(),
		&task,
	)
	.await
	.unwrap();

	tests::complete(&mut agent, "personal").await;

	agent.recover_grok_searches().await.unwrap();

	assert!(agent.managed_tools.background.join_next().await.unwrap().unwrap().unwrap());

	agent.recover_grok_searches().await.unwrap();

	assert!(agent.managed_tools.background.is_empty());
	assert!(store.bind_grok_session(id, task).await.is_err());

	let wake = store.list_agent_wake_events("personal".into(), 10).await.unwrap();

	assert_eq!(wake.len(), 1);
	assert_eq!(wake[0].event_kind, "grok_result");
	assert!(wake[0].payload.contains("before it was sent"));
}
