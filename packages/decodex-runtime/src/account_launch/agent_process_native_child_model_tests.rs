//! Native child model inheritance and explicit tier selection.
use std::{collections::HashSet, env, fs, path::Path, sync::Mutex};

use tokio::{net::TcpListener, time};

use crate::{
	account_launch::{
		agent_process::{
			native_tests,
			native_tests::reviewer::store::live_model::{
				AgentLiveReviewerState, Arc, AtomicUsize, ConversationModel,
				ConversationReasoningEffort, Duration, LiveEdit, NativeSession, Ordering,
				OwnedReviewer, ServerEvent, Value,
			},
		},
		process::APP_SERVER_ARGS,
	},
	agent_live_settings,
};
use decodex_codex::app_server_client::InitializeCapabilities;

fn catalog(home: &Path) -> String {
	let models: Vec<_> = ["gpt-5.6-sol", "gpt-5.6-terra"].into_iter().map(|slug| serde_json::json!({
		"slug":slug,"display_name":slug,"description":"Synthetic model",
		"default_reasoning_level":"low","supported_reasoning_levels":[{"effort":"low","description":"Low"},{"effort":"high","description":"High"}],
		"shell_type":"shell_command","visibility":"list","minimal_client_version":"0.1.0",
		"supported_in_api":true,"priority":0,"support_verbosity":false,"default_verbosity":null,
		"apply_patch_tool_type":null,"truncation_policy":{"mode":"bytes","limit":10_000},
		"supports_image_detail_original":false,"multi_agent_version":"v2","context_window":272_000,
		"max_context_window":272_000,"experimental_supported_tools":[],
		"model_messages":{"instructions_template":"Synthetic fixture","instructions_variables":null,
			"tools":{"multi_agent":{"spawn_agent":{"description":format!("Catalog spawn for {slug}.")}}}}
	})).collect();
	let path = home.join("models.json");

	fs::write(
		&path,
		serde_json::to_vec(&serde_json::json!({"models":models})).expect("catalog JSON"),
	)
	.expect("write fixture catalog");

	format!("model_catalog_json={}\n", serde_json::to_string(&path).expect("catalog path"))
}

fn spawn_spec(body: &Value) -> &Value {
	let tools = body["input"]
		.as_array()
		.and_then(|items| items.iter().rfind(|item| item["type"] == "additional_tools"))
		.unwrap_or(body);

	tools["tools"]
		.as_array()
		.expect("outbound tools")
		.iter()
		.flat_map(|tool| tool["tools"].as_array().into_iter().flatten())
		.find(|tool| tool["name"] == "spawn_agent")
		.expect("native spawn schema")
}

#[tokio::test]
#[ignore = "requires DECODEX_TEST_CODEX_BINARY; isolated captured child settings"]
async fn installed_native_child_inherits_updated_step_model() {
	qualify_child_model(false).await;
}

#[tokio::test]
#[ignore = "requires DECODEX_TEST_CODEX_BINARY; isolated native model-owned spawn descriptions"]
async fn installed_native_spawn_description_follows_updated_step_model() {
	qualify_child_model(true).await;
}

#[tokio::test]
#[ignore = "requires DECODEX_TEST_CODEX_BINARY; isolated child tier request qualification"]
async fn installed_native_spawn_agent_scopes_service_tier_to_one_child() {
	let binary = env::var_os("DECODEX_TEST_CODEX_BINARY").expect("explicit native binary");
	let home = tempfile::tempdir().expect("isolated Codex home");
	let listener = TcpListener::bind("127.0.0.1:0").await.expect("loopback provider");
	let address = listener.local_addr().expect("loopback address");
	let bodies = Arc::new(Mutex::new(Vec::new()));
	let backend = tokio::spawn(native_tests::serve_fixture(
		listener,
		Arc::new(AtomicUsize::new(0)),
		None,
		Some(bodies.clone()),
		Some(serde_json::json!({"input_tokens":1,"output_tokens":1,"total_tokens":2})),
		|serial| {
			if serial != 0 {
				return serde_json::json!({"type":"message","role":"assistant","id":format!("answer-{serial}"),"content":[{"type":"output_text","text":"Done"}]});
			}

			serde_json::json!([
				{"type":"function_call","namespace":"collaboration","name":"spawn_agent","call_id":"fast-child","arguments":serde_json::json!({"task_name":"fast_child","message":"FAST_CHILD_FIXTURE","fork_turns":"none","service_tier":"priority"}).to_string()},
				{"type":"function_call","namespace":"collaboration","name":"spawn_agent","call_id":"default-child","arguments":serde_json::json!({"task_name":"default_child","message":"DEFAULT_CHILD_FIXTURE","fork_turns":"none"}).to_string()}
			])
		},
	));

	fs::write(
		home.path().join("config.toml"),
		format!(
			r#"
model = "gpt-5.6-sol"
model_provider = "fixture"
service_tier = "default"
[features]
multi_agent_v2 = {{ enabled = true, expose_spawn_agent_service_tier = true }}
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
	.expect("isolated provider config");

	let mut session = NativeSession::with_arguments(
		&binary,
		home.path(),
		InitializeCapabilities::for_agent(),
		&APP_SERVER_ARGS,
	);
	let start = session
		.client
		.thread_start(
			serde_json::json!({"cwd":home.path(),"approvalPolicy":"never","sandbox":"read-only"}),
		)
		.await
		.expect("start the root conversation");
	let root = start["thread"]["id"].as_str().expect("root thread");

	session
		.client
		.turn_start(serde_json::json!({"threadId":root,"input":[{"type":"text","text":"Assign the two isolated fixture tasks."}]}))
		.await
		.expect("start the root turn");

	let mut completed = HashSet::new();

	time::timeout(Duration::from_secs(45), async {
		while completed.len() < 3 {
			if let ServerEvent::Notification { method, params } =
				session.events.recv().await.expect("native turn event")
				&& method == "turn/completed"
			{
				assert_eq!(params["turn"]["status"], "completed", "{params}");

				completed.insert(params["threadId"].as_str().expect("completed thread").to_owned());
			}
		}
	})
	.await
	.expect("the root and both children complete");

	backend.abort();

	let captured = bodies.lock().expect("fixture requests");

	assert!(completed.contains(root));
	assert!(spawn_spec(&captured[0])["parameters"]["properties"].get("service_tier").is_some());
	assert!(captured[0]["service_tier"].is_null());

	let child_tier = |marker: &str| {
		let body = captured
			.iter()
			.find(|body| {
				body["client_metadata"]["x-codex-parent-thread-id"] == root
					&& body["input"].to_string().contains(marker)
			})
			.expect("the identified child reached the provider");

		assert!(
			completed
				.contains(body["client_metadata"]["thread_id"].as_str().expect("child thread"))
		);

		&body["service_tier"]
	};

	assert_eq!(child_tier("FAST_CHILD_FIXTURE"), "priority");
	assert_eq!(child_tier("DEFAULT_CHILD_FIXTURE"), &Value::Null);
	assert!(
		captured
			.iter()
			.filter(|body| body["client_metadata"]["thread_id"] == root)
			.all(|body| body["service_tier"].is_null())
	);
}

async fn qualify_child_model(check_catalog: bool) {
	let binary = env::var_os("DECODEX_TEST_CODEX_BINARY").expect("explicit native binary");
	let home = tempfile::tempdir().expect("native fixture");
	let listener = TcpListener::bind("127.0.0.1:0").await.expect("native fixture");
	let address = listener.local_addr().expect("native fixture");
	let calls = Arc::new(AtomicUsize::new(0));
	let bodies = Arc::new(Mutex::new(Vec::new()));
	let backend = tokio::spawn(native_tests::serve_fixture(
		listener,
		calls.clone(),
		None,
		Some(bodies.clone()),
		Some(serde_json::json!({"input_tokens":1,"output_tokens":1,"total_tokens":2})),
		|serial| {
			if serial == 0 {
				serde_json::json!({"type":"function_call","name":"pause_fixture","arguments":"{}","call_id":"pause"})
			} else if serial == 1 {
				serde_json::json!({"type":"function_call","namespace":"collaboration","name":"spawn_agent","call_id":"spawn-updated","arguments":serde_json::json!({"task_name":"settings_child","fork_turns":"none","message":"CHILD_CAPTURED_SETTINGS"}).to_string()})
			} else {
				serde_json::json!({"type":"message","role":"assistant","id":format!("done-{serial}"),"content":[{"type":"output_text","text":"Done"}]})
			}
		},
	));
	let catalog_config = if check_catalog { catalog(home.path()) } else { String::new() };

	fs::write(home.path().join("config.toml"),format!("{catalog_config}model=\"gpt-5.6-sol\"\nmodel_reasoning_effort=\"low\"\nmodel_provider=\"fixture\"\n[features]\nmulti_agent=true\nmulti_agent_v2=true\nstep_model_switching=true\nenable_request_compression=false\n[model_providers.fixture]\nname=\"OpenAI\"\nbase_url=\"http://{address}\"\nwire_api=\"responses\"\nrequires_openai_auth=false\nsupports_websockets=false\n")).expect("native fixture");

	time::timeout(Duration::from_secs(60), async {
        let mut session = NativeSession::start(&binary, home.path());
        let start = session.client.thread_start(serde_json::json!({"cwd":home.path(),"model":"gpt-5.6-sol","approvalPolicy":"never","sandbox":"read-only","dynamicTools":[{"name":"pause_fixture","description":"Pause the isolated test","inputSchema":{"type":"object","properties":{}}}]})).await.expect("native fixture");
        let thread = start["thread"]["id"].as_str().expect("native fixture").to_owned();
        let turn = session.client.turn_start(serde_json::json!({"threadId":thread,"effort":"low","input":[{"type":"text","text":"Pause, then create the isolated child."}]})).await.expect("native fixture");
        let turn = turn["turn"]["id"].as_str().expect("native fixture");
        let (id, method, params) = super::super::super::next_request(&mut session.events).await;

        assert_eq!(method, "item/tool/call");

        let guard = session.client.server_request_guard(&id, &method, &params).expect("native fixture");
        let owned = OwnedReviewer::new(home.path(), &session.client, &thread, turn).await;
        let state = agent_live_settings::read_options(&owned.store, true, || async {Some(owned.source(&owned.key))}).await;
        let AgentLiveReviewerState::Available {review_token, ..} = state else {panic!("live settings unavailable")};

        agent_live_settings::write(&owned.store, || async {Some(owned.source(&owned.key))}, turn, review_token.as_str(), LiveEdit::Model {model:ConversationModel::new("gpt-5.6-terra").expect("native fixture"), effort:ConversationReasoningEffort::High}, "child-step-edit").await.expect("native fixture");

        assert_eq!(calls.load(Ordering::Acquire), 1);

        session.client.respond_guarded(id, serde_json::json!({"contentItems":[{"type":"inputText","text":"Continue"}],"success":true}), guard).await.expect("native fixture");

        let mut completed = HashSet::new();

        while completed.len() < 2 {
            match session.events.recv().await.expect("native child event") {
                ServerEvent::Request {method, ..} => panic!("unexpected child request: {method}"),
                ServerEvent::Notification {method, params} => {
                    assert_ne!(method, "error", "native error: {params}");

                    if method == "turn/completed" {
                        assert_eq!(params["turn"]["status"], "completed");

                        completed.insert(params["threadId"].as_str().expect("native fixture").to_owned());
                    }
                },
                _ => {},
            }
        }

        assert!(completed.contains(&thread));

        let captured = bodies.lock().expect("native fixture");
        let children: Vec<_> = captured.iter().filter(|body|
            body["client_metadata"]["x-codex-parent-thread-id"] == thread
            && body["client_metadata"]["x-openai-subagent"] == "collab_spawn"
        ).collect();

        assert_eq!(children.len(), 1, "exactly one isolated child inference");
        assert!(completed.contains(children[0]["client_metadata"]["thread_id"].as_str().expect("native fixture")));
        assert_eq!(captured[0]["model"], "gpt-5.6-sol");
        assert_eq!(children[0]["model"], "gpt-5.6-terra");

        let metadata: Value = serde_json::from_str(children[0]["client_metadata"]["x-codex-turn-metadata"].as_str().expect("native fixture")).expect("native fixture");

        assert_eq!(metadata["reasoning_effort"], "high");

        if check_catalog {
        for (body, model) in [(&captured[0], "gpt-5.6-sol"), (&captured[1], "gpt-5.6-terra")] {
            let description = spawn_spec(body)["description"].as_str().expect("native fixture");

            assert!(description.contains(&format!("Catalog spawn for {model}.")), "model={model}, actual={description}");
            assert!(!description.contains("Spawns an agent to work on the specified task."));
        }

        assert_eq!(spawn_spec(&captured[0])["parameters"], spawn_spec(&captured[1])["parameters"]);
        }
    }).await.expect("native child model deadline");

	backend.abort();
}
