//! Verify the declared form extension through real native MCP and Agent replies.
use std::{
	env, fs,
	panic::AssertUnwindSafe,
	path::Path,
	sync::{
		Arc,
		atomic::{AtomicUsize, Ordering},
	},
	time::Duration,
};

use futures_util::FutureExt as _;
use serde_json::{self, Value};
use tokio::{io::AsyncWriteExt as _, process::Command, time};

use crate::agent::{
	AgentConfig, AgentCoordinator,
	tests::{self, native_task_references},
};
use decodex_codex::app_server_client::{AppServerClient, RequestId, ServerEvent};

fn assert_record(path: &Path, action: &str) {
	let recorded: Value =
		serde_json::from_slice(&fs::read(path).expect("fixture record")).expect("record JSON");
	let extensions = recorded["capabilities"]["extensions"].as_object().expect("MCP extensions");

	assert_eq!(extensions.get("openai/form"), Some(&serde_json::json!({})));
	assert!(extensions.keys().all(|key| !key.starts_with("openai/") || key == "openai/form"));

	let replies = recorded["replies"].as_array().expect("MCP replies");

	assert_eq!(replies.len(), 1);

	if action == "error" {
		assert_eq!(replies[0]["error"]["code"], -32_602);
		assert!(
			replies[0].get("result").is_none(),
			"unsupported verification must not produce proof"
		);

		return;
	}

	assert_eq!(replies[0]["result"]["action"], action);
	assert_eq!(
		replies[0]["result"]["content"],
		if action == "accept" { serde_json::json!({"answer":"wire-value"}) } else { Value::Null }
	);
}

fn native_form_request(event: &ServerEvent, opaque: bool, verification: bool) -> Option<RequestId> {
	match event {
		ServerEvent::Request { id, method, params }
			if method == "mcpServer/elicitation/request" =>
		{
			assert!(!verification, "undeclared verification must not become a Agent form");
			assert_eq!(params["mode"], "openai/form");
			assert_eq!(params["_meta"]["fixture/source"], "native-mcp");

			if opaque {
				assert_eq!(params["requestedSchema"], true);
			} else {
				assert_eq!(
					params["requestedSchema"]["properties"]["answer"]["oneOf"][0]["const"],
					"wire-value"
				);
			}

			Some(id.clone())
		},
		_ => None,
	}
}

#[tokio::test]
#[ignore = "requires DECODEX_NATIVE_BINARY; isolated native MCP form qualification"]
async fn native_openai_form_negotiates_and_round_trips_through_agent() {
	for (approval, sandbox, opaque, verification) in [
		("on-request", "read-only", false, false),
		("on-request", "read-only", true, false),
		("never", "danger-full-access", false, false),
		("on-request", "read-only", false, true),
	] {
		let binary = env::var("DECODEX_NATIVE_BINARY").unwrap();
		let home = tempfile::tempdir().unwrap();
		let home_path = home.path().canonicalize().unwrap();
		let server_path = home_path.join("form_server.py");
		let record = home_path.join("mcp_record.json");

		fs::write(&server_path, include_str!("native_form_server.py")).unwrap();

		let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
		let address = listener.local_addr().unwrap();
		let calls = Arc::new(AtomicUsize::new(0));
		let backend = tokio::spawn(serve(listener, Arc::clone(&calls)));

		fs::write(home_path.join("config.toml"), format!(
		"model = \"gpt-5.6-sol\"\nmodel_provider = \"fixture\"\ncli_auth_credentials_store = \"file\"\napprovals_reviewer = \"user\"\n[model_providers.fixture]\nname = \"Isolated form fixture\"\nbase_url = \"http://{address}\"\nwire_api = \"responses\"\nrequires_openai_auth = false\nsupports_websockets = false\n[mcp_servers.fixture]\ncommand = \"/usr/bin/python3\"\nargs = [{}, {}, {}, {}]\nrequired = true\n",
		serde_json::json!(server_path),serde_json::json!(record),serde_json::json!(opaque.to_string()),serde_json::json!(verification.to_string()))).unwrap();

		let (mut agent, _, _store_home) = tests::fixture().await;
		let mut command = Command::new(binary);

		command
			.arg("app-server")
			.current_dir(&home_path)
			.env_clear()
			.env("HOME", &home_path)
			.env("CODEX_HOME", &home_path)
			.env("PATH", "/usr/bin:/bin");

		let (client, mut events, mut process) = AppServerClient::spawn(&mut command).unwrap();

		agent.client = client;
		agent.config = AgentConfig::new(
			"gpt-5.6-sol".into(),
			"medium".into(),
			home_path.display().to_string(),
		);
		agent.config.sandbox = sandbox.into();
		agent.config.approval_policy = serde_json::json!(approval);

		let result = AssertUnwindSafe(time::timeout(Duration::from_secs(40), async {
			agent.initialize().await.unwrap();
			agent.start_agent("agent", "Call the fixture MCP tool.").await.unwrap();

			let mut saved = None;

			loop {
				let event = events.recv().await.expect("native form events");
				let request = native_form_request(&event, opaque, verification);
				let done = matches!(&event,ServerEvent::Notification {method,..} if method == "turn/completed");

				if let ServerEvent::Notification { method, params } = &event
					&& method == "turn/completed"
				{
					assert_eq!(params["turn"]["status"], "completed", "fixture terminal: {params}");
				}

				agent.handle_event(event).await.unwrap();

				if let Some(id) = request {
					saved = Some(answer_form(&mut agent, &id, opaque).await);
				}

				if done {
					break;
				}
			}

			if approval == "on-request" && !verification {
				let event = agent
					.store
					.get_agent_inbox_event(saved.expect("native form forwarded"))
					.await
					.unwrap();

				assert!(event.disposition.is_some());
			} else {
				assert!(
					saved.is_none(),
					"native policy and capability gates must remain authoritative"
				);
			}

			assert_record(
				&record,
				if verification {
					"error"
				} else if approval == "never" {
					"decline"
				} else if opaque {
					"cancel"
				} else {
					"accept"
				},
			);

			assert_eq!(calls.load(Ordering::Acquire), 2);
		}))
		.catch_unwind()
		.await;

		process.shutdown().await.unwrap();
		backend.abort();
		result
			.expect("native form qualification panicked")
			.expect("native form qualification timed out");
	}
}

#[tokio::test]
#[ignore = "requires DECODEX_NATIVE_BINARY; isolated native MCP user review qualification"]
async fn native_user_review_preserves_standard_form_and_url_requests() {
	for (mode, approval, sandbox, expected_requests) in [
		("form", "on-request", "read-only", 1),
		("url", "on-request", "read-only", 1),
		("input", "never", "danger-full-access", 1),
		("form", "never", "danger-full-access", 0),
	] {
		let home = tempfile::tempdir().unwrap();
		let path = home.path().canonicalize().unwrap();
		let script = path.join("server.py");
		let record = path.join("record.json");

		fs::write(&script, include_str!("native_form_server.py")).unwrap();

		let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
		let address = listener.local_addr().unwrap();
		let calls = Arc::new(AtomicUsize::new(0));
		let backend = tokio::spawn(serve(listener, Arc::clone(&calls)));

		fs::write(path.join("config.toml"), format!(
			"model = \"gpt-5.6-sol\"\nmodel_provider = \"fixture\"\ncli_auth_credentials_store = \"file\"\napprovals_reviewer = \"user\"\n[model_providers.fixture]\nname = \"Isolated MCP review\"\nbase_url = \"http://{address}\"\nwire_api = \"responses\"\nrequires_openai_auth = false\nsupports_websockets = false\n[mcp_servers.fixture]\ncommand = \"/usr/bin/python3\"\nargs = [{}, {}, \"false\", \"false\", {}]\nrequired = true\n",
			serde_json::json!(script), serde_json::json!(record), serde_json::json!(mode))).unwrap();

		let mut command = Command::new(env::var("DECODEX_NATIVE_BINARY").unwrap());

		command
			.arg("app-server")
			.current_dir(&path)
			.env_clear()
			.env("HOME", &path)
			.env("CODEX_HOME", &path)
			.env("PATH", "/usr/bin:/bin");

		let (client, mut events, mut process) = AppServerClient::spawn(&mut command).unwrap();
		let (mut agent, _, _store_home) = tests::fixture().await;

		agent.client = client;
		agent.config =
			AgentConfig::new("gpt-5.6-sol".into(), "medium".into(), path.display().to_string());
		agent.config.sandbox = sandbox.into();
		agent.config.approval_policy = serde_json::json!(approval);

		let result = AssertUnwindSafe(time::timeout(
			Duration::from_secs(30), async {
				agent.initialize().await.unwrap();
				agent.start_agent("agent", "Call the fixture and ask for my decision.").await.unwrap();

				let mut request_count = 0;

				loop {
					let event = events.recv().await.expect("native MCP event");
					let pending = match &event {
						ServerEvent::Request { id, method, params } if method == "mcpServer/elicitation/request" => {
							assert_eq!(params["mode"], if mode == "input" { "form" } else { mode });

							if mode == "url" { assert_eq!(params["url"], "https://example.test/approval"); }

							else {
								let schema = &params["requestedSchema"];

								assert_eq!(schema["required"], serde_json::json!(["answer"]));

								for key in ["minimum", "maximum", "default"] {
									assert_eq!(schema["properties"]["reference"][key], 9_007_199_254_740_993_u64, "{key}");
								}
							}

							Some(id.clone())
						},
						_ => None,
					};
					let done = matches!(&event, ServerEvent::Notification {method,..} if method == "turn/completed");

					if let ServerEvent::Notification { method, params } = &event
						&& method == "turn/completed"
					{
						assert_eq!(params["turn"]["status"], "completed", "native MCP terminal: {params}");
					}

					agent.handle_event(event).await.unwrap();

					if let Some(id) = pending {
						request_count += 1;

						let saved = agent.pending_requests[&id];

						agent.respond_pending_event(saved, serde_json::json!({"action":"decline","content":null})).await.unwrap();

						assert!(agent.store.get_agent_inbox_event(saved).await.unwrap().disposition.is_some());
						assert!(agent.respond_pending_event(saved, serde_json::json!({"action":"accept"})).await.is_err());
					}

					if done { break; }
				}

				assert_eq!(request_count, expected_requests, "{mode} under {approval}");

				assert_record(&record, "decline");

				assert_eq!(calls.load(Ordering::Acquire), 2);
			},
		)).catch_unwind().await;

		process.shutdown().await.unwrap();
		backend.abort();
		result.expect("native MCP user review panicked").expect("native MCP user review timed out");
	}
}

async fn serve(listener: tokio::net::TcpListener, calls: Arc<AtomicUsize>) {
	while let Ok((mut socket, _)) = listener.accept().await {
		let body = native_task_references::read_http_body(&mut socket).await;
		let serial = calls.fetch_add(1, Ordering::AcqRel);
		let item = if serial == 0 {
			serde_json::json!({"type":"function_call","id":"form-call","call_id":"form-call","namespace":"mcp__fixture","name":"form_fixture","arguments":"{}"})
		} else {
			assert!(body.to_string().contains("Fixture form action:"));

			serde_json::json!({"type":"message","role":"assistant","id":"form-answer","content":[{"type":"output_text","text":"Form complete"}]})
		};
		let frames = [
			serde_json::json!({"type":"response.created","response":{"id":format!("form-{serial}")}}),
			serde_json::json!({"type":"response.output_item.done","item":item}),
			serde_json::json!({"type":"response.completed","response":{"id":format!("form-{serial}")}}),
		];
		let data = frames
			.iter()
			.map(|v| format!("event: {}\ndata: {v}\n\n", v["type"].as_str().expect("event type")))
			.collect::<String>();
		let response = format!(
			"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{data}",
			data.len()
		);

		socket.write_all(response.as_bytes()).await.expect("fixture response");
	}
}

async fn answer_form(agent: &mut AgentCoordinator, id: &RequestId, opaque: bool) -> i64 {
	let event_id = agent.pending_requests[id];

	assert!(
		agent
			.respond_pending_event(
				event_id,
				serde_json::json!({"action":"accept","content":{"answer":"Display label"}})
			)
			.await
			.is_err()
	);

	if opaque {
		assert!(
			agent
				.respond_pending_event(
					event_id,
					serde_json::json!({"action":"accept","content":null})
				)
				.await
				.is_err()
		);
	}

	let response = if opaque {
		serde_json::json!({"action":"cancel","content":null})
	} else {
		serde_json::json!({"action":"accept","content":{"answer":"wire-value"},"_meta":null})
	};

	agent.respond_pending_event(event_id, response).await.expect("explicit native form reply");

	assert!(
		agent
			.respond_pending_event(event_id, serde_json::json!({"action":"cancel","content":null}))
			.await
			.is_err()
	);

	event_id
}
