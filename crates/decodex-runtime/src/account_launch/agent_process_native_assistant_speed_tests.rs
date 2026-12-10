//! Exercise Assistant speed delegation through native tools and provider requests.
use std::{
	collections::VecDeque,
	env, fs,
	sync::{Arc, Mutex, atomic::AtomicUsize},
	time::Duration,
};

use serde_json::{Value, json};
use tokio::{net::TcpListener, time};

use super::{NativeSession, project_work, serve_fixture};
use crate::{
	account_launch::process::{APP_SERVER_ARGS, native_control_tests::attested_profile},
	agent::{AgentConfig, AgentCoordinator},
};
use decodex_codex::app_server_client::InitializeCapabilities;
use decodex_core::{
	DecodexRoot,
	assistant::{AssistantCommand, AssistantSpeedGrant, AssistantSpeedScope, AssistantSpeedTier},
};
use decodex_database::{EnqueueAgentEvent, SqliteStore};

#[tokio::test]
#[ignore = "requires DECODEX_TEST_CODEX_BINARY; signed native Assistant and loopback provider"]
async fn installed_assistant_speed_changes_only_eligible_future_turns() {
	time::timeout(Duration::from_secs(90), qualify()).await.expect("native Assistant deadline");
}

async fn qualify() {
	let binary = env::var_os("DECODEX_TEST_CODEX_BINARY").expect("explicit signed native binary");
	let home = tempfile::tempdir().expect("isolated Codex home");
	let listener = TcpListener::bind("127.0.0.1:0").await.expect("fixture provider");
	let address = listener.local_addr().unwrap();
	let bodies = Arc::new(Mutex::new(Vec::<Value>::new()));
	let scripted = Arc::new(Mutex::new(VecDeque::<Value>::new()));
	let output = scripted.clone();
	let backend = tokio::spawn(serve_fixture(
		listener,
		Arc::new(AtomicUsize::new(0)),
		None,
		Some(bodies.clone()),
		Some(json!({"input_tokens":1,"output_tokens":1,"total_tokens":2})),
		move |serial| {
			output.lock().unwrap().pop_front().unwrap_or_else(|| {
				json!({"type":"message","role":"assistant","id":format!("done-{serial}"),
					"content":[{"type":"output_text","text":"Done"}]})
			})
		},
	));
	fs::write(
		home.path().join("config.toml"),
		format!(
			r#"model = "gpt-5.6-sol"
model_provider = "fixture"
service_tier = "flex"
[features]
fast_mode = true
enable_request_compression = false
[model_providers.fixture]
name = "OpenAI"
base_url = "http://{address}"
wire_api = "responses"
requires_openai_auth = false
supports_websockets = false
"#
		),
	)
	.unwrap();
	let _profile = attested_profile(&binary, home.path());
	let mut session = NativeSession::with_arguments(
		&binary,
		home.path(),
		InitializeCapabilities::for_agent(),
		&APP_SERVER_ARGS,
	);
	let root = DecodexRoot::new(home.path().canonicalize().unwrap().join("data")).unwrap();
	let store = SqliteStore::open(&root.paths()).unwrap();
	let mut config =
		AgentConfig::new("gpt-5.6-sol".into(), "medium".into(), home.path().display().to_string());
	config.sandbox = "read-only".into();
	let mut agent = AgentCoordinator::new(store.clone(), session.client.clone(), config).unwrap();
	store
		.create_assistant(AgentCoordinator::new_conversation_work("assistant").unwrap())
		.await
		.unwrap();
	agent
		.manage_assistant(
			"assistant",
			"grant",
			AssistantCommand::ConfigureSpeedDelegation {
				grant: Some(AssistantSpeedGrant {
					scope: AssistantSpeedScope::All,
					maximum: AssistantSpeedTier::Fast,
				}),
			},
			true,
		)
		.await
		.unwrap();
	let revision = store.assistant_state().await.unwrap().speed_policy.unwrap().grant_revision;

	scripted.lock().unwrap().extend([
		json!({"type":"function_call","namespace":"mcp__decodex","name":"assistant_read",
			"call_id":"read-speed","arguments":"{}"}),
		json!({"type":"function_call","namespace":"mcp__decodex","name":"assistant_manage",
			"call_id":"set-speed","arguments":json!({"commandId":"fast",
				"command":{"operation":"set_managed_speed","grant_revision":revision,"tier":"fast"}
			}).to_string()}),
	]);
	agent.enqueue_user_message("assistant", "set-speed", "Use Fast for my Agents.").await.unwrap();
	let assistant = finish_pending(&mut agent, &mut session, &store, "assistant").await;
	let after_tool = bodies.lock().unwrap().clone();
	assert_eq!(after_tool.len(), 3, "read, change, then finish the same Assistant turn");
	assert!(after_tool.iter().all(|body| body["service_tier"] == "flex"));
	assert!(after_tool[1]["input"].to_string().contains(&revision));
	assert!(
		after_tool[2]["input"].to_string().contains("A manual speed selection takes precedence")
	);
	assert_eq!(
		store.assistant_state().await.unwrap().speed_policy.unwrap().tier,
		Some(AssistantSpeedTier::Fast)
	);

	let managed = finish_new(&mut agent, &mut session, &store, "managed", json!({})).await;
	assert_eq!(bodies.lock().unwrap().last().unwrap()["service_tier"], "priority");
	assert_native_flex(&session, &managed).await;

	let manual =
		finish_new(&mut agent, &mut session, &store, "manual", json!({"service_tier":"flex"}))
			.await;
	assert_eq!(bodies.lock().unwrap().last().unwrap()["service_tier"], "flex");
	assert_native_flex(&session, &manual).await;
	agent
		.manage_assistant(
			"assistant",
			"lock",
			AssistantCommand::SetManualSpeed { agent_id: "manual".into(), enabled: true },
			true,
		)
		.await
		.unwrap();
	agent
		.enqueue_user_message("manual", "locked", "Continue my manual conversation.")
		.await
		.unwrap();
	assert_eq!(finish_pending(&mut agent, &mut session, &store, "manual").await, manual);
	assert_eq!(bodies.lock().unwrap().last().unwrap()["service_tier"], "flex");

	agent
		.manage_assistant(
			"assistant",
			"revoke",
			AssistantCommand::ConfigureSpeedDelegation { grant: None },
			true,
		)
		.await
		.unwrap();
	agent
		.enqueue_user_message("managed", "revoked", "Continue my original conversation.")
		.await
		.unwrap();
	assert_eq!(finish_pending(&mut agent, &mut session, &store, "managed").await, managed);
	assert_eq!(bodies.lock().unwrap().last().unwrap()["service_tier"], "flex");
	assert_native_flex(&session, &managed).await;
	assert_native_flex(&session, &assistant).await;
	backend.abort();
}

async fn finish_new(
	agent: &mut AgentCoordinator,
	session: &mut NativeSession,
	store: &SqliteStore,
	id: &str,
	execution: Value,
) -> String {
	AgentCoordinator::create_conversation(
		store,
		id,
		EnqueueAgentEvent {
			source_event_id: json!(["user_message", id, "first"]).to_string(),
			work_item_id: id.into(),
			event_kind: "user_message".into(),
			payload: json!({"text":"Start this conversation.","source":"user","options":{
				"execution":execution,"attachments":[],"taskReferences":[]
			}})
			.to_string(),
		},
		None,
	)
	.await
	.unwrap();
	finish_pending(agent, session, store, id).await
}

async fn finish_pending(
	agent: &mut AgentCoordinator,
	session: &mut NativeSession,
	store: &SqliteStore,
	id: &str,
) -> String {
	agent.wake_pending().await.unwrap();
	let thread = store.get_agent_work_item(id.into()).await.unwrap().codex_thread_id.unwrap();
	project_work::finish(session, agent, &thread).await;
	thread
}

async fn assert_native_flex(session: &NativeSession, thread: &str) {
	let guard = session.client.thread_settings_guard(thread).unwrap();
	let native = session.client.thread_model_settings(thread, guard).await.unwrap().unwrap();
	assert_eq!(native.service_tier.as_deref(), Some("flex"));
}
