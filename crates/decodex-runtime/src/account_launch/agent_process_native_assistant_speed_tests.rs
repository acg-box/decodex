//! Exercise Assistant speed delegation through native tools and provider requests.
use std::{
	collections::VecDeque,
	env, fs,
	path::Path,
	sync::{Arc, Mutex, atomic::AtomicUsize},
	time::Duration,
};

use serde_json::Value;
use tokio::{net::TcpListener, task::JoinHandle, time};

use crate::{
	account_launch::{
		agent_process::native_tests::{self, NativeSession, project_work},
		process::{APP_SERVER_ARGS, native_control_tests},
	},
	agent::{AgentConfig, AgentCoordinator},
};
use decodex_codex::app_server_client::InitializeCapabilities;
use decodex_core::{
	DecodexRoot,
	assistant::{AssistantCommand, AssistantSpeedGrant, AssistantSpeedScope, AssistantSpeedTier},
};
use decodex_database::{EnqueueAgentEvent, SqliteStore};

fn assert_last_tier(bodies: &Mutex<Vec<Value>>, expected: &str) {
	let requests = bodies.lock().expect("captured provider requests");

	assert_eq!(requests.last().expect("provider request")["service_tier"], expected);
}

#[tokio::test]
#[ignore = "requires DECODEX_TEST_CODEX_BINARY; signed native Assistant and loopback provider"]
async fn installed_assistant_speed_changes_only_eligible_future_turns() {
	time::timeout(Duration::from_secs(90), qualify()).await.expect("native Assistant deadline");
}

async fn start_provider(
	home: &Path,
	bodies: Arc<Mutex<Vec<Value>>>,
	output: Arc<Mutex<VecDeque<Value>>>,
) -> JoinHandle<()> {
	let listener = TcpListener::bind("127.0.0.1:0").await.expect("fixture provider");
	let address = listener.local_addr().expect("fixture provider address");
	let backend = tokio::spawn(native_tests::serve_fixture(
		listener,
		Arc::new(AtomicUsize::new(0)),
		None,
		Some(bodies),
		Some(serde_json::json!({"input_tokens":1,"output_tokens":1,"total_tokens":2})),
		move |serial| {
			output.lock().expect("scripted provider responses").pop_front().unwrap_or_else(|| {
				serde_json::json!({"type":"message","role":"assistant","id":format!("done-{serial}"),
					"content":[{"type":"output_text","text":"Done"}]})
			})
		},
	));

	fs::write(
		home.join("config.toml"),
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
	.expect("write provider configuration");

	backend
}

async fn grant_fast_mode(store: &SqliteStore, agent: &mut AgentCoordinator) -> String {
	store
		.create_assistant(
			AgentCoordinator::new_conversation_work("assistant")
				.expect("build Assistant work item"),
		)
		.await
		.expect("create Assistant");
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
		.expect("grant Fast mode");

	store
		.assistant_state()
		.await
		.expect("read Assistant state")
		.speed_policy
		.expect("active speed policy")
		.grant_revision
}

async fn qualify() {
	let binary = env::var_os("DECODEX_TEST_CODEX_BINARY").expect("explicit signed native binary");
	let home = tempfile::tempdir().expect("isolated Codex home");
	let bodies = Arc::new(Mutex::new(Vec::<Value>::new()));
	let scripted = Arc::new(Mutex::new(VecDeque::<Value>::new()));
	let backend = start_provider(home.path(), bodies.clone(), scripted.clone()).await;
	let _profile = native_control_tests::attested_profile(&binary, home.path());
	let mut session = NativeSession::with_arguments(
		&binary,
		home.path(),
		InitializeCapabilities::for_agent(),
		&APP_SERVER_ARGS,
	);
	let root =
		DecodexRoot::new(home.path().canonicalize().expect("resolve test home").join("data"))
			.expect("create Decodex root");
	let store = SqliteStore::open(&root.paths()).expect("open test store");
	let mut config =
		AgentConfig::new("gpt-5.6-sol".into(), "medium".into(), home.path().display().to_string());

	config.sandbox = "read-only".into();

	let mut agent = AgentCoordinator::new(store.clone(), session.client.clone(), config)
		.expect("create agent coordinator");
	let revision = grant_fast_mode(&store, &mut agent).await;

	scripted.lock().expect("scripted provider responses").extend([
		serde_json::json!({"type":"function_call","namespace":"mcp__decodex","name":"assistant_read",
			"call_id":"read-speed","arguments":"{}"}),
		serde_json::json!({"type":"function_call","namespace":"mcp__decodex","name":"assistant_manage",
			"call_id":"set-speed","arguments":serde_json::json!({"commandId":"fast",
				"command":{"operation":"set_managed_speed","grant_revision":revision,"tier":"fast"}
			}).to_string()}),
	]);
	agent
		.enqueue_user_message("assistant", "set-speed", "Use Fast for my Agents.")
		.await
		.expect("queue speed request");

	let assistant = finish_pending(&mut agent, &mut session, &store, "assistant").await;
	let after_tool = bodies.lock().expect("captured provider requests").clone();

	assert_eq!(after_tool.len(), 3, "read, change, then finish the same Assistant turn");
	assert!(after_tool.iter().all(|body| body["service_tier"] == "flex"));
	assert!(after_tool[1]["input"].to_string().contains(&revision));
	assert!(
		after_tool[2]["input"].to_string().contains("A manual speed selection takes precedence")
	);
	assert_eq!(
		store
			.assistant_state()
			.await
			.expect("read Assistant state")
			.speed_policy
			.expect("active speed policy")
			.tier,
		Some(AssistantSpeedTier::Fast)
	);

	let managed =
		finish_new(&mut agent, &mut session, &store, "managed", serde_json::json!({})).await;

	assert_last_tier(&bodies, "priority");
	assert_native_flex(&session, &managed).await;

	let manual = finish_new(
		&mut agent,
		&mut session,
		&store,
		"manual",
		serde_json::json!({"service_tier":"flex"}),
	)
	.await;

	assert_last_tier(&bodies, "flex");
	assert_native_flex(&session, &manual).await;

	agent
		.manage_assistant(
			"assistant",
			"lock",
			AssistantCommand::SetManualSpeed { agent_id: "manual".into(), enabled: true },
			true,
		)
		.await
		.expect("lock manual mode");
	agent
		.enqueue_user_message("manual", "locked", "Continue my manual conversation.")
		.await
		.expect("queue follow-up with manual speed");

	assert_eq!(finish_pending(&mut agent, &mut session, &store, "manual").await, manual);

	assert_last_tier(&bodies, "flex");

	agent
		.manage_assistant(
			"assistant",
			"revoke",
			AssistantCommand::ConfigureSpeedDelegation { grant: None },
			true,
		)
		.await
		.expect("revoke Fast mode");
	agent
		.enqueue_user_message("managed", "revoked", "Continue my original conversation.")
		.await
		.expect("queue follow-up after revocation");

	assert_eq!(finish_pending(&mut agent, &mut session, &store, "managed").await, managed);

	assert_last_tier(&bodies, "flex");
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
			source_event_id: serde_json::json!(["user_message", id, "first"]).to_string(),
			work_item_id: id.into(),
			event_kind: "user_message".into(),
			payload:
				serde_json::json!({"text":"Start this conversation.","source":"user","options":{
					"execution":execution,"attachments":[],"taskReferences":[]
				}})
				.to_string(),
		},
		None,
	)
	.await
	.expect("create test conversation");

	finish_pending(agent, session, store, id).await
}

async fn finish_pending(
	agent: &mut AgentCoordinator,
	session: &mut NativeSession,
	store: &SqliteStore,
	id: &str,
) -> String {
	agent.wake_pending().await.expect("wake the waiting agent");

	let thread = store
		.get_agent_work_item(id.into())
		.await
		.expect("load agent work item")
		.codex_thread_id
		.expect("native thread ID");

	project_work::finish(session, agent, &thread).await;

	thread
}

async fn assert_native_flex(session: &NativeSession, thread: &str) {
	let guard =
		session.client.thread_settings_guard(thread).expect("settings guard for active thread");
	let native = session
		.client
		.thread_model_settings(thread, guard)
		.await
		.expect("read native model settings")
		.expect("native settings snapshot");

	assert_eq!(native.service_tier.as_deref(), Some("flex"));
}
