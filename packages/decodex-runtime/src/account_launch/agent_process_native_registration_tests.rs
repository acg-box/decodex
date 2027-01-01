//! Registered and locally created Agents use real native turns and the same Work authority.
use std::{
	collections::VecDeque,
	env, fs,
	path::Path,
	slice,
	sync::{Arc, Mutex},
	time::{Duration, SystemTime, UNIX_EPOCH},
};

use rusqlite::Connection;
use tempfile::TempDir;
use tokio::{process::Command, task::JoinHandle, time};

use crate::{
	account_launch::{
		agent_process::native_tests::{NativeSession, ServerEvent, Value, project_work},
		process::APP_SERVER_ARGS,
	},
	agent::{AgentConfig, AgentCoordinator},
	agent_model_settings::tests::OwnedReviewer,
	work_portfolio,
};
use decodex_codex::app_server_client::InitializeCapabilities;
use decodex_core::{
	DecodexRoot,
	work::{
		DecisionReply, Material, ResultSource, ThreadRegistration, WorkAssessment, WorkCommand,
		WorkResult, WorkState,
	},
};
use decodex_database::{AgentDisposition, EnqueueAgentEvent, SqliteStore};

type ModelOutput = Arc<Mutex<VecDeque<Value>>>;

type ModelRequests = Arc<Mutex<Vec<Value>>>;

const MCP: Option<&str> = Some("mcp__decodex");
const DOMAIN_RULE: &str = "Use the external archive as the source of historical facts.";

fn coordinator(store: &SqliteStore, session: &NativeSession, home: &Path) -> AgentCoordinator {
	let mut config =
		AgentConfig::new("gpt-5.6-sol".into(), "medium".into(), home.display().to_string());

	config.sandbox = "read-only".into();

	AgentCoordinator::new(store.clone(), session.client.clone(), config)
		.expect("create the registration coordinator")
}

fn create_call(id: &str, owner: &str, decision: i64, namespace: Option<&str>) -> Value {
	let command = serde_json::json!({"operation":"create","work":{
		"id":id,"owner_agent_id":owner,"title":id,"state":"open","user_hold":false,
		"requirements":{"id":format!("{id}-r1"),"goal":"Review the fixture",
			"criteria":"Return one finding","source":format!("event:{decision}")}
	}});

	work_call(id, command, namespace)
}

fn work_call(id: &str, command: Value, namespace: Option<&str>) -> Value {
	let args = serde_json::json!({"commandId":id,"command":command});
	let mut call = serde_json::json!({"type":"function_call","name":"work_manage","call_id":id,"arguments":args.to_string()});

	if let Some(namespace) = namespace {
		call["namespace"] = serde_json::json!(namespace);
	}

	call
}

fn read_work(actor: &str) -> Value {
	serde_json::json!({"type":"function_call","namespace":MCP,"name":"work_read","call_id":format!("read-{actor}"),"arguments":"{}"})
}

fn reopen(home: &Path) -> NativeSession {
	let binary = env::var_os("DECODEX_TEST_CODEX_BINARY").expect("explicit native test executable");

	NativeSession::with_arguments(
		&binary,
		home,
		InitializeCapabilities::for_agent(),
		&APP_SERVER_ARGS,
	)
}

fn assert_work_commands(db: &Connection, registered: &str) {
	let mut stmt = db
		.prepare("SELECT id,agent_id FROM work_commands ORDER BY id")
		.expect("prepare work command query");
	let commands = stmt
		.query_map([], |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?)))
		.expect("read work commands")
		.collect::<Result<Vec<_>, _>>()
		.expect("decode work command owners");

	assert_eq!(
		commands,
		vec![
			("created-work".into(), "created".into()),
			("registered-work".into(), registered.to_owned())
		]
	);
}

fn assert_mcp_call(items: &[Value], id: &str) {
	let call = items
		.iter()
		.find(|item| item["id"] == id)
		.unwrap_or_else(|| panic!("Missing tool call {id}: {items:?}"));

	assert_eq!(call["type"], "mcpToolCall");
	assert_eq!(call["tool"], "work_manage");
	assert_eq!(call["server"], "decodex");
}

fn assert_model_contract(
	requests: &ModelRequests,
	turn: &Value,
	actor: Option<&str>,
	external: bool,
) {
	let requests = requests.lock().expect("captured provider requests");
	let mut bodies = requests.iter().filter(|body| {
		body["client_metadata"]["x-codex-turn-metadata"]
			.as_str()
			.and_then(|metadata| serde_json::from_str::<Value>(metadata).ok())
			.is_some_and(|metadata| metadata["turn_id"] == turn["id"])
	});
	let first = bodies.next().expect("first native Responses request for this turn");
	let input = first["input"].to_string();

	assert_eq!(
		input.contains("decodex_agent_work"),
		actor.is_some() && !external,
		"adoption makes Work tools available without replacing the external conversation role"
	);

	let domain = if external {
		DOMAIN_RULE
	} else {
		"you are a persistent Agent with one current native conversation"
	};

	assert!(
		input.contains(domain)
			|| first["instructions"].as_str().is_some_and(|s| s.contains(domain)),
		"retained native developer instruction"
	);

	if let Some(actor) = actor {
		let call_id = format!("read-{actor}");
		let output = bodies
			.flat_map(|body| body["input"].as_array().expect("model input items"))
			.find(|item| item["type"] == "function_call_output" && item["call_id"] == call_id)
			.expect("real work_read reply delivered to the model");
		let contract = output["output"].to_string();

		for field in [
			"commandContract",
			"Example create arguments",
			"operation",
			"owner_agent_id",
			"criteria",
			"record_result",
			"complete",
			"agentId",
			actor,
		] {
			assert!(contract.contains(field), "Missing Work contract field {field} in {contract}");
		}
	}
}

// Read the actual MCP result sent to the provider. The confirmation must fit in the same
// native turn and must never be constructed from service state or a predetermined token.
fn review_output(v: &Value) -> Option<Value> {
	match v {
		Value::Object(obj) if obj.contains_key("reviewId") => Some(v.clone()),
		Value::Object(obj) => obj.values().find_map(review_output),
		Value::Array(items) => items.iter().find_map(review_output),
		Value::String(s) if s.trim_start().starts_with(['{', '[']) =>
			serde_json::from_str(s).ok().as_ref().and_then(review_output),
		_ => None,
	}
}

fn confirm_review(request: &Value, mut call: Value) -> Value {
	let output = request["input"]
		.as_array()
		.expect("native model input")
		.iter()
		.rev()
		.find(|i| i["type"] == "function_call_output" && i["call_id"] == "complete-review")
		.expect("delivery preview");
	let preview =
		review_output(&output["output"]).expect("the model must receive the actual review");

	assert_eq!(preview["recorded"], false);
	assert_eq!(preview["criteria"], "Return one finding");
	assert_eq!(
		preview["results"][0]["excerpt"],
		"The historical user turn is still readable from the registered conversation."
	);

	let arguments = call["arguments"].as_str().expect("native tool arguments");
	let mut arguments: Value = serde_json::from_str(arguments).expect("valid tool arguments");

	arguments["reviewId"] = preview["reviewId"].clone();
	call["arguments"] = Value::String(arguments.to_string());

	call
}

fn assert_coordination_guidance(first: &Value) {
	let instructions = first["input"].to_string();

	for marker in [
		"native plan",
		"delegation and approval choices",
		"one combined answer",
		"then write_drafts",
		"merge_drafts",
	] {
		assert!(instructions.contains(marker), "Missing first-turn guidance: {marker}");
	}
}

fn assert_ordinary_chat_request(requests: &ModelRequests) {
	let captured = requests.lock().expect("captured ordinary chat");
	let [first] = captured.as_slice() else { panic!("Expected one ordinary model request") };
	let payload = first.to_string();

	// The Lite fixture accepts native content attribution. Codex strips that field
	// for standard Responses. Do not suppress it for every model at launch.
	assert!(first["input"].as_array().expect("model input").iter().any(|item| {
		let metadata = &item["internal_chat_message_metadata_passthrough"];

		metadata["content_item_kinds"].is_array() && metadata["content_item_metadata"].is_array()
	}));

	// The fixture model supports native tool search. Work remains discoverable
	// without the full schema or the Assistant role in the first request.
	assert_coordination_guidance(first);

	for marker in [
		"decodex_agent_work",
		"decodex_agent_skills",
		"you are a persistent Agent with one current native conversation",
		"assistant_memory",
		"commandContract",
		"nativeContributionId",
		"update_plan",
	] {
		assert!(!payload.contains(marker), "Unexpected first-turn context {marker}");
	}
}

async fn native_turn(session: &NativeSession, thread: &str, turn: &str) -> Value {
	let history = session.client.thread_read_turn(thread, turn).await.expect("read native turn");

	history["thread"]["turns"]
		.as_array()
		.expect("native turn list")
		.iter()
		.find(|row| row["id"] == turn)
		.expect("retained native turn")
		.clone()
}

async fn setup() -> (TempDir, NativeSession, ModelOutput, ModelRequests, JoinHandle<()>) {
	let next = ModelOutput::default();
	let output = next.clone();
	let requests = ModelRequests::default();
	let observed = requests.clone();
	let (home, original, _, _, backend) =
		project_work::setup_with_requests(Some(requests.clone()), move |serial| {
			let call = output.lock().expect("scripted provider responses").pop_front();

			if let Some(next) = call.as_ref().filter(|c| c["call_id"] == "confirm-review") {
				let captured = observed.lock().expect("captured provider requests");

				return confirm_review(captured.last().expect("current request"), next.clone());
			}

			call.unwrap_or_else(|| {
				serde_json::json!({"type":"message","role":"assistant",
			"id":format!("answer-{serial}"),"content":[{"type":"output_text","text":"Fixture complete"}]})
			})
		})
		.await;

	(home, original, next, requests, backend)
}

async fn external_conversation(session: &mut NativeSession, home: &Path) -> (String, String) {
	let old = session
		.client
		.thread_start(serde_json::json!({
			"cwd":home,"model":"gpt-5.6-sol","approvalPolicy":"never","sandbox":"read-only",
			"developerInstructions":DOMAIN_RULE,"dynamicTools":[{"name":"work_manage","description":"Tool provided by the original client",
				"inputSchema":{"type":"object","properties":{}}}]
		}))
		.await
		.expect("start external conversation");
	let imported = old["thread"]["id"].as_str().expect("native thread ID");
	let response = session
		.client
		.turn_start(serde_json::json!({"threadId":imported,
			"input":[{"type":"text","text":"Historical user input"}]}))
		.await
		.expect("submit original user turn");
	let historical = response["turn"]["id"].as_str().expect("native turn ID");

	while let Some(event) = session.events.recv().await {
		if matches!(&event, ServerEvent::Notification { method, params }
				if method == "turn/completed" && params["turn"]["id"] == historical)
		{
			break;
		}
	}

	(imported.to_owned(), historical.to_owned())
}

async fn hold_busy_input(agent: &mut AgentCoordinator, store: &SqliteStore, actor: &str) -> i64 {
	agent
		.enqueue_user_message(actor, "busy", "Hold this input until I resend it")
		.await
		.expect("queue input for a busy conversation");
	agent.wake_pending().await.expect("check pending work");

	let held = store
		.read_agent_work_events(actor.to_owned(), 10)
		.await
		.expect("load held messages")
		.into_iter()
		.find(|event| event.event_kind == "user_message")
		.expect("held user message");

	assert_eq!(held.disposition, Some(AgentDisposition::UserDecision));
	assert!(held.delivered_turn_id.is_none());
	assert_eq!(
		store.list_agent_thread_in_use_events().await.expect("list thread conflicts").len(),
		1
	);

	held.id
}

async fn assert_thread_tools(session: &NativeSession, thread: &str, actor: &str) {
	let catalog = session
		.client
		.request(
			"mcpServerStatus/list",
			serde_json::json!({"threadId":thread,"serverName":"decodex","detail":"toolsAndAuthOnly"}),
		)
		.await
		.expect("list thread tools");
	let tools = catalog["data"][0]["tools"].as_object().expect("thread MCP tool catalog");

	assert!(tools.contains_key("work_manage"));

	for private in ["assistant_read", "assistant_manage", "assistant_memory"] {
		assert_eq!(
			tools.contains_key(private),
			actor == "created",
			"Personal Assistant tool {private}"
		);
	}
}

#[tokio::test]
#[ignore = "requires DECODEX_TEST_CODEX_BINARY; native thread registration and real Work authority"]
async fn registered_and_created_agents_create_work_after_cold_resume() {
	let (home, mut original, next, requests, backend) = setup().await;

	time::timeout(Duration::from_secs(90), async {
		let (thread_id, turn_id) = external_conversation(&mut original, home.path()).await;
		let (imported, historical) = (thread_id.as_str(), turn_id.as_str());
		let retained = native_turn(&original, imported, historical).await;
		let mut session = reopen(home.path());
		let root = DecodexRoot::new(home.path().canonicalize().unwrap().join("state")).unwrap();
		let store = SqliteStore::open(&root.paths()).unwrap();
		let mut agent = coordinator(&store, &session, home.path());
		let adopted =
			agent.register_native_thread(imported, ThreadRegistration::Promote {}).await.unwrap();

		assert_eq!(adopted.codex_thread_id.as_deref(), Some(imported));
		assert!(adopted.active_turn_id.is_none());
		assert!(store.read_agent_work_events(adopted.id.clone(), 10).await.unwrap().is_empty());

		let held_id = hold_busy_input(&mut agent, &store, &adopted.id).await;

		assert_eq!(native_turn(&original, imported, historical).await, retained);

		drop(original);

		store
			.create_assistant(AgentCoordinator::new_conversation_work("created").unwrap())
			.await
			.unwrap();
		agent
			.enqueue_user_message("created", "first-input", "Start this conversation")
			.await
			.unwrap();
		agent.wake_pending().await.unwrap();

		let created =
			store.get_agent_work_item("created".into()).await.unwrap().codex_thread_id.unwrap();

		project_work::finish(&mut session, &mut agent, &created).await;

		drop(agent);
		drop(session);
		drop(store);

		let mut session = reopen(home.path());
		let authority =
			OwnedReviewer::new(home.path(), &session.client, "fixture-host", "host-turn").await;
		let reopened = &authority.store;
		let mut agent = coordinator(reopened, &session, home.path());

		agent.bind_native_generation(authority.key.generation.clone());

		for (actor, thread, work) in [
			("created", created.as_str(), "created-work"),
			(adopted.id.as_str(), imported, "registered-work"),
		] {
			let decision = user_decision(&mut agent, reopened, actor, work).await;
			let foreign = format!("{work}-foreign");
			let mut calls = vec![
				create_call(work, actor, decision, MCP),
				create_call(&foreign, actor, decision, None),
			];

			if thread == imported {
				calls.push(create_call("wrong-owner", "created", decision, MCP));
			}

			next.lock().unwrap().extend([read_work(actor), Value::Array(calls)]);

			let history = deliver(&mut agent, &mut session, reopened, actor, thread).await;

			assert_model_contract(&requests, &history, Some(actor), thread == imported);
			assert_thread_tools(&session, thread, actor).await;
			assert_owned_work(
				&authority,
				&history,
				actor,
				thread,
				work,
				decision,
				(thread == imported).then_some(foreign),
			)
			.await;
		}

		let db = Connection::open(root.paths().product_database_file()).unwrap();

		assert_work_commands(&db, &adopted.id);

		assert_eq!(reopened.work_portfolio(None).await.unwrap().works.len(), 2);
		assert!(reopened.get_agent_inbox_event(held_id).await.unwrap().delivered_turn_id.is_none());
		assert_eq!(native_turn(&session, imported, historical).await, retained);

		let (result, assessment) = complete_registered_work(
			&mut agent,
			&mut session,
			reopened,
			&next,
			&adopted.id,
			imported,
		)
		.await;

		drop(db);
		drop(agent);
		drop(session);
		drop(authority);
		assert_restored_work(&root, &adopted.id, result, assessment).await;
	})
	.await
	.expect("bounded native registration and Work acceptance");

	backend.abort();
}

async fn assert_restored_work(
	root: &DecodexRoot,
	agent_id: &str,
	result: WorkResult,
	assessment: WorkAssessment,
) {
	let restored = SqliteStore::open(&root.paths()).expect("reopen the product database");
	let work =
		restored.work_portfolio(Some(result.work_id.clone())).await.expect("read completed work");

	assert_eq!(work.works.len(), 1);
	assert_eq!(work.works[0].state, WorkState::Completed);
	assert_eq!(work.works[0].owner_agent_id, agent_id);
	assert_eq!(work.works[0].assessment.as_ref(), Some(&assessment));
	assert_eq!(work.results, [result]);
}

async fn assert_owned_work(
	authority: &OwnedReviewer,
	history: &Value,
	actor: &str,
	thread: &str,
	work: &str,
	decision: i64,
	foreign: Option<String>,
) {
	let reopened = &authority.store;
	let items = history["items"].as_array().expect("native thread items");

	assert_mcp_call(items, work);

	if let Some(foreign) = foreign {
		let old =
			items.iter().find(|item| item["id"] == foreign).expect("original client tool call");

		assert_eq!(old["type"], "dynamicToolCall");
		assert_eq!(old["success"], false);

		assert_mcp_call(items, "wrong-owner");
	}

	assert!(
		reopened
			.agent_thread_is_owned(
				actor.into(),
				thread.into(),
				Some(authority.key.generation.as_str().into())
			)
			.await
			.expect("verify native thread ownership")
	);

	let result = reopened.work_portfolio(Some(work.into())).await.expect("load the work portfolio");

	assert_eq!(result.works.len(), 1, "Expected a Work from {actor} on {thread}");
	assert_eq!(result.works[0].owner_agent_id, actor);
	assert_eq!(result.works[0].requirements.source, format!("event:{decision}"));
}

async fn complete_registered_work(
	agent: &mut AgentCoordinator,
	session: &mut NativeSession,
	store: &SqliteStore,
	next: &ModelOutput,
	actor: &str,
	thread: &str,
) -> (WorkResult, WorkAssessment) {
	let finding = "The historical user turn is still readable from the registered conversation.";

	agent
		.enqueue_user_message(
			actor,
			"inspect-history",
			"Review the retained conversation and report one finding.",
		)
		.await
		.expect("queue history review");
	next.lock()
		.expect("scripted provider responses")
		.push_back(serde_json::json!({"type":"message","role":"assistant","id":"history-finding",
		"content":[{"type":"output_text","text":finding}]}));

	let history = deliver(agent, session, store, actor, thread).await;
	let item = history["items"]
		.as_array()
		.expect("history items")
		.iter()
		.find(|i| i["type"] == "agentMessage" && i["text"] == finding)
		.expect("retained assistant message");
	let result = WorkResult {
		id: "history-result".into(),
		work_id: "registered-work".into(),
		requirements_id: "registered-work-r1".into(),
		instruction_id: None,
		native_contribution_id: None,
		agent_id: actor.into(),
		summary: finding.into(),
		source: ResultSource::NativeItem {
			thread_id: thread.into(),
			turn_id: history["id"].as_str().expect("native turn ID").into(),
			item_id: item["id"].as_str().expect("retained message ID").into(),
		},
		limits: "Local fixture history only".into(),
	};
	let assessment = WorkAssessment {
		input_check_ids: vec![],
		requirements_id: result.requirements_id.clone(),
		result_ids: vec![result.id.clone()],
		summary: "The retained turn supplies the requested finding.".into(),
		limits: result.limits.clone(),
	};

	for (id, message, command) in [
		(
			"record-finding",
			"Record the finding with its original evidence.",
			WorkCommand::RecordResult { result: result.clone() },
		),
		(
			"complete-review",
			"Assess the recorded result and complete the review.",
			WorkCommand::Complete {
				work_id: result.work_id.clone(),
				expected_requirements: result.requirements_id.clone(),
				assessment: assessment.clone(),
			},
		),
	] {
		agent.enqueue_user_message(actor, id, message).await.expect("queue work command");

		let mut call =
			work_call(id, serde_json::to_value(command).expect("serialize work command"), MCP);

		next.lock().expect("scripted provider responses").push_back(call.clone());

		if id == "complete-review" {
			call["call_id"] = "confirm-review".into();

			next.lock().expect("scripted provider responses").push_back(call);
		}

		let turn = deliver(agent, session, store, actor, thread).await;
		let items = turn["items"].as_array().expect("work turn items");

		assert_mcp_call(items, id);

		if id == "complete-review" {
			assert_mcp_call(items, "confirm-review");
		}
	}

	(result, assessment)
}

async fn user_decision(
	agent: &mut AgentCoordinator,
	store: &SqliteStore,
	actor: &str,
	work: &str,
) -> i64 {
	agent
		.enqueue_user_message(actor, work, "Create a Work to review the fixture")
		.await
		.expect("queue user decision");

	store
		.list_undelivered_agent_events(10)
		.await
		.expect("list pending decisions")
		.into_iter()
		.find(|e| e.work_item_id == actor && e.event_kind == "user_message")
		.expect("pending decision for the actor")
		.id
}

async fn deliver(
	agent: &mut AgentCoordinator,
	session: &mut NativeSession,
	store: &SqliteStore,
	actor: &str,
	thread: &str,
) -> Value {
	agent.wake_pending().await.expect("dispatch pending work");

	let turn = store
		.get_agent_work_item(actor.into())
		.await
		.expect("load agent work item")
		.active_turn_id
		.expect("active turn after dispatch");

	project_work::finish(session, agent, thread).await;

	native_turn(session, thread, &turn).await
}

#[tokio::test]
#[ignore = "requires DECODEX_TEST_CODEX_BINARY; native Assistant scheduling and loopback provider"]
async fn installed_assistant_checks_for_local_changes_before_spending_a_turn() {
	const MINUTE: i64 = 60_000_000;

	let (home, mut session, next, requests, backend) = setup().await;

	time::timeout(Duration::from_secs(60), async {
		let root = DecodexRoot::new(home.path().canonicalize().expect("home").join("state"))
			.expect("test root");
		let store = SqliteStore::open(&root.paths()).expect("store");
		let mut agent = coordinator(&store, &session, home.path());
		let name = "research";

		store
			.create_assistant(AgentCoordinator::new_conversation_work(name).expect("Assistant"))
			.await
			.expect("create Assistant");
		agent
			.enqueue_user_message(
				name,
				"start",
				"Track attendance. Every minute, check the saved Work and update only if it changed.",
			)
			.await
			.expect("request change checks");

		let decision = store
			.list_undelivered_agent_events(10)
			.await
			.expect("events")
			.into_iter()
			.find(|e| e.event_kind == "user_message")
			.expect("decision");
		let due = i64::try_from(
			SystemTime::now().duration_since(UNIX_EPOCH).expect("Unix time").as_micros(),
		)
		.expect("time fits")
			+ MINUTE;
		let command = serde_json::json!({"commandId":"watch","command":{"operation":"schedule","wake":{
			"id":"attendance","watch_work_id":"forecast","authority_event_id":decision.id,
			"instruction":"Update the changed attendance forecast","due_at_micros":due,"interval_seconds":60
		}}});

		next.lock().expect("provider").extend([
			create_call("forecast", name, decision.id, MCP),
			serde_json::json!({"type":"function_call","name":"assistant_manage","namespace":MCP,
				"call_id":"watch","arguments":command.to_string()}),
		]);
		agent.wake_pending().await.expect("start");

		let current = || store.get_agent_work_item(name.into());
		let thread = current().await.expect("owner").codex_thread_id.expect("native thread");

		project_work::finish(&mut session, &mut agent, &thread).await;

		let state = store.assistant_state().await.expect("scheduled check");

		assert_eq!(state.wakes.len(), 1);
		assert_eq!(state.wakes[0].watch_work_id.as_deref(), Some("forecast"));

		let count = || requests.lock().expect("provider requests").len();
		let initial = count();

		for minute in 0..3 {
			agent.check_due_followups(due + minute * MINUTE).await.expect("check");

			assert!(current().await.expect("owner").active_turn_id.is_none());
		}

		assert_eq!(count(), initial, "quiet checks must not make a provider request");

		for id in ["morning", "evening"] {
			let material = Material {
				id: id.into(),
				work_id: "forecast".into(),
				title: "Gate count".into(),
				reference: format!("https://example.org/count/{id}"),
				sha256: None,
			};

			store
				.apply_work_command(
					name.into(),
					id.into(),
					WorkCommand::AddMaterial { material },
					true,
				)
				.await
				.expect("new counts");
		}

		agent.check_due_followups(due + 3 * MINUTE).await.expect("dispatch changed Work");

		let active = current().await.expect("owner");

		assert_eq!(active.codex_thread_id.as_ref(), Some(&thread));
		assert!(active.active_turn_id.is_some());

		project_work::finish(&mut session, &mut agent, &thread).await;

		assert_eq!(count(), initial + 1, "both changes need one native turn");

		let sent =
			requests.lock().expect("requests").last().expect("wake request")["input"].to_string();

		assert!(
			sent.contains("Update the changed attendance forecast") && sent.contains("watchWorkId")
		);

		agent.check_due_followups(due + 4 * MINUTE).await.expect("no replay");

		assert!(current().await.expect("owner").active_turn_id.is_none());
		assert_eq!(count(), initial + 1);
	})
	.await
	.expect("native schedule deadline");

	backend.abort();
}

#[tokio::test]
#[ignore = "requires DECODEX_TEST_CODEX_BINARY; isolated ordinary chat to Work transition"]
async fn ordinary_chat_can_start_work_on_the_same_native_thread() {
	let (home, mut session, next, requests, backend) = setup().await;
	let authority =
		OwnedReviewer::new(home.path(), &session.client, "fixture-host", "host-turn").await;
	let store = &authority.store;
	let mut agent = coordinator(store, &session, home.path());
	let actor = "ordinary";

	agent.bind_native_generation(authority.key.generation.clone());

	AgentCoordinator::create_conversation(
		store,
		actor,
		EnqueueAgentEvent {
			source_event_id: "train-times".into(),
			work_item_id: actor.into(),
			event_kind: "user_message".into(),
			payload:
				serde_json::json!({"source":"user","text":"How can I compare train schedules?"})
					.to_string(),
		},
		None,
	)
	.await
	.unwrap();

	agent.wake_pending().await.unwrap();

	let thread = store.get_agent_work_item(actor.into()).await.unwrap().codex_thread_id.unwrap();

	project_work::finish(&mut session, &mut agent, &thread).await;

	assert!(store.work_portfolio(None).await.unwrap().works.is_empty());

	assert_thread_tools(&session, &thread, actor).await;
	assert_ordinary_chat_request(&requests);

	let work = "compare-trains";
	let decision = user_decision(&mut agent, store, actor, work).await;

	next.lock().unwrap().extend([
		serde_json::json!({
			"type":"tool_search_call", "call_id":"find-work", "execution":"client",
			"arguments":{"query":"work_read work_manage","limit":5}
		}),
		read_work(actor),
		create_call(work, actor, decision, MCP),
	]);

	let history = deliver(&mut agent, &mut session, store, actor, &thread).await;

	assert_owned_work(&authority, &history, actor, &thread, work, decision, None).await;

	// The answer goes to the original native thread as task evidence. It must
	// not enter an unrelated chat, or be submitted as a fresh user message.
	let question = "Do we need a direct train?";
	let answer = "Allow one transfer at Coimbra.";
	let revision = format!("{work}-r1");

	store
		.apply_work_command(
			actor.into(),
			"ask-trains".into(),
			WorkCommand::AskDecision {
				id: "transfer".into(),
				work_id: work.into(),
				expected_requirements: revision.clone(),
				question: question.into(),
			},
			false,
		)
		.await
		.unwrap();

	let start = WorkCommand::Start {
		work_id: work.into(),
		expected_requirements: revision,
		reply: Some(DecisionReply { id: "transfer".into(), answer: answer.into() }),
	};

	assert!(work_portfolio::starts_work(&start));
	assert!(!work_portfolio::local(&start));

	let before = requests.lock().unwrap().len();

	work_portfolio::save(store, actor, "continue-trains".into(), start).await.unwrap();

	let resumed = deliver(&mut agent, &mut session, store, actor, &thread).await;

	assert_ne!(history["id"], resumed["id"]);
	assert!(
		!resumed["items"]
			.as_array()
			.unwrap()
			.iter()
			.any(|i| i["type"] == "userMessage" && i.to_string().contains(answer))
	);
	assert!(
		requests.lock().unwrap()[before..].iter().any(|r| {
			let input = r["input"].to_string();

			input.contains(question) && input.contains(answer) && input.contains(work)
		}),
		"The native request must contain the exact question and answer."
	);

	backend.abort();

	let captured = requests.lock().unwrap();
	let tools = captured
		.iter()
		.flat_map(|request| request["input"].as_array().unwrap())
		.find(|item| item["type"] == "tool_search_output" && item["call_id"] == "find-work")
		.expect("Codex returned the matching tools")["tools"]
		.to_string();

	assert!(tools.contains("work_manage") && tools.contains("work_read"));
}

#[tokio::test]
#[ignore = "requires DECODEX_TEST_CODEX_BINARY; native managed thread adoption"]
async fn loaded_managed_thread_keeps_its_original_agent() {
	let (home, mut original, next, requests, backend) = setup().await;

	time::timeout(Duration::from_secs(90), async {
		let (thread, _) = external_conversation(&mut original, home.path()).await;

		drop(original);

		let mut session = reopen(home.path());
		let authority =
			OwnedReviewer::new(home.path(), &session.client, "fixture-host", "host-turn").await;
		let store = &authority.store;
		let mut agent = coordinator(store, &session, home.path());

		agent.bind_native_generation(authority.key.generation.clone());

		let owner = store
			.register_native_thread(
				"manager".into(),
				"Manager".into(),
				ThreadRegistration::Promote {},
			)
			.await
			.unwrap();
		let ordinary = agent
			.register_native_thread(
				&thread,
				ThreadRegistration::Assign { agent_id: owner.id.clone() },
			)
			.await
			.unwrap();
		let actor = &ordinary.id;
		let decision = user_decision(&mut agent, store, actor, "ordinary").await;

		next.lock().unwrap().push_back(create_call("before-promotion", actor, decision, MCP));

		let ordinary_turn = deliver(&mut agent, &mut session, store, actor, &thread).await;

		assert_model_contract(&requests, &ordinary_turn, None, true);

		assert!(store.work_portfolio(None).await.unwrap().works.is_empty());
		assert!(
			agent.register_native_thread(&thread, ThreadRegistration::Promote {}).await.is_err()
		);
		assert_eq!(store.managed_conversation_ids(owner.id).await.unwrap(), slice::from_ref(actor));
	})
	.await
	.expect("bounded native adoption");

	backend.abort();
}

#[tokio::test]
#[ignore = "requires the pinned Codex CLI and its Code Mode helper"]
async fn promoted_exec_discovers_and_uses_work_in_code_mode() {
	let (home, original, next, requests, backend) = setup().await;

	drop(original);

	let config = home.path().join("config.toml");
	let contents =
		fs::read_to_string(&config).unwrap().replace("[features]", "[features]\ncode_mode=true");

	fs::write(config, contents).unwrap();

	time::timeout(Duration::from_secs(60), async {
		let output = Command::new(env::var_os("DECODEX_TEST_CODEX_BINARY").unwrap())
			.args([
				"exec",
				"--json",
				"--skip-git-repo-check",
				"--sandbox",
				"read-only",
				"--model",
				"gpt-6.2-sol",
				"Record historical fixture input",
			])
			.env_clear()
			.env("HOME", home.path())
			.env("CODEX_HOME", home.path())
			.env("PATH", "/usr/bin:/bin:/usr/sbin:/sbin")
			.current_dir(home.path())
			.kill_on_drop(true)
			.output()
			.await
			.unwrap();

		assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));

		let thread = String::from_utf8(output.stdout)
			.unwrap()
			.lines()
			.filter_map(|line| serde_json::from_str::<Value>(line).ok())
			.find_map(|event| event["thread_id"].as_str().map(str::to_owned))
			.expect("exec thread");
		let mut session = reopen(home.path());
		let authority =
			OwnedReviewer::new(home.path(), &session.client, "fixture-host", "host-turn").await;
		let mut agent = coordinator(&authority.store, &session, home.path());

		agent.bind_native_generation(authority.key.generation.clone());

		let adopted =
			agent.register_native_thread(&thread, ThreadRegistration::Promote {}).await.unwrap();
		// Opening chat history can trigger a prompt suggestion before the first user input.
		let history = session.client.thread_history_page(&thread, None, 2).await.unwrap();

		assert_eq!(history["thread"]["id"], thread);

		agent.prepare_sample_source(&thread).await.unwrap();

		let decision = user_decision(&mut agent, &authority.store, &adopted.id, "exec-work").await;
		let args = create_call("exec-work", &adopted.id, decision, MCP);
		let args = args["arguments"].as_str().unwrap();
		let input = format!(
			concat!(
				"text(ALL_TOOLS.filter(t => t.name.includes('mcp__decodex__')).map(t => t.name));",
				"text(await tools.mcp__decodex__work_read({{}}));",
				"text(await tools.mcp__decodex__work_manage({}));"
			),
			args
		);

		next.lock().unwrap().push_back(serde_json::json!({
			"type": "custom_tool_call", "name": "exec", "call_id": "exec-tools", "input": input,
		}));

		let history =
			deliver(&mut agent, &mut session, &authority.store, &adopted.id, &thread).await;
		let output = requests
			.lock()
			.unwrap()
			.iter()
			.flat_map(|body| body["input"].as_array().unwrap())
			.find(|item| {
				item["type"] == "custom_tool_call_output" && item["call_id"] == "exec-tools"
			})
			.expect("Code Mode output")
			.to_string();

		for field in ["mcp__decodex__work_read", "mcp__decodex__work_manage", "commandContract"] {
			assert!(output.contains(field), "Code Mode did not return {field}: {output}");
		}

		let work = authority.store.work_portfolio(Some("exec-work".into())).await.unwrap();

		assert_eq!(work.works.len(), 1, "{history}");
	})
	.await
	.expect("managed Code Mode acceptance");

	backend.abort();
}
