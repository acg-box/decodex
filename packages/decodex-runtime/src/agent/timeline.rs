//! Bounded public projection of native timeline facts; never enqueue history as input.
pub(crate) mod media;
pub(crate) mod metrics;
pub(crate) mod side_chat;
pub(crate) mod tool_output;

mod attachments;
mod board;
mod observed;
mod promotions;
mod saved;
mod statistics;
mod summary;

use std::{
	collections::{BTreeMap, BTreeSet},
	future::Future,
	time::Duration,
};

use serde_json::Value;
use tokio::time::{self, Instant};

use crate::{
	agent::{activity, reasoning},
	agent_message_history,
	agent_usage_estimate::Source,
};
use decodex_codex::app_server_client::{AppServerClient, ClientError};
use decodex_database::SqliteStore;
use decodex_protocol::{
	AgentActivityDto, AgentCollaborationResultDto, AgentTimelineContent, AgentTimelineEntry,
	AgentTimelineError, AgentTimelinePage, AgentTimelineResult, AgentTimelineTurnOutcome, EntityId,
};

pub(crate) const MAX_TIMELINE_BYTES: usize = 60 * 1_024;

#[derive(Debug)]
pub(crate) enum ProjectionError {
	Malformed,
	Capacity,
}

#[cfg(test)]
pub(crate) fn project(thread: &str, value: &Value) -> Result<AgentTimelinePage, ProjectionError> {
	project_with_origins(thread, value, &[])
}

pub(crate) fn timeline_page_fits(page: &AgentTimelinePage) -> bool {
	serde_json::to_vec(page).is_ok_and(|encoded| encoded.len() <= MAX_TIMELINE_BYTES)
}

pub(crate) fn ordinary(row: &Value) -> Option<AgentTimelineContent> {
	let item = &row["item"];
	let kind = id(&item["type"])?;
	// Assigned instructions are visible context. Automatic wakeups stay in the
	// execution details instead of adding synthetic chat messages.
	let delegated_input = is_work_instruction(item);
	let (mut attachments, mut omitted) = attachments::project(item);
	let source = match kind.as_str() {
		"agentMessage" => agent_message_history::assistant_text(item)?.to_owned(),
		"plan" => item["text"].as_str()?.to_owned(),
		"reasoning" => item["summary"]
			.as_array()?
			.iter()
			.map(Value::as_str)
			.collect::<Option<Vec<_>>>()?
			.join("\n\n"),
		"functionCallOutput" if delegated_input =>
			tool_output::parts(item)?.into_iter().skip(1).collect::<Vec<_>>().join("\n"),
		"functionCallOutput" => board::receipt(item).or_else(|| tool_output::text(item))?,
		"mcpToolCall" => board::receipt(item).unwrap_or_default(),
		"userMessage" => attachments::user_text(item, &mut attachments, &mut omitted)?,
		_ => String::new(),
	};
	let (text, truncated, answers) = if kind == "userMessage" {
		let display = decodex_protocol::render_agent_async_question_history(&source);
		let (text, truncated) = visible_text(&display);
		let answers = if truncated || omitted {
			Vec::new()
		} else {
			decodex_protocol::agent_answer_pairs(&source, &text)
		};

		(text, truncated, answers)
	} else {
		let (text, truncated) = visible_text(&source);

		(text, truncated, Vec::new())
	};
	let turn_id = id(&row["turnId"])?;
	let completed = !matches!(item["status"].as_str(), Some("inProgress" | "in_progress"));
	let activity = (kind != "reasoning")
		.then(|| activity::project(&serde_json::json!({"turnId":turn_id,"item":item}), completed))
		.flatten();

	Some(AgentTimelineContent::Item {
		answers,
		collaboration: collaboration(item),
		phase: item["phase"].as_str().map(str::to_owned),

		turn_id,
		item_id: id(&item["id"])?,
		kind: if delegated_input { "agentInput".into() } else { kind },
		text,
		truncated: truncated || omitted,
		activity,
		attachments,
	})
}

pub(crate) fn visible_text(text: &str) -> (String, bool) {
	if decodex_core::contains_credential_material(text) {
		return ("Sensitive details omitted".into(), true);
	}

	let end = text.floor_char_boundary(8_192.min(text.len()));

	(text[..end].into(), end < text.len())
}

pub(crate) fn is_work_instruction(item: &Value) -> bool {
	item["type"] == "functionCallOutput"
		&& item["namespace"] == "decodex"
		&& item["name"] == "work_instruction"
}

/// Enrich copies after native and observed items are reconciled. The store only sees boundaries.
pub(crate) fn apply_mcp_progress<'a>(
	client: &AppServerClient,
	thread: &str,
	contents: impl Iterator<Item = &'a mut AgentTimelineContent>,
	observed: &'a mut [AgentActivityDto],
) {
	let native = contents.filter_map(|content| match content {
		AgentTimelineContent::Item { activity, .. } => activity.as_mut(),
		_ => None,
	});

	for activity in native.chain(observed) {
		if activity.kind == "mcpToolCall" && activity.status == "running" {
			activity.mcp_progress =
				client.mcp_progress(thread, &activity.turn_id, &activity.item_id);
		}
	}
}

pub(crate) async fn read<F, Fut>(
	store: Option<&SqliteStore>,
	source: F,
	cursor: Option<&str>,
) -> AgentTimelineResult
where
	F: Fn() -> Fut,
	Fut: Future<Output = Option<Source>>,
{
	let Some(before) = source().await else {
		return AgentTimelineResult::Unavailable;
	};

	if cursor.is_some_and(saved::is_cursor) {
		let result = time::timeout(Duration::from_secs(25), saved::read(store, &before, cursor))
			.await
			.ok()
			.flatten();

		return if source().await.is_some_and(|after| after.key == before.key) {
			result.unwrap_or(AgentTimelineResult::Unavailable)
		} else {
			AgentTimelineResult::Unavailable
		};
	}

	let deadline = Instant::now() + Duration::from_secs(25);
	let operation = async {
		let first = cursor.is_none();
		let limits: &[u32] = if first { &[30, 15, 7, 3, 1] } else { &[15, 7, 3, 1] };
		// A smaller projection can reuse the headers only within this source-checked read.
		let mut headers = None;

		for &limit in limits {
			let Some(current) = source().await else {
				return AgentTimelineResult::Unavailable;
			};

			if current.key != before.key {
				return AgentTimelineResult::Unavailable;
			}

			let response =
				before.client.thread_timeline_page(&before.key.thread, cursor, limit).await;
			let Some(after) = source().await else {
				return AgentTimelineResult::Unavailable;
			};

			if after.key != before.key {
				return AgentTimelineResult::Unavailable;
			}

			match response {
				Ok(value) =>
					match project_native_page(store, &before, &value, first, &mut headers).await {
						Ok(mut page) => {
							let enrichment_deadline = (Instant::now() + Duration::from_secs(1))
								.min(deadline - Duration::from_millis(200));

							if Instant::now() < enrichment_deadline {
								page.terminal_turns = time::timeout_at(
									enrichment_deadline,
									terminal_turns(&before.client, &page, headers.as_deref()),
								)
								.await
								.unwrap_or_default();
							}
							if source().await.is_none_or(|after| after.key != before.key) {
								return AgentTimelineResult::Unavailable;
							}
							if !timeline_page_fits(&page) {
								if limit > 1
									|| page.terminal_turns.is_empty()
										&& page.scheduled_followup_turns.is_empty()
								{
									continue;
								}

								page.terminal_turns.clear();
								page.scheduled_followup_turns.clear();

								if !timeline_page_fits(&page) {
									continue;
								}
							}

							let (Ok(work_id), Ok(account_id)) = (
								EntityId::new(before.key.work.clone()),
								EntityId::new(before.key.account.as_str()),
							) else {
								return AgentTimelineResult::Unavailable;
							};

							return AgentTimelineResult::Available { work_id, account_id, page };
						},
						Err(ProjectionError::Capacity) => {},
						Err(ProjectionError::Malformed) => return AgentTimelineResult::Unavailable,
					},
				Err(ClientError::Remote(error)) if error.code == -32_601 =>
					return AgentTimelineResult::Unsupported,
				Err(ClientError::CapacityExceeded) => {},
				Err(_) => return AgentTimelineResult::Unavailable,
			}
		}

		AgentTimelineResult::CapacityExceeded
	};
	let result =
		time::timeout_at(deadline, operation).await.unwrap_or(AgentTimelineResult::Unavailable);

	if cursor.is_some() || matches!(result, AgentTimelineResult::Available { .. }) {
		return result;
	}
	if source().await.is_none_or(|after| after.key != before.key) {
		return AgentTimelineResult::Unavailable;
	}

	let recovered = recover_saved(store, &before).await;

	if source().await.is_none_or(|after| after.key != before.key) {
		return AgentTimelineResult::Unavailable;
	}

	recovered.unwrap_or(result)
}

fn project_with_origins(
	thread: &str,
	value: &Value,
	origins: &[(String, Vec<String>)],
) -> Result<AgentTimelinePage, ProjectionError> {
	let page = project_fields(thread, value, origins).ok_or(ProjectionError::Malformed)?;

	if serde_json::to_vec(&page).map_err(|_| ProjectionError::Malformed)?.len() > MAX_TIMELINE_BYTES
	{
		return Err(ProjectionError::Capacity);
	}

	Ok(page)
}

fn project_fields(
	thread: &str,
	value: &Value,
	origins: &[(String, Vec<String>)],
) -> Option<AgentTimelinePage> {
	let rows = value["data"].as_array()?;

	if rows.len() > 100 {
		return None;
	}

	let handoffs = rows
		.iter()
		.filter(|row| row["type"] == "item" && reasoning::voice_handoff(&row["item"]))
		.filter_map(|row| Some((row["turnId"].as_str()?, row["position"].as_u64()?)))
		.collect::<Vec<_>>();
	let visible = |row: &&Value| {
		if row["type"] == "item" && activity::grok_delivery(&row["item"]) {
			return false;
		}
		if row["item"]["type"] != "reasoning" {
			return true;
		}

		let turn = row["turnId"].as_str().unwrap_or_default();

		if let Some((_, typed)) = origins.iter().find(|(saved, _)| saved == turn) {
			return row["item"]["id"]
				.as_str()
				.is_some_and(|id| typed.iter().any(|saved| saved == id));
		}

		!handoffs.iter().any(|(delegated, position)| {
			*delegated == turn
				&& row["position"].as_u64().is_some_and(|current| current > *position)
		})
	};
	let page = AgentTimelinePage {
		scheduled_followup_turns: Default::default(),
		terminal_turns: Default::default(),
		source_threads: Default::default(),
		thread_id: id(&Value::String(thread.into()))?,
		entries: rows
			.iter()
			.filter(visible)
			.map(|row| {
				let mut entry = entry(row)?;

				if row["item"]["type"] == "subAgentActivity"
					&& let AgentTimelineContent::Item { collaboration, .. } = &mut entry.content
				{
					*collaboration = subagent_activity(thread, &row["item"]);
				}

				Some(entry)
			})
			.collect::<Option<Vec<_>>>()?,
		next_cursor: nullable_text(value.get("nextCursor")?, 4_096)?,
		weather: Default::default(),
		thread_token_total: None,
		thread_token_breakdown: None,
		thread_metrics: None,
		safety_buffering_turn_id: None,
		observed_activities: Vec::new(),
		active_realtime_session_at_page_start: nullable_text(
			value.get("activeRealtimeSessionAtPageStart")?,
			512,
		)?,
	};

	Some(page)
}

fn entry(row: &Value) -> Option<AgentTimelineEntry> {
	let content = match row["type"].as_str()? {
		"item" => ordinary(row)?,
		"realtime" => realtime(&row["item"])?,
		"turnStarted" | "turnCompleted" => turn_boundary(row)?,
		_ => return None,
	};

	Some(AgentTimelineEntry { position: row["position"].as_u64()?, content })
}

fn turn_boundary(row: &Value) -> Option<AgentTimelineContent> {
	let completed = row["type"] == "turnCompleted";
	let (status, error) = if completed {
		let outcome = terminal_outcome(&row["status"], &row["error"])?;

		(Some(outcome.status), outcome.error)
	} else {
		(None, None)
	};
	let timestamp = |value: &Value| {
		value.as_i64().filter(|time| *time > 0).and_then(|time| time.checked_mul(1_000_000))
	};

	Some(AgentTimelineContent::TurnBoundary {
		turn_id: id(&row["turn_id"])?,
		completed,
		status,
		started_at_micros: timestamp(&row["started_at"]),
		completed_at_micros: if completed { timestamp(&row["completed_at"]) } else { None },
		duration_ms: row["duration_ms"].as_u64(),
		usage: None,
		timing: None,
		usage_summary: None,
		work_links: Vec::new(),
		unfinished: Vec::new(),
		error,
	})
}

fn terminal_outcome(status: &Value, error: &Value) -> Option<AgentTimelineTurnOutcome> {
	let status = status.as_str()?;

	if !matches!(status, "completed" | "interrupted" | "failed") {
		return None;
	}

	let error = if error.is_null() {
		None
	} else {
		let (message, truncated) = visible_text(error["message"].as_str()?);

		Some(AgentTimelineError { message, truncated })
	};

	Some(AgentTimelineTurnOutcome { status: status.into(), error })
}

fn realtime(item: &Value) -> Option<AgentTimelineContent> {
	let item_id = id(&item["id"])?;
	let session_id = id(&item["realtimeSessionId"])?;

	match item["type"].as_str()? {
		"transcriptSegment" => {
			let role = item["role"].as_str()?;

			if !["user", "assistant"].contains(&role) {
				return None;
			}

			let (text, truncated) = visible_text(item["text"].as_str()?);

			Some(AgentTimelineContent::Speech {
				item_id,
				session_id,
				role: role.into(),
				text,
				truncated,
			})
		},
		"realtimeSessionStarted" | "realtimeSessionClosed" => {
			let outcome = if item["type"] == "realtimeSessionClosed" {
				let outcome = item["outcome"].as_str()?;

				if !["ended", "failed"].contains(&outcome) {
					return None;
				}

				Some(outcome.into())
			} else {
				None
			};

			Some(AgentTimelineContent::VoiceBoundary {
				item_id,
				session_id,
				kind: id(&item["type"])?,
				outcome,
			})
		},
		"bemItemPromoted" => {
			let presentation = item["presentation"]["type"].as_str()?;
			let index = match presentation {
				"inlineVisualization" =>
					Some(u32::try_from(item["presentation"]["index"].as_u64()?).ok()?),
				"wholeItem" | "inlineMarkdown" => None,
				_ => return None,
			};

			Some(AgentTimelineContent::Promotion {
				item_id,
				session_id,
				turn_id: id(&item["turnId"])?,
				agent_item_id: id(&item["itemId"])?,
				presentation: presentation.into(),
				resolved: None,
				index,
			})
		},
		_ => None,
	}
}

fn id(value: &Value) -> Option<String> {
	let value = value.as_str()?;

	(!value.is_empty() && value.len() <= 512).then(|| value.to_owned())
}

fn nullable_text(value: &Value, bound: usize) -> Option<Option<String>> {
	if value.is_null() {
		return Some(None);
	}

	let text = value.as_str()?;

	(!text.is_empty() && text.len() <= bound).then(|| Some(text.into()))
}

// Current native sessions use this compact event instead of the older tool-call record.
// Fields and kinds verified against installed 0.162.0-alpha.2 and upstream 9b738582.
fn subagent_activity(
	thread: &str,
	item: &Value,
) -> Option<decodex_protocol::AgentCollaborationDto> {
	let kind = item["kind"].as_str()?;

	if !["started", "interacted", "interrupted", "completed"].contains(&kind) {
		return None;
	}

	Some(decodex_protocol::AgentCollaborationDto {
		model: creation_setting(item, "model"),
		reasoning_effort: creation_setting(item, "reasoningEffort"),
		sender_thread_id: id(&Value::String(thread.into()))?,
		receiver_thread_ids: vec![id(&item["agentThreadId"])?],
		tool: format!("subAgentActivity/{kind}"),
		status: kind.into(),
		prompt: String::new(),
		results: vec![],
	})
}

// Verified against openai/codex 9b738582 and installed 0.162.0-alpha.2 schemas.
fn collaboration(item: &Value) -> Option<decodex_protocol::AgentCollaborationDto> {
	if item["type"] != "collabAgentToolCall" {
		return None;
	}

	let receivers = item["receiverThreadIds"].as_array()?;

	if receivers.len() > 128 {
		return None;
	}

	let prompt = item["prompt"].as_str().unwrap_or("");
	let (prompt, _) = visible_text(prompt);

	Some(decodex_protocol::AgentCollaborationDto {
		model: creation_setting(item, "model"),
		reasoning_effort: creation_setting(item, "reasoningEffort"),
		results: receivers
			.iter()
			.filter_map(|receiver| {
				let thread = id(receiver)?;
				let state = &item["agentsStates"][&thread];

				Some(AgentCollaborationResultDto {
					thread_id: thread,
					status: state["status"].as_str()?.chars().take(64).collect(),
					message: visible_text(state["message"].as_str().unwrap_or(""))
						.0
						.chars()
						.take(1_024)
						.collect(),
				})
			})
			.collect(),
		sender_thread_id: id(&item["senderThreadId"])?,
		receiver_thread_ids: receivers.iter().map(id).collect::<Option<Vec<_>>>()?,
		tool: item["tool"].as_str()?.chars().take(64).collect(),
		status: item["status"].as_str()?.chars().take(64).collect(),
		prompt: prompt.chars().take(1_024).collect(),
	})
}

fn creation_setting(item: &Value, key: &str) -> Option<String> {
	let text = item[key].as_str()?;

	(!text.is_empty() && text.len() <= 160 && !decodex_core::contains_credential_material(text))
		.then(|| text.into())
}

async fn project_native_page(
	store: Option<&SqliteStore>,
	source: &Source,
	value: &Value,
	first_page: bool,
	headers: &mut Option<Vec<Value>>,
) -> Result<AgentTimelinePage, ProjectionError> {
	let client = &source.client;
	let work = &source.key.work;
	let thread = &source.key.thread;
	let mut page = project_with_saved_origins(store, client, work, thread, value).await?;

	promotions::enrich(client, &mut page).await;

	page.safety_buffering_turn_id = client.safety_buffering_turn(thread);

	if let Some(store) = store {
		metrics::enrich(store, work, &mut page).await.map_err(|_| ProjectionError::Malformed)?;

		page.observed_activities =
			observed::read(store, work, thread, page.entries.iter().map(|entry| &entry.content))
				.await?;
		page.scheduled_followup_turns = scheduled_followup_turns(
			store,
			source,
			page.entries.iter().map(|entry| &entry.content),
		)
		.await;

		if first_page {
			if headers.is_none() {
				*headers = client.thread_turns_since(thread, None).await.ok();
			}

			if let Some(turns) = headers {
				page.thread_metrics =
					statistics::read(client, store, work, thread, turns).await.map(Box::new);
			}
		}
	}

	apply_mcp_progress(
		client,
		thread,
		page.entries
			.iter_mut()
			.filter(|entry| page.source_threads.get(&entry.position).is_none_or(|id| id == thread))
			.map(|entry| &mut entry.content),
		&mut page.observed_activities,
	);

	Ok(page)
}

async fn scheduled_followup_turns<'a>(
	store: &SqliteStore,
	source: &Source,
	contents: impl Iterator<Item = &'a AgentTimelineContent>,
) -> BTreeSet<String> {
	let turns = contents
		.filter_map(|content| match content {
			AgentTimelineContent::Item { turn_id, .. }
			| AgentTimelineContent::TurnBoundary { turn_id, .. } => Some(turn_id.clone()),
			_ => None,
		})
		.collect();

	store
		.read_agent_scheduled_followup_turns(
			source.key.work.clone(),
			source.key.thread.clone(),
			turns,
		)
		.await
		.unwrap_or_default()
}

async fn terminal_turns(
	client: &AppServerClient,
	page: &AgentTimelinePage,
	headers: Option<&[Value]>,
) -> BTreeMap<String, AgentTimelineTurnOutcome> {
	let mut needed = BTreeSet::new();
	let mut completed = BTreeSet::new();

	for entry in &page.entries {
		match &entry.content {
			AgentTimelineContent::Item { turn_id, .. } => {
				needed.insert(turn_id.clone());
			},
			AgentTimelineContent::TurnBoundary { turn_id, completed: true, .. } => {
				completed.insert(turn_id);
			},
			_ => {},
		}
	}
	for turn_id in completed {
		needed.remove(turn_id);
	}

	if needed.is_empty() {
		return BTreeMap::new();
	}

	if let Some(headers) = headers {
		return headers
			.iter()
			.filter_map(|header| {
				let turn_id = needed.take(header["id"].as_str()?)?;

				Some((turn_id, terminal_outcome(&header["status"], &header["error"])?))
			})
			.collect();
	}

	// Older pages and failed full reads can still resolve the visible turns alone.
	client
		.thread_turn_headers(&page.thread_id, needed)
		.await
		.unwrap_or_default()
		.into_iter()
		.filter_map(|(turn_id, header)| {
			Some((turn_id, terminal_outcome(&header["status"], &header["error"])?))
		})
		.collect()
}

async fn recover_saved(
	store: Option<&SqliteStore>,
	before: &Source,
) -> Option<AgentTimelineResult> {
	time::timeout(Duration::from_secs(15), async {
		if let Some(page) = saved::read(store, before, None).await {
			Some(page)
		} else {
			summary::read(before).await
		}
	})
	.await
	.ok()
	.flatten()
}

async fn project_with_saved_origins(
	store: Option<&SqliteStore>,
	client: &AppServerClient,
	work: &str,
	thread: &str,
	value: &Value,
) -> Result<AgentTimelinePage, ProjectionError> {
	let rows = value["data"].as_array().ok_or(ProjectionError::Malformed)?;
	let turns = rows
		.iter()
		.filter(|row| row["item"]["type"] == "reasoning")
		.filter_map(|row| row["turnId"].as_str().map(str::to_owned))
		.collect::<BTreeSet<_>>();
	let mut origins = match store {
		Some(store) => store
			.read_agent_reasoning_origins(
				work.into(),
				thread.into(),
				turns.iter().cloned().collect(),
			)
			.await
			.map_err(|_| ProjectionError::Malformed)?,
		None => Vec::new(),
	};

	for turn in turns {
		if origins.iter().any(|(saved, _)| saved == &turn) {
			continue;
		}

		let items = client
			.thread_read_turn_items(thread, &turn)
			.await
			.map_err(|_| ProjectionError::Malformed)?;
		let items = items.as_array().ok_or(ProjectionError::Malformed)?;
		// Read from the turn's beginning, not from the displayed timeline page.
		// This includes handoffs recorded by another client or before first launch.
		let typed = items
			.iter()
			.take_while(|item| !reasoning::voice_handoff(item))
			.filter(|item| item["type"] == "reasoning")
			.filter_map(|item| item["id"].as_str().map(str::to_owned))
			.collect();

		origins.push((turn, typed));
	}

	project_with_origins(thread, value, &origins)
}

#[cfg(test)]
mod tests {

	use std::sync::atomic::{AtomicUsize, Ordering};

	use tokio::io::{self, AsyncBufReadExt as _, AsyncWriteExt as _, BufReader};

	use crate::{
		agent::{
			tests,
			timeline::{self, AgentTimelineContent, ProjectionError, Value, activity, board},
		},
		agent_usage_estimate::{Source, SourceKey},
	};
	use decodex_codex::app_server_client::AppServerClient;
	use decodex_protocol::AgentTimelineResult;

	#[test]
	fn board_post_requires_a_completed_native_receipt() {
		let mut row = serde_json::json!({"turnId":"turn","item":{
			"id":"post","type":"mcpToolCall","server":"codex_message_board","tool":"post",
			"status":"completed","arguments":{"text":"Checked the packing list."},
			"result":{"structuredContent":{"message_id":"receipt","thread_id":"original-topic","created_at":"2026-11-26T12:00:01Z","channel_name":"packing","author":"/root/checker"}}
		}});
		let text = |row: &Value| match timeline::ordinary(row).unwrap() {
			AgentTimelineContent::Item { text, .. } => text,
			_ => panic!("expected tool item"),
		};

		assert_eq!(
			serde_json::from_str::<Value>(&text(&row)).unwrap()["text"],
			"Checked the packing list."
		);
		assert_eq!(
			serde_json::from_str::<Value>(&text(&row)).unwrap()["thread_id"],
			"original-topic"
		);

		row["item"]["status"] = "failed".into();

		assert!(text(&row).is_empty());

		row["item"]["status"] = "completed".into();
		row["item"]["result"] = Value::Null;

		assert!(text(&row).is_empty());
	}

	#[test]
	fn native_board_read_keeps_the_topic_and_does_not_replace_the_prefix_with_a_tail() {
		let mut result = serde_json::json!({"message_id":"reply","thread_id":"topic","channel_name":"team","author":"/root/reviewer",
            "created_at":"2026-11-26T13:00:00Z","text":"回复","n_chars":6,"next_offset_chars":2});
		let read = |payload: &Value| {
			let native = serde_json::json!({"type":"functionCallOutput","name":"read_post","namespace":"collaboration",
                "success":true,"output":[{"type":"input_text","text":payload.to_string()}]});

			serde_json::from_str::<Value>(&board::receipt(&native).unwrap()).unwrap()
		};

		assert_eq!(read(&result)["thread_id"], "topic");
		assert_eq!(read(&result)["text"], "回复");
		assert_eq!(read(&result)["truncated"], true);

		result["next_offset_chars"] = 6.into();

		assert_eq!(read(&result)["text"], "");
	}

	#[test]
	fn native_subagent_activity_keeps_thread_identity_without_inventing_message_body() {
		for kind in ["started", "interacted", "interrupted", "completed"] {
			let value = serde_json::json!({"data":[{"type":"item","position":1,"turnId":"turn","item":{"type":"subAgentActivity","id":"activity","kind":kind,"agentThreadId":"child","agentPath":"/root/reviewer"}}],"nextCursor":null,"activeRealtimeSessionAtPageStart":null});
			let page = super::project("parent", &value).unwrap();
			let decodex_protocol::AgentTimelineContent::Item { collaboration: Some(call), .. } =
				&page.entries[0].content
			else {
				panic!("missing collaboration")
			};

			assert_eq!(call.sender_thread_id, "parent");
			assert_eq!(call.receiver_thread_ids, ["child"]);
			assert_eq!(call.tool, format!("subAgentActivity/{kind}"));
			assert!(call.prompt.is_empty() && call.results.is_empty());
			assert!(call.model.is_none() && call.reasoning_effort.is_none());

			let mut with_model = value.clone();

			with_model["data"][0]["item"]["model"] = serde_json::json!("role-model");
			with_model["data"][0]["item"]["reasoningEffort"] = serde_json::json!("high");

			let page = super::project("parent", &with_model).unwrap();

			assert!(matches!(&page.entries[0].content,
				AgentTimelineContent::Item { collaboration: Some(call), .. }
				if call.model.as_deref() == Some("role-model") && call.reasoning_effort.as_deref() == Some("high")));
		}
	}

	#[test]
	fn collaboration_preserves_receivers_and_reply_evidence() {
		let item = serde_json::json!({"type":"collabAgentToolCall","senderThreadId":"sender","receiverThreadIds":["child"],"tool":"wait","status":"completed","prompt":null,"agentsStates":{"child":{"status":"completed","message":"Review complete"}}});
		let call = super::collaboration(&item).unwrap();

		assert_eq!(call.receiver_thread_ids, vec!["child"]);
		assert_eq!(call.results[0].message, "Review complete");
		assert!(call.model.is_none() && call.reasoning_effort.is_none());

		let spawned = super::collaboration(&serde_json::json!({"type":"collabAgentToolCall","senderThreadId":"sender","receiverThreadIds":["child"],"tool":"spawnAgent","status":"completed","model":"child-model","reasoningEffort":"medium"})).unwrap();

		assert_eq!(spawned.model.as_deref(), Some("child-model"));
		assert_eq!(spawned.reasoning_effort.as_deref(), Some("medium"));
		assert!(
			super::collaboration(
				&serde_json::json!({"type":"agentMessage","text":item.to_string()})
			)
			.is_none()
		);
	}

	#[test]
	fn reasoning_history_hides_voice_items_and_uses_saved_origins_across_pages() {
		let row = |position, item: &str| serde_json::json!({"type":"item","position":position,"turnId":"turn","item":{"type":"reasoning","id":item,"summary":[item]}});
		let marker = serde_json::json!({"type":"item","position":2,"turnId":"turn","item":{"type":"userMessage","id":"handoff","content":[{"type":"text","text":"<realtime_delegation><input>Voice</input></realtime_delegation>","textElements":[]}]}});
		let mut page = serde_json::json!({"data":[row(1,"typed"),marker,row(3,"voice")],"nextCursor":null,"activeRealtimeSessionAtPageStart":null});
		let projected = timeline::project("thread", &page).unwrap();

		assert_eq!(projected.entries.len(), 2);
		assert!(!serde_json::to_string(&projected).unwrap().contains("\"voice\""));

		// A later page can omit the marker and contain a typed completion after it.
		page["data"] = serde_json::json!([row(4, "typed"), row(5, "voice")]);

		let projected = timeline::project_with_origins(
			"thread",
			&page,
			&[("turn".into(), vec!["typed".into()])],
		)
		.unwrap();

		assert_eq!(projected.entries.len(), 1);
		assert!(
			matches!(&projected.entries[0].content, AgentTimelineContent::Item { item_id, .. } if item_id == "typed")
		);
	}

	#[test]
	fn reasoning_history_projects_only_public_summary_without_inventing_completion() {
		let mut row = serde_json::json!({"type":"item","position":1,"turnId":"turn","item":{
			"type":"reasoning","id":"reasoning-item","summary":["Checking the request.","Comparing the results."],
			"content":["PRIVATE_RAW_REASONING"],"encryptedContent":"PRIVATE_ENCRYPTED"}});
		let projected = timeline::ordinary(&row).expect("public summary");

		assert!(
			matches!(&projected, AgentTimelineContent::Item { text, activity: None, truncated: false, .. }
			if text == "Checking the request.\n\nComparing the results.")
		);
		assert!(!serde_json::to_string(&projected).unwrap().contains("PRIVATE"));

		row["item"]["summary"] = serde_json::json!(["界".repeat(4_000)]);

		assert!(
			matches!(timeline::ordinary(&row).unwrap(), AgentTimelineContent::Item { text, truncated: true, .. }
			if text.len() <= 8_192 && text.chars().all(|c| c == '界'))
		);

		row["item"]["summary"] = serde_json::json!([]);

		assert!(
			matches!(timeline::ordinary(&row).unwrap(), AgentTimelineContent::Item { text, .. } if text.is_empty())
		);

		row["item"]["summary"] = serde_json::json!([{"text":"do not coerce"}]);

		assert!(timeline::ordinary(&row).is_none());
	}

	#[test]
	fn grok_delivery_keeps_the_public_request_and_hides_the_internal_continuation() {
		let call = serde_json::json!({"type":"item","position":1,"turnId":"request","item":{
			"type":"mcpToolCall","id":"call","server":"decodex","tool":"ask_grok",
			"arguments":{"kind":"research"},"status":"completed"}});
		let delivery = serde_json::json!({"type":"item","position":2,"turnId":"reply","item":{
			"type":"functionCallOutput","id":"delivery","namespace":"decodex",
			"name":"grok_result","output":"Internal instruction"}});

		assert!(super::activity::project(&delivery, true).is_none());

		let page = serde_json::json!({"data":[call,delivery],"nextCursor":null,
			"activeRealtimeSessionAtPageStart":null});
		let projected = timeline::project("thread", &page).expect("history");

		assert_eq!(projected.entries.len(), 1);
		assert!(matches!(&projected.entries[0].content,
			AgentTimelineContent::Item {activity:Some(activity),..} if activity.label=="Grok web search"));
	}

	#[test]
	fn mcp_authentication_challenge_survives_history_projection_without_raw_metadata() {
		let page = serde_json::json!({"data":[{"type":"item","position":1,"turnId":"turn","item":{
			"type":"mcpToolCall","id":"call","server":"docs","tool":"search","status":"failed",
			"result":{"content":[{"type":"text","text":"Authentication required"}],
			"_meta":{"mcp/www_authenticate":["Bearer PRIVATE"]}}}}],"nextCursor":null,
			"activeRealtimeSessionAtPageStart":null});
		let projected = timeline::project("thread", &page).expect("history");
		let AgentTimelineContent::Item { activity: Some(activity), .. } =
			&projected.entries[0].content
		else {
			panic!("missing tool activity");
		};

		assert_eq!(activity.label, "Sign-in required");
		assert_eq!(activity.status, "failed");
		assert!(!serde_json::to_string(&projected).expect("json").contains("PRIVATE"));
	}

	#[test]
	fn native_history_uses_valid_item_lifecycle_timestamps_without_inventing_old_durations() {
		let row = |start: Value, end: Value, native_duration: Value| {
			serde_json::json!({"turnId":"turn","item":{
				"type":"mcpToolCall","id":"call","server":"docs","tool":"search",
				"status":"completed","startedAtMs":start,"completedAtMs":end,
				"durationMs":native_duration
			}})
		};

		for (start, end, native_duration, expected) in [
			(serde_json::json!(1_000), serde_json::json!(1_600), Value::Null, Some(600)),
			(serde_json::json!(1_000), serde_json::json!(1_600), serde_json::json!(250), Some(250)),
			(Value::Null, serde_json::json!(1_600), Value::Null, None),
			(serde_json::json!(1_600), serde_json::json!(1_000), Value::Null, None),
			(serde_json::json!(0), serde_json::json!(1_600), Value::Null, None),
		] {
			let projected = timeline::ordinary(&row(start, end, native_duration)).unwrap();
			let AgentTimelineContent::Item { activity: Some(activity), .. } = projected else {
				panic!("expected native activity")
			};

			assert_eq!(activity.duration_ms, expected);
		}
	}

	#[test]
	fn command_activity_keeps_the_same_target_in_live_events_and_history() {
		for (status, label) in
			[("inProgress", "Reading Cargo.toml"), ("completed", "Read Cargo.toml")]
		{
			let row = serde_json::json!({"turnId":"turn","item":{"id":"read","type":"commandExecution",
				"status":status,"command":"/bin/zsh -lc 'cat Cargo.toml'",
				"commandActions":[{"type":"read","name":"Cargo.toml","path":"/repo/Cargo.toml","command":"cat Cargo.toml"}]}});
			let live = super::activity::project(&row, status == "completed").unwrap();
			let AgentTimelineContent::Item { activity: Some(history), text, .. } =
				timeline::ordinary(&row).unwrap()
			else {
				panic!("native command")
			};

			assert!(text.is_empty());
			assert_eq!(live.label, label);
			assert_eq!(history, live);
		}
	}

	#[test]
	fn mcp_failures_prefer_measured_execution_then_exact_call_lifecycle() {
		for (status, reported, start, end, expected) in [
			("failed", 620, Some(1_000), Some(1_622), Some(620)),
			("failed", 0, Some(1_000), Some(4_012), Some(3_012)),
			("failed", 0, Some(1_000), Some(1_000), Some(0)),
			("failed", 0, None, Some(4_012), None),
			("failed", 0, Some(4_012), Some(1_000), None),
			("completed", 0, None, None, Some(0)),
		] {
			let item = serde_json::json!({"id":"call","type":"mcpToolCall","tool":"search",
				"status":status,"durationMs":reported});
			let live = activity::project(
				&serde_json::json!({"turnId":"turn", "item":item,"startedAtMs":start,"completedAtMs":end}),
				true,
			)
			.unwrap();
			let mut saved = item;

			saved["startedAtMs"] = serde_json::json!(start);
			saved["completedAtMs"] = serde_json::json!(end);

			let AgentTimelineContent::Item { activity: Some(history), .. } =
				timeline::ordinary(&serde_json::json!({"turnId":"turn","item":saved})).unwrap()
			else {
				panic!("native activity")
			};

			assert_eq!(live.duration_ms, expected);
			assert_eq!(history.duration_ms, expected);
		}
	}

	#[test]
	fn proposed_plan_history_preserves_authoritative_text_and_bounds() {
		let mut row = serde_json::json!({"type":"item","position":4,"turnId":"turn","item":{"type":"plan","id":"plan-item","text":"## Final plan\n1. Verify the source\n2. Apply the change"}});

		assert!(
			matches!(timeline::ordinary(&row).unwrap(),AgentTimelineContent::Item {kind,text,truncated:false,..} if kind == "plan" && text == row["item"]["text"])
		);

		row["item"]["text"] = serde_json::json!("界".repeat(4_000));

		assert!(
			matches!(timeline::ordinary(&row).unwrap(),AgentTimelineContent::Item {text,truncated:true,..} if text.len() <= 8_192 && text.chars().all(|c| c == '界'))
		);

		row["item"]["text"] = Value::Null;

		assert!(timeline::ordinary(&row).is_none());
	}

	#[test]
	fn assistant_phase_survives_the_public_timeline_projection() {
		for phase in ["commentary", "final_answer"] {
			let row = serde_json::json!({"turnId":"turn","item":{"id":"item","type":"agentMessage","text":"Public text","phase":phase}});

			assert!(
				matches!(timeline::ordinary(&row).unwrap(),AgentTimelineContent::Item {phase:Some(observed),..} if observed == phase)
			);
		}
	}

	#[test]
	fn native_boundary_preserves_seconds_as_microseconds_and_unknown_time_stays_unknown() {
		let mut row = serde_json::json!({"type":"turnCompleted","position":9,
			"turn_id":"turn","started_at":1_800_000_000,"completed_at":1_800_000_005,
			"status":"completed","duration_ms":5_000});

		assert!(matches!(
			timeline::entry(&row).unwrap().content,
			AgentTimelineContent::TurnBoundary {
				started_at_micros: Some(1_800_000_000_000_000),
				completed_at_micros: Some(1_800_000_005_000_000),
				duration_ms: Some(5_000),
				..
			}
		));

		row["type"] = serde_json::json!("turnStarted");

		assert!(matches!(
			timeline::entry(&row).unwrap().content,
			AgentTimelineContent::TurnBoundary { completed_at_micros: None, .. }
		));

		row["type"] = serde_json::json!("turnCompleted");

		for missing in [
			serde_json::Value::Null,
			serde_json::json!(0),
			serde_json::json!(-1),
			serde_json::json!(i64::MAX),
		] {
			row["started_at"] = missing.clone();
			row["completed_at"] = missing;

			assert!(matches!(
				timeline::entry(&row).unwrap().content,
				AgentTimelineContent::TurnBoundary {
					started_at_micros: None,
					completed_at_micros: None,
					..
				}
			));
		}
	}

	#[test]
	fn failed_turn_keeps_public_reason_and_explicit_bounds() {
		let mut row = serde_json::json!({"type":"turnCompleted","position":9,"turn_id":"turn",
			"status":"failed","duration_ms":5,"error":{"message":"Model is overloaded. Try again.","additionalDetails":"private raw metadata"}});
		let projected = timeline::entry(&row).unwrap();

		assert!(
			matches!(projected.content, AgentTimelineContent::TurnBoundary { error:Some(ref error), .. }
			if error.message == "Model is overloaded. Try again." && !error.truncated)
		);
		assert!(!serde_json::to_string(&projected).unwrap().contains("private raw metadata"));

		row["error"]["message"] = serde_json::json!("界".repeat(4_000));

		assert!(
			matches!(timeline::entry(&row).unwrap().content, AgentTimelineContent::TurnBoundary { error:Some(error), .. }
			if error.truncated && error.message.len() <= 8_192 && error.message.chars().all(|c| c == '界'))
		);

		row["error"]["message"] = serde_json::json!("Bearer abcdefgh");

		assert!(
			matches!(timeline::entry(&row).unwrap().content, AgentTimelineContent::TurnBoundary { error:Some(error), .. }
			if error.truncated && error.message == "Sensitive details omitted")
		);

		row["error"] = serde_json::json!({"message":false});

		assert!(timeline::entry(&row).is_none());
	}

	#[test]
	fn native_question_replies_share_readable_history_without_decoding_quoted_examples() {
		let envelope = "<send_user_message_question_reply>\n[{\"questionItemId\":\"opaque\",\"question\":\"Which option?\\nExplain why.\",\"answer\":\"Second option.\"}]\n</send_user_message_question_reply>";
		let expected = "> Which option?\n> Explain why.\n\nSecond option.";

		for (kind, source, display) in [
			("userMessage", envelope.to_owned(), expected.to_owned()),
			("userMessage", format!("Example: {envelope}"), format!("Example: {envelope}")),
			("userMessage", expected.to_owned(), expected.to_owned()),
			("agentMessage", envelope.to_owned(), envelope.to_owned()),
		] {
			let row = serde_json::json!({"type":"item","position":1,"turnId":"turn","item":{
				"type":kind,"id":"message","text":source,"content":[{"type":"text","text":source}]
			}});
			let content = timeline::ordinary(&row).unwrap();

			assert!(
				matches!(content, AgentTimelineContent::Item { text,answers, truncated:false, ref turn_id, ref item_id, .. }
                if text == display && turn_id == "turn" && item_id == "message"
                && answers.len()==usize::from(kind=="userMessage" && source==envelope))
			);
		}
	}

	#[test]
	fn speech_identity_and_promotions_survive_without_copying_tool_arguments() {
		let value = serde_json::json!({"data":[
			{"type":"realtime","position":1,"item":{"type":"transcriptSegment","id":"speech","realtimeSessionId":"session","role":"assistant","text":"Hello"}},
			{"type":"realtime","position":2,"item":{"type":"bemItemPromoted","id":"promotion","realtimeSessionId":"session","turnId":"turn","itemId":"tool","presentation":{"type":"wholeItem"}}},
			{"type":"item","position":3,"turnId":"turn","item":{"type":"dynamicToolCall","id":"tool","tool":"action","arguments":{"private":"NEVER_PROJECT"},"status":"completed","success":true}}
		],"nextCursor":"older","activeRealtimeSessionAtPageStart":"session"});
		let page = timeline::project("thread", &value).unwrap();

		assert_eq!(page.active_realtime_session_at_page_start.as_deref(), Some("session"));
		assert!(
			matches!(&page.entries[1].content, AgentTimelineContent::Promotion {item_id,agent_item_id,..} if item_id=="promotion" && agent_item_id=="tool")
		);
		assert!(!serde_json::to_string(&page).unwrap().contains("NEVER_PROJECT"));
	}

	#[test]
	fn malformed_realtime_and_unicode_bounds_are_explicit() {
		let (text, truncated) = timeline::visible_text(&"界".repeat(4_000));

		assert!(truncated && text.len() <= 8_192 && text.ends_with('界'));

		let item = serde_json::json!({"type":"bemItemPromoted","id":"p","realtimeSessionId":"s","turnId":"t","itemId":"i","presentation":{"type":"inlineVisualization","index":-1}});

		assert!(timeline::realtime(&item).is_none());
		assert!(
			timeline::project("thread", &serde_json::json!({"data":[],"nextCursor":null})).is_err()
		);
	}

	#[test]
	fn large_pages_report_capacity_and_running_items_stay_running() {
		let rows: Vec<_> = (0..20).map(|n| serde_json::json!({"type":"realtime","position":n,
			"item":{"type":"transcriptSegment","id":format!("speech-{n}"),"realtimeSessionId":"session","role":"user","text":"x".repeat(8_192)}})).collect();

		assert!(matches!(
			timeline::project(
				"thread",
				&serde_json::json!({"data":rows,"nextCursor":null,"activeRealtimeSessionAtPageStart":null})
			),
			Err(ProjectionError::Capacity)
		));

		let content = timeline::ordinary(&serde_json::json!({"turnId":"turn","item":{"type":"commandExecution","id":"command","status":"inProgress"}})).unwrap();

		assert!(
			matches!(content, AgentTimelineContent::Item { activity:Some(activity), .. } if activity.status=="running")
		);
	}

	fn assert_mixed_page(case: &str, result: AgentTimelineResult) {
		let AgentTimelineResult::Available { page, .. } = result else {
			panic!("missing mixed timeline page");
		};

		assert_eq!(page.next_cursor.as_deref(), Some("older"));
		assert_eq!(
			page.entries.iter().map(|entry| entry.position).collect::<Vec<_>>(),
			[815, 817, 871, 872]
		);
		assert_eq!(
			page.thread_metrics.as_ref().and_then(|metrics| metrics.completed_ms),
			(case == "first").then_some(2_000)
		);

		if case != "unsupported" {
			assert_eq!(page.terminal_turns.len(), 1);

			let outcome = &page.terminal_turns["failed"];

			assert_eq!(outcome.status, "failed");
			assert_eq!(outcome.error.as_ref().unwrap().message, "Quota reached");
		} else {
			assert!(page.terminal_turns.is_empty());
		}
	}

	#[tokio::test]
	async fn reasoning_origins_read_earlier_native_item_pages_without_local_handoff() {
		let (local, remote) = io::duplex(65_536);
		let (reader, writer) = io::split(local);
		let (client, _events) = AppServerClient::from_io(reader, writer);
		let server = tokio::spawn(async move {
			let item = |id, kind, text| serde_json::json!({"turnId":"turn","item":{"id":id,"type":kind,"summary":[text]}});
			let marker = serde_json::json!({"turnId":"turn","item":{"type":"userMessage","id":"handoff","content":[{"type":"text","text":"<realtime_delegation><input>Voice</input></realtime_delegation>"}]}});
			let (reader, mut writer) = io::split(remote);
			let mut lines = BufReader::new(reader).lines();

			for (cursor, page) in [
				(
					Value::Null,
					serde_json::json!({"data":[item("typed","reasoning","Public"),marker],"nextCursor":"next"}),
				),
				(
					serde_json::json!("next"),
					serde_json::json!({"data":[item("voice","reasoning","PRIVATE")],"nextCursor":null}),
				),
			] {
				let request: Value =
					serde_json::from_str(&lines.next_line().await.unwrap().unwrap()).unwrap();

				assert_eq!(request["method"], "thread/items/list");
				assert_eq!(request["params"]["threadId"], "thread");
				assert_eq!(request["params"]["turnId"], "turn");
				assert_eq!(request["params"]["sortDirection"], "asc");
				assert_eq!(request["params"]["cursor"], cursor);

				writer
					.write_all(
						format!("{}\n", serde_json::json!({"id":request["id"],"result":page}))
							.as_bytes(),
					)
					.await
					.unwrap();
			}
		});
		let row = |position, id, text| serde_json::json!({"type":"item","position":position,"turnId":"turn","item":{"type":"reasoning","id":id,"summary":[text]}});
		let page = serde_json::json!({"data":[row(40,"typed","Public"),row(41,"voice","PRIVATE")],"nextCursor":"older","activeRealtimeSessionAtPageStart":null});
		let projected =
			timeline::project_with_saved_origins(None, &client, "work", "thread", &page)
				.await
				.unwrap();

		assert_eq!(projected.entries.len(), 1);
		assert!(!serde_json::to_string(&projected).unwrap().contains("PRIVATE"));
		assert!(
			matches!(&projected.entries[0].content,AgentTimelineContent::Item { item_id,.. } if item_id == "typed")
		);

		server.await.unwrap();
	}

	#[tokio::test]
	async fn mixed_pages_read_missing_terminal_outcomes_without_moving_items_or_cursors() {
		let (agent, _sent, _directory) = tests::fixture_with_history(Value::Null).await;

		for case in ["first", "first_without_stats", "supported", "unsupported", "changed"] {
			let first = matches!(case, "first" | "first_without_stats");
			let (local, remote) = io::duplex(65_536);
			let (reader, writer) = io::split(local);
			let (client, _events) = AppServerClient::from_io(reader, writer);
			let server = tokio::spawn(async move {
				let (reader, mut writer) = io::split(remote);
				let mut lines = BufReader::new(reader).lines();
				let item = |position, turn| {
					serde_json::json!({
						"type":"item","position":position,"turnId":turn,
						"item":{"type":"plan","id":format!("plan-{position}"),"text":"Late steps"}
					})
				};
				let mixed_page = serde_json::json!({"data":[
					item(815, "resolved"),
					{"type":"turnCompleted","position":817,"turnId":"resolved","status":"completed"},
					item(871, "failed"),
					item(872, "running")
				],"nextCursor":"older","activeRealtimeSessionAtPageStart":null});
				let header_page = serde_json::json!({"data":[
					{"id":"running","status":"inProgress"},
					{"id":"failed","status":"failed","durationMs":1_500,"error":{"message":"Quota reached"}},
					{"id":"resolved","status":"failed","durationMs":400},
					{"id":"unrelated","status":"interrupted","durationMs":100}
				],"nextCursor":null});
				let mut responses = vec![
					("thread/read", serde_json::json!({"thread":{"id":"thread"}})),
					("thread/timeline/list", mixed_page),
				];

				if first {
					let mode = if case == "first" { "paginated" } else { "unknown" };

					responses.push((
						"thread/read",
						serde_json::json!({"thread":{"id":"thread","historyMode":mode}}),
					));
				}

				// Only one header page is available for both metrics and missing outcomes.
				responses.push(("thread/turns/list", header_page));

				for (method, result) in responses {
					let request: Value =
						serde_json::from_str(&lines.next_line().await.unwrap().unwrap()).unwrap();

					assert_eq!(request["method"], method);
					assert_eq!(request["params"]["threadId"], "thread");

					if method == "thread/timeline/list" {
						assert_eq!(
							request["params"]["cursor"].as_str(),
							(!first).then_some("same-cursor")
						);
					}

					let mut response = serde_json::json!({"id":request["id"],"result":result});

					if method == "thread/turns/list" {
						assert_eq!(request["params"]["itemsView"], "notLoaded");

						if case == "unsupported" {
							response = serde_json::json!({
								"id":request["id"],"error":{"code":-32_601,"message":"Unsupported"}
							});
						}
					}

					writer.write_all(format!("{response}\n").as_bytes()).await.unwrap();
				}
			});
			let calls = AtomicUsize::new(0);
			let result = timeline::read(
				first.then_some(&agent.store),
				|| {
					let observation = calls.fetch_add(1, Ordering::SeqCst);
					let client = client.clone();

					async move {
						Some(Source {
							client,
							key: SourceKey {
								generation: decodex_core::ProcessGenerationId::new(
									"10000000-0000-4000-8000-000000000001",
								)
								.unwrap(),
								account: decodex_core::AccountId::new(
									"30000000-0000-4000-8000-000000000003",
								)
								.unwrap(),
								revision: 1,
								history_revision: u64::from(case == "changed" && observation >= 3),
								thread: "thread".into(),
								work: "work".into(),
							},
						})
					}
				},
				(!first).then_some("same-cursor"),
			)
			.await;

			server.await.unwrap();

			if case == "changed" {
				assert!(matches!(result, AgentTimelineResult::Unavailable));

				continue;
			}

			assert_mixed_page(case, result);
		}
	}

	#[tokio::test]
	async fn dense_pages_shrink_without_advancing_cursor_and_source_changes_discard_results() {
		for change in ["none", "revision", "history", "account", "generation", "thread", "closed"] {
			let changed = change != "none";
			let (local, remote) = io::duplex(512 * 1_024);
			let (reader, writer) = io::split(local);
			let (client, _events) = AppServerClient::from_io(reader, writer);
			let server = tokio::spawn(async move {
				let limits = if changed { vec![15] } else { vec![15, 7] };
				let (reader, mut writer) = io::split(remote);
				let mut lines = BufReader::new(reader).lines();

				for limit in limits {
					for method in ["thread/read", "thread/timeline/list"] {
						let request: Value =
							serde_json::from_str(&lines.next_line().await.unwrap().unwrap())
								.unwrap();

						assert_eq!(request["method"], method);

						let result = if method == "thread/read" {
							serde_json::json!({"thread":{"id":"thread"}})
						} else {
							assert_eq!(request["params"]["limit"], limit);
							assert_eq!(request["params"]["cursor"], "same-cursor");

							let rows:Vec<_> = (0..limit).map(|n| serde_json::json!({"type":"realtime","position":n,"item":{"type":"transcriptSegment","id":format!("s{n}"),"realtimeSessionId":"session","role":"user","text":"x".repeat(8_192)}})).collect();

							serde_json::json!({"data":rows,"nextCursor":"older","activeRealtimeSessionAtPageStart":"session"})
						};

						writer
							.write_all(
								format!(
									"{}\n",
									serde_json::json!({"id":request["id"],"result":result})
								)
								.as_bytes(),
							)
							.await
							.unwrap();
					}
				}
			});
			let calls = AtomicUsize::new(0);
			let result = timeline::read(
				None,
				|| {
					let observation = calls.fetch_add(1, Ordering::SeqCst);
					let client = client.clone();

					async move {
						if change == "closed" && observation >= 2 {
							return None;
						}

						Some(Source {
							client,
							key: SourceKey {
								history_revision: u64::from(
									change == "history" && observation >= 2,
								),
								generation: decodex_core::ProcessGenerationId::new(
									if change == "generation" && observation >= 2 {
										"20000000-0000-4000-8000-000000000002"
									} else {
										"10000000-0000-4000-8000-000000000001"
									},
								)
								.unwrap(),
								account: decodex_core::AccountId::new(
									if change == "account" && observation >= 2 {
										"40000000-0000-4000-8000-000000000004"
									} else {
										"30000000-0000-4000-8000-000000000003"
									},
								)
								.unwrap(),
								revision: if change == "revision" && observation >= 2 {
									2
								} else {
									1
								},
								thread: if change == "thread" && observation >= 2 {
									"other"
								} else {
									"thread"
								}
								.into(),
								work: "work".into(),
							},
						})
					}
				},
				Some("same-cursor"),
			)
			.await;

			server.await.unwrap();

			if changed {
				assert!(matches!(result, AgentTimelineResult::Unavailable));
			} else {
				assert!(
					matches!(result, AgentTimelineResult::Available {page,..} if page.entries.len()==7 && page.next_cursor.as_deref()==Some("older"))
				);
			}
		}
	}
}
