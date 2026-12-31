//! Ephemeral tool status for calls started on this app-server connection.
use std::{collections::HashMap, sync::Mutex};

use serde_json::Value;

use crate::app_server_client::{AppServerClient, MAX_BUFFERED_EVENTS, ServerEvent};

/// Best-effort progress is separate from authoritative tool and turn boundaries.
pub const MCP_PROGRESS_METHOD: &str = "item/mcpToolCall/progress";

type Call = (String, String, String);

#[derive(Default)]
pub(super) struct McpProgress(Mutex<HashMap<Call, Option<String>>>);

impl McpProgress {
	pub(super) fn clear(&self) {
		if let Ok(mut calls) = self.0.lock() {
			calls.clear();
		}
	}

	pub(super) fn observe(&self, event: &ServerEvent) {
		let ServerEvent::Notification { method, params } = event else { return };
		let Some(thread) = params["threadId"].as_str() else { return };

		match method.as_str() {
			"item/started" | "item/completed" => {
				let item = &params["item"];

				if item["type"] != "mcpToolCall" {
					return;
				}

				let Some(key) = identity(params, &item["id"]) else { return };
				let Ok(mut calls) = self.0.lock() else { return };

				calls.remove(&key);

				if method == "item/started" && calls.len() < MAX_BUFFERED_EVENTS {
					calls.insert(key, None);
				}
			},
			"turn/completed" => {
				if let Some(turn) = params["turn"]["id"].as_str()
					&& let Ok(mut calls) = self.0.lock()
				{
					calls.retain(|(t, u, _), _| t != thread || u != turn);
				}
			},
			"turn/started" | "thread/closed" | "thread/archived" | "thread/deleted"
			| "thread/reverted" =>
				if let Ok(mut calls) = self.0.lock() {
					calls.retain(|(t, _, _), _| t != thread);
				},
			_ => {},
		}
	}

	pub(super) fn update(&self, params: &Value) {
		let Some(key) = identity(params, &params["itemId"]) else { return };
		if let Some(raw) = params["message"].as_str() {
			self.report(key, raw);
		}
	}

	fn report(&self, key: Call, raw: &str) {
		let Some(message) = public_message(raw) else { return };

		if let Ok(mut calls) = self.0.lock()
			&& let Some(slot) = calls.get_mut(&key)
		{
			*slot = Some(message);
		}
	}
}

impl AppServerClient {
	/// Attach local MCP status to a call that Codex has already started.
	/// A synchronous tool may not receive a progress token on this transport.
	pub fn report_local_mcp_progress(&self, thread: &str, turn: &str, item: &str, message: &str) {
		self.server_requests
			.mcp_progress()
			.report((thread.into(), turn.into(), item.into()), message);
	}

	/// Latest public message for this exact live MCP call. Never use it as a result.
	pub fn mcp_progress(&self, thread: &str, turn: &str, item: &str) -> Option<String> {
		let calls = self.server_requests.mcp_progress().0.lock().ok()?;

		calls.get(&(thread.into(), turn.into(), item.into()))?.clone()
	}
}

fn identity(params: &Value, item: &Value) -> Option<Call> {
	let id = |value: &Value| {
		value
			.as_str()
			.filter(|s| !s.is_empty() && s.len() <= 512 && !s.chars().any(char::is_control))
			.map(str::to_owned)
	};

	Some((id(&params["threadId"])?, id(&params["turnId"])?, id(item)?))
}

fn public_message(raw: &str) -> Option<String> {
	if raw.len() > 4_096 || decodex_core::contains_credential_material(raw) {
		return None;
	}

	let text: String = raw.chars().filter(|c| {
		(!c.is_control() || c.is_whitespace()) && !matches!(c,
			'\u{061c}' | '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}' | '\u{feff}')
	}).collect();

	decodex_core::assignment_preview(&text)
}

#[cfg(test)]
#[path = "mcp_progress_tests.rs"]
mod tests;
