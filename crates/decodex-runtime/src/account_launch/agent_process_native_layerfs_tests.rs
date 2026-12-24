//! Opt-in macOS contract for the LayerFS and Codex boundary. No account or checkout is used.
use std::{
	collections::HashSet,
	env, fs,
	path::{Path, PathBuf},
	process::Command,
	sync::{Arc, Mutex, atomic::AtomicUsize},
	thread,
	time::Duration,
};

use serde_json::Value;
use tempfile::TempDir;
use tokio::{net::TcpListener, time};

use crate::account_launch::{
	agent_process::native_tests::{self, NativeSession, ServerEvent},
	process::APP_SERVER_ARGS,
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

	fn cli(&self, args: &[&str]) -> Command {
		let dir = self.root.path();
		let mut command = Command::new(&self.binary);

		command
			.env_clear()
			.env("HOME", dir)
			.env("LAYERFS_ROOT", dir.join("store"))
			.env("LAYERFS_CALLER", "decodex_test")
			.env("LAYERFS_TEST_HOST_IDLE_MS", "1000")
			.env("PATH", "/usr/bin:/bin:/usr/sbin:/sbin")
			.current_dir(dir)
			.args(args)
			.arg("--json");

		command
	}

	fn call(&self, args: &[&str]) -> Value {
		let out = self.cli(args).output().expect("run LayerFS");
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

		assert!(self.idle(), "LayerFS still owns {}", self.root.path().display());

		self.root.disable_cleanup(false);
	}

	fn idle(&self) -> bool {
		// The CLI owns the daemon. Wait until it releases the private store.
		for _ in 0..60 {
			let Ok(out) = self.cli(&["sandbox", "get", "host", "--detail"]).output() else {
				return false;
			};
			let Ok(host) = serde_json::from_slice::<Value>(&out.stdout) else {
				return false;
			};

			if out.status.success()
				&& host["workspaces"] == serde_json::json!([])
				&& host["daemons"][0]["ended"] == true
			{
				return true;
			}

			thread::sleep(Duration::from_millis(100));
		}

		false
	}
}

impl Drop for LayerFs {
	fn drop(&mut self) {
		if thread::panicking() {
			// Only the two disposable mounts in this test's private home can exist here.
			for handle in ["host:west", "host:east"] {
				let _ = self.cli(&["workspace", "unmount", handle, "--discard"]).output();
			}

			if self.idle() {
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
