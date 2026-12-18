//! Installed native skill discovery and exact skill input, against a local provider only.
use std::{
	env, fs,
	path::{Path, PathBuf},
	sync::{Mutex, atomic::AtomicUsize},
};

use serde_json::Value;
use tokio::{net::TcpListener, time};

use crate::{
	account_launch::agent_process::native_tests::{
		self, Arc, Duration, NativeSession, Ordering, ServerEvent,
	},
	agent, agent_skills,
};
use decodex_protocol::AgentAsyncQuestionDto;

const MARKER: &str = "DECODEX_EXPLICIT_SKILL_BODY_91";

fn write_unsupported_skill_path(roots: &Path, skill: &PathBuf) {
	let unsupported = roots.join("tab\tpath");

	for (directory, name, marker) in
		[(skill, "explicit-fixture", MARKER), (&unsupported, "tab-fixture", "UNSELECTABLE_SKILL")]
	{
		fs::create_dir_all(directory).expect("create skill directory");
		fs::write(directory.join("SKILL.md"), format!(
			    "---\nname: {name}\ndescription: Verify native skill invocation.\n---\nUse {marker} when replying.\n"
		    )).expect("write test skill");
	}
}

#[tokio::test]
#[ignore = "requires DECODEX_TEST_CODEX_BINARY; isolated skills inventory and injection"]
async fn installed_skill_picker_inventory_and_exact_input_use_native_skill_owner() {
	time::timeout(Duration::from_secs(45), qualify_skill_input()).await.unwrap();
}

async fn qualify_skill_input() {
	let binary = env::var_os("DECODEX_TEST_CODEX_BINARY").expect("explicit binary");
	let temp = tempfile::tempdir().expect("isolated test directory");
	let home = temp.path().canonicalize().expect("resolve skill fixture directory");
	let roots = home.join("skills (fixture)");
	let skill = roots.join("explicit-skill");

	write_unsupported_skill_path(&roots, &skill);

	let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind fixture provider");
	let address = listener.local_addr().expect("fixture provider address");
	let bodies = Arc::new(Mutex::new(Vec::new()));
	let calls = Arc::new(AtomicUsize::new(0));
	let backend = tokio::spawn(native_tests::serve_fixture(
		listener,
		calls.clone(),
		None,
		Some(bodies.clone()),
		None,
		|_| serde_json::json!({"type":"message","role":"assistant","content":[{"type":"output_text","text":"Done"}]}),
	));

	fs::write(
		home.join("config.toml"),
		format!(
			r#"
model = "gpt-5.6-sol"
model_provider = "fixture"
[features]
enable_request_compression = false
[model_providers.fixture]
name = "fixture"
base_url = "http://{address}"
wire_api = "responses"
requires_openai_auth = false
supports_websockets = false
"#
		),
	)
	.expect("write provider configuration");

	let mut session = NativeSession::start(&binary, &home);

	session
		.client
		.request("skills/extraRoots/set", serde_json::json!({"extraRoots":[roots]}))
		.await
		.expect("set extra skill roots");

	let inventory = session
		.client
		.request("skills/list", serde_json::json!({"cwds":[home],"forceReload":true}))
		.await
		.expect("refresh skill inventory");
	let page =
		agent_skills::project(&inventory, home.to_str().expect("UTF-8 test home"), "fixture")
			.expect("inventory for the fixture directory");
	let selected = page
		.skills
		.iter()
		.find(|s| s.name.as_str() == "explicit-fixture")
		.expect("explicit fixture skill");

	assert!(!page.skills.iter().any(|s| s.name.as_str() == "tab-fixture"));
	assert_eq!(calls.load(Ordering::SeqCst), 0, "discovery must not start inference");
	assert_eq!(selected.path.as_str(), skill.join("SKILL.md").to_str().expect("UTF-8 skill path"));

	let mut params =
		serde_json::json!({"input":[{"type":"text","text":"Use the selected skill."}]});
	let options = serde_json::json!({"options":{"attachments":[{
		"path":selected.path.as_str(),"image":false,"skill_name":selected.name.as_str()
	}]}});

	agent::apply_message_options(&mut params, &options.to_string())
		.expect("apply explicit skill selection");

	send(&mut session, &home, params).await;

	assert!(bodies.lock().expect("captured provider requests")[0].to_string().contains(MARKER));
	assert_eq!(calls.load(Ordering::SeqCst), 1);

	// Start fresh threads so an earlier skill injection cannot satisfy a later assertion.
	for (id, answer, inject) in [
		("$explicit-fixture".to_owned(), "No", false),
		("x".repeat(513), "No", false),
		("question".to_owned(), "Yes, use $explicit-fixture", true),
	] {
		let question = AgentAsyncQuestionDto {
			id,
			arrived_live: true,
			title: "Use $explicit-fixture?".into(),
			options: Vec::new(),
		};
		let reply = decodex_protocol::agent_async_question_reply(&question, answer)
			.expect("serialize the selected reply");
		let params = serde_json::json!({"input":[{"type":"text","text":reply.as_str()}]});
		let index = bodies.lock().expect("captured provider requests").len();

		send(&mut session, &home, params).await;

		assert_eq!(calls.load(Ordering::SeqCst), index + 1);
		assert_eq!(
			bodies.lock().expect("captured provider requests")[index].to_string().contains(MARKER),
			inject,
			"unexpected skill selection for {}",
			reply.as_str()
		);
	}

	drop(session);

	backend.abort();
}

async fn send(session: &mut NativeSession, home: &Path, mut params: Value) {
	let start = serde_json::json!({"cwd":home,"approvalPolicy":"never","sandbox":"read-only"});
	let thread = session.client.thread_start(start).await.expect("start skill test thread");

	params["threadId"] = thread["thread"]["id"].clone();

	session.client.turn_start(params).await.expect("start skill test turn");

	loop {
		if let ServerEvent::Notification { method, params } =
			session.events.recv().await.expect("native event")
			&& method == "turn/completed"
		{
			assert_eq!(params["turn"]["status"], "completed");

			break;
		}
	}
}
