//! Exact model-defined effort through native discovery and coordinator dispatch.
use std::{
	env, fs,
	path::Path,
	sync::{Mutex, atomic::AtomicUsize},
};

use tokio::{net::TcpListener, time};

use crate::{
	account_launch::agent_process::native_tests::{
		self, Arc, Duration, NativeSession, Ordering, ServerEvent, Value,
	},
	agent::{AgentConfig, AgentCoordinator},
	agent_capabilities, agent_host,
};
use decodex_core::DecodexRoot;
use decodex_database::SqliteStore;
use decodex_protocol::{
	AgentCapabilitiesResult, AgentExecutionOverrides, AgentStartDto, ConversationModel,
	ConversationReasoningEffort, ConversationWorkingDirectory, EntityId, HistoryText,
	PermissionMode,
};

const EFFORT: &str = "future-provider-reasoning-effort-over-32-bytes";

pub(in crate::account_launch) fn fixture_model(slug: &str, effort: &str) -> Value {
	serde_json::json!({
		"slug":slug,"display_name":"Fixture","description":"Synthetic model",
		"default_reasoning_level":effort,"supported_reasoning_levels":[{"effort":effort,"description":"Custom"}],
		"shell_type":"shell_command","visibility":"list","minimal_client_version":"0.1.0",
		"supported_in_api":true,"priority":0,"support_verbosity":false,"default_verbosity":null,
		"apply_patch_tool_type":null,"truncation_policy":{"mode":"bytes","limit":10_000},
		"supports_image_detail_original":false,"multi_agent_version":"v2","context_window":272_000,
		"max_context_window":272_000,"experimental_supported_tools":[],
		"model_messages":{"instructions_template":"Synthetic fixture","instructions_variables":null}
	})
}

fn creation_action(requested: Option<&str>, home: &Path) -> decodex_protocol::AgentActionDto {
	let model = ConversationModel::new("gpt-5.6-sol").expect("model");
	let effort = requested.map(|value| ConversationReasoningEffort::new(value).expect("effort"));

	decodex_protocol::AgentActionDto::StartConfigured {
		start: AgentStartDto {
			root_id: EntityId::new("agent").expect("root"),
			prompt: HistoryText::new("Return fixture output").expect("prompt"),
			model: model.clone(),
			effort: effort.clone(),
			cwd: ConversationWorkingDirectory::new(home.display().to_string()).expect("cwd"),
			account_id: None,
			permission_mode: PermissionMode::ReadOnly,
		},
		execution: AgentExecutionOverrides {
			model: Some(model),
			reasoning_effort: effort,
			..Default::default()
		},
		attachments: vec![],
		task_references: vec![],
	}
}

fn write_effort_catalog(catalog: &Path, catalog_default: Option<&str>) {
	let mut model = fixture_model("gpt-5.6-sol", EFFORT);

	model["default_reasoning_level"] = serde_json::json!(catalog_default);

	if catalog_default.is_none() {
		model["supported_reasoning_levels"] = serde_json::json!([]);
	}

	fs::write(
		catalog,
		serde_json::to_vec(&serde_json::json!({"models":[model]})).expect("catalog JSON"),
	)
	.expect("write catalog");
}

fn configure_effort(home: &Path, configured: Option<&str>) {
	if let Some(configured) = configured {
		let path = home.join("config.toml");
		let original = fs::read_to_string(&path).expect("config");

		fs::write(
			path,
			format!("model_reasoning_effort={}\n{original}", serde_json::json!(configured)),
		)
		.expect("native effort config");
	}
}

#[tokio::test]
#[ignore = "requires DECODEX_TEST_CODEX_BINARY; isolated native custom-effort qualification"]
async fn installed_custom_effort_survives_catalog_and_coordinator_dispatch() {
	time::timeout(Duration::from_secs(45), qualify(Some(EFFORT), None, Some(EFFORT)))
		.await
		.expect("bounded fixture");
}

#[tokio::test]
#[ignore = "requires DECODEX_TEST_CODEX_BINARY; native configured and absent effort inheritance"]
async fn installed_inherited_effort_survives_coordinator_creation_and_restart() {
	for (configured, catalog_default) in
		[(Some(EFFORT), Some(EFFORT)), (None, Some(EFFORT)), (None, None)]
	{
		time::timeout(Duration::from_secs(45), qualify(None, configured, catalog_default))
			.await
			.expect("bounded inherited effort fixture");
	}
}

async fn qualify(
	requested: Option<&'static str>,
	configured: Option<&'static str>,
	catalog_default: Option<&'static str>,
) {
	let selected = requested.or(configured);
	let effective = selected.or(catalog_default);
	let binary = env::var_os("DECODEX_TEST_CODEX_BINARY").expect("explicit native binary");

	assert!(std::path::Path::new(&binary).is_absolute());

	let home = tempfile::tempdir_in("/tmp").expect("fixture home");
	let catalog = home.path().join("models.json");

	write_effort_catalog(&catalog, catalog_default);

	let listener = TcpListener::bind("127.0.0.1:0").await.expect("loopback fixture");
	let address = listener.local_addr().expect("fixture address");
	let requests = Arc::new(AtomicUsize::new(0));
	let bodies = Arc::new(Mutex::new(Vec::new()));
	let backend = tokio::spawn(native_tests::serve_fixture(
		listener,
		requests.clone(),
		effective,
		Some(bodies.clone()),
		None,
		|serial| serde_json::json!({"type":"message","role":"assistant","id":format!("answer-{serial}"),"content":[{"type":"output_text","text":"Native Agent answer"}]}),
	));

	fs::write(home.path().join("config.toml"), format!("model = \"gpt-5.6-sol\"\nmodel_catalog_json={}\nmodel_provider=\"fixture\"\n[features]\nenable_request_compression=false\n[model_providers.fixture]\nname=\"OpenAI\"\nbase_url=\"http://{address}\"\nwire_api=\"responses\"\nrequires_openai_auth=false\nsupports_websockets=false\n", serde_json::to_string(&catalog).expect("catalog path"))).expect("write config");

	configure_effort(home.path(), configured);

	let root = DecodexRoot::new(home.path().canonicalize().expect("fixture path").join("product"))
		.expect("product root");

	root.paths().ensure_layout().expect("fixture layout");

	let store = SqliteStore::open(&root.paths()).expect("fixture store");
	let mut session = NativeSession::start(&binary, home.path());
	let AgentCapabilitiesResult::Available { models, .. } =
		agent_capabilities::read(&session.client).await
	else {
		panic!("native catalog available")
	};
	let model =
		models.iter().find(|model| model.model.as_str() == "gpt-5.6-sol").expect("custom model");

	assert_eq!(model.default_effort.as_ref().map(|v| v.as_str()), catalog_default);

	let action = creation_action(requested, home.path());
	let config = agent_host::queue_start_for_native_test(&store, action).await;
	let mut agent = AgentCoordinator::new(store.clone(), session.client.clone(), config)
		.expect("creation config admitted");

	agent.wake_pending().await.expect("dispatch persisted first input");

	let first = store.get_agent_work_item("agent".into()).await.expect("started Agent");

	handle_completed_effort_turn(&mut session, &mut agent, "native event", "native observation")
		.await;

	let thread = store
		.get_agent_work_item("agent".into())
		.await
		.expect("work")
		.codex_thread_id
		.expect("bound native thread");
	let guard = session.client.thread_settings_guard(&thread).expect("live native settings");
	let settings = session
		.client
		.thread_model_settings(&thread, guard)
		.await
		.expect("native settings read")
		.expect("supported native settings");

	assert_eq!(settings.model.as_deref(), Some("gpt-5.6-sol"));
	assert_eq!(settings.reasoning_effort.as_deref(), selected);
	assert_eq!(settings.model_provider.as_deref(), Some("fixture"));
	assert_eq!(requests.load(Ordering::Acquire), 1, "one original request only");

	drop(agent);
	drop(session);

	let mut session = NativeSession::start(&binary, home.path());
	let config = AgentConfig::new(
		"unrelated-startup-model".into(),
		"low".into(),
		home.path().display().to_string(),
	);
	let mut agent = AgentCoordinator::new(store.clone(), session.client.clone(), config)
		.expect("restarted coordinator");
	let second = agent
		.send_fixture_input("agent", "Continue the saved task")
		.await
		.expect("cold continuation");

	handle_completed_effort_turn(
		&mut session,
		&mut agent,
		"native event after restart",
		"resumed native observation",
	)
	.await;

	assert_eq!(requests.load(Ordering::Acquire), 2, "one continuation, no replay");

	assert_recorded_effort(
		&store,
		&thread,
		[first.active_turn_id.expect("initial turn"), second],
		selected,
	)
	.await;

	assert!(!backend.is_finished(), "fixture server must not fail an effort assertion");

	for body in bodies.lock().expect("captured inference bodies").iter() {
		assert_eq!(body["reasoning"]["effort"], serde_json::json!(effective));
	}

	backend.abort();
}

async fn handle_completed_effort_turn(
	session: &mut NativeSession,
	agent: &mut AgentCoordinator,
	receive_context: &str,
	observation_context: &str,
) {
	loop {
		let event = session.events.recv().await.expect(receive_context);
		let terminal = matches!(&event, ServerEvent::Notification { method, params } if method == "turn/completed" && params["turn"]["status"] == "completed");

		agent.handle_event(event).await.expect(observation_context);

		if terminal {
			break;
		}
	}
}

async fn assert_recorded_effort(
	store: &SqliteStore,
	thread: &str,
	turns: [String; 2],
	selected: Option<&str>,
) {
	for turn in turns {
		let recorded = store
			.agent_turn_execution("agent".into(), thread.to_owned(), turn)
			.await
			.expect("execution lookup")
			.expect("atomic native ACK selection");

		assert_eq!(recorded.model, "gpt-5.6-sol");
		assert_eq!(recorded.effort.as_deref(), selected);
	}
}
