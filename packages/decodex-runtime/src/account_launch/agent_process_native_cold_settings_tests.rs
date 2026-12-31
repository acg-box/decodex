//! Isolated account-bound runtime qualification; never use the real user's home.
#[path = "agent_process_native_recap_socket_tests.rs"] mod recap_socket;
#[path = "agent_process_native_runtime_submit_tests.rs"] mod submit;

use std::{
	env,
	ffi::OsStr,
	fs::{self, OpenOptions},
	io::Write as _,
	os::unix::fs::OpenOptionsExt as _,
	path::{Path, PathBuf},
	sync::atomic::AtomicBool,
};

use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use rusqlite::Connection;
use tokio::{
	io::{AsyncBufReadExt as _, AsyncReadExt as _, AsyncWriteExt as _},
	net::TcpStream,
	sync::Notify,
	task, time,
};

use crate::{
	account_launch::{
		RunnerCapacity,
		agent_process::native_tests::{
			Arc, Duration, NativeSession, Ordering, ServerEvent, Value, effort,
		},
	},
	account_service::{
		AccountService, CredentialRefreshError, CredentialRefreshPort, CredentialRefreshResult,
	},
	conversation::ConversationRuntime,
	host_credentials::{CredentialSecretBundle, SqliteCredentialStore},
	process_supervisor::ProcessGenerationControl,
	provider_attempt_service::ProviderAttemptControl,
};
use decodex_core::{
	AccountId, AccountOperationId, BlobStore, ConversationId, DecodexRoot,
	ProcessExecutionAuthorization, ProcessExecutionEpochId,
};
use decodex_database::{
	AccountCommandKind, AccountCommandReceiptClaim, CommandIdentity, SqliteStore,
};
use decodex_protocol::ConversationModelSettingsResult;
use recap_socket::desktop_controls::{self, Provider};

pub(crate) struct NoRefresh;
impl CredentialRefreshPort for NoRefresh {
	fn refresh(
		&self,
		_: &CredentialSecretBundle,
	) -> Result<CredentialRefreshResult, CredentialRefreshError> {
		panic!("fresh synthetic credentials must not refresh");
	}
}

#[derive(Default)]
struct QuotaFault {
	pending: AtomicBool,
	expect_fast: AtomicBool,
	started: Notify,
	release: Notify,
}

pub(super) fn write_fixture_credentials(path: &Path, workspace: &str) {
	let claims = serde_json::json!({"email":"fixture@example.test","exp":4_102_444_800_u64,"https://api.openai.com/auth":{"chatgpt_account_id":workspace,"chatgpt_user_id":"user-fixture","chatgpt_plan_type":"team"}});
	let token = format!(
		"{}.{}.fixture-signature",
		URL_SAFE_NO_PAD.encode(r#"{"alg":"none"}"#),
		URL_SAFE_NO_PAD.encode(claims.to_string())
	);
	let value = serde_json::json!({"auth_mode":"chatgpt","tokens":{"access_token":token,"id_token":token,"refresh_token":"fixture-only","account_id":workspace},"last_refresh":"2026-09-24T00:00:00Z"});
	let mut file = OpenOptions::new()
		.write(true)
		.create_new(true)
		.mode(0o600)
		.open(path)
		.expect("synthetic account enrollment");

	file.write_all(value.to_string().as_bytes()).expect("synthetic account enrollment");
}

pub(crate) async fn enroll(
	store: &SqliteStore,
	service: &AccountService,
	home: &Path,
) -> AccountId {
	enroll_numbered(store, service, home, 1).await
}

pub(crate) async fn runtime(
	root: &DecodexRoot,
	store: &SqliteStore,
	accounts: Arc<AccountService>,
	profile: crate::account_launch::AttestedAppServerProfile,
) -> ConversationRuntime {
	ConversationRuntime::new(
		store.clone(),
		BlobStore::open(root.paths()).expect("production runtime fixture"),
		accounts,
		ProcessGenerationControl::start(store.clone()).await.expect("production runtime fixture"),
		ProviderAttemptControl::start(store.clone()).await.expect("production runtime fixture"),
		ProcessExecutionAuthorization::new(
			ProcessExecutionEpochId::new("30000000-0000-4000-8000-000000000001")
				.expect("production runtime fixture"),
			"1".repeat(64),
		)
		.expect("production runtime fixture"),
		profile,
		RunnerCapacity::daemon().expect("production runtime fixture"),
	)
}

fn seed(root: &DecodexRoot, account: &AccountId, thread: &str, directory: &Path) {
	let source = include_str!("../../tests/fixtures/opaque_resume_authority.sql");
	let operations = &source[source
		.find("INSERT INTO account_operations")
		.expect("settled conversation history fixture")
		..source.find("INSERT INTO accounts").expect("settled conversation history fixture")];
	let facts = &source
		[source.find("INSERT INTO conversations").expect("settled conversation history fixture")..];
	let sql = format!("PRAGMA foreign_keys=ON;\n{operations}{facts}")
		.replace("46000000-0000-4000-8000-000000000001", account.as_str())
		.replace("opaque-restart-provider", "workspace-fixture")
		.replace("sha256:fixture", &format!("sha256:{}", "a".repeat(64)))
		.replace("provider/thread?after#restart%opaque", thread);
	let connection = Connection::open(root.paths().product_database_file())
		.expect("settled conversation history fixture");

	connection.execute_batch(&sql).expect("settled conversation history fixture");
	// The initial native process has exited. Seed settled historical ownership,
	// not a fictitious live process for the supervisor to recover.
	connection
		.execute_batch(
			"INSERT INTO process_generation_death_evidence
		(evidence_id,generation_id,kind,observed_boot_id,bound_boot_id,process_id,
		process_start_id,process_group_id,session_id,witness_sha256,observed_at_micros)
		SELECT '51000000-0000-4000-8000-000000000001',generation_id,'owned_child_exit',
		bound_boot_id,bound_boot_id,process_id,process_start_id,process_group_id,session_id,
		'aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa',2
		FROM process_generations;
		UPDATE process_generations SET state='dead',
		death_evidence_id='51000000-0000-4000-8000-000000000001',revision=4,updated_at_micros=2;",
		)
		.expect("settled conversation history fixture");
	connection.execute("INSERT INTO quick_task_requests(conversation_id,operation_key,correlation_id,initial_turn_id,message,working_directory,model,reasoning_effort,created_at_micros,service_tier) VALUES (?1,'original-key','original-key','45000000-0000-4000-8000-000000000000','Original input',?2,'old-requested-model','low',1,'flex')", rusqlite::params!["44000000-0000-4000-8000-000000000001", directory.to_str().expect("settled conversation history fixture")]).expect("settled conversation history fixture");
}

fn tool_call(input: &Value, suffix: &str, id: &str, args: Value) -> Value {
	let mut specs = input["tools"].as_array().cloned().unwrap_or_default();

	for item in input["input"].as_array().expect("fixture input") {
		if item["type"] == "additional_tools" {
			specs.extend(item["tools"].as_array().cloned().unwrap_or_default());
		}
	}

	fn find(specs: &[Value], namespace: Option<&str>, suffix: &str) -> Option<Value> {
		for spec in specs {
			if let Some(children) = spec["tools"].as_array() {
				if let Some(call) = find(children, spec["name"].as_str(), suffix) {
					return Some(call);
				}
			} else if spec["name"].as_str().is_some_and(|name| name.contains(suffix)) {
				let mut call = serde_json::json!({"type":"function_call","name":spec["name"]});

				if let Some(namespace) = namespace {
					call["namespace"] = serde_json::json!(namespace);
				}

				return Some(call);
			}
		}

		None
	}

	let mut call = find(&specs, None, suffix).unwrap_or_else(|| {
		panic!(
			"missing native {suffix} tool; advertised names: {:?}",
			specs.iter().filter_map(|s| s["name"].as_str()).collect::<Vec<_>>()
		)
	});
	call["id"] = id.into();
	call["call_id"] = format!("{id}-call").into();
	call["arguments"] = args.to_string().into();
	call
}

fn metadata_response(path: &str) -> (u16, &'static str, String) {
	if path.contains("/models") {
		(200, "application/json", serde_json::json!({"models":[effort::fixture_model("cold-native-model", "provider-effort")]}).to_string())
	} else if path.contains("/accounts/check") {
		(200,"application/json",serde_json::json!({"accounts":[{"id":"workspace-fixture","workspace_backend_origin":"https://chatgpt.com","account_routing_override":"NO_CONSTRAINT"},{"id":"workspace-fixture-2","workspace_backend_origin":"https://chatgpt.com","account_routing_override":"NO_CONSTRAINT"}]}).to_string())
	} else if path.contains("/settings/user") {
		(
			200,
			"application/json",
			serde_json::json!({"commit_attribution_enabled":false}).to_string(),
		)
	} else if path.contains("/plugins/featured") {
		(200, "application/json", "[]".into())
	} else {
		eprintln!("optional fixture metadata unavailable: {path}");

		(404, "application/json", "{}".into())
	}
}

fn fixture_inference_response(
	input: &Value,
	title: bool,
	serial: usize,
	expected_recap: Option<&str>,
) -> (u16, &'static str, String) {
	let id = format!("cold-fixture-{serial}");
	let answer = if title {
		r#"{"title":"Account handover"}"#
	} else if input["text"]["format"]["type"] == "json_schema" {
		if let Some(expected) = expected_recap {
			assert!(input.to_string().contains(expected), "recap omitted visible voice input");
		}

		assert!(
			input["tools"].as_array().is_none_or(Vec::is_empty),
			"structured fixture tool names: {:?}; schema fields: {:?}",
			input["tools"].as_array().map(|tools| tools
				.iter()
				.map(|tool| (&tool["type"], &tool["name"]))
				.collect::<Vec<_>>()),
			input["text"]["format"]["schema"]["properties"]
				.as_object()
				.map(|p| p.keys().collect::<Vec<_>>())
		);
		r#"{"summary":"The requested fix was tested; installation is still pending.","next_action":null}"#
	} else {
		recap_socket::plans::answer(input, serial).unwrap_or("Saved native answer")
	};
	let output = if env::var("DECODEX_TEST_APP_UI").as_deref() == Ok("1") && serial == 0 {
		tool_call(input, "counter", "widget-origin", serde_json::json!({"value":7}))
	} else if !title && let Some(call) = recap_socket::plans::reply(input, serial) {
		call
	} else {
		serde_json::json!({"type":"message","role":"assistant","id":"answer","content":[{"type":"output_text","text":answer}]})
	};
	let frames = [
		serde_json::json!({"type":"response.created","response":{"id":id}}),
		serde_json::json!({"type":"response.output_item.done","item":output}),
		serde_json::json!({"type":"response.completed","response":{"id":id,"usage":{"input_tokens":0,"output_tokens":0,"total_tokens":0}}}),
	];

	(
		200,
		"text/event-stream",
		frames
			.iter()
			.map(|value| {
				format!(
					"event: {}\ndata: {value}\n\n",
					value["type"].as_str().expect("loopback native backend")
				)
			})
			.collect::<String>(),
	)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "run alone with isolated HOME, DECODEX_TEST_ACCOUNT_HOME and DECODEX_TEST_CODEX_BINARY"]
async fn installed_cold_runtime_settings_read_and_submit_without_replaying() {
	let home = PathBuf::from(env::var_os("DECODEX_TEST_ACCOUNT_HOME").expect("isolated home"))
		.canonicalize()
		.expect("isolated fixture home");

	assert_eq!(std::path::PathBuf::from(env::var_os("HOME").expect("isolated fixture home")), home);
	assert_eq!(
		fs::read_to_string(home.join(".decodex-cold-settings-fixture"))
			.expect("isolated fixture home"),
		"isolated-native-settings\n"
	);
	assert!(!home.join(".codex").exists());

	time::timeout(Duration::from_secs(90), qualify(&home))
		.await
		.expect("bounded native cold runtime fixture");
}

async fn qualify(home: &Path) {
	let native_home = home.join(".codex");
	let working_directory = recap_socket::fixture_working_directory();

	fs::create_dir(&native_home).expect("native cold-read qualification");

	let binary = env::var_os("DECODEX_TEST_CODEX_BINARY").expect("native cold-read qualification");
	let listener =
		tokio::net::TcpListener::bind("127.0.0.1:0").await.expect("native cold-read qualification");
	let address = listener.local_addr().expect("native cold-read qualification");
	let requests = Arc::new(std::sync::atomic::AtomicUsize::new(0));
	let metadata_requests = Arc::new(std::sync::atomic::AtomicUsize::new(0));
	let backend = tokio::spawn(serve(listener, requests.clone(), metadata_requests.clone(), None));
	let catalog = native_home.join("models.json");

	fs::write(
		&catalog,
		serde_json::to_vec(
			&serde_json::json!({"models":[effort::fixture_model("cold-native-model", "provider-effort")]}),
		)
		.expect("native cold-read qualification"),
	)
	.expect("native cold-read qualification");
	fs::write(native_home.join("config.toml"), format!("model=\"cold-native-model\"\nmodel_reasoning_effort=\"provider-effort\"\nmodel_catalog_json={}\nmodel_provider=\"fixture\"\nchatgpt_base_url=\"http://{address}/backend-api\"\ncli_auth_credentials_store=\"file\"\n[features]\nenable_request_compression=false\napps=false\nremote_plugins=false\n[analytics]\nenabled=false\n[model_providers.fixture]\nname=\"Isolated fixture\"\nbase_url=\"http://{address}\"\nwire_api=\"responses\"\nrequires_openai_auth=false\nsupports_websockets=false\n", serde_json::json!(catalog))).expect("native cold-read qualification");

	let thread = seed_native_thread(&binary, &native_home, &working_directory).await;
	// The saved fixture turn did not need authentication. The production reader
	// uses the enrolled ChatGPT account and must admit native token projection.
	let config = native_home.join("config.toml");
	let text = fs::read_to_string(&config).expect("native cold-read qualification");

	fs::write(config, text.replace("requires_openai_auth=false", "requires_openai_auth=true"))
		.expect("native cold-read qualification");

	assert_eq!(requests.load(Ordering::Acquire), 1);

	let root = DecodexRoot::new(home.join("product")).expect("native cold-read qualification");

	root.paths().ensure_layout().expect("native cold-read qualification");

	let store = SqliteStore::open(&root.paths()).expect("native cold-read qualification");
	let accounts = Arc::new(AccountService::new(
		store.clone(),
		Arc::new(SqliteCredentialStore::new(store.clone())),
		Arc::new(NoRefresh),
	));
	let account = enroll(&store, &accounts, home).await;
	let directory = home.to_owned();
	let profile = task::spawn_blocking(move || {
		crate::account_launch::process::AttestedAppServerProfile::attest(
			directory,
			Duration::from_secs(15),
		)
	})
	.await
	.expect("native cold-read qualification")
	.expect("production native profile attestation");

	accounts
		.attest_callback_capability(profile.account_callback_attestation())
		.await
		.expect("native cold-read qualification");

	seed(&root, &account, &thread, &working_directory);

	let runtime = runtime(&root, &store, accounts.clone(), profile.clone()).await;
	let id = ConversationId::new("44000000-0000-4000-8000-000000000001")
		.expect("native cold-read qualification");
	let before = store
		.read_ordinary_runtime_session_for_resume(&id)
		.await
		.expect("native cold-read qualification");
	let routing =
		store.read_account_routing_control().await.expect("native cold-read qualification");
	let result = runtime.model_settings("cold-model-query", id.as_str()).await;

	assert!(
		matches!(result, ConversationModelSettingsResult::Available{ model: Some(ref model), reasoning_effort: Some(ref effort), requested_service_tier: None, .. } if model.as_str() == "cold-native-model" && effort.as_str() == "provider-effort"),
		"cold owned settings read: {result:?}"
	);
	assert_eq!(
		before,
		store
			.read_ordinary_runtime_session_for_resume(&id)
			.await
			.expect("native cold-read qualification")
	);
	assert_eq!(
		routing,
		store.read_account_routing_control().await.expect("native cold-read qualification")
	);
	assert_eq!(requests.load(Ordering::Acquire), 1, "metadata read cannot infer or replay");

	submit::qualify(&runtime, &store, home).await;

	assert_eq!(
		requests.load(Ordering::Acquire),
		3,
		"one original fixture and two explicit runtime turns"
	);

	runtime.begin_shutdown();
	runtime.wait_for_shutdown().await;

	drop(runtime);
	drop(accounts);
	drop(store);
	restart_and_submit(&root, profile, home).await;

	assert_eq!(requests.load(Ordering::Acquire), 4, "restart sends exactly one new turn");
	assert!(!backend.is_finished());
	eprintln!(
		"native fixture: {} metadata requests, {} inference requests",
		metadata_requests.load(Ordering::Acquire),
		requests.load(Ordering::Acquire)
	);

	backend.abort();
}

async fn seed_native_thread(binary: &OsStr, native_home: &Path, directory: &Path) -> String {
	let mut native = NativeSession::start(binary, native_home);
	let started = native
		.client
		.thread_start(
			serde_json::json!({"cwd":directory,"approvalPolicy":"never","sandbox":"read-only"}),
		)
		.await
		.expect("native cold-read qualification");
	let thread =
		started["thread"]["id"].as_str().expect("native cold-read qualification").to_owned();
	let turn = native
		.client
		.turn_start(
			serde_json::json!({"threadId":thread,"input":[{"type":"text","text":"Save fixture input"}]}),
		)
		.await
		.expect("native cold-read qualification");

	loop {
		if matches!(native.events.recv().await.expect("native cold-read qualification"), ServerEvent::Notification { method, params } if method == "turn/completed" && params["threadId"] == thread && params["turn"]["id"] == turn["turn"]["id"])
		{
			break;
		}
	}

	drop(native);

	thread
}

async fn restart_and_submit(
	root: &DecodexRoot,
	profile: crate::account_launch::AttestedAppServerProfile,
	home: &Path,
) {
	let store = SqliteStore::open(&root.paths()).expect("reopen product store");
	let accounts = Arc::new(AccountService::new(
		store.clone(),
		Arc::new(SqliteCredentialStore::new(store.clone())),
		Arc::new(NoRefresh),
	));

	accounts
		.attest_callback_capability(profile.account_callback_attestation())
		.await
		.expect("restore account callback capability");

	let restarted = runtime(root, &store, accounts, profile).await;

	submit::assert_warning_history(&restarted, &store, home).await;
	submit::submit_inherited(
		&restarted,
		&store,
		home,
		"native-runtime-restarted",
		"62000000-0000-4000-8000-000000000002",
	)
	.await;
	submit::archive(&restarted, &store, home).await;

	restarted.begin_shutdown();
	restarted.wait_for_shutdown().await;
}

async fn enroll_numbered(
	store: &SqliteStore,
	service: &AccountService,
	home: &Path,
	number: u64,
) -> AccountId {
	let account = AccountId::new(format!("10000000-0000-4000-8000-{number:012}"))
		.expect("synthetic account enrollment");
	let workspace = if number == 1 {
		"workspace-fixture".to_owned()
	} else {
		format!("workspace-fixture-{number}")
	};
	let path = home.join("synthetic-credential.json");

	write_fixture_credentials(&path, &workspace);

	let identity =
		CommandIdentity::new(format!("cold-fixture-enroll-{number}"), b"synthetic enrollment")
			.expect("synthetic account enrollment");
	let AccountCommandReceiptClaim::Owned(lease) = store
		.reserve_account_command(&identity, AccountCommandKind::Enroll, account.as_str(), None)
		.await
		.expect("synthetic account enrollment")
	else {
		panic!("enrollment owner")
	};

	service
		.enroll_from_credential_file_command(
			lease,
			AccountOperationId::new(format!("20000000-0000-4000-8000-{number:012}"))
				.expect("synthetic account enrollment"),
			account.clone(),
			true,
			path.to_str().expect("synthetic account enrollment"),
			|result| {
				assert!(result.is_ok());

				Ok(serde_json::json!({"enrolled":true}))
			},
		)
		.await
		.expect("synthetic account enrollment");

	fs::remove_file(path).expect("synthetic account enrollment");

	account
}

async fn serve(
	listener: tokio::net::TcpListener,
	requests: Arc<std::sync::atomic::AtomicUsize>,
	metadata: Arc<std::sync::atomic::AtomicUsize>,
	expected_recap: Option<&str>,
) {
	serve_with_quota_fault(listener, requests, metadata, expected_recap, None).await;
}

async fn serve_with_quota_fault(
	listener: tokio::net::TcpListener,
	requests: Arc<std::sync::atomic::AtomicUsize>,
	metadata: Arc<std::sync::atomic::AtomicUsize>,
	expected_recap: Option<&str>,
	fault: Option<Arc<QuotaFault>>,
) {
	let mut title_requests = 0;
	let mut controls = desktop_controls::enabled().then(Provider::default);

	while let Ok((socket, _)) = listener.accept().await {
		let mut socket = tokio::io::BufReader::new(socket);
		let Some((first, path, length)) = read_fixture_headers(&mut socket).await else {
			continue;
		};
		let (status, content_type, body) = if first.starts_with("GET ")
			|| (first.starts_with("POST ")
				&& matches!(
					path.as_str(),
					"/backend-api/wham/usage/thread_usage/query"
						| "/backend-api/wham/statsig/bootstrap"
				)) {
			metadata.fetch_add(1, Ordering::AcqRel);

			metadata_response(&path)
		} else {
			assert!(
				first.starts_with("POST ") && path.ends_with("/responses"),
				"unexpected fixture inference route: {path}"
			);
			assert!((1..=2 * 1_024 * 1_024).contains(&length));

			let mut input = vec![0; length];

			socket.read_exact(&mut input).await.expect("loopback native backend");

			let input: Value = serde_json::from_slice(&input).expect("loopback native backend");
			let title = input.pointer("/text/format/schema/properties/title").is_some();
			// Background naming is a separate inference request, not a user-input replay.
			let serial = if title {
				title_requests += 1;

				usize::MAX - title_requests
			} else {
				requests.fetch_add(1, Ordering::AcqRel)
			};

			if let Some(controls) = &mut controls {
				let (status, content_type, body) = controls.respond(&input, title, serial);

				socket.get_mut().write_all(format!("HTTP/1.1 {status} Fixture\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",body.len()).as_bytes()).await.expect("desktop controls backend");

				continue;
			}

			assert_eq!(input["model"], "cold-native-model");
			assert_eq!(input["reasoning"]["effort"], "provider-effort");

			if !title && let Some(fault) = &fault {
				let expected = (serial > 0).then(|| {
					if fault.expect_fast.load(Ordering::Acquire) { "priority" } else { "ultrafast" }
				});

				assert_eq!(
					input["service_tier"].as_str(),
					expected,
					"actual provider tier must follow the admitted account"
				);
			} else {
				assert!(
					input.get("service_tier").is_none(),
					"cached priority must not override Standard"
				);
			}
			if !title
				&& let Some(fault) =
					fault.as_ref().filter(|fault| fault.pending.swap(false, Ordering::AcqRel))
			{
				write_quota_failure(&mut socket, fault).await;

				continue;
			}

			let held = if env::var_os("DECODEX_TEST_ACTIVE_SERVICE_SHUTDOWN").is_some() {
				Some("active")
			} else if env::var_os("DECODEX_TEST_NATIVE_SAMPLE").is_some()
				&& input.to_string().contains("Hold this sample until cancellation.")
			{
				Some("sample")
			} else {
				None
			};

			if let Some(witness) = held {
				hold_fixture_response(&mut socket, witness).await;

				continue;
			}

			if env::var_os("DECODEX_TEST_DESKTOP_TIMELINE").is_some()
				&& !title
				&& serial > 0
				&& input["text"]["format"]["type"] != "json_schema"
			{
				stream_desktop_timeline(&mut socket, serial).await;

				continue;
			}

			fixture_inference_response(&input, title, serial, expected_recap)
		};

		socket.get_mut().write_all(format!("HTTP/1.1 {status} Fixture\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",body.len()).as_bytes()).await.expect("loopback native backend");
	}
}

async fn stream_desktop_timeline(socket: &mut tokio::io::BufReader<TcpStream>, serial: usize) {
	let id = format!("timeline-{serial}");
	let reasoning =
		"Checking the current conversation. Verifying the response layout and its final state.";
	let chunks = if serial.is_multiple_of(2) {
		vec![
			"已完成检查。\n\n",
			"聊天正文保留原有阅读节奏。这个段落用于观察中英文混排、自动换行以及新文字到达时的滚动位置，",
			"不应突然跳动、重复整段内容，或把最后一行压到输入栏下面。\n\n",
			"- 锁定时只读，草稿不发送。\n",
			"- 工作过程中展示进度。\n",
			"- 完成后保留最终答复，过程可以再次展开。\n\n",
			"```text\nready → thinking → completed\n```\n\n",
			"这是独立测试会话。验证结束后移除测试数据，不改动正在执行的 Codex 会话。",
		]
	} else {
		vec![
			"The conversation keeps ",
			"its live output smooth.\n\n",
			"When work finishes, ",
			"the process folds away ",
			"and the final reply stays visible.",
		]
	};
	let answer = chunks.concat();
	let mut frames = vec![
		serde_json::json!({"type":"response.created","response":{"id":id}}),
		serde_json::json!({"type":"response.output_item.added","output_index":0,"item":{"type":"reasoning","id":"process","summary":[]}}),
		serde_json::json!({"type":"response.reasoning_summary_part.added","item_id":"process","output_index":0,"summary_index":0,"part":{"type":"summary_text","text":""}}),
	];

	for chunk in [
		"Checking the current conversation. ",
		"Verifying the response layout ",
		"and its final state.",
	] {
		frames.push(serde_json::json!({"type":"response.reasoning_summary_text.delta","item_id":"process","output_index":0,"summary_index":0,"delta":chunk}));
	}

	frames.extend([
		serde_json::json!({"type":"response.reasoning_summary_text.done","item_id":"process","output_index":0,"summary_index":0,"text":reasoning}),
		serde_json::json!({"type":"response.output_item.done","output_index":0,"item":{"type":"reasoning","id":"process","summary":[{"type":"summary_text","text":reasoning}]}}),
		serde_json::json!({"type":"response.output_item.added","output_index":1,"item":{"type":"message","id":"answer","role":"assistant","content":[]}}),
		serde_json::json!({"type":"response.content_part.added","item_id":"answer","output_index":1,"content_index":0,"part":{"type":"output_text","text":""}}),
	]);

	for chunk in chunks {
		frames.push(serde_json::json!({"type":"response.output_text.delta","item_id":"answer","output_index":1,"content_index":0,"delta":chunk}));
	}

	frames.extend([
		serde_json::json!({"type":"response.output_text.done","item_id":"answer","output_index":1,"content_index":0,"text":answer}),
		serde_json::json!({"type":"response.output_item.done","output_index":1,"item":{"type":"message","id":"answer","role":"assistant","content":[{"type":"output_text","text":answer}]}}),
		serde_json::json!({"type":"response.completed","response":{"id":id,"usage":{"input_tokens":20,"output_tokens":40,"total_tokens":60}}}),
	]);

	let data: Vec<_> = frames
		.iter()
		.map(|value| {
			format!(
				"event: {}\ndata: {value}\n\n",
				value["type"].as_str().expect("fixture event type")
			)
		})
		.collect();
	let length: usize = data.iter().map(String::len).sum();

	socket.get_mut().write_all(format!("HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {length}\r\nConnection: close\r\n\r\n").as_bytes()).await.expect("fixture response write");

	for frame in data {
		socket.get_mut().write_all(frame.as_bytes()).await.expect("fixture response write");

		time::sleep(Duration::from_millis(400)).await;
	}
}

async fn read_fixture_headers(
	socket: &mut tokio::io::BufReader<TcpStream>,
) -> Option<(String, String, usize)> {
	let mut first = String::new();

	if socket.read_line(&mut first).await.expect("loopback native backend") == 0 {
		return None;
	}

	let path = first.split_whitespace().nth(1).expect("loopback native backend").to_owned();
	let mut length = 0;

	loop {
		let mut line = String::new();

		assert!(socket.read_line(&mut line).await.expect("loopback native backend") > 0);

		if line == "\r\n" {
			break;
		}

		if let Some(value) = line.to_ascii_lowercase().strip_prefix("content-length:") {
			length = value.trim().parse::<usize>().expect("loopback native backend");
		}
	}

	Some((first, path, length))
}

async fn write_quota_failure(socket: &mut tokio::io::BufReader<TcpStream>, fault: &QuotaFault) {
	let frames = [
		serde_json::json!({"type":"response.created","response":{"id":"quota-fault"}}),
		serde_json::json!({"type":"response.output_item.done","item":{"type":"message","role":"assistant","id":"partial-quota-answer","content":[{"type":"output_text","text":"Partial result before quota exhaustion."}]}}),
	];
	let body = frames
		.iter()
		.map(|frame| {
			format!(
				"event: {}\ndata: {frame}\n\n",
				frame["type"].as_str().expect("synthetic quota response")
			)
		})
		.collect::<String>();

	socket
		.get_mut()
		.write_all(
			format!(
				"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\n{body}"
			)
			.as_bytes(),
		)
		.await
		.expect("synthetic quota response");
	fault.started.notify_one();
	fault.release.notified().await;

	let frame = serde_json::json!({"type":"response.failed","response":{"id":"quota-fault","error":{"code":"credit_balance_exhausted","message":"Synthetic account quota exhausted."}}});

	socket
		.get_mut()
		.write_all(format!("event: response.failed\ndata: {frame}\n\n").as_bytes())
		.await
		.expect("synthetic quota response");
}

async fn hold_fixture_response(socket: &mut tokio::io::BufReader<TcpStream>, witness: &str) {
	let home = PathBuf::from(env::var_os("DECODEX_TEST_ACCOUNT_HOME").expect("isolated home"));

	socket
		.get_mut()
		.write_all(
			b"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\n",
		)
		.await
		.expect("pending fixture response");

	fs::write(home.join(format!("{witness}-provider-started")), "pending\n")
		.expect("pending witness");

	let mut byte = [0];
	let read = socket.read(&mut byte).await;

	assert!(
		matches!(read, Ok(0))
			|| matches!(&read, Err(error) if error.kind() == std::io::ErrorKind::ConnectionReset),
		"provider did not observe cancellation: {read:?}"
	);

	fs::write(home.join(format!("{witness}-provider-closed")), "closed\n")
		.expect("closure witness");
}
