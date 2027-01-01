//! Opt-in installed-native qualification with a local Responses fixture and no credentials.

#[path = "agent_process_native_cold_settings_tests.rs"] pub(crate) mod cold_settings;

#[path = "agent_process_native_effort_tests.rs"] pub(in crate::account_launch) mod effort;

#[path = "agent_process_native_archive_tests.rs"] mod archive;
#[cfg(target_os = "macos")]
#[path = "agent_process_native_assistant_speed_tests.rs"]
mod assistant_speed;
#[path = "agent_process_native_audio_tests.rs"] mod audio;
#[path = "agent_process_native_capacity_tests.rs"] mod capacity;
#[path = "agent_process_native_catalog_tests.rs"] mod catalog;
#[path = "agent_process_native_catalog_auth_tests.rs"] mod catalog_auth;
#[path = "agent_process_native_code_mode_tests.rs"] mod code_mode;
#[path = "agent_process_native_compaction_tests.rs"] mod compaction;
#[path = "agent_process_native_config_recovery_tests.rs"] mod config_recovery;
#[path = "agent_process_native_context_tests.rs"] mod context;
#[path = "agent_process_native_detail_tests.rs"] mod detail;
#[path = "agent_process_native_discovery_tests.rs"] mod discovery;
#[path = "agent_process_native_file_approval_tests.rs"] mod file_approval;
#[path = "agent_process_native_file_image_tests.rs"] mod file_image;
#[path = "agent_process_native_flex_tests.rs"] mod flex;
#[path = "agent_process_native_folder_trust_tests.rs"] mod folder_trust;
#[path = "agent_process_native_goal_tests.rs"] mod goals;
#[path = "agent_process_native_history_recovery_tests.rs"] mod history_recovery;
#[path = "agent_process_native_hook_settings_tests.rs"] mod hook_settings;
#[path = "agent_process_native_image_storage_tests.rs"] mod image_storage;
#[cfg(target_os = "macos")]
#[path = "agent_process_native_layerfs_tests.rs"]
mod layerfs;
#[path = "agent_process_native_lookup_tests.rs"] mod lookup;
#[path = "agent_process_native_mcp_output_tests.rs"] mod mcp_output;
#[path = "agent_process_native_mcp_progress_tests.rs"] mod mcp_progress;
#[path = "agent_process_native_mcp_sharing_tests.rs"] mod mcp_sharing;
#[cfg(unix)]
#[path = "agent_process_native_mcp_socket_tests.rs"]
mod mcp_socket;
#[path = "agent_process_native_memory_tests.rs"] mod memory;
#[path = "agent_process_native_misalignment_tests.rs"] mod misalignment;
#[path = "agent_process_native_model_access_tests.rs"] mod model_access;
#[path = "agent_process_native_model_recovery_tests.rs"] mod model_recovery;
#[path = "agent_process_native_model_tests.rs"] mod models;
#[path = "agent_process_native_ordinary_effort_tests.rs"] mod ordinary_effort;
#[path = "agent_process_native_permission_tests.rs"] mod permissions;
#[path = "agent_process_native_prediction_tests.rs"] mod prediction;
#[path = "agent_process_native_project_sync_tests.rs"] mod project_sync;
#[path = "agent_process_native_project_work_tests.rs"] mod project_work;
#[path = "agent_process_native_read_state_tests.rs"] mod read_state;
#[path = "agent_process_native_realtime_tests.rs"] mod realtime;
#[path = "agent_process_native_reasoning_tests.rs"] mod reasoning;
#[path = "agent_process_native_recap_service_tests.rs"] mod recap_service;
#[path = "agent_process_native_registration_tests.rs"] mod registration;
#[path = "agent_process_native_reviewer_tests.rs"] mod reviewer;
#[path = "agent_process_native_sample_tests.rs"] mod sample;
#[path = "agent_process_native_skills_tests.rs"] mod skills;
#[path = "agent_process_native_steer_tests.rs"] mod steer;
#[path = "agent_process_native_structured_tests.rs"] mod structured;
#[path = "agent_process_native_summary_tests.rs"] mod summary;
#[path = "agent_process_native_upgrade_tests.rs"] mod upgrade;
#[path = "agent_process_native_usage_tests.rs"] mod usage;

use std::{
	collections::HashSet,
	env,
	ffi::OsStr,
	fs,
	io::BufRead,
	path::Path,
	process::{Child, Command, Stdio},
	thread,
	time::{Duration, Instant},
};

use base64::Engine as _;
use serde_json::json;
use tokio::{
	io::{AsyncBufReadExt as _, AsyncReadExt as _, AsyncWriteExt as _},
	sync::Notify,
	time,
};

use crate::{
	account_launch::agent_process::{
		AccountBinding, AgentProcessBridge, AppServerClient, Arc, AtomicBool, ClientError,
		InboundFrame, JoinHandle, Ordering, ServerEvent, Value, Write, mpsc, mpsc::Receiver,
	},
	agent::{AgentConfig, timeline, timeline::media::Transfers},
	agent_usage_estimate::{Source, SourceKey},
};
use decodex_core::{AccountId, DecodexRoot, ProcessGenerationId};
use decodex_database::SqliteStore;
use decodex_protocol::{
	AgentMediaRequest, AgentMediaResult, AgentTimelineContent, AgentTimelineEntry, EntityId,
};

const PNG: &str = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR4nGP4z8DwHwAFAAH/iZk9HQAAAABJRU5ErkJggg==";

struct NativeChild(Child);
impl Drop for NativeChild {
	fn drop(&mut self) {
		let _ = self.0.kill();
		let _ = self.0.wait();
	}
}

struct NativeSession {
	child: NativeChild,
	reader: Option<JoinHandle<()>>,
	bridge: AgentProcessBridge,
	client: AppServerClient,
	events: Receiver<ServerEvent>,
}
impl NativeSession {
	fn start(binary: &OsStr, home: &Path) -> Self {
		Self::with_capabilities(
			binary,
			home,
			decodex_codex::app_server_client::InitializeCapabilities::default(),
		)
	}

	fn with_capabilities(
		binary: &OsStr,
		home: &Path,
		capabilities: decodex_codex::app_server_client::InitializeCapabilities,
	) -> Self {
		Self::with_arguments(binary, home, capabilities, &["app-server"])
	}

	fn with_arguments(
		binary: &OsStr,
		home: &Path,
		capabilities: decodex_codex::app_server_client::InitializeCapabilities,
		arguments: &[&str],
	) -> Self {
		let mut child = NativeChild(
			Command::new(binary)
				.args(arguments)
				.env_clear()
				.env("HOME", home)
				.env("CODEX_HOME", home)
				.env("PATH", "/usr/bin:/bin:/usr/sbin:/sbin")
				.current_dir(home)
				.stdin(Stdio::piped())
				.stdout(Stdio::piped())
				.stderr(Stdio::null())
				.spawn()
				.expect("native session setup"),
		);
		let mut stdin = child.0.stdin.take().expect("native session setup");
		let stdout = child.0.stdout.take().expect("native session setup");
		let (send, receive) = std::sync::mpsc::sync_channel(64);
		let ready = Arc::new(Notify::new());
		let reader_ready = Arc::clone(&ready);
		let reader = thread::spawn(move || {
			for line in std::io::BufReader::new(stdout).lines() {
				let Ok(line) = line else { break };

				if send.send(InboundFrame::fixture(line.as_bytes())).is_err() {
					break;
				}

				reader_ready.notify_one();
			}

			drop(send);

			reader_ready.notify_one();
		});

		writeln!(stdin, "{}", serde_json::json!({"id":1,"method":"initialize","params":{"clientInfo":{"name":"decodex_native_history_test","version":"0.1"},"capabilities":capabilities}})).expect("native session setup");

		let deadline = Instant::now() + Duration::from_secs(15);

		loop {
			let frame = receive
				.recv_timeout(deadline.saturating_duration_since(Instant::now()))
				.expect("native session setup")
				.into_contiguous();
			let value: Value = serde_json::from_slice(&frame).expect("native session setup");

			if value["id"] == 1 {
				assert!(value.get("result").is_some(), "native initialization failed");

				break;
			}
		}

		writeln!(stdin, "{}", serde_json::json!({"method":"initialized"}))
			.expect("native session setup");

		let binding = AccountBinding::fixture(
			AccountId::new("10000000-0000-4000-8000-000000000001").expect("native session setup"),
			home.into(),
		);
		let (bridge, client, events) = AgentProcessBridge::start(
			Box::new(stdin),
			receive,
			ready,
			binding,
			Arc::new(AtomicBool::new(false)),
			2,
			vec![],
		)
		.expect("native session setup");

		Self { child, reader: Some(reader), bridge, client, events }
	}
}

impl Drop for NativeSession {
	fn drop(&mut self) {
		self.bridge.close();

		let _ = self.child.0.kill();
		let _ = self.child.0.wait();

		if let Some(reader) = self.reader.take() {
			let _ = reader.join();
		}
	}
}

fn start_read_only_agent(binary: &OsStr, home: &Path) -> (SqliteStore, NativeSession, AgentConfig) {
	let root = DecodexRoot::new(
		home.canonicalize().expect("resolve the temporary agent home").join("state"),
	)
	.expect("create the test state root");

	root.paths().ensure_layout().expect("prepare the test state directories");

	let store = SqliteStore::open(&root.paths()).expect("open the test database");
	let session = NativeSession::start(binary, home);
	let mut config =
		AgentConfig::new("gpt-5.6-sol".into(), "medium".into(), home.display().to_string());

	config.sandbox = "read-only".into();
	config.approval_policy = serde_json::json!("never");

	(store, session, config)
}

#[tokio::test]
#[ignore = "requires explicit DECODEX_TEST_CODEX_BINARY; isolated native history qualification"]
async fn installed_native_history_reads_cross_retained_bridge_without_new_model_work() {
	let unfiltered = qualify_notification_media(false).await;
	let filtered = qualify_notification_media(true).await;

	assert_eq!(filtered, unfiltered, "notification filtering changed model images");
}

async fn qualify_notification_media(omit_media: bool) -> Vec<Vec<Value>> {
	let binary = env::var_os("DECODEX_TEST_CODEX_BINARY").expect("explicit native binary");

	assert!(std::path::Path::new(&binary).is_absolute());

	let home = tempfile::tempdir().expect("native notification media fixture");
	let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
		.await
		.expect("native notification media fixture");
	let address = listener.local_addr().expect("native notification media fixture");
	let requests = Arc::new(std::sync::atomic::AtomicUsize::new(0));
	let bodies = Arc::new(std::sync::Mutex::new(Vec::new()));
	let backend = tokio::spawn(serve_fixture(
		listener,
		Arc::clone(&requests),
		None,
		Some(Arc::clone(&bodies)),
		None,
		|serial| serde_json::json!({"type":"message","role":"assistant","id":format!("answer-{serial}"),"content":[{"type":"output_text","text":"Native bridge answer"}]}),
	));

	fs::write(home.path().join("config.toml"), format!("model = \"gpt-5.6-sol\"\nmodel_provider = \"fixture\"\ncli_auth_credentials_store = \"file\"\n[model_providers.fixture]\nname = \"Isolated history fixture\"\nbase_url = \"http://{address}\"\nwire_api = \"responses\"\nrequires_openai_auth = false\nsupports_websockets = false\n[features]\nomit_app_server_notification_media = {omit_media}\n")).expect("native notification media fixture");

	let mut session = NativeSession::start(&binary, home.path());
	let (id, before) = time::timeout(Duration::from_secs(30), async {
		let client = &session.client;
		let started = client.thread_start(serde_json::json!({"cwd":home.path(),"historyMode":"paginated","approvalPolicy":"never","sandbox":"read-only"})).await.expect("native notification media fixture");
		let id = started["thread"]["id"].as_str().expect("native notification media fixture");

		assert!(matches!(client.thread_timeline_page(id, None, 30).await,
			Err(ClientError::Remote(error)) if error.code == -32_601));

		let read = client.thread_read(serde_json::json!({"threadId":id,"includeTurns":false})).await.expect("native notification media fixture");

		assert_eq!(read["thread"]["id"], id);
		assert_eq!(read["thread"]["historyMode"], "paginated");

		qualify_history(client, &mut session.events, id, &requests, omit_media).await;

		(id.to_owned(), read_history(client, id, &requests).await)
	}).await.expect("native notification media fixture");

	drop(session);

	let reopened = NativeSession::start(&binary, home.path());
	let after =
		time::timeout(Duration::from_secs(30), read_history(&reopened.client, &id, &requests))
			.await
			.expect("native notification media fixture");

	assert_eq!(
		serde_json::to_value(before).expect("native notification media fixture"),
		serde_json::to_value(after).expect("native notification media fixture"),
		"restart changed native history"
	);

	let model_images = {
		let bodies = bodies.lock().expect("native notification media fixture");

		assert_eq!(bodies.len(), 2);

		bodies
			.iter()
			.enumerate()
			.map(|(turn_index, body)| {
				let images = body["input"]
					.as_array()
					.expect("native notification media fixture")
					.iter()
					.filter(|item| item["role"] == "user")
					.filter_map(|item| item["content"].as_array())
					.flatten()
					.filter(|part| part["type"] == "input_image")
					.cloned()
					.collect::<Vec<_>>();

				assert_eq!(images.len(), turn_index + 1, "native model request lost user image");

				images
			})
			.collect()
	};

	drop(reopened);

	backend.abort();

	model_images
}

async fn qualify_history(
	client: &AppServerClient,
	events: &mut Receiver<ServerEvent>,
	thread_id: &str,
	requests: &std::sync::atomic::AtomicUsize,
	omit_media: bool,
) {
	for text in ["First native history input", "Second native history input"] {
		let turn = client
			.turn_start(serde_json::json!({"threadId":thread_id,"input":[{"type":"text","text":text},{"type":"image","url":format!("data:image/png;base64,{PNG}")}]}))
			.await
			.expect("native history fixture operation");
		let mut user_events = HashSet::new();

		loop {
			let event = events.recv().await.expect("native event stream");

			if let ServerEvent::Notification { method, params } = &event
				&& matches!(method.as_str(), "item/started" | "item/completed")
				&& params["threadId"] == thread_id
				&& params["turnId"] == turn["turn"]["id"]
				&& params["item"]["type"] == "userMessage"
			{
				let content = params["item"]["content"]
					.as_array()
					.expect("native notification media fixture");

				assert_eq!(content.iter().any(|part| part["type"] == "image"), !omit_media);
				assert!(content.iter().any(|part| part["text"] == text));

				user_events.insert(method.clone());
			}
			if let ServerEvent::Notification { method, params } = event
				&& method == "turn/completed"
				&& params["threadId"] == thread_id
				&& params["turn"]["id"] == turn["turn"]["id"]
			{
				assert_eq!(params["turn"]["status"], "completed");

				break;
			}
		}

		assert_eq!(user_events.len(), 2, "both user item notifications must be observed");
	}

	assert_eq!(requests.load(Ordering::Acquire), 2);

	read_history(client, thread_id, requests).await;
}

async fn read_history(
	client: &AppServerClient,
	thread_id: &str,
	requests: &std::sync::atomic::AtomicUsize,
) -> Vec<AgentTimelineEntry> {
	let mut cursor = None;
	let mut entries = Vec::new();
	let mut cursors = HashSet::new();

	for _ in 0..20 {
		let page = client
			.thread_timeline_page(thread_id, cursor.as_deref(), 1)
			.await
			.expect("native history fixture operation");
		let projected =
			timeline::project(thread_id, &page).expect("native history fixture operation");

		assert_eq!(projected.entries.len(), 1);

		entries.extend(projected.entries);

		cursor = projected.next_cursor;

		let Some(value) = cursor.as_ref() else { break };

		assert!(cursors.insert(value.clone()), "native cursor cycle");
	}

	assert!(cursor.is_none(), "bounded history must reach its beginning");
	assert_eq!(entries.len(), 8, "two starts, user messages, answers and completions");

	let text = serde_json::to_string(&entries).expect("native history fixture operation");

	assert!(text.contains("First native history input"));
	assert!(text.contains("Second native history input"));
	assert!(text.contains("Native bridge answer"));

	let markdown = client.thread_markdown_transcript(thread_id).await.expect("complete export");

	assert_eq!(markdown.matches("[Image attachment]").count(), 2);
	assert_eq!(markdown.matches("Native bridge answer").count(), 2);
	assert!(!markdown.contains(PNG));
	assert!(
		markdown.find("First native history input").expect("first input in transcript")
			< markdown.find("Second native history input").expect("second input in transcript")
	);

	let page = client
		.search_threads(
			serde_json::json!({"searchTerm":"First native history input","archived":false,"limit":1}),
			|_| async {},
		)
		.await
		.expect("streaming search across the retained account bridge");

	assert_eq!(page["data"][0]["thread"]["id"], thread_id);
	assert!(
		page["data"][0]["snippet"]
			.as_str()
			.is_some_and(|s| s.contains("First native history input"))
	);

	qualify_media(client, thread_id, &entries).await;

	assert_eq!(requests.load(Ordering::Acquire), 2, "history reads started model work");

	entries
}

async fn qualify_media(client: &AppServerClient, thread_id: &str, entries: &[AgentTimelineEntry]) {
	let (turn_id, item_id, index) = entries
		.iter()
		.find_map(|entry| {
			let AgentTimelineContent::Item { turn_id, item_id, attachments, .. } = &entry.content
			else {
				return None;
			};

			attachments.first().map(|media| (turn_id, item_id, media.index))
		})
		.expect("native user image descriptor");

	assert_eq!(index, 1, "image retains its original user content index");

	let request = AgentMediaRequest {
		work_id: EntityId::new("work").expect("native history fixture operation"),
		thread_id: EntityId::new(thread_id).expect("native history fixture operation"),
		turn_id: EntityId::new(turn_id).expect("native history fixture operation"),
		item_id: EntityId::new(item_id).expect("native history fixture operation"),
		index,
		offset: 0,
		fingerprint: None,
	};
	let result = Transfers::default()
		.read(
			|| {
				let client = client.clone();

				async move {
					Some(Source {
						key: SourceKey {
							history_revision: client.history_revision(),
							generation: ProcessGenerationId::new(
								"10000000-0000-4000-8000-000000000002",
							)
							.expect("native history fixture operation"),
							account: AccountId::new("10000000-0000-4000-8000-000000000001")
								.expect("native history fixture operation"),
							revision: 1,
							thread: thread_id.into(),
							work: "work".into(),
						},
						client,
					})
				}
			},
			|_| None,
			&request,
		)
		.await;
	let AgentMediaResult::Available { bytes, total_bytes, mime_type, .. } = result else {
		panic!("native source image did not resolve through the retained bridge: {result:?}");
	};

	assert_eq!(mime_type, "image/png");
	assert_eq!(
		bytes,
		base64::engine::general_purpose::STANDARD
			.decode(PNG)
			.expect("native history fixture operation")
	);
	assert_eq!(total_bytes as usize, bytes.len());
}

async fn serve(listener: tokio::net::TcpListener, requests: Arc<std::sync::atomic::AtomicUsize>) {
	serve_with_effort(listener, requests, None).await;
}

async fn serve_with_effort(
	listener: tokio::net::TcpListener,
	requests: Arc<std::sync::atomic::AtomicUsize>,
	effort: Option<&str>,
) {
	serve_fixture(listener, requests, effort, None, None, |serial| serde_json::json!({"type":"message","role":"assistant","id":format!("answer-{serial}"),"content":[{"type":"output_text","text":"Native bridge answer"}]})).await;
}

async fn serve_fixture(
	listener: tokio::net::TcpListener,
	requests: Arc<std::sync::atomic::AtomicUsize>,
	effort: Option<&str>,
	bodies: Option<Arc<std::sync::Mutex<Vec<Value>>>>,
	usage: Option<Value>,
	output: impl Fn(usize) -> Value,
) {
	serve_fixture_usage(listener, requests, effort, bodies, |_| usage.clone().unwrap_or_else(|| serde_json::json!({"extra":{"fixture":"native-usage"},"input_tokens":0,"output_tokens":0,"total_tokens":0})), output).await;
}

async fn serve_fixture_usage(
	listener: tokio::net::TcpListener,
	requests: Arc<std::sync::atomic::AtomicUsize>,
	effort: Option<&str>,
	bodies: Option<Arc<std::sync::Mutex<Vec<Value>>>>,
	usage: impl Fn(usize) -> Value,
	output: impl Fn(usize) -> Value,
) {
	serve_fixture_frames(listener, requests, effort, bodies, |serial| {
			let id = format!("fixture-{serial}");
			let output = output(serial);
			let items = output.as_array().cloned().unwrap_or_else(|| vec![output]);
			let mut frames = vec![serde_json::json!({"type":"response.created","response":{"id":id}})];

			frames.extend(
				items.into_iter().map(|item| serde_json::json!({"type":"response.output_item.done","item":item})),
			);
			frames.extend([
				serde_json::json!({"type":"response.completed","response":{"id":id,"usage_metadata":{"amount":"0.12345678901234567890"},"usage":usage(serial)}}),
			]);

			frames
		}).await;
}

async fn serve_fixture_frames(
	listener: tokio::net::TcpListener,
	requests: Arc<std::sync::atomic::AtomicUsize>,
	effort: Option<&str>,
	bodies: Option<Arc<std::sync::Mutex<Vec<Value>>>>,
	frames: impl Fn(usize) -> Vec<Value>,
) {
	while let Ok((socket, _)) = listener.accept().await {
		let mut socket = tokio::io::BufReader::new(socket);
		let mut length = 0;

		loop {
			let mut line = String::new();

			assert!(
				socket.read_line(&mut line).await.expect("HTTP header") > 0,
				"truncated HTTP header"
			);

			if line == "\r\n" {
				break;
			}

			if let Some(value) = line.to_ascii_lowercase().strip_prefix("content-length:") {
				length = value.trim().parse::<usize>().expect("HTTP content length");
			}
		}

		assert!((1..=2 * 1_024 * 1_024).contains(&length));

		let mut body = vec![0; length];

		socket.read_exact(&mut body).await.expect("native history fixture operation");

		let body: Value = serde_json::from_slice(&body).expect("Responses request JSON");

		if let Some(effort) = effort {
			assert_eq!(body["reasoning"]["effort"], effort);

			let metadata: Value = serde_json::from_str(
				body["client_metadata"]["x-codex-turn-metadata"].as_str().expect("turn metadata"),
			)
			.expect("metadata JSON");

			assert_eq!(metadata["turn_trigger"], "user");
			assert!(metadata["thread_id"].as_str().is_some_and(|id| !id.is_empty()));
			assert!(metadata["turn_id"].as_str().is_some_and(|id| !id.is_empty()));
		}
		if let Some(bodies) = &bodies {
			bodies.lock().expect("fixture bodies").push(body);
		}

		let serial = requests.fetch_add(1, Ordering::AcqRel);
		let frames = frames(serial);
		let data = frames
			.iter()
			.map(|v| {
				format!("event: {}\ndata: {v}\n\n", v["type"].as_str().expect("SSE event type"))
			})
			.collect::<String>();
		let response = format!(
			"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{data}",
			data.len()
		);

		socket
			.get_mut()
			.write_all(response.as_bytes())
			.await
			.expect("native history fixture operation");
	}
}
