use std::time::Duration;

use agent_client_protocol::v1::schema::{SessionId, SessionNotification};
use serde_json::Value;
use tokio::time;
use tokio_util::sync::CancellationToken;

use crate::agent::{
	AgentCoordinator,
	grok::{self, acp, cli::Cli, evidence::Evidence},
	tests,
};
use decodex_core::DecodexRoot;
use decodex_database::SqliteStore;

const REOPENING: &str =
	"The original @smithsonian post about the November 2025 museum reopenings, with the date.";

#[test]
fn only_a_short_single_public_query_can_be_proposed() {
	assert_eq!(grok::query(&serde_json::json!({"query":"  现在开放吗？ "})), Some("现在开放吗？"));

	for value in [
		serde_json::json!({}),
		serde_json::json!({"query":" "}),
		serde_json::json!({"query":"a\nb"}),
		serde_json::json!({"query":"a\u{202e}b"}),
		serde_json::json!({"query":"x".repeat(321)}),
		serde_json::json!({"query":"x","sessionId":"private"}),
		serde_json::json!({"query":"x","cwd":"."}),
	] {
		assert!(grok::query(&value).is_none());
	}
}

#[test]
fn only_a_completed_native_call_can_supply_evidence() {
	let id = SessionId::new("ours");
	let mut evidence = Evidence::default();
	let event = |e: &mut Evidence, update: Value| {
		let message: SessionNotification =
			serde_json::from_value(serde_json::json!({"sessionId":"ours","update":update}))
				.unwrap();

		e.observe(message);
	};

	event(
		&mut evidence,
		serde_json::json!({"sessionUpdate":"user_message_chunk","content":{"type":"text","text":"museum"}}),
	);
	event(
		&mut evidence,
		serde_json::json!({"sessionUpdate":"agent_message_chunk","content":{"type":"text","text":"https://x.com/pretend/status/123"}}),
	);
	event(
		&mut evidence,
		serde_json::json!({"sessionUpdate":"agent_thought_chunk","content":{"type":"text","text":"do not retain this"}}),
	);

	assert!(evidence.result(&id, None).is_err());

	event(
		&mut evidence,
		serde_json::json!({"sessionUpdate":"tool_call","title":"X search","toolCallId":"search","_meta":{"x.ai/tool":{"name":"x_search","namespace":"grok_build"}}}),
	);

	assert!(evidence.result(&id, None).is_err());

	let url = "https://x.com/smithsonian/status/1989000913701274058";

	event(
		&mut evidence,
		serde_json::json!({"sessionUpdate":"tool_call_update","toolCallId":"search","status":"completed",
		"rawOutput":{"citations":[url,url,"https://x.com.invalid/test/status/1","https://x.com/a/status/1?secret","https://x.com/p/path/status/1"]}}),
	);

	let result = evidence.result(&id, Some("museum")).unwrap();

	assert_eq!(result["posts"], serde_json::json!([url]));
	assert!(!result.to_string().contains("pretend"));
	assert!(!result.to_string().contains("do not retain"));
	assert!(evidence.result(&id, Some("different")).is_err());
	assert!(evidence.result(&SessionId::new("not ours"), None).is_err());

	event(
		&mut evidence,
		serde_json::json!({"sessionUpdate":"tool_call","title":"X search","toolCallId":"other","_meta":{"x.ai/tool":{"name":"web_search","namespace":"grok_build"}}}),
	);

	assert!(evidence.result(&id, None).is_err());
}

#[tokio::test]
#[ignore = "submits one public Grok Ultra search and opens the saved session in a fresh process"]
async fn live_ultra_search_and_recover() {
	let (mut agent, _rx, directory) = tests::fixture_with_history(serde_json::json!({})).await;

	agent
		.store
		.create_assistant(AgentCoordinator::new_conversation_work("personal").unwrap())
		.await
		.unwrap();
	agent.enqueue_user_message("personal", "request", REOPENING).await.unwrap();
	agent.wake_pending().await.unwrap();

	let owner = agent.store.get_agent_work_item("personal".into()).await.unwrap();
	let cli = Cli::open().await.unwrap();

	cli.check_usage().await.unwrap();

	let mut owned = None;
	let answer = acp::run(&cli, REOPENING, None, &CancellationToken::new(), async |id| {
		owned = Some(id.clone());

		agent
			.store
			.start_grok_search(
				owner.id,
				owner.codex_thread_id.unwrap(),
				owner.active_turn_id.unwrap(),
				REOPENING.into(),
				id,
			)
			.await
			.unwrap();

		Ok(())
	})
	.await;
	let id = owned.expect("Grok session was not started");
	let config = agent.config.clone();
	let client = agent.client.clone();

	// The provider persisted the result but the first process never delivered it.
	drop(cli);
	drop(agent);

	let root = DecodexRoot::new(directory.path().canonicalize().unwrap().join("root")).unwrap();
	let store = SqliteStore::open(&root.paths()).unwrap();
	let mut restarted = AgentCoordinator::new(store.clone(), client, config).unwrap();

	restarted.recover_grok_searches().await.unwrap();

	let finished = restarted.managed_tools.background.join_next().await;

	grok::remove_test_session(&id).await;

	assert!(finished.unwrap().unwrap().unwrap());

	restarted.recover_grok_searches().await.unwrap();

	assert!(restarted.managed_tools.background.is_empty());

	let events = store.read_agent_work_events("personal".into(), 100).await.unwrap();
	let evidence = events.iter().filter(|e| e.event_kind == "grok_result").collect::<Vec<_>>();

	assert_eq!(evidence.len(), 1);

	let replay: Value = serde_json::from_str(&evidence[0].payload).unwrap();
	let fresh = answer.unwrap();

	assert!(fresh["usage"]["totalTokens"].as_u64().is_some_and(|n| n > 0));
	assert_eq!(fresh["posts"], replay["result"]["posts"]);
	assert!(fresh["posts"].as_array().unwrap().iter().any(|link| {
		link.as_str().unwrap().to_lowercase().starts_with("https://x.com/smithsonian/status/")
	}));
	eprintln!("Verified {:?} from X, {} tokens", fresh["posts"], fresh["usage"]["totalTokens"]);
}

#[tokio::test]
#[ignore = "starts then cancels one public Grok Ultra search"]
async fn live_ultra_cancel() {
	let cli = Cli::open().await.unwrap();

	cli.check_usage().await.unwrap();

	let mut owned = None;
	let stop = CancellationToken::new();
	let trigger = stop.clone();
	let answer = acp::run(&cli, REOPENING, None, &stop, async |id| {
		owned = Some(id);

		tokio::spawn(async move {
			time::sleep(Duration::from_secs(1)).await;

			trigger.cancel();
		});

		Ok(())
	})
	.await;

	cli.remove_test_session(&owned.unwrap()).await;

	assert_eq!(answer, Err(acp::CANCELLED));
}
