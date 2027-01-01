//! Qualify the installed catalog route without assuming upstream-main endpoint support.
//! Reference: openai/codex 595cc91e8cbb1c2ca822d0311dcf12709410c582,
//! model-provider/src/models_endpoint.rs and app-server model_list tests.
use std::{env, fs, path::Path, sync::Mutex};

use tokio::{
	io::{AsyncBufReadExt as _, AsyncReadExt as _, AsyncWriteExt as _, BufReader},
	time,
};

use crate::{
	account_launch::agent_process::native_tests::{
		Arc, Duration, NativeSession, ServerEvent, Value, effort,
	},
	agent_capabilities,
};
use decodex_protocol::AgentCapabilitiesResult;

// Standard Responses now prefixes base instructions as a developer input message.
// Reference: openai/codex c9253c4977e485d6a098282ad583a6db9585d7ff.
pub(super) fn base_instructions(body: &Value) -> &str {
	assert!(body.get("instructions").is_none());

	let message = &body["input"][0];

	assert_eq!(message["type"], "message");
	assert_eq!(message["role"], "developer");

	let content = message["content"].as_array().expect("instruction content");

	assert_eq!(content.len(), 1);
	assert_eq!(content[0]["type"], "input_text");

	content[0]["text"].as_str().expect("base instruction text")
}

fn instructions(explicit: bool) -> &'static str {
	if explicit { "Explicit catalog instructions." } else { "Legacy catalog instructions." }
}

#[tokio::test]
#[ignore = "requires DECODEX_TEST_CODEX_BINARY; isolated provider catalog qualification"]
async fn installed_catalog_discovery_reports_endpoint_and_opt_in_behavior() {
	for (explicit, enabled) in [(true, true), (false, true), (true, false)] {
		time::timeout(Duration::from_secs(45), qualify(explicit, enabled))
			.await
			.expect("bounded catalog fixture");
	}
}

async fn qualify(explicit: bool, enabled: bool) {
	let binary = env::var_os("DECODEX_TEST_CODEX_BINARY").expect("explicit binary");
	let home = tempfile::tempdir_in("/tmp").expect("fixture home");
	let catalog = tokio::net::TcpListener::bind("127.0.0.1:0").await.expect("catalog listener");
	let catalog_address = catalog.local_addr().expect("catalog address");
	let catalog_calls = Arc::new(Mutex::new(Vec::new()));
	let catalog_server = tokio::spawn(serve(catalog, catalog_calls.clone(), true));
	let inference = tokio::net::TcpListener::bind("127.0.0.1:0").await.expect("inference listener");
	let inference_address = inference.local_addr().expect("inference address");
	let inference_calls = Arc::new(Mutex::new(Vec::new()));
	let inference_server = tokio::spawn(serve(inference, inference_calls.clone(), false));
	let catalog_setting = if explicit {
		format!("model_catalog_url=\"http://{catalog_address}/provider-catalog?fixture=yes\"\n")
	} else {
		String::new()
	};

	fs::write(home.path().join("config.toml"),format!("model=\"catalog-model\"\nmodel_provider=\"fixture\"\n[features]\nenable_request_compression=false\napi_key_model_discovery={enabled}\n[model_providers.fixture]\nname=\"OpenAI\"\nbase_url=\"http://{inference_address}\"\n{catalog_setting}wire_api=\"responses\"\nrequires_openai_auth=true\nsupports_websockets=false\n")).expect("config");
	fs::write(
		home.path().join("auth.json"),
		serde_json::json!({"OPENAI_API_KEY":"synthetic-catalog-token"}).to_string(),
	)
	.expect("synthetic API-key auth");

	let mut session = NativeSession::start(&binary, home.path());
	let AgentCapabilitiesResult::Available { models, .. } =
		agent_capabilities::read(&session.client).await
	else {
		panic!("native catalog result")
	};
	let model = models.iter().find(|model| model.model.as_str() == "catalog-model");
	let found = model.is_some();
	let explicit_used = !catalog_calls.lock().expect("catalog calls").is_empty();
	let legacy_used = !inference_calls.lock().expect("inference calls").is_empty();

	assert!(!(explicit_used && legacy_used), "one native metadata authority");
	assert_eq!(found, explicit_used || legacy_used);
	assert!(!explicit_used || explicit && enabled);
	assert!(!legacy_used || enabled);

	if explicit && enabled {
		assert!(found, "native catalog discovery must have an observable owner");
	}

	eprintln!(
		"catalog explicit={explicit} enabled={enabled}: {}",
		if explicit_used {
			"explicit endpoint"
		} else if legacy_used {
			"legacy inference endpoint; model_catalog_url not honored"
		} else {
			"bundled catalog"
		}
	);

	if let Some(model) = model {
		assert!(model.efforts.iter().any(|level| level.as_str() == "persistent"));

		qualify_inference(&mut session, home.path(), &inference_calls, explicit_used).await;
	}

	drop(session);

	assert!(!catalog_server.is_finished(), "catalog route/auth assertions passed");
	assert!(!inference_server.is_finished(), "inference route/auth assertions passed");
	assert!(catalog_calls.lock().expect("calls").iter().all(|v| v["method"] == "GET"));

	catalog_server.abort();
	inference_server.abort();
}

async fn qualify_inference(
	session: &mut NativeSession,
	home: &Path,
	calls: &Mutex<Vec<Value>>,
	explicit: bool,
) {
	assert!(
		calls.lock().expect("calls").iter().all(|v| v["method"] == "GET"),
		"discovery does not start inference"
	);

	let response = session
		.client
		.thread_start(
			serde_json::json!({"cwd":home,"model":"catalog-model","approvalPolicy":"never","sandbox":"read-only"}),
		)
		.await
		.expect("thread");
	let thread = response["thread"]["id"].as_str().expect("thread id");

	session
		.client
		.turn_start(
			serde_json::json!({"threadId":thread,"input":[{"type":"text","text":"Return fixture output"}]}),
		)
		.await
		.expect("turn");

	loop {
		if let ServerEvent::Notification { method, params } =
			session.events.recv().await.expect("event")
			&& method == "turn/completed"
			&& params["threadId"] == thread
		{
			assert_eq!(params["turn"]["status"], "completed");

			break;
		}
	}

	let calls = calls.lock().expect("calls");
	let bodies: Vec<_> = calls.iter().filter(|v| v["method"] == "POST").collect();

	assert_eq!(bodies.len(), 1);
	assert_eq!(bodies[0]["body"]["model"], "catalog-model");
	assert_eq!(base_instructions(&bodies[0]["body"]), instructions(explicit));

	// Standard Responses accepts content kinds but not per-content attribution.
	let items = bodies[0]["body"]["input"].as_array().expect("native Responses input");

	assert!(items.iter().all(|item| {
		item["internal_chat_message_metadata_passthrough"].get("content_item_metadata").is_none()
	}));
}

async fn serve(listener: tokio::net::TcpListener, calls: Arc<Mutex<Vec<Value>>>, explicit: bool) {
	while let Ok((socket, _)) = listener.accept().await {
		let mut socket = BufReader::new(socket);
		let mut line = String::new();

		socket.read_line(&mut line).await.expect("request");

		let mut parts = line.split_whitespace();
		let method = parts.next().expect("method").to_owned();
		let target = parts.next().expect("target").to_owned();
		let mut length = 0;
		let mut authenticated = false;

		loop {
			line.clear();

			assert!(socket.read_line(&mut line).await.expect("header") > 0);

			if line == "\r\n" {
				break;
			}

			if let Some((name, value)) = line.split_once(':') {
				if name.eq_ignore_ascii_case("content-length") {
					length = value.trim().parse::<usize>().expect("length");
				}
				if name.eq_ignore_ascii_case("authorization") {
					assert_eq!(value.trim(), "Bearer synthetic-catalog-token");

					authenticated = true;
				}
			}
		}

		assert!(authenticated);
		assert!(length <= 2 * 1_024 * 1_024);

		let mut bytes = vec![0; length];

		socket.read_exact(&mut bytes).await.expect("body");

		let body = if bytes.is_empty() {
			Value::Null
		} else {
			serde_json::from_slice(&bytes).expect("JSON")
		};

		calls
			.lock()
			.expect("calls")
			.push(serde_json::json!({"method":method,"target":target,"body":body}));

		let (content_type, response) = if method == "GET" {
			assert!(target.starts_with(if explicit { "/provider-catalog?" } else { "/models?" }));

			let version = target
				.split_once('?')
				.and_then(|(_, query)| {
					query.split('&').find_map(|part| part.strip_prefix("client_version="))
				})
				.expect("native model discovery reports its build version");

			assert!(!version.is_empty());

			// The catalog uses the numerical Cargo version, independent of the source SHA.
			#[cfg(target_os = "macos")]
			{
				let pin = decodex_components::RuntimeLock::embedded().expect("reviewed runtime");

				assert_eq!(Some(version), pin.version.split(['+', '-']).next());
			}

			if explicit {
				assert!(target.contains("fixture=yes"));
			}

			let mut model = effort::fixture_model("catalog-model", "high");

			model["supported_reasoning_levels"]
				.as_array_mut()
				.expect("fixture model reasoning levels")
				.push(serde_json::json!({"effort":"persistent","description":"Persistent mode"}));

			model["model_messages"]["instructions_template"] =
				serde_json::json!(instructions(explicit));

			("application/json", serde_json::json!({"models":[model]}).to_string())
		} else {
			assert!(!explicit);
			assert_eq!(method, "POST");
			assert_eq!(target, "/responses");

			let frames = [
				serde_json::json!({"type":"response.created","response":{"id":"fixture"}}),
				serde_json::json!({"type":"response.completed","response":{"id":"fixture","usage":{"input_tokens":1,"output_tokens":0,"total_tokens":1}}}),
			];

			(
				"text/event-stream",
				frames
					.iter()
					.map(|v| format!("event: {}\ndata: {v}\n\n", v["type"].as_str().expect("type")))
					.collect(),
			)
		};
		let response = format!(
			"HTTP/1.1 200 OK\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{response}",
			response.len()
		);

		socket.get_mut().write_all(response.as_bytes()).await.expect("response");
	}
}
