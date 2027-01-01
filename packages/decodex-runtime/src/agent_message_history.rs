//! Read public native messages through the existing bounded item-page owner.
pub(crate) mod excerpts;

pub(crate) use decodex_codex::app_server_client::assistant_text;

use std::{collections::HashSet, mem, time::Duration};

use serde_json::Value;
use tokio::time;

use crate::{
	agent::{self, selected_input},
	agent_message_history::excerpts::Exchange,
};
use decodex_codex::app_server_client::{AppServerClient, ClientError, MAX_FRAME_BYTES};

pub(crate) struct History {
	pub exchanges: Vec<Exchange>,
	pub latest_turn: Option<String>,
}

pub(crate) struct Message {
	pub user: bool,
	pub text: String,
}

#[derive(Default)]
struct Recent {
	purpose: Purpose,
	seen: HashSet<String>,
	messages: Vec<Message>,
	latest: Option<String>,
	bytes: usize,
}
impl Recent {
	fn push(&mut self, turn: &Value, items: &Value) -> Result<bool, ClientError> {
		let id = turn_id(turn)?;

		if !self.seen.insert(id.to_owned()) {
			return Err(ClientError::InvalidFrame);
		}

		self.latest.get_or_insert_with(|| id.into());

		match turn["status"].as_str() {
			Some("inProgress") => return Err(ClientError::StaleHistory),
			Some("completed" | "interrupted" | "failed") => {},
			_ => return Err(ClientError::InvalidFrame),
		}

		let items = items.as_array().ok_or(ClientError::InvalidFrame)?;
		let filtered = items.iter().filter(|item| {
			(!self.purpose.voice() || !agent::voice_handoff(item))
				&& (!self.purpose.final_only()
					|| item["type"] != "agentMessage"
					|| item["phase"].as_str().is_none_or(|phase| phase == "final_answer"))
		});
		let mut next = visible(filtered, self.purpose)?;

		if self.purpose.voice() {
			for message in &mut next {
				message.text =
					format!("[Native task turn {}]\n{}", serde_json::json!(id), message.text);
			}
		}
		if turn["status"] != "completed"
			&& let Some(user) = next.iter_mut().find(|m| m.user)
		{
			user.text.push_str(if turn["status"] == "failed" {
				"\n[Native turn failed]"
			} else {
				"\n[Native turn interrupted]"
			});
		}

		self.bytes += next.iter().map(|message| message.text.len()).sum::<usize>();

		if self.bytes > MAX_FRAME_BYTES {
			return Err(ClientError::CapacityExceeded);
		}

		next.reverse();
		self.messages.extend(next);

		Ok(select(&self.messages).iter().filter(|e| !e.assistant.is_empty()).count() >= 8)
	}

	fn finish(self) -> Result<History, ClientError> {
		if self.purpose.voice() {
			Ok(History { exchanges: select(&self.messages), latest_turn: self.latest })
		} else {
			finish(select(&self.messages), self.latest)
		}
	}
}

#[derive(Clone, Copy, Default, PartialEq)]
enum Purpose {
	#[default]
	History,
	Voice,
	Title,
	Assistant,
}
impl Purpose {
	fn voice(self) -> bool {
		matches!(self, Self::Voice | Self::Assistant)
	}

	fn final_only(self) -> bool {
		matches!(self, Self::Title | Self::Assistant)
	}
}

// Input is newest-first, including native item order within each turn.
pub(crate) fn select(messages: &[Message]) -> Vec<Exchange> {
	let mut exchanges = Vec::new();
	let mut current = Exchange::default();
	let mut answered = 0;

	for message in messages {
		if !message.user && !current.user.is_empty() {
			answered += usize::from(!current.assistant.is_empty());

			exchanges.push(mem::take(&mut current));

			if answered == 8 {
				break;
			}
		}

		let field = if message.user { &mut current.user } else { &mut current.assistant };

		*field = if field.is_empty() {
			message.text.clone()
		} else {
			format!("{}\n\n{field}", message.text)
		};
	}

	if !current.user.is_empty() || !current.assistant.is_empty() {
		exchanges.push(current);
	}

	exchanges.reverse();

	exchanges
}

pub(crate) async fn read(
	client: &AppServerClient,
	thread: &str,
	voice: bool,
) -> Result<History, ClientError> {
	let purpose = if voice { Purpose::Voice } else { Purpose::History };

	time::timeout(Duration::from_secs(25), read_inner(client, thread, purpose))
		.await
		.map_err(|_| ClientError::Io)?
}

pub(crate) async fn read_for_title(
	client: &AppServerClient,
	thread: &str,
) -> Result<History, ClientError> {
	time::timeout(Duration::from_secs(25), read_inner(client, thread, Purpose::Title))
		.await
		.map_err(|_| ClientError::Io)?
}

/// Read source-backed context handoff text, excluding internal voice delegation and commentary.
pub(crate) async fn read_for_assistant(
	client: &AppServerClient,
	thread: &str,
) -> Result<History, ClientError> {
	time::timeout(Duration::from_secs(25), read_inner(client, thread, Purpose::Assistant))
		.await
		.map_err(|_| ClientError::Io)?
}

fn turn_id(turn: &Value) -> Result<&str, ClientError> {
	turn["id"]
		.as_str()
		.filter(|id| !id.is_empty() && id.len() <= 512)
		.ok_or(ClientError::InvalidFrame)
}

fn finish(exchanges: Vec<Exchange>, latest_turn: Option<String>) -> Result<History, ClientError> {
	if exchanges.iter().all(|e| e.user.is_empty() && e.assistant.is_empty()) {
		return Err(ClientError::InvalidFrame);
	}

	Ok(History { exchanges, latest_turn })
}

fn visible<'a>(
	items: impl IntoIterator<Item = &'a Value>,
	purpose: Purpose,
) -> Result<Vec<Message>, ClientError> {
	let mut messages = Vec::new();

	for item in items {
		// This internal handoff is not the visible voice transcript. Do not summarize it.
		if agent::voice_handoff(item) {
			return Err(ClientError::InvalidFrame);
		}

		let (user, text) = match item["type"].as_str() {
			Some("userMessage") => {
				let parts = item["content"].as_array().ok_or(ClientError::InvalidFrame)?;
				// A title describes the question. Exclude only the verified, separate
				// file and reference envelopes. Keep genuine user text and all handoffs.
				let omit_context =
					purpose == Purpose::Title && selected_input::split(parts).is_some();
				let text = parts
					.iter()
					.enumerate()
					.map(|(index, part)| match part["type"].as_str() {
						Some("text") if omit_context && index > 0 => Ok("[Attachment]".into()),
						Some("text") => part["text"]
							.as_str()
							.map(str::to_owned)
							.ok_or(ClientError::InvalidFrame),
						Some("image" | "localImage") => Ok("[Image attachment]".into()),
						Some("skill" | "mention") => part["name"]
							.as_str()
							.map(|name| format!("[Reference: {name}]"))
							.ok_or(ClientError::InvalidFrame),
						_ => Ok("[Attachment]".into()),
					})
					.collect::<Result<Vec<_>, _>>()?
					.join("\n");

				(true, decodex_protocol::render_agent_async_question_history(&text))
			},
			Some("agentMessage") =>
				(false, assistant_text(item).ok_or(ClientError::InvalidFrame)?.to_owned()),
			_ => continue,
		};

		if !text.trim().is_empty() {
			messages.push(Message { user, text: text.trim().into() });
		}
	}

	Ok(messages)
}

async fn read_inner(
	client: &AppServerClient,
	thread: &str,
	purpose: Purpose,
) -> Result<History, ClientError> {
	let metadata = client.thread_read(serde_json::json!({"threadId":thread})).await?;

	if metadata["thread"]["id"] != thread {
		return Err(ClientError::InvalidFrame);
	}

	let mut recent = Recent { purpose, ..Default::default() };

	match metadata["thread"]["historyMode"].as_str() {
		Some("legacy") => {
			let history = client
				.thread_read(serde_json::json!({"threadId":thread,"includeTurns":true}))
				.await?;

			if history["thread"]["id"] != thread {
				return Err(ClientError::InvalidFrame);
			}

			// Migration can finish between the metadata read and the legacy read.
			if let Some(mode) = history["thread"].get("historyMode") {
				if mode == "paginated" {
					return read_pages(client, thread, recent).await;
				}
				if mode != "legacy" {
					return Err(ClientError::InvalidFrame);
				}
			}

			let turns = history["thread"]["turns"].as_array().ok_or(ClientError::InvalidFrame)?;

			for turn in turns.iter().rev().take(64) {
				if recent.push(turn, &turn["items"])? {
					return recent.finish();
				}
			}

			if turns.len() > 64 {
				return Err(ClientError::CapacityExceeded);
			}

			recent.finish()
		},
		Some("paginated") => read_pages(client, thread, recent).await,
		_ => Err(ClientError::InvalidFrame),
	}
}

async fn read_pages(
	client: &AppServerClient,
	thread: &str,
	mut recent: Recent,
) -> Result<History, ClientError> {
	let mut cursor: Option<String> = None;
	let mut cursors = HashSet::new();
	let mut item_pages = client.thread_message_items(thread, true);

	for _ in 0..8 {
		let page = client
			.request(
				"thread/turns/list",
				serde_json::json!({
					"threadId":thread, "cursor":cursor, "limit":8, "sortDirection":"desc", "itemsView":"notLoaded"
				}),
			)
			.await?;
		let turns = page["data"].as_array().ok_or(ClientError::InvalidFrame)?;

		if turns.len() > 8 {
			return Err(ClientError::InvalidFrame);
		}

		for turn in turns {
			let items = item_pages.read_turn(turn_id(turn)?).await?;

			if recent.push(turn, &items)? {
				return recent.finish();
			}
		}

		match page.get("nextCursor").ok_or(ClientError::InvalidFrame)? {
			Value::Null => {
				item_pages.finish()?;

				return recent.finish();
			},
			Value::String(next)
				if !next.is_empty() && next.len() <= 4_096 && cursors.insert(next.clone()) =>
				cursor = Some(next.clone()),
			_ => return Err(ClientError::InvalidFrame),
		}
	}

	Err(ClientError::CapacityExceeded)
}

#[cfg(test)]
#[path = "agent_message_history/tests.rs"]
mod tests;
