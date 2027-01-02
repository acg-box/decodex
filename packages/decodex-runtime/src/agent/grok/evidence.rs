//! Accept evidence only from Grok Build's completed X search, including replay.
//! Never retain thoughts or pass through arbitrary tool output and metadata.
use std::collections::{BTreeSet, HashMap};

use agent_client_protocol::v1::schema::{
	ContentBlock, SessionId, SessionNotification, SessionUpdate, ToolCall, ToolCallId,
	ToolCallStatus,
};
use serde_json::Value;

#[derive(Default)]
pub(super) struct Evidence {
	session: Option<SessionId>,
	input: String,
	answer: String,
	calls: HashMap<ToolCallId, ToolCall>,
	invalid: bool,
}
impl Evidence {
	pub fn observe(&mut self, notification: SessionNotification) {
		let id = self.session.get_or_insert_with(|| notification.session_id.clone());

		if *id != notification.session_id {
			self.invalid = true;

			return;
		}

		match notification.update {
			SessionUpdate::AgentMessageChunk(chunk) => {
				if let ContentBlock::Text(text) = chunk.content {
					self.answer.push_str(&text.text);
				}
			},
			SessionUpdate::UserMessageChunk(chunk) => {
				if let ContentBlock::Text(text) = chunk.content {
					self.input.push_str(&text.text);
				}
			},
			SessionUpdate::ToolCall(call) => {
				self.calls.insert(call.tool_call_id.clone(), call);
			},
			SessionUpdate::ToolCallUpdate(update) => {
				if let Some(call) = self.calls.get_mut(&update.tool_call_id) {
					call.update(update.fields);

					if let Some(meta) = update.meta {
						call.meta.get_or_insert_default().extend(meta);
					}
				}
			},
			_ => {},
		}
	}

	pub fn result(&self, id: &SessionId, replay: Option<&str>) -> Result<Value, &'static str> {
		if self.invalid
			|| self.session.as_ref() != Some(id)
			|| replay.is_some_and(|expected| self.input != expected)
		{
			return Err("Grok did not return the requested session.");
		}

		let mut sources = BTreeSet::new();

		for call in self.calls.values() {
			let Some(tool) = call.meta.as_ref().and_then(|m| m.get("x.ai/tool")) else {
				return Err("Grok returned an unidentified tool.");
			};

			if tool["namespace"] != "grok_build"
				|| !matches!(tool["name"].as_str(), Some("search_tool" | "x_search"))
			{
				return Err("Grok used a tool outside the requested X search.");
			}
			if tool["name"] == "x_search"
				&& call.status == ToolCallStatus::Completed
				&& let Some(links) =
					call.raw_output.as_ref().and_then(|v| v["citations"].as_array())
			{
				sources.extend(links.iter().filter_map(Value::as_str).filter(|s| post_url(s)));
			}
		}

		if sources.is_empty() {
			return Err("Grok returned no verifiable X posts. Do not cite an unverified link.");
		}

		let mut result =
			serde_json::json!({"posts":sources.into_iter().take(20).collect::<Vec<_>>()});
		// The model may add a plausible link even if the search did not return it.
		// Keep citation provenance independent of the optional plain-text summary.
		let answer = self.answer.trim();

		if !answer.is_empty()
			&& answer.len() <= 16_384
			&& !decodex_core::contains_credential_material(answer)
			&& !answer.contains("://")
			&& !answer.to_ascii_lowercase().contains("x.com/")
		{
			result["summary"] = serde_json::json!(answer);
		}

		Ok(result)
	}
}

fn post_url(url: &str) -> bool {
	let Some(path) = url.strip_prefix("https://x.com/") else { return false };
	let Some((author, id)) = path.split_once("/status/") else { return false };

	(1..=15).contains(&author.len())
		&& author.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
		&& !id.is_empty()
		&& id.bytes().all(|b| b.is_ascii_digit())
		&& id.parse::<u64>().is_ok_and(|n| n > 0)
}
