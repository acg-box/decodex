//! Fixed Responses API replies for two diagnostic conversations. The synthetic
//! model can only return text or ask Codex to delegate one fixed task.
use axum::{
	Router,
	body::Bytes,
	http::{
		StatusCode,
		header::{CONTENT_TYPE, HeaderName},
	},
	routing,
};
use serde_json::Value;
use tokio::net::TcpListener;

pub(super) const PROVIDER: &str = "diagnostic";
pub(super) const ARCHIVE: &str = "Decodex archive sample";
pub(super) const DELEGATE: &str = "Decodex delegation sample";
pub(super) const REPLY: &str = "Decodex child reply";

const TASK: &str = "Decodex child sample";

pub(super) fn config(port: u16) -> String {
	format!(
		r#"model="gpt-5.6-sol"
model_provider="{PROVIDER}"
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
[model_providers.{PROVIDER}]
name="Decodex local diagnostic"
base_url="http://127.0.0.1:{port}"
wire_api="responses"
requires_openai_auth=false
supports_websockets=false
"#
	)
}

pub(super) async fn serve(listener: TcpListener) {
	let router = Router::new().route("/responses", routing::post(response));
	let _ = axum::serve(listener, router).await;
}

fn message(text: &str) -> Value {
	serde_json::json!({
		"type": "message", "role": "assistant", "id": "reply",
		"content": [{"type":"output_text", "text":text}]
	})
}

fn output(input: &Value) -> Option<Value> {
	let text = input.pointer("/content/0/text").and_then(Value::as_str);

	match (input["type"].as_str()?, text) {
		("message", Some(ARCHIVE)) if input["role"] == "user" =>
			Some(message("Archive sample saved")),
		("message", Some(DELEGATE)) if input["role"] == "user" => Some(serde_json::json!({
			"type":"function_call","id":"spawn","call_id":"spawn",
			"namespace":"collaboration","name":"spawn_agent",
			"arguments":serde_json::json!({"task_name":"check","message":TASK,"fork_turns":"none"}).to_string()
		})),
		("function_call_output", _) if input["call_id"] == "spawn" => Some(message("Delegated")),
		("agent_message", _)
			if input["author"] == "/root"
				&& input["recipient"] == "/root/check"
				&& input["content"]
					.as_array()?
					.iter()
					.any(|part| part["encrypted_content"] == TASK || part["text"] == TASK) =>
			Some(message(REPLY)),
		_ => None,
	}
}

async fn response(bytes: Bytes) -> Result<([(HeaderName, &'static str); 1], String), StatusCode> {
	let body: Value = serde_json::from_slice(&bytes).map_err(|_| StatusCode::BAD_REQUEST)?;
	let item = body["input"]
		.as_array()
		.and_then(|input| input.last())
		.and_then(output)
		.ok_or(StatusCode::BAD_REQUEST)?;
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

	#[test]
	fn fixed_replies_require_the_expected_request_and_child_recipient() {
		let mut task = serde_json::json!({
			"type":"agent_message", "author":"/root", "recipient":"/root/check",
			"content":[
				{"type":"input_text","text":"NEW_TASK"},
				{"type":"encrypted_content","encrypted_content":super::TASK}
			]
		});

		assert_eq!(super::output(&task).unwrap()["content"][0]["text"], super::REPLY);

		task["recipient"] = serde_json::json!("/root/other");

		assert!(super::output(&task).is_none());
		assert!(
			super::output(&serde_json::json!({"type":"message","content":[{"text":"arbitrary"}]}))
				.is_none()
		);
		assert!(
			super::output(&serde_json::json!({"type":"function_call_output","call_id":"other"}))
				.is_none()
		);
	}
}
