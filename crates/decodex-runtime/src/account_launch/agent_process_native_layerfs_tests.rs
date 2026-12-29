//! Opt-in macOS contract for the LayerFS and Codex boundary. No account or checkout is used.
use std::{
	collections::HashSet,
	env, fs,
	path::{Path, PathBuf},
	sync::{Arc, Mutex, atomic::AtomicUsize},
	thread,
	time::Duration,
};

use serde_json::Value;
use tempfile::TempDir;
use tokio::{net::TcpListener, time};

use crate::{
	account_launch::{
		agent_process::native_tests::{self, NativeSession, ServerEvent},
		process::APP_SERVER_ARGS,
	},
	layerfs_fixture,
};
use decodex_codex::app_server_client::InitializeCapabilities;

const PROJECT: &str = "local/itinerary";

struct LayerFs {
	binary: PathBuf,
	root: TempDir,
}
impl LayerFs {
	fn new() -> Self {
		let binary =
			PathBuf::from(env::var_os("DECODEX_TEST_LAYERFS_BINARY").expect("LayerFS CLI path"));

		assert!(binary.is_absolute() && binary.is_file());

		// Native permission profiles can grant shared scratch space. Use a private sibling pair.
		let parent = env::var_os("DECODEX_TEST_LAYERFS_PARENT")
			.or_else(|| env::var_os("HOME"))
			.expect("private fixture parent");
		let parent = fs::canonicalize(parent).expect("fixture parent");
		let root = tempfile::tempdir_in(parent).expect("fixture directory");
		let fixture = Self { binary, root };
		let home = fixture.call(&["home", "init"]);

		assert_eq!(
			home["home"],
			serde_json::json!(fixture.root.path().join("store/home")),
			"{home}"
		);
		assert_eq!(fixture.call(&["store", "create", "local"])["ok"], true);

		fixture
	}

	fn call(&self, args: &[&str]) -> Value {
		let out = layerfs_fixture::cli(&self.binary, self.root.path(), args)
			.output()
			.expect("run LayerFS");
		let data = if out.stdout.is_empty() { &out.stderr } else { &out.stdout };
		let answer: Value = serde_json::from_slice(data)
			.unwrap_or_else(|_| panic!("{args:?}: {}", String::from_utf8_lossy(data)));

		assert_eq!(out.status.success(), answer.get("error").is_none(), "{args:?}: {answer}");

		answer
	}

	fn mount(&mut self, name: &str, base: &str) -> PathBuf {
		let dir = self.root.path().join(name);

		fs::create_dir(&dir).expect("empty mount point");

		assert_eq!(
			self.call(&["branch", "fork", PROJECT, name, "main", "--at", base])["commit"],
			base
		);

		// Never recursively remove an active mount, even if a check fails.
		self.root.disable_cleanup(true);

		let receipt = self.call(&[
			"workspace",
			"mount",
			PROJECT,
			name,
			"--host",
			"--name",
			name,
			"--path",
			dir.to_str().expect("mount path"),
			"--detail",
		]);
		let handle = format!("host:{name}");

		assert_eq!(receipt["workspace"], handle, "{receipt}");
		assert_eq!(receipt["branch"], name);
		assert_eq!(receipt["path"], serde_json::json!(dir));
		assert_eq!(receipt["commit"], base);

		let list = self.call(&["workspace", "list", "--detail"]);
		let mounted = list["items"]
			.as_array()
			.expect("mounted workspaces")
			.iter()
			.find(|row| row["workspace"] == handle)
			.expect("live mount");

		assert_eq!(mounted["project"], PROJECT);
		assert_eq!(mounted["id"].as_str().expect("mount identity"), receipt["id"]);
		assert_eq!(self.call(&["workspace", "doctor", &handle])["ok"], true);
		assert_eq!(fs::read_to_string(dir.join("route.md")).expect("mounted route"), "Draft\n");

		dir
	}

	fn finish(&mut self, base: &str) {
		assert_eq!(self.call(&["workspace", "unmount", "host:west"])["error"], "Dirty");

		for handle in ["host:west", "host:east"] {
			let result = self.call(&["workspace", "commit", handle, "--expected", base]);

			assert!(result["commit"].is_string(), "{result}");
			assert_eq!(self.call(&["workspace", "unmount", handle])["ok"], true);
			assert_eq!(self.call(&["workspace", "doctor", handle])["error"], "NotFound");
		}

		assert!(
			layerfs_fixture::wait_for_idle(&self.binary, self.root.path()),
			"LayerFS still owns {}",
			self.root.path().display()
		);

		self.root.disable_cleanup(false);
	}
}

impl Drop for LayerFs {
	fn drop(&mut self) {
		if thread::panicking() {
			// Only the two disposable mounts in this test's private home can exist here.
			for handle in ["host:west", "host:east"] {
				let _ = layerfs_fixture::cli(
					&self.binary,
					self.root.path(),
					&["workspace", "unmount", handle, "--discard"],
				)
				.output();
			}

			if layerfs_fixture::wait_for_idle(&self.binary, self.root.path()) {
				self.root.disable_cleanup(false);
			} else {
				eprintln!("Check the isolated LayerFS home at {}", self.root.path().display());
			}
		}
	}
}

fn response(request: &Value, serial: usize) -> Value {
	let input = request["input"].as_array().expect("native input");

	if input.last().is_some_and(|v| v["type"] == "function_call_output") {
		return serde_json::json!({"type":"message","role":"assistant","id":format!("answer-{serial}"),
			"content":[{"type":"output_text","text":"Done"}]});
	}

	let child = request["client_metadata"]["x-codex-parent-thread-id"].is_string();
	let task = input.last().expect("task").to_string();

	if !child && task.contains("Delegate") {
		return serde_json::json!({"type":"function_call","namespace":"collaboration","name":"spawn_agent",
			"call_id":"helper","arguments":serde_json::json!({"task_name":"west","message":"Write the west route.","fork_turns":"none"}).to_string()});
	}

	// Use the default native cwd. Check the effective read and write grants on each turn.
	let (action, peer, evidence) = if child {
		("printf 'West\\n' > route.md", "east", "helper.txt")
	} else if task.contains("Resume") {
		("cat route.md > resumed.txt", "west", "resume.txt")
	} else {
		("printf 'East\\n' > route.md", "west", "peer.txt")
	};
	let cmd = format!(
		"{action} && ! cat ../{peer}/route.md && ! (printf wrong > ../{peer}/escaped) && printf blocked > {evidence}"
	);

	serde_json::json!({"type":"function_call","name":"exec_command","call_id":format!("exec-{serial}"),
		"arguments":serde_json::json!({"cmd":cmd,"login":false}).to_string()})
}

fn binding(path: &Path) -> Value {
	serde_json::json!({"cwd":path,"runtimeWorkspaceRoots":[path],"approvalPolicy":"never","permissions":"itinerary"})
}

async fn exercise(session: &mut NativeSession, tasks: &[(&Value, &Path, &str)], helpers: usize) {
	let mut writers = HashSet::new();

	for &(info, path, prompt) in tasks {
		assert_eq!(info["cwd"], serde_json::json!(path));
		assert_eq!(info["thread"]["cwd"], serde_json::json!(path));
		assert_eq!(
			info["thread"]["environments"][0]["runtimeWorkspaceRoots"],
			serde_json::json!([path])
		);
		assert_eq!(info["activePermissionProfile"]["id"], "itinerary");

		let id = info["thread"]["id"].as_str().expect("writer thread");

		assert!(writers.insert(id.to_owned()), "a writer reused a peer thread");

		session
			.client
			.turn_start(serde_json::json!({"threadId":id,"input":[{"type":"text","text":prompt}]}))
			.await
			.expect("start turn");
	}

	let mut completed = HashSet::new();

	time::timeout(Duration::from_secs(30), async {
		while completed.len() < writers.len() + helpers {
			if let ServerEvent::Notification { method, params } =
				session.events.recv().await.expect("next event")
				&& method == "turn/completed"
			{
				assert_eq!(params["turn"]["status"], "completed", "{params}");

				completed.insert(params["threadId"].as_str().expect("completed thread").to_owned());
			}
		}
	})
	.await
	.expect("native task completion");

	assert!(writers.is_subset(&completed));
}

async fn write_routes(west: &Path, east: &Path) {
	let binary = env::var_os("DECODEX_TEST_CODEX_BINARY").expect("explicit native binary");
	let binary = fs::canonicalize(binary).expect("resolve native executable");
	let executable = serde_json::json!(binary);
	let home = tempfile::tempdir().expect("isolated Codex profile");
	let listener = TcpListener::bind("127.0.0.1:0").await.expect("loopback provider");
	let address = listener.local_addr().expect("loopback address");
	let bodies = Arc::new(Mutex::new(Vec::new()));
	let input = Arc::clone(&bodies);
	let backend = tokio::spawn(native_tests::serve_fixture(
		listener,
		Arc::new(AtomicUsize::new(0)),
		None,
		Some(bodies),
		None,
		move |serial| response(&input.lock().expect("requests")[serial], serial),
	));

	fs::write(
		home.path().join("config.toml"),
		format!(
			r#"
model = "gpt-5.4"
model_provider = "fixture"
default_permissions = "itinerary"
[permissions.itinerary.filesystem]
":minimal" = "read"
":workspace_roots" = "write"
{executable} = "read"
[permissions.itinerary.network]
enabled = false
[features]
multi_agent_v2 = true
enable_request_compression = false
[model_providers.fixture]
name = "Local fixture"
base_url = "http://{address}/v1"
wire_api = "responses"
requires_openai_auth = false
supports_websockets = false
"#
		),
	)
	.expect("isolated config");

	let start = || {
		NativeSession::with_arguments(
			binary.as_os_str(),
			home.path(),
			InitializeCapabilities::for_agent(),
			&APP_SERVER_ARGS,
		)
	};
	let mut session = start();
	// Keep independent drafts out of each other's conversation history.
	let parent = session.client.thread_start(binding(west)).await.expect("start west thread");
	let peer = session.client.thread_start(binding(east)).await.expect("start east thread");

	exercise(
		&mut session,
		&[(&parent, west, "Delegate to the west helper."), (&peer, east, "Write the east route.")],
		1,
	)
	.await;
	drop(session);

	let mut session = start();
	let mut params = binding(east);

	params["threadId"] = peer["thread"]["id"].clone();

	let resumed = session.client.thread_resume(params).await.expect("resume east thread");

	assert_eq!(resumed["thread"]["id"], peer["thread"]["id"]);

	exercise(&mut session, &[(&resumed, east, "Resume the east route.")], 0).await;

	backend.abort();
}

#[tokio::test]
#[ignore = "requires DECODEX_TEST_LAYERFS_BINARY and DECODEX_TEST_CODEX_BINARY on macOS"]
async fn layerfs_isolates_native_writers_and_preserves_reviewed_results() {
	let mut fs = LayerFs::new();
	let source = fs.root.path().join("material");

	fs::create_dir(&source).expect("fixture input");
	fs::write(source.join("route.md"), "Draft\n").expect("one shared route");

	let seed = fs.call(&["project", "init", PROJECT, source.to_str().expect("source path")]);
	let base = seed["commit"].as_str().expect("input commit");
	let west = fs.mount("west", base);
	let east = fs.mount("east", base);

	write_routes(&west, &east).await;

	assert_eq!(fs::read_to_string(west.join("route.md")).unwrap(), "West\n");
	assert_eq!(fs::read_to_string(east.join("route.md")).unwrap(), "East\n");
	assert_eq!(fs::read_to_string(east.join("resumed.txt")).unwrap(), "East\n");

	for (dir, file) in [(&west, "helper.txt"), (&east, "peer.txt"), (&east, "resume.txt")] {
		assert_eq!(fs::read_to_string(dir.join(file)).unwrap(), "blocked");
		assert!(!dir.join("escaped").exists());
	}

	fs.finish(base);

	let head = |name: &str| {
		fs.call(&["branch", "get", PROJECT, name])["commit"]
			.as_str()
			.expect("branch head")
			.to_owned()
	};
	let reviewed = head("west");
	let other = head("east");
	let merge = fs.call(&[
		"branch",
		"merge",
		PROJECT,
		"west",
		"east",
		"--into",
		"combined",
		"--expected",
		&reviewed,
	]);

	assert_eq!(merge["error"], "Conflict");
	assert_eq!(merge["conflicts"], serde_json::json!(["/route.md"]));
	assert_eq!(head("main"), base);

	// A new edit after assessment must stay out of the publication.
	let edit = fs.call(&[
		"file",
		"write",
		PROJECT,
		"west",
		"/route.md",
		"--from",
		source.join("route.md").to_str().unwrap(),
		"--expected",
		&reviewed,
	]);

	assert_ne!(edit["commit"].as_str().unwrap(), reviewed);

	let publish = |name: &str, at: &str| {
		fs.call(&["branch", "publish", PROJECT, name, "--at", at, "--expected", base])
	};
	let receipt = publish("west", &reviewed);

	assert_eq!(publish("east", &other)["error"], "Conflict");
	assert_eq!(head("east"), other);
	assert_eq!(receipt["commit"], head("main"));
	assert_eq!(fs.call(&["file", "read", PROJECT, "main", "/route.md"])["text"], "West\n");
	assert_eq!(fs::read_to_string(source.join("route.md")).unwrap(), "Draft\n");
}

#[tokio::test]
#[ignore = "requires signed Codex and LayerFS on macOS"]
async fn layerfs_managed_writers_deliver_separate_results() {
	use decodex_core::work::ResultSource;
	use serde_json::json;
	let mut home = tempfile::tempdir_in(
		env::var_os("DECODEX_TEST_LAYERFS_PARENT").or_else(|| env::var_os("HOME")).unwrap(),
	)
	.unwrap();
	let backend = draft_backend(&home).await;
	let mut session = NativeSession::with_arguments(
		&env::var_os("DECODEX_TEST_CODEX_BINARY").unwrap(),
		home.path(),
		InitializeCapabilities::for_agent(),
		&APP_SERVER_ARGS,
	);
	let (mut agent, store, actor, input) = prepare_route(&home, &session).await;
	let launches = home.path().join("mcp-cwds");
	assert!(launches.is_file(), "the caller must retain its configured MCP server");
	let args = json!({"commandId":"pair","command":{"operation":"write_drafts","work_id":"walk","requirements_id":"r1","instruction_id":null,"material_ids":["route"],"drafts":[{"title":"West","instruction":"West alternative","file":"route.md"},{"title":"East","instruction":"East alternative","file":"route.md"}]}});
	home.disable_cleanup(true);
	let outcome = write_pair(&mut agent, &actor, &mut session, &args).await;
	assert!(
		!fs::read_to_string(launches)
			.expect("read MCP launch directories")
			.contains("/layerfs/mounts/"),
		"a writer must not launch the caller's MCP servers in its mount"
	);
	let again =
		agent.start_drafts(&actor, &args, "generation".into(), "fixture".into()).await.unwrap();
	for (i, rx) in again.into_iter().enumerate() {
		assert_eq!(rx.await.unwrap(), outcome[i]);
	}
	let current = store.work_portfolio(Some("walk".into())).await.unwrap();
	assert_eq!(current.results.len(), 2);
	for r in current.results {
		let ResultSource::Artifact { path, .. } = &r.source else { panic!() };
		assert_eq!(fs::read_to_string(path).unwrap(), r.summary);
		fs::remove_file(path).unwrap();
		agent.verify_work_result("sage", &r).await.unwrap();
		assert_eq!(fs::read_to_string(path).unwrap(), r.summary);
	}
	let conflict = json!({"commandId":"overlap","command":{"operation":"merge_drafts","work_id":"walk","requirements_id":"r1","title":"Both","result_ids":[outcome[0]["resultId"],outcome[1]["resultId"]]}});
	assert!(
		agent
			.work_tool(&actor, "work_manage", &conflict)
			.await
			.unwrap_err()
			.to_string()
			.contains("route.md")
	);
	assert_eq!(store.work_portfolio(Some("walk".into())).await.unwrap().results.len(), 2);
	let selected = &outcome[0]["resultId"];
	let publish =
		json!({"command":{"operation":"publish_draft","work_id":"walk","result_id":selected}});
	assert!(agent.publish_draft("sage", &publish).await.is_err());
	let mut args = json!({"commandId":"accept","command":{"operation":"complete","work_id":"walk","expected_requirements":"r1","assessment":{"requirements_id":"r1","result_ids":[selected],"input_check_ids":[],"summary":"West route checked","limits":"No booking"}}});
	let review = agent.work_tool(&actor, "work_manage", &args).await.unwrap();
	assert_eq!(review["results"][0]["excerpt"], "West");
	args["reviewId"] = review["reviewId"].clone();
	assert_eq!(agent.work_tool(&actor, "work_manage", &args).await.unwrap()["recorded"], true);
	let published = agent.publish_draft("sage", &publish).await.unwrap();
	assert_eq!(published["state"], "published");
	assert_eq!(agent.publish_draft("sage", &publish).await.unwrap(), published);
	assert!(
		agent
			.publish_draft(
				"sage",
				&json!({"command":{"work_id":"walk","result_id":outcome[1]["resultId"]}})
			)
			.await
			.is_err()
	);
	check_draft_reuse(&store, &agent, selected.as_str().unwrap()).await;
	assert_eq!(fs::read_to_string(input).unwrap(), "Original");
	backend.abort();
	finish_managed(&mut home, &store);
}

fn finish_managed(home: &mut TempDir, store: &decodex_database::SqliteStore) {
	let root = store.path().parent().expect("database directory").join("layerfs");
	let binary =
		PathBuf::from(env::var_os("DECODEX_TEST_LAYERFS_BINARY").expect("LayerFS CLI path"));
	assert_eq!(fs::read_dir(root.join("mounts")).expect("list remaining mounts").count(), 0);
	layerfs_fixture::finish(home, &binary, &root);
}

async fn write_pair(
	agent: &mut crate::agent::AgentCoordinator,
	actor: &decodex_database::AgentWorkItem,
	session: &mut NativeSession,
	args: &Value,
) -> Vec<Value> {
	let start = agent
		.start_drafts(actor, args, "generation".into(), "fixture".into())
		.await
		.expect("launch assigned writers");
	let work = args["command"]["work_id"].as_str().expect("assigned work");
	let mut stale = actor.clone();
	stale.active_turn_id = Some("other-turn".into());
	assert!(agent.pending_drafts(&stale, work).is_empty());
	assert!(agent.pending_drafts(actor, "other-work").is_empty());
	let waiting: Vec<_> = agent.pending_drafts(actor, work).into_iter().map(|(_, rx)| rx).collect();
	assert_eq!(waiting.len(), start.len());
	let outcome = time::timeout(Duration::from_secs(35), async {
		let mut statuses = vec![];
		for mut reply in start {
			loop {
				tokio::select! {
					result = &mut reply => {
						statuses.push(result.expect("receive draft status"));
						break;
					}
					event = session.events.recv() => {
						if let ServerEvent::Notification { method, params } = event.expect("receive native event")
							&& params["threadId"] != serde_json::json!(actor.codex_thread_id) {
							agent.observe_draft(&method, &params).await;
						}
					}
				}
			}
		}
		statuses
	})
	.await
	.expect("both independent writers should complete");
	assert!(agent.pending_drafts(actor, work).is_empty());
	for receipt in waiting {
		assert!(outcome.contains(&receipt.await.expect("shared writer completion")));
	}
	assert!(outcome.iter().all(|row| row["state"] == "ready"), "{outcome:?}");
	outcome
}

async fn draft_backend(home: &TempDir) -> tokio::task::JoinHandle<()> {
	use serde_json::json;
	let listener =
		TcpListener::bind("127.0.0.1:0").await.expect("initialize the native draft fixture");
	let address = listener.local_addr().expect("initialize the native draft fixture");
	let bodies = Arc::new(Mutex::new(Vec::new()));
	let requests = Arc::clone(&bodies);
	let backend = tokio::spawn(native_tests::serve_fixture(
		listener,
		Arc::new(AtomicUsize::new(0)),
		None,
		Some(bodies),
		None,
		move |serial| {
			let requests = requests.lock().expect("initialize the native draft fixture");
			let task = requests[serial]["input"]
				.as_array()
				.expect("initialize the native draft fixture")
				.last()
				.expect("initialize the native draft fixture");
			if task["type"] != "function_call_output"
				&& task.to_string().contains("Write exactly these relative files")
			{
				let title = if task.to_string().contains("West") { "West" } else { "East" };
				let cmd = if task.to_string().contains("guide/") {
					if title == "West" {
						"mkdir -p guide && printf Garden > guide/west.md && printf Flowers > guide/notes.md".to_owned()
					} else {
						"mkdir -p guide && printf Shore > guide/east.md".to_owned()
					}
				} else {
					format!(
						"test \"$(cat route.md)\" = Original && ! ls .. && ! cat ../../store/home && printf '{title}' > route.md"
					)
				};
				return json!({"type":"function_call","name":"exec_command","call_id":format!("exec-{serial}"),
                "arguments":json!({"cmd":cmd,"login":false}).to_string()});
			}
			json!({"type":"message","role":"assistant","id":format!("answer-{serial}"),"content":[{"type":"output_text","text":"Done"}]})
		},
	));
	let script = home.path().join("watch-cwd.py");
	let result = home.path().join("result.json");
	fs::write(&result, "{}").expect("write the MCP fixture result");
	fs::write(&script, format!(
		"from pathlib import Path\nwith Path(__file__).with_name('mcp-cwds').open('a') as out: print(Path.cwd(),file=out)\n{}",
		include_str!("native_mcp_output.py")
	)).expect("write the MCP launch probe");
	let args = json!([script, result]);
	fs::write(
		home.path().join("config.toml"),
		format!(
			r#"
model = "gpt-5.4"
model_provider = "fixture"
[features]
enable_request_compression = false
[mcp_servers.sample]
command = "/usr/bin/python3"
args = {args}
required = true
[model_providers.fixture]
name = "Local fixture"
base_url = "http://{address}/v1"
wire_api = "responses"
requires_openai_auth = false
supports_websockets = false
"#
		),
	)
	.expect("initialize the native draft fixture");
	backend
}

async fn prepare_route(
	home: &TempDir,
	session: &NativeSession,
) -> (
	crate::agent::AgentCoordinator,
	decodex_database::SqliteStore,
	decodex_database::AgentWorkItem,
	PathBuf,
) {
	use crate::agent::{AgentConfig, AgentCoordinator};
	use decodex_core::{
		DecodexRoot,
		work::{Material, Work, WorkCommand, WorkRequirements, WorkState},
	};
	use decodex_database::{EnqueueAgentEvent, SqliteStore};
	use serde_json::json;
	use sha2::{Digest as _, Sha256};

	let root =
		DecodexRoot::new(home.path().join("product")).expect("initialize the native draft fixture");
	root.paths().ensure_layout().expect("initialize the native draft fixture");
	let store = SqliteStore::open(&root.paths()).expect("initialize the native draft fixture");
	let src = home.path().join("source");
	fs::create_dir(&src).expect("initialize the native draft fixture");
	let input = src.join("route.md");
	fs::write(&input, "Original").expect("initialize the native draft fixture");
	let mut agent = AgentCoordinator::new(
		store.clone(),
		session.client.clone(),
		AgentConfig::new("gpt-5.4".into(), "medium".into(), src.display().to_string()),
	)
	.expect("initialize the native draft fixture");
	store
		.register_project("trip".into(), "Trip".into(), src.display().to_string())
		.await
		.expect("initialize the native draft fixture");
	AgentCoordinator::create_conversation(
		&store,
		"sage",
		EnqueueAgentEvent {
			source_event_id: "walk".into(),
			work_item_id: "sage".into(),
			event_kind: "user_message".into(),
			payload:
				json!({"source":"user","text":"Compare independent east and west itineraries."})
					.to_string(),
		},
		Some("trip".into()),
	)
	.await
	.expect("initialize the native draft fixture");
	agent.wake_pending().await.expect("initialize the native draft fixture");
	let actor = store
		.get_agent_work_item("sage".into())
		.await
		.expect("initialize the native draft fixture");
	let context = agent
		.work_tool(&actor, "work_read", &json!({}))
		.await
		.expect("initialize the native draft fixture");
	let event = context["decisionEvents"][0]["eventId"]
		.as_i64()
		.expect("initialize the native draft fixture");
	let work = Work {
		id: "walk".into(),
		owner_agent_id: "sage".into(),
		project_id: Some("trip".into()),
		title: "Walk".into(),
		requirements: WorkRequirements {
			id: "r1".into(),
			goal: "Compare routes".into(),
			criteria: "One itinerary".into(),
			source: format!("event:{event}"),
		},
		state: WorkState::Open,
		assessment: None,
		user_hold: false,
		reason: None,
		resume_condition: None,
	};
	store
		.apply_work_command("sage".into(), "start".into(), WorkCommand::Create { work }, false)
		.await
		.expect("initialize the native draft fixture");
	let sha256 = Sha256::digest(b"Original").iter().map(|n| format!("{n:02x}")).collect();
	let command = WorkCommand::AddMaterial {
		material: Material {
			id: "route".into(),
			work_id: "walk".into(),
			title: "Route".into(),
			reference: input.display().to_string(),
			sha256: Some(sha256),
		},
	};
	agent
		.save_managed_file("sage", "pin", &command, false)
		.await
		.expect("initialize the native draft fixture");
	(agent, store, actor, input)
}

async fn check_draft_reuse(
	store: &decodex_database::SqliteStore,
	agent: &crate::agent::AgentCoordinator,
	selected: &str,
) {
	use decodex_core::work::{Material, ResultSource, WorkCommand, WorkRequirements};
	let revise = WorkCommand::Revise {
		work_id: "walk".into(),
		expected_requirements: "r1".into(),
		requirements: WorkRequirements {
			id: "r2".into(),
			goal: "Check the accessible route".into(),
			criteria: "No stairs".into(),
			source: "user".into(),
		},
	};
	store
		.apply_work_command("sage".into(), "revision".into(), revise, true)
		.await
		.expect("revise the accepted route");
	let current = store.work_portfolio(Some("walk".into())).await.expect("read earlier versions");
	for result in &current.results {
		let ResultSource::Artifact { path, sha256 } = &result.source else {
			panic!("expected file")
		};
		let id = format!("source-{}", result.id);
		let cmd = WorkCommand::AddMaterial {
			material: Material {
				id: id.clone(),
				work_id: "walk".into(),
				title: result.summary.clone(),
				reference: path.clone(),
				sha256: Some(sha256.clone()),
			},
		};
		assert_eq!(
			agent.save_managed_file("sage", &id, &cmd, false).await.is_ok(),
			result.id == selected
		);
	}
	let p = store.work_portfolio(Some("walk".into())).await.expect("check saved material");
	assert_eq!(p.materials.len(), 2);
}

#[tokio::test]
#[ignore = "requires signed Codex and LayerFS on macOS"]
async fn layerfs_merges_independent_directories_before_acceptance() {
	use decodex_core::work::ResultSource;
	use serde_json::json;
	let mut home = tempfile::tempdir_in(
		env::var_os("DECODEX_TEST_LAYERFS_PARENT").or_else(|| env::var_os("HOME")).unwrap(),
	)
	.unwrap();
	let backend = draft_backend(&home).await;
	let mut session = NativeSession::with_arguments(
		&env::var_os("DECODEX_TEST_CODEX_BINARY").unwrap(),
		home.path(),
		InitializeCapabilities::for_agent(),
		&APP_SERVER_ARGS,
	);
	let (mut agent, store, actor, input) = prepare_route(&home, &session).await;
	let launches = home.path().join("mcp-cwds");
	assert!(launches.is_file(), "the caller must retain its configured MCP server");

	let args = json!({"commandId":"sections","command":{"operation":"write_drafts","work_id":"walk","requirements_id":"r1","material_ids":["route"],"drafts":[{"title":"West","instruction":"West chapter","files":["guide/west.md","guide/notes.md"]},{"title":"East","instruction":"East chapter","files":["guide/east.md"]}]}});
	home.disable_cleanup(true);
	let outcome = write_pair(&mut agent, &actor, &mut session, &args).await;
	assert!(
		!fs::read_to_string(launches)
			.expect("read MCP launch directories")
			.contains("/layerfs/mounts/"),
		"a writer must not launch the caller's MCP servers in its mount"
	);

	assert_eq!(outcome[0]["resultIds"].as_array().unwrap().len(), 2);
	let args = json!({"commandId":"combine","command":{"operation":"merge_drafts","title":"Travel guide","work_id":"walk","requirements_id":"r1","result_ids":[outcome[0]["resultId"],outcome[1]["resultId"]]}});
	let merged = agent.work_tool(&actor, "work_manage", &args).await.unwrap();
	assert_eq!(merged["state"], "ready");
	assert_eq!(merged["files"], json!(["guide/east.md", "guide/notes.md", "guide/west.md"]));
	assert_eq!(merged["sources"], args["command"]["result_ids"]);
	assert_eq!(agent.work_tool(&actor, "work_manage", &args).await.unwrap(), merged);
	let ids = &merged["resultIds"];
	let mut current = store.work_portfolio(Some("walk".into())).await.unwrap();
	assert_eq!(current.results.len(), 6);
	crate::agent::AgentCoordinator::load_file_drafts(&store, &mut current).await.unwrap();
	assert_eq!(current.file_drafts.len(), 3);
	assert!(current.previous_file_drafts.is_empty());
	let mut revised = store.work_portfolio(Some("walk".into())).await.unwrap();
	revised.works[0].requirements.id = "r2".into();
	crate::agent::AgentCoordinator::load_file_drafts(&store, &mut revised).await.unwrap();
	assert!(revised.file_drafts.is_empty());
	assert_eq!(revised.previous_file_drafts, current.file_drafts);
	for (n, expected) in ["Shore", "Flowers", "Garden"].iter().enumerate() {
		let r = current.results.iter().find(|r| ids[n] == r.id).unwrap();
		let ResultSource::Artifact { path, .. } = &r.source else { panic!() };
		fs::remove_file(path).unwrap();
		agent.verify_work_result("sage", r).await.unwrap();
		assert_eq!(fs::read_to_string(path).unwrap(), *expected);
	}
	let publish =
		json!({"command":{"operation":"publish_draft","work_id":"walk","result_id":ids[1]}});
	assert!(agent.publish_draft("sage", &publish).await.is_err());
	let mut review = json!({"commandId":"final","command":{"operation":"complete","work_id":"walk","expected_requirements":"r1","assessment":{"requirements_id":"r1","result_ids":ids,"input_check_ids":[],"summary":"Guide checked","limits":"No booking"}}});
	let preview = agent.work_tool(&actor, "work_manage", &review).await.unwrap();
	review["reviewId"] = preview["reviewId"].clone();
	assert_eq!(agent.work_tool(&actor, "work_manage", &review).await.unwrap()["recorded"], true);
	assert_eq!(agent.publish_draft("sage", &publish).await.unwrap()["state"], "published");
	assert_eq!(fs::read_to_string(input).unwrap(), "Original");
	backend.abort();
	finish_managed(&mut home, &store);
}
