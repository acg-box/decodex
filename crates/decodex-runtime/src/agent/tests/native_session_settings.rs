//! Check the native Code Mode settings proposal through Decodex approval.
use std::{env, fs, panic::AssertUnwindSafe, time::Duration};

use futures_util::FutureExt as _;
use serde_json::Value;
use tokio::{
	io::AsyncWriteExt as _,
	net::TcpListener,
	process::Command,
	sync::{
		mpsc,
		mpsc::{Receiver, UnboundedReceiver, UnboundedSender},
	},
	time,
};

use crate::{
	AgentCoordinator,
	account_launch::process::APP_SERVER_ARGS,
	agent::{
		AgentConfig, AgentError,
		tests::{self, native_task_references},
	},
};
use decodex_codex::app_server_client::{AppServerClient, ServerEvent};
use decodex_database::EnqueueAgentEvent;

fn verified_settings_output(body: &Value, id: &str, marker: &str) -> bool {
	body["input"].as_array().into_iter().flatten().any(|item| {
		item["type"] == "custom_tool_call_output"
			&& item["call_id"] == id
			&& item["output"].as_array().is_some_and(|output| {
				output
					.first()
					.and_then(|part| part["text"].as_str())
					.is_some_and(|header| header.lines().next() == Some("Script completed"))
					&& output.iter().skip(1).any(|part| part["text"] == marker)
			})
	})
}

async fn serve_settings_requests(listener: TcpListener, provider_tx: UnboundedSender<Value>) {
	let mut serial = 0;

	while let Ok((mut socket, _)) = listener.accept().await {
		serial += 1;

		provider_tx.send(native_task_references::read_http_body(&mut socket).await).unwrap();

		let item = match serial {
			1 =>
				serde_json::json!({"type":"custom_tool_call","name":"exec","call_id":"settings-fixture","input":r#"
const result = await tools.codex_settings__update({reasoning_effort: "high", max_concurrent_subagents: 4});
const current = await tools.codex_settings__list({});
if (!result.updated || result.saved_as_default || current.reasoning_effort !== "low" || current.max_concurrent_subagents !== 5) {
  throw new Error(JSON.stringify({result,current}));
}
text("SESSION_SETTINGS_VERIFIED");
"#}),
			3 =>
				serde_json::json!({"type":"custom_tool_call","name":"exec","call_id":"read-settings-fixture","input":r#"
const current = await tools.codex_settings__list({});
if (current.reasoning_effort !== "low" || current.max_concurrent_subagents !== 5) {
  throw new Error(JSON.stringify(current));
}
text("LATER_SETTINGS_VERIFIED");
"#}),
			_ =>
				serde_json::json!({"type":"message","role":"assistant","id":format!("message-{serial}"),"content":[{"type":"output_text","text":"Done"}]}),
		};
		let response = format!("settings-{serial}");
		let frames = [
			serde_json::json!({"type":"response.created","response":{"id":response}}),
			serde_json::json!({"type":"response.output_item.done","item":item}),
			serde_json::json!({"type":"response.completed","response":{"id":response,"usage":{"input_tokens":1,"output_tokens":1,"total_tokens":2}}}),
		];
		let body = frames
			.iter()
			.map(|frame| format!("event: {}\ndata: {frame}\n\n", frame["type"].as_str().unwrap()))
			.collect::<String>();
		let reply = format!(
			"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
			body.len()
		);

		socket.write_all(reply.as_bytes()).await.unwrap();
	}
}

#[tokio::test]
#[ignore = "requires DECODEX_NATIVE_BINARY and the packaged Code Mode host"]
async fn native_settings_approval_changes_only_the_current_session() {
	let binary = env::var_os("DECODEX_NATIVE_BINARY").expect("explicit signed native launcher");
	let temporary = tempfile::tempdir().unwrap();
	let home = temporary.path().canonicalize().unwrap();
	let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
	let address = listener.local_addr().unwrap();
	let (provider_tx, mut provider_rx) = mpsc::unbounded_channel();
	let backend = tokio::spawn(serve_settings_requests(listener, provider_tx));
	let config = format!(
		r#"model = "gpt-5.6-sol"
model_reasoning_effort = "medium"
model_provider = "fixture"
approvals_reviewer = "user"
[agents]
max_concurrent_threads_per_session = 3
[features]
multi_agent = true
multi_agent_v2 = true
code_mode = true
config_tools = true
enable_request_compression = false
[model_providers.fixture]
name = "Isolated session settings fixture"
base_url = "http://{address}"
wire_api = "responses"
requires_openai_auth = false
supports_websockets = false
"#
	);
	let config_file = home.join("config.toml");

	fs::write(&config_file, &config).unwrap();

	let (mut agent, _, _store_home) = tests::fixture().await;
	let mut command = Command::new(binary);

	command
		.args(APP_SERVER_ARGS)
		.current_dir(&home)
		.env_clear()
		.env("HOME", &home)
		.env("CODEX_HOME", &home)
		.env("PATH", "/usr/bin:/bin");

	let (client, events, mut process) = AppServerClient::spawn(&mut command).unwrap();

	agent.client = client;
	agent.config =
		AgentConfig::new("gpt-5.6-sol".into(), "medium".into(), home.display().to_string());
	agent.config.sandbox = "read-only".into();
	agent.config.approval_policy = serde_json::json!("on-request");

	let outcome = AssertUnwindSafe(time::timeout(Duration::from_secs(45), async {
		agent.initialize().await.unwrap();
		agent
			.start_agent("agent", "Request high effort and four helpers for this session.")
			.await
			.unwrap();

		approve_native_settings(&mut provider_rx, agent, events).await;

		let later = provider_rx.try_recv().unwrap();
		let readback = provider_rx.try_recv().unwrap();

		assert_eq!(later["reasoning"]["effort"], "low");
		assert!(verified_settings_output(
			&readback,
			"read-settings-fixture",
			"LATER_SETTINGS_VERIFIED"
		));
		assert_eq!(fs::read_to_string(&config_file).unwrap(), config);
	}))
	.catch_unwind()
	.await;

	process.shutdown().await.unwrap();
	backend.abort();
	outcome.expect("native settings fixture panicked").expect("native settings fixture timed out");
}

async fn approve_native_settings(
	provider_rx: &mut UnboundedReceiver<Value>,
	mut agent: AgentCoordinator,
	mut events: Receiver<ServerEvent>,
) {
	let mut approved = false;

	loop {
		let event = events.recv().await.expect("native settings event");
		let request = match &event {
			ServerEvent::Request { id, method, params }
				if method == "mcpServer/elicitation/request"
					&& params["serverName"] == "codex_settings" =>
			{
				let properties = &params["requestedSchema"]["properties"];
				let choices = properties["scope"]["oneOf"].as_array().unwrap();

				assert!(
					choices.iter().any(|choice| choice["const"] == "save"),
					"the native tool offered persistence"
				);
				assert_eq!(properties["reasoning_effort"]["default"], "high");
				assert_eq!(properties["max_concurrent_subagents"]["default"], 4);

				Some(id.clone())
			},

			_ => None,
		};
		let completed = matches!(&event, ServerEvent::Notification { method, .. } if method == "turn/completed");

		agent.handle_event(event).await.unwrap();

		if let Some(id) = request {
			assert!(!approved, "one native confirmation");

			let saved = agent.pending_requests[&id];
			let rejected = agent.respond_pending_event(saved, serde_json::json!({"action":"accept","content":{"scope":"save","reasoning_effort":"low","max_concurrent_subagents":5}})).await;

			assert!(matches!(rejected, Err(AgentError::Rejected(_))));

			let incomplete = agent
				.respond_pending_event(
					saved,
					serde_json::json!({"action":"accept","content":{"scope":"now","reasoning_effort":"low"}}),
				)
				.await;

			assert!(matches!(incomplete, Err(AgentError::Rejected(_))));
			assert_eq!(
				agent.pending_requests[&id], saved,
				"invalid choice leaves the exact request pending"
			);

			agent.respond_pending_event(saved, serde_json::json!({"action":"accept","content":{"scope":"now","reasoning_effort":"low","max_concurrent_subagents":5}})).await.unwrap();

			approved = true;
		}

		if completed {
			break;
		}
	}

	assert!(approved);

	let before = provider_rx.try_recv().unwrap();
	let after = provider_rx.try_recv().unwrap();

	assert_eq!(before["reasoning"]["effort"], "medium");
	assert_eq!(after["reasoning"]["effort"], "low");
	assert!(verified_settings_output(&after, "settings-fixture", "SESSION_SETTINGS_VERIFIED"));

	agent.store.enqueue_agent_event(EnqueueAgentEvent {
			    work_item_id: "agent".into(),
			    source_event_id: "read-current-session-settings".into(),
			    event_kind: "user_message".into(),
			    payload: serde_json::json!({"text":"Check the current session settings.","source":"user","options":{"attachments":[],"taskReferences":[]}}).to_string(),
		    }).await.unwrap();
	agent.wake_pending().await.unwrap();

	loop {
		let event = events.recv().await.expect("later native turn");
		let completed = matches!(&event, ServerEvent::Notification { method, .. } if method == "turn/completed");

		agent.handle_event(event).await.unwrap();

		if completed {
			break;
		}
	}
}
