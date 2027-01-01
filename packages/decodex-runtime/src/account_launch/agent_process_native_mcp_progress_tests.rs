//! Exercise the pinned app-server with local Responses and MCP Tasks endpoints.
use std::{
	env, fs, iter,
	sync::{
		Arc,
		atomic::{AtomicBool, AtomicUsize, Ordering},
	},
};

use axum::{Router, routing};
use serde_json::Value;
use tokio::{net::TcpListener, time};

use crate::{
	account_launch::{
		agent_process::native_tests::{self, Duration, NativeSession, ServerEvent},
		process::APP_SERVER_ARGS,
	},
	agent::timeline,
};
use decodex_codex::app_server_client::AppServerClient;
use decodex_protocol::AgentTimelineContent;

const STATUS: &str = "Scanning 12 of 30 partitions";

fn warehouse(body: &str, finish: bool) -> String {
	let call: Value = serde_json::from_str(body).expect("MCP request");
	let mut task = serde_json::json!({
		"resultType":"complete","taskId":"scan","status":"working","ttlMs":null,"pollIntervalMs":10,
		"createdAt":"2026-07-29T01:02:03Z","lastUpdatedAt":"2026-07-29T01:02:04Z"
	});
	let result = match call["method"].as_str() {
		Some("server/discover") => serde_json::json!({
			"resultType":"complete","supportedVersions":["2026-07-28"],
			"capabilities":{"tools":{},"extensions":{"io.modelcontextprotocol/tasks":{}}},
			"_meta":{"io.modelcontextprotocol/serverInfo":{"name":"warehouse","version":"1.0.0"}},
			"ttlMs":0,"cacheScope":"private"
		}),
		Some("tools/list") =>
			serde_json::json!({"resultType":"complete","tools":[{"name":"query","inputSchema":{"type":"object"}}]}),
		Some("tools/call") => {
			task["resultType"] = "task".into();
			task["statusMessage"] = "Queued".into();

			task
		},
		Some("tasks/get") => {
			assert_eq!(call["params"]["taskId"], "scan");

			if finish {
				task["status"] = "completed".into();
				task["result"] =
					serde_json::json!({"content":[{"type":"text","text":"42"}],"isError":false});
			} else {
				task["statusMessage"] = STATUS.into();
			}

			task
		},
		_ => serde_json::json!({"resultType":"complete"}),
	};

	serde_json::json!({"jsonrpc":"2.0","id":call["id"],"result":result}).to_string()
}

#[tokio::test]
#[ignore = "requires DECODEX_TEST_CODEX_BINARY; loopback MCP task and Responses fixture"]
async fn native_task_progress_updates_the_original_row_until_completion() {
	let binary = env::var_os("DECODEX_TEST_CODEX_BINARY").expect("native binary");
	let home = tempfile::tempdir().unwrap();
	let mcp = TcpListener::bind("127.0.0.1:0").await.unwrap();
	let server = mcp.local_addr().unwrap();
	let finish = Arc::new(AtomicBool::new(false));
	let seen = finish.clone();
	let router = Router::new().route(
		"/mcp",
		routing::post(move |body: String| async move {
			([("content-type", "application/json")], warehouse(&body, seen.load(Ordering::Acquire)))
		}),
	);
	let tasks = tokio::spawn(async move { axum::serve(mcp, router).await.unwrap() });
	let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
	let address = listener.local_addr().unwrap();
	let responses = tokio::spawn(native_tests::serve_fixture(
		listener,
		Arc::new(AtomicUsize::new(0)),
		None,
		None,
		None,
		|serial| match serial {
			0 =>
				serde_json::json!({"type":"function_call","id":"fc-1","call_id":"query-1","namespace":"mcp__warehouse","name":"query","arguments":"{}"}),
			_ =>
				serde_json::json!({"type":"message","role":"assistant","id":"answer-1","content":[{"type":"output_text","text":"Done"}]}),
		},
	));

	fs::write(
		home.path().join("config.toml"),
		format!(
			r#"cli_auth_credentials_store="file"
model="gpt-5.6-sol"
model_provider="fixture"
[model_providers.fixture]
name="fixture"
base_url="http://{address}"
wire_api="responses"
requires_openai_auth=false
supports_websockets=false
[features]
code_mode=false
enable_request_compression=false
mcp_2026_07_28=true
[mcp_servers.warehouse]
url="http://{server}/mcp"
required=true
default_tools_approval_mode="approve"
"#
		),
	)
	.unwrap();

	time::timeout(Duration::from_secs(45), async {
		let mut session = NativeSession::with_arguments(
			&binary,
			home.path(),
			Default::default(),
			&APP_SERVER_ARGS,
		);
		let start = session
			.client
			.thread_start(
				serde_json::json!({"cwd":home.path(),"approvalPolicy":"never","sandbox":"read-only"}),
			)
			.await
			.unwrap();
		let thread = start["thread"]["id"].as_str().unwrap();
		let start = session
			.client
			.turn_start(
				serde_json::json!({"threadId":thread,"input":[{"type":"text","text":"Query the warehouse."}]}),
			)
			.await
			.unwrap();
		let turn = start["turn"]["id"].as_str().unwrap();
		let mut completed = false;

		loop {
			let ServerEvent::Notification { method, params } = session.events.recv().await.unwrap()
			else {
				continue;
			};

			if params["threadId"] != thread {
				continue;
			}
			if method == "turn/completed" && params["turn"]["id"] == turn {
				assert_eq!(params["turn"]["status"], "completed");
				assert!(completed);

				break;
			}
			if params["turnId"] != turn || params["item"]["type"] != "mcpToolCall" {
				continue;
			}

			let id = params["item"]["id"].as_str().unwrap();

			if method == "item/started" {
				verify_progress(&session.client, thread, id, &params).await;

				finish.store(true, Ordering::Release);
			} else if method == "item/completed" {
				assert!(finish.load(Ordering::Acquire));
				assert_eq!(params["item"]["status"], "completed");
				assert_eq!(session.client.mcp_progress(thread, turn, id), None);

				completed = true;
			}
		}
	})
	.await
	.expect("native task must report progress before its result");

	tasks.abort();
	responses.abort();
}

async fn verify_progress(client: &AppServerClient, thread: &str, id: &str, params: &Value) {
	let mut content = timeline::ordinary(params).expect("live MCP item");
	let AgentTimelineContent::Item { activity: Some(observed), .. } = content.clone() else {
		panic!("tool row")
	};
	let mut observed = [observed];

	loop {
		timeline::apply_mcp_progress(client, thread, iter::once(&mut content), &mut observed);

		if observed[0].mcp_progress.as_deref() == Some(STATUS) {
			break;
		}

		time::sleep(Duration::from_millis(10)).await;
	}

	let AgentTimelineContent::Item { activity: Some(row), .. } = content else {
		panic!("tool row")
	};

	assert_eq!(row, observed[0]);
	assert_eq!(row.item_id, id);
	assert_eq!(row.status, "running");
	assert_eq!(row.detail, "warehouse/query");
}
