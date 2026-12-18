//! Fixed Responses API replies for two disposable conversations. Only the
//! private route and the test step select a reply. Never decode the request body.

use std::sync::{
	Arc,
	atomic::{AtomicBool, Ordering},
};

use axum::{
	Router,
	body::Bytes,
	extract::{DefaultBodyLimit, State},
	http::{
		HeaderMap, StatusCode,
		header::{CONTENT_TYPE, HeaderName},
	},
	routing,
};
use tokio::net::TcpListener;

use decodex_core::ServerIdentity;

pub(super) const ARCHIVE: &str = "diagnostic_archive";
pub(super) const DELEGATE: &str = "diagnostic_delegate";
pub(super) const REPLY: &str = "Decodex sample complete";

const MAX_REQUEST: usize = 256 * 1_024;

pub(super) fn config(port: u16, session: &ServerIdentity) -> String {
	let mut config = format!(
		r#"model="gpt-5.6-sol"
model_provider="{ARCHIVE}"
cli_auth_credentials_store="file"
chatgpt_base_url="http://127.0.0.1:{port}"
check_for_update_on_startup=false
[features]
multi_agent=true
multi_agent_v2=true
remote_plugins=false
hooks=false
memories=false
enable_request_compression=false
[analytics]
enabled=false
"#
	);

	for provider in [ARCHIVE, DELEGATE] {
		config.push_str(&format!(
			r#"[model_providers.{provider}]
name="Decodex local diagnostic"
base_url="http://127.0.0.1:{port}/{session}/{provider}"
wire_api="responses"
requires_openai_auth=false
supports_websockets=false
"#
		));
	}

	config
}

pub(super) async fn serve(listener: TcpListener, session: ServerIdentity) {
	let mut router = Router::new();

	for provider in [ARCHIVE, DELEGATE] {
		let path = format!("/{session}/{provider}/responses");
		let pending = Arc::new(AtomicBool::new(provider == DELEGATE));

		router = router.route(&path, routing::post(response).with_state(pending));
	}

	let _ = axum::serve(listener, router.layer(DefaultBodyLimit::max(MAX_REQUEST))).await;
}

async fn response(
	State(pending): State<Arc<AtomicBool>>,
	headers: HeaderMap,
	body: Bytes,
) -> Result<([(HeaderName, &'static str); 1], String), StatusCode> {
	if !headers.get(CONTENT_TYPE).is_some_and(|value| value == "application/json") {
		return Err(StatusCode::UNSUPPORTED_MEDIA_TYPE);
	}
	if body.is_empty() {
		return Err(StatusCode::BAD_REQUEST);
	}

	// Only the initial delegation request can spawn a child. Both agents can
	// finish in either order. The observer checks the sender, turn and parent.
	let item = if pending.swap(false, Ordering::Relaxed) {
		serde_json::json!({
			"type":"function_call","id":"spawn","call_id":"spawn",
			"namespace":"collaboration","name":"spawn_agent",
			"arguments":serde_json::json!({
				"task_name":"check","message":"Decodex child sample","fork_turns":"none"
			}).to_string()
		})
	} else {
		serde_json::json!({
			"type":"message", "role":"assistant", "id":"reply",
			"content":[{"type":"output_text","text":REPLY}]
		})
	};
	let mut stream = String::new();

	for frame in [
		serde_json::json!({"type":"response.created","response":{"id":"diagnostic"}}),
		serde_json::json!({"type":"response.output_item.done","item":item}),
		serde_json::json!({
			"type": "response.completed",
			"response": {"id":"diagnostic","usage":{"input_tokens":1,"output_tokens":1,"total_tokens":2}}
		}),
	] {
		let event = frame["type"].as_str().expect("fixed event type");

		stream.push_str(&format!("event: {event}\ndata: {frame}\n\n"));
	}

	Ok(([(CONTENT_TYPE, "text/event-stream")], stream))
}

#[cfg(test)]
mod tests {
	use std::{net::Ipv4Addr, time::Duration};

	use reqwest::{Client, StatusCode, header::CONTENT_TYPE};
	use tokio::net::TcpListener;

	use crate::native_diagnostics::simulations::model::{
		self, ARCHIVE, DELEGATE, MAX_REQUEST, REPLY,
	};
	use decodex_core::ServerIdentity;

	#[tokio::test]
	async fn only_the_private_delegation_route_can_request_one_child() {
		let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
		let session = ServerIdentity::generate().unwrap();
		let host = format!("http://{}", listener.local_addr().unwrap());
		let url = |provider: &str| format!("{host}/{session}/{provider}/responses");
		let delegate = url(DELEGATE);
		let archive = url(ARCHIVE);
		let server = tokio::spawn(model::serve(listener, session));
		let client = Client::builder().no_proxy().timeout(Duration::from_secs(2)).build().unwrap();
		let post = |path: &str| client.post(path).header(CONTENT_TYPE, "application/json");

		assert_eq!(
			post(&format!("{host}/responses")).body("{}").send().await.unwrap().status(),
			StatusCode::NOT_FOUND
		);
		assert_eq!(
			client.post(&delegate).body("wrong type").send().await.unwrap().status(),
			StatusCode::UNSUPPORTED_MEDIA_TYPE
		);
		assert_eq!(post(&delegate).send().await.unwrap().status(), StatusCode::BAD_REQUEST);
		assert_eq!(
			post(&delegate).body(vec![0; MAX_REQUEST + 1]).send().await.unwrap().status(),
			StatusCode::PAYLOAD_TOO_LARGE
		);

		for (path, spawn) in
			[(&archive, false), (&delegate, true), (&delegate, false), (&delegate, false)]
		{
			let answer = post(path)
				.body(r#"{"input":"ignored sample"}"#)
				.send()
				.await
				.unwrap()
				.text()
				.await
				.unwrap();

			assert!(!answer.contains("ignored sample"));
			assert_eq!(answer.contains("spawn_agent"), spawn);
			assert_eq!(answer.contains(REPLY), !spawn);
		}

		server.abort();
	}
}
