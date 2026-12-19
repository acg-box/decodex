//! Verify native image storage with local model and image endpoints and synthetic credentials.
use std::{
	env, fs,
	sync::{
		Arc,
		atomic::{AtomicUsize, Ordering},
	},
};

use axum::{Router, routing::post};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use serde_json::Value;
use tokio::{net::TcpListener, time};

use crate::{
	account_launch::{
		agent_process::native_tests::{Duration, NativeSession, PNG, ServerEvent, cold_settings},
		process::APP_SERVER_ARGS,
	},
	agent::{image_generation, timeline},
};
use decodex_protocol::{AgentTimelineAttachmentSource, AgentTimelineContent};

fn response(serial: usize) -> String {
	let item = if serial == 0 {
		serde_json::json!({"type":"function_call","id":"fc-1","call_id":"vase","namespace":"image_gen","name":"imagegen","arguments":r#"{"prompt":"draw a vase"}"#})
	} else {
		serde_json::json!({"type":"message","id":"msg-1","role":"assistant","content":[{"type":"output_text","text":"Done"}]})
	};
	let id = format!("response-{serial}");

	[
		serde_json::json!({"type":"response.created","response":{"id":id}}),
		serde_json::json!({"type":"response.output_item.done","item":item}),
		serde_json::json!({"type":"response.completed","response":{"id":id,"usage":{"input_tokens":4,"output_tokens":5,"total_tokens":9}}}),
	].iter().map(|frame| format!("event: {}\ndata: {frame}\n\n", frame["type"].as_str().expect("SSE event type"))).collect()
}

#[tokio::test]
#[ignore = "requires DECODEX_TEST_CODEX_BINARY; isolated native image destinations"]
async fn native_image_storage_respects_the_working_folder_and_read_only_denial() {
	for (sandbox, enabled) in [
		("workspace-write", None),
		("workspace-write", Some(true)),
		("read-only", Some(true)),
		("workspace-write", Some(false)),
	] {
		time::timeout(Duration::from_secs(45), verify_storage(sandbox, enabled))
			.await
			.expect("image turn timed out");
	}
}

async fn verify_storage(sandbox: &str, enabled: Option<bool>) {
	let home = tempfile::tempdir().expect("isolated Codex home");
	let project = tempfile::tempdir().expect("isolated project");
	let cwd = project.path().canonicalize().expect("project path");
	let listener = TcpListener::bind("127.0.0.1:0").await.expect("loopback listener");
	let url = format!("http://{}", listener.local_addr().expect("fixture address"));
	let calls = Arc::new(AtomicUsize::new(0));
	let router = Router::new()
		.route("/api/codex/responses", post(move || async move {
			([("content-type","text/event-stream")],response(calls.fetch_add(1, Ordering::Relaxed)))
		}))
		.route("/api/codex/images/generations", post(|| async {
			([("content-type","application/json")],serde_json::json!({"created":1,"background":"opaque","data":[{"b64_json":PNG,"generation_id":"gen-fixture"}]}).to_string())
		}));
	let backend =
		tokio::spawn(
			async move { axum::serve(listener, router).await.expect("serve image fixture") },
		);

	cold_settings::write_fixture_credentials(&home.path().join("auth.json"), "image-fixture");
	fs::write(
		home.path().join("config.toml"),
		format!(
			r#"cli_auth_credentials_store="file"
model="gpt-5.6-sol"
model_provider="openai-custom"
chatgpt_base_url="{url}"
[model_providers.openai-custom]
name="OpenAI"
base_url="{url}/api/codex"
wire_api="responses"
requires_openai_auth=true
supports_websockets=false
[features]
code_mode=false
enable_request_compression=false
"#
		),
	)
	.expect("write native configuration");

	let binary = env::var_os("DECODEX_TEST_CODEX_BINARY").expect("native binary");
	let mut session =
		NativeSession::with_arguments(&binary, home.path(), Default::default(), &APP_SERVER_ARGS);
	let settings = session
		.client
		.context_settings(cwd.to_str().expect("UTF-8 working folder"))
		.await
		.expect("read native settings");

	assert_eq!(settings.workspace_images, Some((false, None)));

	if let Some(enabled) = enabled {
		let saved = session
			.client
			.write_workspace_images_preference(&settings, enabled)
			.await
			.expect("save and verify image destination");

		assert_eq!(saved.workspace_images, Some((enabled, Some(enabled))));
	}

	let params = generate(&mut session, &cwd, sandbox).await;
	let item = &params["item"];
	let local = home.path().canonicalize().expect("Codex home path").join("generated_images");
	let workspace = cwd.join("generated_images");
	let AgentTimelineContent::Item { activity: Some(row), attachments, .. } =
		timeline::ordinary(&params).expect("image content")
	else {
		panic!("image row")
	};

	assert_eq!(item["status"], "completed");
	assert_eq!(item["result"], PNG);
	assert_eq!(attachments.len(), 1);

	if sandbox == "read-only" {
		assert!(image_generation::inline_only(item));
		assert_eq!(row.label, "Image available in chat only");
		assert_eq!(attachments[0].source, AgentTimelineAttachmentSource::Inline);
		assert!(!local.exists() && !workspace.exists());
	} else {
		let (destination, other) =
			if enabled == Some(true) { (workspace, local) } else { (local, workspace) };
		let path = std::path::Path::new(item["savedPath"].as_str().expect("native image path"));

		assert!(path.starts_with(destination));
		assert_eq!(
			fs::read(path).expect("read saved image"),
			STANDARD.decode(PNG).expect("PNG fixture")
		);
		assert!(!other.exists());
		assert_eq!(row.label, "Generated image");
	}

	backend.abort();
}

async fn generate(session: &mut NativeSession, cwd: &std::path::Path, sandbox: &str) -> Value {
	let start = session
		.client
		.thread_start(serde_json::json!({"cwd":cwd,"sandbox":sandbox,"approvalPolicy":"never"}))
		.await
		.expect("start thread");
	let thread = &start["thread"]["id"];
	let start = session
		.client
		.turn_start(
			serde_json::json!({"threadId":thread,"input":[{"type":"text","text":"Draw a vase."}]}),
		)
		.await
		.expect("start image turn");
	let turn = &start["turn"]["id"];
	let mut image = None;

	loop {
		let ServerEvent::Notification { method, params } =
			session.events.recv().await.expect("native connection")
		else {
			continue;
		};

		if params["threadId"] != *thread {
			continue;
		}
		if method == "turn/completed" && params["turn"]["id"] == *turn {
			assert_eq!(params["turn"]["status"], "completed");
			return image.expect("completed image");
		}
		if method == "item/completed"
			&& params["turnId"] == *turn
			&& params["item"]["type"] == "imageGeneration"
		{
			image = Some(params);
		}
	}
}
