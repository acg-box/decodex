//! A native call can mutate Work only during its matching Agent turn and process generation.
use std::time::Duration;

use futures_util::FutureExt as _;
use rmcp::{
	ServerHandler as _,
	model::{CallToolRequestParams, CallToolResponse, RequestId},
	service::{self, RequestContext},
};
use rusqlite::Connection;
use serde_json::Value;
use tokio::{
	io,
	sync::{mpsc, oneshot, oneshot::Receiver},
	time::{self, Instant},
};

use crate::{
	agent::{
		AgentConfig, AgentCoordinator, AppServerClient,
		managed_tools::{
			Call, DRAFT_WAIT, DraftBatch, ManagedTools, NativeCall, ToolOutput, ToolResponse,
		},
		tests,
	},
	agent_model_settings::tests::OwnedReviewer,
};
use decodex_core::{
	DecodexRoot, ProcessBootIdentity, ProcessDeathEvidence, ProcessDeathEvidenceId,
	ProcessDeathEvidenceKind, work::ThreadRegistration,
};
use decodex_database::ProcessGenerationMutationOutcome;

const THREAD: &str = "registered-thread";
const CURRENT_TURN: &str = "current-turn";

fn queued_call(
	agent: &mut AgentCoordinator,
	decision: i64,
	id: &str,
	observed_turn: &str,
	presented_thread: &str,
) -> (Call, Receiver<ToolResponse>) {
	let arguments = serde_json::json!({"commandId":id,"command":{"operation":"create","work":{
		"id":id,"owner_agent_id":THREAD,"title":id,"state":"open","user_hold":false,
		"requirements":{"id":format!("{id}-r1"),"goal":"Review the fixture","criteria":"Record one finding","source":format!("event:{decision}")}
	}}});

	agent.managed_tools.observe("item/started",&serde_json::json!({"threadId":THREAD,"turnId":observed_turn,
        "item":{"id":id,"type":"mcpToolCall","server":"decodex","tool":"work_manage","arguments":arguments}}));

	let (admit, admitted) = oneshot::channel();

	(
		Call {
			key: (presented_thread.into(), id.into()),
			native: NativeCall {
				claimed: false,
				turn: observed_turn.into(),
				tool: "work_manage".into(),
				arguments,
			},
			admit,
		},
		admitted,
	)
}

#[test]
fn writer_progress_reports_the_first_finished_assignment_in_place() {
	let titles = ["East".to_owned(), "West".to_owned()];
	let rows = [
		serde_json::json!({"state":"pending"}),
		serde_json::json!({"state":"ready","resultId":"private-id"}),
	];

	assert_eq!(super::writer_progress(&titles, &rows), "East writing, West ready");
}

#[tokio::test]
async fn an_ended_tool_or_cancelled_mcp_request_stops_its_own_native_search() {
	let (mut agent, _sent, _directory) = tests::fixture_with_history(serde_json::json!({})).await;
	let manager = agent.start_agent("lead", "Review a museum exhibit").await.unwrap();
	let thread = manager.codex_thread_id.unwrap();
	let turn = manager.active_turn_id.unwrap();
	let (wire, incoming) = mpsc::channel(8);
	let (outgoing, mut sent) = mpsc::channel(8);
	let (client, _events) = AppServerClient::from_framed(1, incoming, outgoing).unwrap();

	agent.client = client;

	let catalog = agent.managed_tools.catalog.clone();
	let (server, _peer) = io::duplex(4_096);
	let service = service::serve_directly(catalog.clone(), server, None);

	for id in ["stop-mcp", "stop-turn"] {
		let arguments = serde_json::json!({"searchTerm":"exhibit"});

		agent.managed_tools.observe("item/started",&serde_json::json!({"threadId":thread,"turnId":turn,
			"item":{"id":id,"type":"mcpToolCall","server":"decodex","tool":"agent_read_work","arguments":arguments}}));

		let mut ctx = RequestContext::new(RequestId::Number(3), service.peer().clone());

		ctx.meta.insert("threadId".into(), serde_json::json!(thread));
		ctx.meta.insert("callId".into(), serde_json::json!(id));

		let stop = ctx.ct.clone();
		let req = CallToolRequestParams::new("agent_read_work")
			.with_arguments(arguments.as_object().unwrap().clone());
		let service_call = catalog.call_tool(req, ctx);
		let execution = async {
			let call = agent.managed_tools.rx.recv().await.unwrap();

			agent.finish_managed_tool(call).await;

			let list = sent.recv().await.unwrap();

			assert_eq!(list["method"], "thread/list");

			wire.send(Ok(
				serde_json::json!({"id":list["id"],"result":{"data":[{"id":thread,"historyMode":"legacy"}]}}),
			))
			.await
			.unwrap();

			let stream = sent.recv().await.unwrap();

			assert_eq!(stream["method"], "thread/search/stream");

			if id == "stop-mcp" {
				stop.cancel();
			} else {
				agent.managed_tools.observe(
					"turn/completed",
					&serde_json::json!({"threadId":thread,"turn":{"id":turn}}),
				);
			}

			let cancel = sent.recv().await.unwrap();

			assert_eq!(cancel["method"], "thread/search/stream/cancel");
			assert_eq!(cancel["params"]["requestId"], stream["id"]);

			wire.send(Ok(serde_json::json!({"id":cancel["id"],"result":{}}))).await.unwrap();
			wire.send(Ok(
				serde_json::json!({"id":stream["id"],"error":{"code":-32_600,"message":"cancelled"}}),
			))
			.await
			.unwrap();
		};
		let (response, ()) =
			time::timeout(Duration::from_secs(3), async { tokio::join!(service_call, execution) })
				.await
				.unwrap();
		let CallToolResponse::Complete(result) = response.unwrap() else {
			panic!("expected a completed tool call")
		};

		assert_eq!(result.is_error, Some(true));
	}

	service.cancel().await.unwrap();
}

async fn call(
	agent: &mut AgentCoordinator,
	decision: i64,
	id: &str,
	observed_turn: &str,
	presented_thread: &str,
) -> Result<Value, String> {
	let (call, admitted) = queued_call(agent, decision, id, observed_turn, presented_thread);

	agent.finish_managed_tool(call).await;

	match admitted.await.unwrap().await.unwrap()? {
		ToolOutput::Complete(value) => Ok(value),
		_ => panic!("unexpected deferred response"),
	}
}

#[tokio::test]
async fn work_mutations_require_the_observed_thread_current_turn_and_ready_generation() {
	let home = tempfile::tempdir().unwrap();
	let (transport, _server) = io::duplex(1_024);
	let (reader, writer) = io::split(transport);
	let (client, _events) = AppServerClient::from_io(reader, writer);
	let host = OwnedReviewer::new(home.path(), &client, "host-thread", "host-turn").await;
	let store = &host.store;
	let generation = &host.key.generation;

	store
		.register_native_thread(THREAD.into(), "Registered".into(), ThreadRegistration::Promote {})
		.await
		.unwrap();

	assert!(
		store
			.attach_independent_agent_process(
				THREAD.into(),
				THREAD.into(),
				generation.as_str().into()
			)
			.await
			.unwrap()
	);

	let config =
		AgentConfig::new("fixture".into(), "medium".into(), home.path().display().to_string());
	let mut agent = AgentCoordinator::new(store.clone(), client, config).unwrap();

	agent.bind_native_generation(generation.clone());
	store.begin_agent_dispatch(THREAD.into()).await.unwrap();
	store.acknowledge_agent_dispatch(THREAD.into(), "previous-turn".into()).await.unwrap();
	store.complete_agent_turn(THREAD.into(), "previous-turn".into()).await.unwrap();
	agent
		.enqueue_user_message(THREAD, "decision", "Create a Work to review the fixture")
		.await
		.unwrap();

	let decision = store
		.list_undelivered_agent_events(10)
		.await
		.unwrap()
		.into_iter()
		.find(|e| e.work_item_id == THREAD)
		.unwrap()
		.id;

	store.begin_agent_dispatch_with_events(THREAD.into(), vec![decision]).await.unwrap();
	store.acknowledge_agent_dispatch(THREAD.into(), CURRENT_TURN.into()).await.unwrap();

	let (cancelled, admission) =
		queued_call(&mut agent, decision, "cancelled", CURRENT_TURN, THREAD);

	drop(admission);

	agent.finish_managed_tool(cancelled).await;

	assert!(store.work_portfolio(None).await.unwrap().works.is_empty());

	let foreign =
		call(&mut agent, decision, "foreign", CURRENT_TURN, "host-thread").await.unwrap_err();

	assert!(foreign.contains("Native call has ended"), "{foreign}");

	let stale = call(&mut agent, decision, "stale", "previous-turn", THREAD).await.unwrap_err();

	assert!(stale.contains("current Agent turn"), "{stale}");
	assert!(store.work_portfolio(None).await.unwrap().works.is_empty());

	let accepted = call(&mut agent, decision, "authorized", CURRENT_TURN, THREAD).await.unwrap();

	assert_eq!(accepted["recorded"], true);

	let evidence = ProcessDeathEvidence::new(
		ProcessDeathEvidenceId::new("60000000-0000-4000-8000-000000000001").unwrap(),
		generation.clone(),
		ProcessDeathEvidenceKind::PriorBootEnded,
		ProcessBootIdentity::new("subsequent-boot").unwrap(),
		None,
		"a".repeat(64),
	)
	.unwrap();
	let retired = store.record_process_generation_death(3, &evidence).await.unwrap();

	assert!(matches!(retired, ProcessGenerationMutationOutcome::Applied(_)), "{retired:?}");

	let retired = call(&mut agent, decision, "retired", CURRENT_TURN, THREAD).await.unwrap_err();

	assert!(retired.contains("process has changed"), "{retired}");

	let works = store.work_portfolio(None).await.unwrap().works;

	assert_eq!(works.len(), 1);
	assert_eq!(works[0].id, "authorized");

	let root = DecodexRoot::new(home.path().canonicalize().unwrap().join("state")).unwrap();
	let db = Connection::open(root.paths().product_database_file()).unwrap();
	let receipts: (i64, String) = db
		.query_row("SELECT count(*), min(id) FROM work_commands", [], |row| {
			Ok((row.get(0)?, row.get(1)?))
		})
		.unwrap();

	assert_eq!(receipts, (1, "authorized".into()));
}

#[tokio::test(start_paused = true)]
async fn slow_writers_finish_in_place_or_hand_off_the_same_receipt_to_work_read() {
	let (transport, _server) = io::duplex(1_024);
	let (reader, writer) = io::split(transport);
	let (client, _events) = AppServerClient::from_io(reader, writer);
	let tools = ManagedTools::default();
	let (server, _peer) = io::duplex(4_096);
	let service = service::serve_directly(tools.catalog.clone(), server, None);
	let ctx = RequestContext::new(RequestId::Number(3), service.peer().clone());
	let key = (THREAD.into(), "files".into());
	let (west, first) = oneshot::channel();
	let (east, second) = oneshot::channel();
	let first = first.shared();
	let batch = DraftBatch {
		work: "guide".into(),
		replies: vec![first.clone(), second.shared()],
		titles: vec!["West".into(), "East".into()],
		client: client.clone(),
		turn: CURRENT_TURN.into(),
	};
	let deadline = Instant::now() + DRAFT_WAIT;
	let initial = super::collect_drafts(&ctx, &key, batch, deadline);

	tokio::pin!(initial);

	assert!(futures_util::poll!(&mut initial).is_pending());

	time::advance(Duration::from_secs(45)).await;

	assert!(futures_util::poll!(&mut initial).is_pending());

	east.send(serde_json::json!({"state":"ready","resultId":"east"})).unwrap();

	assert!(futures_util::poll!(&mut initial).is_pending());

	let receipt = initial.await;

	assert_eq!(receipt["drafts"][1]["resultId"], "east");
	assert_eq!(receipt["drafts"][0]["state"], "pending");
	assert_eq!(receipt["work_read"], serde_json::json!({"workId":"guide","waitForDrafts":true}));

	let batch = DraftBatch {
		work: "guide".into(),
		replies: vec![first],
		titles: vec!["West".into()],
		client,
		turn: CURRENT_TURN.into(),
	};
	let resumed = super::collect_drafts(&ctx, &key, batch, Instant::now() + DRAFT_WAIT);

	tokio::pin!(resumed);

	assert!(futures_util::poll!(&mut resumed).is_pending());

	west.send(serde_json::json!({"state":"ready","resultId":"west"})).unwrap();

	let final_receipt = resumed.await;

	assert_eq!(final_receipt["drafts"][0]["resultId"], "west");
	assert!(final_receipt.get("next").is_none());

	service.cancel().await.unwrap();
}
