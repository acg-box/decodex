//! Inspect what the provider receives after a direct MCP call.

use std::{
	env, fs,
	path::Path,
	sync::{Arc, Mutex, atomic::AtomicUsize},
};

use serde_json::Value;
use tokio::{net::TcpListener, time};

use crate::account_launch::{
	agent_process::native_tests::{self, Duration, NativeSession, PNG, ServerEvent},
	process::APP_SERVER_ARGS,
};

#[tokio::test]
#[ignore = "requires DECODEX_TEST_CODEX_BINARY; isolated direct MCP output"]
async fn direct_mcp_preserves_the_image_and_one_copy_of_structured_content() {
	let binary = env::var_os("DECODEX_TEST_CODEX_BINARY").expect("explicit native binary");

	assert!(Path::new(&binary).is_absolute());

	let root = tempfile::tempdir().expect("MCP fixture home");
	let home = root.path();
	let fixture = home.join("mcp.py");
	let result = home.join("result.json");
	let metadata = serde_json::json!({"path":"chart.png","mimeType":"image/png"});
	let response = serde_json::json!({
		"structuredContent":metadata,
		"content":[
			{"type":"image","mimeType":"image/png","data":PNG},
			{"type":"text","text":metadata.to_string()},
			{"type":"text","text":"Read the right axis."}
		],
		"_meta":{"private":"fixture-only"}
	});

	fs::write(&fixture, include_str!("native_mcp_output.py")).expect("write MCP server");
	fs::write(&result, response.to_string()).expect("write MCP result");

	let listener = TcpListener::bind("127.0.0.1:0").await.expect("fixture listener");
	let address = listener.local_addr().expect("fixture address");
	let config = format!(
		"cli_auth_credentials_store=\"file\"\nmodel=\"gpt-5.6-sol\"\nmodel_provider=\"fixture\"\n\
		[model_providers.fixture]\nname=\"fixture\"\nbase_url=\"http://{address}\"\nwire_api=\"responses\"\nrequires_openai_auth=false\nsupports_websockets=false\n\
		[features]\ncode_mode=false\nenable_request_compression=false\n\
		[mcp_servers.sample]\ncommand=\"/usr/bin/python3\"\nargs={}\nrequired=true\n",
		serde_json::json!([fixture, result])
	);

	fs::write(home.join("config.toml"), config).expect("fixture config");

	let bodies = Arc::new(Mutex::new(Vec::new()));
	let backend = tokio::spawn(native_tests::serve_fixture(
		listener,
		Arc::new(AtomicUsize::new(0)),
		None,
		Some(bodies.clone()),
		None,
		|serial| match serial {
			0 => serde_json::json!({"type":"function_call","id":"fc-1","call_id":"read-1",
				"namespace":"mcp__sample","name":"read_result","arguments":"{}"}),
			_ => serde_json::json!({"type":"message","role":"assistant","id":"answer-1",
				"content":[{"type":"output_text","text":"Done"}]}),
		},
	));

	time::timeout(Duration::from_secs(45), async {
		let mut session =
			NativeSession::with_arguments(&binary, home, Default::default(), &APP_SERVER_ARGS);
		let start = session
			.client
			.thread_start(serde_json::json!({
				"cwd":home,"approvalPolicy":"never","sandbox":"read-only"
			}))
			.await
			.expect("start fixture thread");
		let thread = &start["thread"]["id"];
		let start = session
			.client
			.turn_start(serde_json::json!({
				"threadId":thread,"input":[{"type":"text","text":"Read the chart."}]
			}))
			.await
			.expect("start fixture turn");
		let turn = &start["turn"]["id"];

		loop {
			let event = session.events.recv().await.expect("fixture connection");

			if let ServerEvent::Notification { method, params } = event
				&& method == "turn/completed"
				&& params["threadId"] == *thread
				&& params["turn"]["id"] == *turn
			{
				assert_eq!(params["turn"]["status"], "completed");

				break;
			}
		}
	})
	.await
	.expect("bounded MCP turn");

	backend.abort();

	let requests = bodies.lock().expect("fixture requests");
	let input = requests[1]["input"].as_array().expect("request after MCP call");
	let call = input
		.iter()
		.find(|item| item["type"] == "function_call_output" && item["call_id"] == "read-1")
		.expect("direct tool output");
	let output = call["output"].as_array().expect("structured data and media");

	assert!(!call.to_string().contains("fixture-only"));

	let [_, data, image, caption] = output.as_slice() else {
		panic!("expected timing, one JSON block, image and caption: {output:?}");
	};

	assert_eq!(
		serde_json::from_str::<Value>(data["text"].as_str().expect("JSON text"))
			.expect("valid JSON"),
		metadata
	);
	assert_eq!(image["type"], "input_image");
	assert_eq!(image["image_url"], format!("data:image/png;base64,{PNG}"));
	assert_eq!(caption["text"], "Read the right axis.");
}
