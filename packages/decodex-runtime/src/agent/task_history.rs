//! Native task evidence under the existing manager ownership boundary.

mod scoped;

use std::{collections::BTreeMap, time::Duration};

use ::time::{OffsetDateTime, UtcOffset, format_description::well_known::Rfc3339};
use reqwest::Url;
use serde_json::Value;
use tokio::time;

use crate::agent::{self, AgentCoordinator, AgentError, AgentWorkItem, timeline};
use decodex_codex::app_server_client::{self, AppServerClient};
use decodex_database::{AssistantChat, AssistantReply, SqliteStore};
use decodex_protocol::AgentTimelineContent;

const PAGE_SIZE: usize = 20;
const SOURCE_KINDS: &[&str] = &[
	"cli",
	"vscode",
	"exec",
	"appServer",
	"subAgent",
	"subAgentReview",
	"subAgentCompact",
	"subAgentThreadSpawn",
	"subAgentOther",
	"unknown",
];

impl AgentCoordinator {
	/// Only offer an assessment for an exact, current public answer. The target
	/// comes from the receipt. No history access is added to the wake.
	pub(super) async fn assistant_result(&self, owner: &str, event: i64) -> Value {
		let unavailable = || serde_json::json!({"status":"unverified","evidenceOnly":true});
		let Ok(Some(reply)) = self.store.assistant_reply(owner.to_owned(), event).await else {
			return unavailable();
		};

		self.public_result(reply, event).await.unwrap_or_else(|_| unavailable())
	}

	pub(super) async fn check_assessment(
		&self,
		owner: &str,
		turn: &str,
		event: i64,
		repair: bool,
	) -> Result<(String, String), AgentError> {
		let stale = || {
			AgentError::Invalid(
				"This answer cannot be reviewed now. Do not resend the instruction.".into(),
			)
		};
		let reply = self
			.store
			.delivered_assistant_reply(owner.into(), event, turn.into())
			.await?
			.ok_or_else(stale)?;
		let target = (reply.work.clone(), reply.thread_id.clone());
		let receipt = self.public_result(reply, event).await?;

		if receipt["review"]["receiptId"] != event
			|| repair && receipt["review"]["remainingRepairs"].as_u64().unwrap_or(0) == 0
		{
			return Err(stale());
		}

		Ok(target)
	}

	// Only use the stored title of a verified binding. Missing display data
	// must never turn a successful send into a retry.
	pub(super) async fn chat_title(&self, work: String, thread: String) -> Option<String> {
		self.store.agent_conversation_title(work, thread).await.ok()??.name
	}

	async fn public_result(&self, reply: AssistantReply, event: i64) -> Result<Value, AgentError> {
		let thread = &reply.thread_id;
		let status =
			scoped::active_status(&self.client, thread, reply.project_id.as_deref()).await?;
		let superseded = || serde_json::json!({"status":"superseded","evidenceOnly":true,"sourceUrl":source_url(thread)});

		if reply.superseded {
			return Ok(superseded());
		}

		let Some(mut receipt) = followup_receipt(thread, &reply.terminal) else {
			return Ok(
				serde_json::json!({"status":"unverified","evidenceOnly":true,"sourceUrl":source_url(thread)}),
			);
		};

		if let Some(review) = reply.review
			&& receipt["finalAnswer"].is_string()
		{
			if !matches!(status.as_str(), "idle" | "notLoaded") {
				return Ok(superseded());
			}

			// An external Codex client can advance a thread without changing the local inbox.
			let page = self.client.thread_history_page(thread, None, 1).await?;
			let latest = &page["turns"][0];

			if latest["id"] != reply.terminal["terminal"]["turn"]["id"]
				|| latest["status"] != "completed"
			{
				return Ok(superseded());
			}

			receipt["review"] = serde_json::json!({
				"receiptId":event,"criteria":review.criteria,"remainingRepairs":review.remaining_repairs
			});
		}

		Ok(receipt)
	}

	// Check the native catalog as well as the Decodex binding. thread/read
	// alone can still return an archived conversation.
	pub(super) async fn assistant_chat(
		&self,
		agent: &AgentWorkItem,
		thread: &str,
		read_for: Option<&str>,
	) -> Result<AssistantChat, AgentError> {
		let invalid =
			|| AgentError::Invalid("Chat unavailable. Refresh recent conversations.".into());
		let turn = agent.active_turn_id.clone().ok_or_else(invalid)?;
		let mut chat = self
			.store
			.assistant_chats(agent.id.clone(), turn, Some(thread.to_owned()))
			.await?
			.remove(thread)
			.filter(|chat| read_for.is_none_or(|id| chat.work_id == id))
			.ok_or_else(invalid)?;

		verify_reader(&self.client, &chat).await?;

		let status =
			scoped::active_status(&self.client, thread, chat.project_id.as_deref()).await?;

		if !matches!(status.as_str(), "idle" | "notLoaded") {
			if read_for.is_none() {
				return Err(AgentError::Invalid(
					"Chat is busy or unavailable. Check recent conversations.".into(),
				));
			}

			chat.revision = None;
		}

		Ok(chat)
	}

	pub(super) async fn verify_watch(
		&self,
		agent: &AgentWorkItem,
		threads: &[String],
	) -> Result<(), AgentError> {
		let unavailable =
			|| AgentError::Invalid("Check current chats before scheduling follow-up.".into());

		if threads.len() > PAGE_SIZE {
			return Err(unavailable());
		}

		let turn = agent.active_turn_id.clone().ok_or_else(unavailable)?;
		let mut chats = self.store.assistant_chats(agent.id.clone(), turn, None).await?;
		let mut selected = BTreeMap::new();

		for thread in threads {
			let chat = chats.remove(thread).filter(|c| !c.read_only).ok_or_else(unavailable)?;

			selected.insert(thread.clone(), chat.project_id);
		}

		scoped::verify_projects(&self.client, &selected).await?;

		Ok(())
	}

	pub(crate) async fn read_work_history(
		&self,
		agent: &AgentWorkItem,
		args: &Value,
	) -> Result<Value, AgentError> {
		if args.get("id").is_some() != args.get("threadId").is_some() {
			return Err(AgentError::Invalid("id and threadId must be supplied together".into()));
		}
		if is_work_search(args) {
			if !self.is_manager(&agent.id).await? {
				return Err(AgentError::Invalid("history reading requires a manager".into()));
			}

			return WorkSearch::new(self, agent, args).run(|| async {}).await;
		}

		self.read_chat_turns(agent, args, false).await
	}

	pub(super) async fn read_chat_turns(
		&self,
		agent: &AgentWorkItem,
		args: &Value,
		watched_only: bool,
	) -> Result<Value, AgentError> {
		let id = agent::exact(args, "/id")?;
		let expected = agent::exact(args, "/threadId")?;
		let binding = || async {
			if watched_only {
				// References and assignments belong to other requests.
				return Ok(None);
			}

			self.store.agent_history_binding(agent.id.clone(), id.clone(), expected.clone()).await
		};
		let original = binding().await?;
		let chat = if original.is_none() {
			Some(self.assistant_chat(agent, &expected, Some(&id)).await?)
		} else {
			None
		};
		let (limit, cursor, outputs) = Self::history_options(args)?;
		let search = args.get("searchTerm").is_some();

		if chat.is_some() && (outputs || search) {
			return Err(AgentError::Invalid(
				"Read visible chat messages with turnLimit and cursor. Omit searchTerm and includeOutputs.".into(),
			));
		}

		let previous = if !search && original.as_ref().is_some_and(|b| b.owned) {
			self.store.agent_previous_threads(id.clone()).await?
		} else {
			Vec::new()
		};
		let native = if search {
			native_history_search(&self.client, args, &expected).await?
		} else {
			self.client.thread_history_page(&expected, cursor, limit).await?
		};

		if binding().await? != original {
			return Err(AgentError::Invalid(
				"Conversation access changed. Refresh agent_list_work.".into(),
			));
		}
		if search {
			return Ok(
				serde_json::json!({"workId":id,"threadId":expected,"occurrences":native["data"],
				"nextCursor":native["nextCursor"],"evidenceOnly":true,"sourceUrl":source_url(&expected)}),
			);
		}

		let turns: Vec<_> =
			native["turns"]
				.as_array()
				.ok_or_else(|| AgentError::Invalid("native history has no turns".into()))?
				.iter()
				.map(|turn| {
					if chat.is_some() { chat_messages(turn) } else { summarize_turn(turn, outputs) }
				})
				.collect();
		let mut result = serde_json::json!({"workId":id,"threadId":expected,"turns":turns,
			"order":"newest_first","nextCursor":native["nextCursor"],
			"evidenceOnly":true,"previousThreadIds":previous});

		if let Some(chat) = chat {
			let mut latest = self.assistant_chat(agent, &expected, Some(&id)).await?;

			if chat.project_id != latest.project_id || chat.project_reader != latest.project_reader
			{
				return Err(AgentError::Invalid(
					"Project changed. Read recent chats again.".into(),
				));
			}
			if cursor.is_some()
				|| chat.revision != latest.revision
				|| result["turns"][0]["status"] != "completed"
			{
				latest.revision = None;
			}
			if !latest.read_only {
				let ids =
					turns.iter().filter_map(|t| t["id"].as_str().map(str::to_owned)).collect();
				let notes = self
					.store
					.assistant_review_notes(
						agent.id.clone(),
						agent.active_turn_id.clone().unwrap_or_default(),
						expected.clone(),
						latest.project_id.clone(),
						ids,
					)
					.await?;

				if !notes.is_empty() {
					result["reviewNotes"] = Value::Array(notes);
				}
			}

			if let Some(title) = self.chat_title(id, expected.clone()).await {
				result["referenceTitle"] = Value::String(title);
			}

			result["chat"] = serde_json::json!(latest);
			result["sourceUrl"] = Value::String(source_url(&expected));
		}
		if let Some(title) = original.and_then(|b| b.reference_title) {
			result["referenceTitle"] = Value::String(title);
		}

		if result.to_string().len() > 64 * 1_024 {
			return Err(AgentError::Invalid(
				"history summary exceeds budget; reduce turnLimit".into(),
			));
		}

		Ok(result)
	}

	fn history_options(args: &Value) -> Result<(u32, Option<&str>, bool), AgentError> {
		let limit = args.get("turnLimit").map_or(Ok(3), |v| {
			v.as_u64()
				.filter(|v| (1..=5).contains(v))
				.map(|v| v as u32)
				.ok_or_else(|| AgentError::Invalid("turnLimit must be between 1 and 5".into()))
		})?;
		let cursor = match args.get("cursor") {
			None | Some(Value::Null) => None,
			Some(Value::String(value)) => Some(value.as_str()),
			_ => return Err(AgentError::Invalid("cursor must be a string".into())),
		};
		let outputs = match args.get("includeOutputs") {
			None => false,
			Some(Value::Bool(value)) => *value,
			_ => return Err(AgentError::Invalid("includeOutputs must be boolean".into())),
		};

		Ok((limit, cursor, outputs))
	}
}

/// Read-only work can run outside the coordinator so it can receive interrupts.
/// Codex owns the search. The manager scope restricts both progress and evidence.
pub(super) struct WorkSearch {
	store: SqliteStore,
	client: AppServerClient,
	manager: String,
	turn: Option<String>,
	watched_only: bool,
	args: Value,
}
impl WorkSearch {
	pub(super) fn new(owner: &AgentCoordinator, agent: &AgentWorkItem, args: &Value) -> Self {
		Self {
			store: owner.store.clone(),
			client: owner.client.clone(),
			manager: agent.id.clone(),
			turn: agent.active_turn_id.clone(),
			watched_only: false,
			args: args.clone(),
		}
	}

	pub(super) fn watched_only(mut self) -> Self {
		self.watched_only = true;

		self
	}

	async fn scope(
		&self,
		recent: bool,
	) -> Result<(BTreeMap<String, String>, BTreeMap<String, AssistantChat>), AgentError> {
		let mut scope = if self.watched_only {
			BTreeMap::new()
		} else {
			self.store.agent_history_scope(self.manager.clone()).await?
		};
		let mut chats = BTreeMap::new();

		if recent && let Some(turn) = &self.turn {
			chats = self.store.assistant_chats(self.manager.clone(), turn.clone(), None).await?;

			// Preserve existing management and read-only reference contracts.
			chats.retain(|thread, _| !scope.contains_key(thread));

			for (thread, chat) in &mut chats {
				scope.insert(thread.clone(), chat.work_id.clone());

				chat.revision = None;
			}
		}

		Ok((scope, chats))
	}

	pub(super) async fn run<F>(self, on_match: impl FnOnce() -> F) -> Result<Value, AgentError>
	where
		F: Future<Output = ()>,
	{
		let (term, cursor, archived) = self.search_options()?;
		let recent = term.is_none() && !archived;
		let (scope, initial) = self.scope(recent).await?;
		let timed_out =
			|_| AgentError::Invalid("Native search timed out. Try a specific conversation.".into());
		let scoped = time::timeout(
			Duration::from_secs(20),
			scoped::page(&self.client, &scope, &self.manager, term, archived, cursor),
		)
		.await
		.map_err(timed_out)??;
		let page = if let Some(page) = scoped {
			page
		} else {
			// A recent page never falls back to a search outside the requested IDs.
			let term = term.ok_or_else(|| AgentError::Invalid("Invalid recent cursor".into()))?;
			// Legacy history cannot use searchOccurrences. The stream can be quiet
			// during compressed history discovery, including for a valid empty page.
			let params = serde_json::json!({
				"searchTerm":term, "cursor":cursor, "limit":PAGE_SIZE,
				"archived":archived,"sortKey":"recency_at","sourceKinds":SOURCE_KINDS
			});
			// A provisional match may be repeated or disappear. Report progress
			// once, without forwarding provisional text, identities or counts.
			let mut first_match = Some(on_match);
			let search = self.client.search_threads(params, |rows| {
				let progress = if first_match.is_some()
					&& rows.iter().any(|row| {
						row["thread"]["id"].as_str().is_some_and(|id| scope.contains_key(id))
					}) {
					first_match.take()
				} else {
					None
				};

				async move {
					if let Some(report) = progress {
						report().await;
					}
				}
			});
			let result =
				time::timeout(Duration::from_secs(60), search).await.map_err(timed_out)??;

			project_page(&result, cursor, None, PAGE_SIZE)?
		};
		// A native hit grants no access. A transfer during the search cannot change
		// the owner or grant a result outside the original set.
		let (current, chats) = self.scope(recent).await?;

		if let Some(chat) = chats.values().next() {
			verify_reader(&self.client, chat).await?;
		}

		let mut changed = false;
		let mut matches = Vec::new();

		for row in page["data"].as_array().expect("validated search page") {
			let thread = row["threadId"].as_str().expect("validated thread");

			if let Some(work) = scope.get(thread).filter(|work| current.get(thread) == Some(*work))
			{
				// Both catalog and search pages have already projected their public fields.
				let mut entry = row.clone();

				if initial.contains_key(thread) != chats.contains_key(thread) {
					continue;
				}

				if let Some(chat) = chats.get(thread) {
					if chat.project_id.as_deref() != row["projectId"].as_str()
						|| initial[thread].project_id != chat.project_id
					{
						changed = true;

						continue;
					}

					entry["chat"] = serde_json::json!(chat);
				}

				entry["workId"] = serde_json::json!(work);
				entry["sourceUrl"] = serde_json::json!(source_url(thread));

				matches.push(entry);
			}
		}

		let mut result = serde_json::json!({"matches":matches,"nextCursor":page["nextCursor"],"evidenceOnly":true,
			"scope":"Owned work, managed conversations and exact user references on the current native connection.",
			"pageMayBeEmptyAfterScopeFilter":true});

		if changed {
			result["incomplete"] = Value::String(
				"Some conversations changed projects. Their messages are unavailable.".into(),
			);
		}
		if !chats.is_empty() {
			result["scope"]=Value::String("Check projectId and chat.projectName. Read relevant turns before acting. A readOnly chat is evidence only.".into());
		}
		if term.is_none() {
			result["localNow"] =
				serde_json::json!(local_time(OffsetDateTime::now_utc().unix_timestamp()));
		}
		if result.to_string().len() > 64 * 1_024 {
			return Err(AgentError::Invalid(
				"work search result exceeds the history budget".into(),
			));
		}

		Ok(result)
	}

	fn search_options(&self) -> Result<(Option<&str>, Option<&str>, bool), AgentError> {
		let (term, cursor) = if let Some(recent) = self.args.get("recent") {
			if recent != true
				|| self
					.args
					.as_object()
					.expect("recent field")
					.keys()
					.any(|key| !matches!(key.as_str(), "recent" | "archived" | "cursor"))
			{
				return Err(AgentError::Invalid(
					"Use recent=true with only an optional archived flag and cursor.".into(),
				));
			}

			(None, search_cursor(&self.args)?)
		} else {
			let (term, cursor) = search_input(&self.args)?;

			(Some(term.trim()), cursor)
		};
		let archived = match self.args.get("archived") {
			None => false,
			Some(Value::Bool(value)) => *value,
			_ => return Err(AgentError::Invalid("archived must be boolean".into())),
		};

		Ok((term, cursor, archived))
	}
}

pub(super) fn is_work_search(args: &Value) -> bool {
	args.get("recent").is_some()
		|| (args.get("searchTerm").is_some()
			&& args.get("id").is_none()
			&& args.get("threadId").is_none())
}

pub(crate) async fn native_history_search(
	client: &AppServerClient,
	args: &Value,
	thread: &str,
) -> Result<Value, AgentError> {
	let (term, cursor) = search_input(args)?;

	time::timeout(Duration::from_secs(20), occurrences(client, term, cursor, thread, PAGE_SIZE))
		.await
		.map_err(|_| AgentError::Invalid("native search timed out".into()))?
}

// Resolve the offset at the event, including across daylight saving transitions.
fn local_time(seconds: i64) -> Option<String> {
	let time = OffsetDateTime::from_unix_timestamp(seconds).ok()?;
	let offset = UtcOffset::local_offset_at(time).ok()?;

	time.checked_to_offset(offset)?.format(&Rfc3339).ok()
}

fn search_input(args: &Value) -> Result<(&str, Option<&str>), AgentError> {
	let query = args["searchTerm"]
		.as_str()
		.filter(|s| !s.trim().is_empty() && s.len() <= 512)
		.ok_or_else(|| AgentError::Invalid("searchTerm must contain 1 to 512 bytes".into()))?;

	Ok((query, search_cursor(args)?))
}

fn search_cursor(args: &Value) -> Result<Option<&str>, AgentError> {
	match args.get("cursor") {
		None | Some(Value::Null) => Ok(None),
		Some(Value::String(s)) if !s.is_empty() && s.len() <= 4_096 => Ok(Some(s.as_str())),
		_ => Err(AgentError::Invalid("invalid search cursor".into())),
	}
}

fn followup_receipt(thread: &str, reply: &Value) -> Option<Value> {
	let mut receipt =
		serde_json::json!({"recorded":true,"sourceUrl":source_url(thread),"evidenceOnly":true});
	let turn = &reply["terminal"]["turn"];

	if !matches!(turn["status"].as_str()?, "completed" | "failed" | "interrupted") {
		return None;
	}

	receipt["status"] = turn["status"].clone();

	let source = &reply["threadReadback"];

	if turn["status"] == "completed" {
		if source["exactTurnReadback"] != true
			|| source["threadId"] != thread
			|| source["turnId"].as_str()? != turn["id"].as_str()?
		{
			return None;
		}

		let item = source["assistantMessages"].as_array()?.iter().rev().find(|item| {
			item["type"] == "agentMessage"
				&& (item["phase"].is_null() || item["phase"] == "final_answer")
		})?;
		let row = serde_json::json!({"turnId":turn["id"],"item":item});
		let AgentTimelineContent::Item { text, truncated, .. } = timeline::ordinary(&row)? else {
			return None;
		};

		if truncated || item["truncated"] == true || text.trim().is_empty() {
			return None;
		}

		receipt["finalAnswer"] = Value::String(text);
	}

	Some(receipt)
}

fn source_url(thread: &str) -> String {
	let mut url = Url::parse("codex://threads/").expect("constant URL");

	url.path_segments_mut().expect("hierarchical URL").pop_if_empty().push(thread);

	url.into()
}

// Use the timeline's public text projection. Preserve delegated follow-ups
// while excluding tool transcripts, attachments, and private reasoning.
fn chat_messages(turn: &Value) -> Value {
	let mut public = serde_json::json!({"id":turn["id"],"status":turn["status"],
		"startedAt":turn["startedAt"],"completedAt":turn["completedAt"]});
	let messages = turn["items"]
		.as_array()
		.expect("validated turn")
		.iter()
		.filter_map(|item| {
			if !matches!(item["type"].as_str(), Some("agentMessage" | "userMessage"))
				&& !timeline::is_work_instruction(item)
			{
				return None;
			}

			let row = serde_json::json!({"turnId":turn["id"],"item":item});
			let AgentTimelineContent::Item { kind, text, truncated, .. } =
				timeline::ordinary(&row)?
			else {
				return None;
			};

			Some(
				serde_json::json!({"type":kind,"text":text,"truncated":truncated,"phase":item["phase"]}),
			)
		})
		.collect();

	public["items"] = Value::Array(messages);

	summarize_turn(&public, false)
}

fn summarize_turn(turn: &Value, outputs: bool) -> Value {
	let items = turn["items"].as_array().expect("native page validates items");
	// Keep the request and the latest correction even after a long run of tools.
	// Reserve a slot only for input that would have fallen outside the tail.
	let user_input = |item: &Value| item["type"] == "userMessage";
	let mut start = items.len().saturating_sub(20);
	let mut summarized = Vec::with_capacity(items.len().min(20));

	if let Some(first) = items[..start].iter().position(user_input) {
		summarized.push(summarize_item(&items[first], outputs));

		start += 1;

		if let Some(last) = items.iter().rposition(user_input)
			&& last > first
			&& last < start
		{
			summarized.push(summarize_item(&items[last], outputs));

			start += 1;
		}
	}

	summarized.extend(items[start..].iter().map(|item| summarize_item(item, outputs)));

	serde_json::json!({"id":turn["id"],"status":turn["status"],"items":summarized,
		"omittedEarlierItems":items.len()-summarized.len(),
		"startedAt":turn["startedAt"],"completedAt":turn["completedAt"],
		"localStart":turn["startedAt"].as_i64().and_then(local_time),
		"localEnd":turn["completedAt"].as_i64().and_then(local_time)})
}

fn summarize_item(item: &Value, outputs: bool) -> Value {
	let mut result = serde_json::json!({});
	let mut truncated = item["truncated"] == true;
	let withheld = item["type"] == "agentMessage"
		&& !app_server_client::answer_is_visible(&item["moderation"]);

	for field in [
		"id",
		"type",
		"status",
		"phase",
		"text",
		"content",
		"summary",
		"command",
		"cwd",
		"exitCode",
		"durationMs",
		"name",
		"namespace",
		"tool",
		"server",
		"success",
		"query",
		"path",
		"kind",
		"agentThreadId",
		"agentPath",
		"review",
	] {
		if (withheld && field == "text") || (item["type"] == "reasoning" && field == "content") {
			continue;
		}

		if let Some(value) = item.get(field) {
			// User content contains attachment references; never inline media bytes.
			result[field] = bounded(value, 0, &mut truncated);
		}
	}

	if outputs {
		for field in ["output", "aggregatedOutput", "changes"] {
			if let Some(value) = item.get(field) {
				result[field] = bounded(value, 0, &mut truncated);
			}
		}
	}

	result["truncated"] = serde_json::json!(truncated);
	result["outputsIncluded"] = serde_json::json!(outputs);

	result
}

fn bounded(value: &Value, depth: usize, truncated: &mut bool) -> Value {
	if depth > 4 {
		*truncated = true;

		return serde_json::json!("[depth omitted]");
	}

	match value {
		Value::String(text) => {
			if text.starts_with("data:") {
				*truncated = true;

				return serde_json::json!("[inline media omitted]");
			}

			let shortened: String = text.chars().take(1_024).collect();

			*truncated |= shortened.len() < text.len();

			serde_json::json!(shortened)
		},
		Value::Array(values) => {
			*truncated |= values.len() > 16;

			Value::Array(values.iter().take(16).map(|v| bounded(v, depth + 1, truncated)).collect())
		},
		Value::Object(values) => {
			*truncated |= values.len() > 16;

			Value::Object(
				values
					.iter()
					.take(16)
					.map(|(k, v)| (k.clone(), bounded(v, depth + 1, truncated)))
					.collect(),
			)
		},
		_ => value.clone(),
	}
}

fn project_page(
	page: &Value,
	cursor: Option<&str>,
	thread: Option<&str>,
	limit: usize,
) -> Result<Value, AgentError> {
	let invalid = || AgentError::Invalid("invalid or oversized native search page".into());
	let rows = page["data"].as_array().filter(|rows| rows.len() <= limit).ok_or_else(invalid)?;
	let next = match page.get("nextCursor").ok_or_else(invalid)? {
		Value::Null => Value::Null,
		Value::String(next)
			if !next.is_empty() && next.len() <= 4_096 && Some(next.as_str()) != cursor =>
			serde_json::json!(next),
		_ => return Err(invalid()),
	};
	let mut data = Vec::new();

	for row in rows {
		let snippet = row["snippet"].as_str().filter(|s| s.len() <= 8_192).ok_or_else(invalid)?;
		let projected = if let Some(thread) = thread {
			let turn = agent::exact(row, "/turnId")?;
			let item = agent::exact(row, "/itemId")?;
			let turn_cursor = row["turnCursor"]
				.as_str()
				.filter(|s| !s.is_empty() && s.len() <= 4_096)
				.ok_or_else(invalid)?;

			serde_json::json!({"threadId":thread,"turnId":turn,"itemId":item,"turnCursor":turn_cursor,"snippet":snippet,
					"snippetMatchRange":row["snippetMatchRange"],"rangeEncoding":"utf16"})
		} else {
			let id = agent::exact(row, "/thread/id")?;
			let title = row["thread"]["name"].as_str().filter(|s| s.len() <= 4_096);

			serde_json::json!({"threadId":id,"title":title,"snippet":snippet})
		};

		data.push(projected);
	}

	let result = serde_json::json!({"data":data,"nextCursor":next});

	if result.to_string().len() > 64 * 1_024 {
		return Err(invalid());
	}

	Ok(result)
}

async fn verify_reader(client: &AppServerClient, chat: &AssistantChat) -> Result<(), AgentError> {
	if let Some(reader) = &chat.project_reader {
		scoped::active_status(client, reader, chat.project_id.as_deref()).await?;
	}

	Ok(())
}

async fn occurrences(
	client: &AppServerClient,
	query: &str,
	cursor: Option<&str>,
	thread: &str,
	limit: usize,
) -> Result<Value, AgentError> {
	let params =
		serde_json::json!({"searchTerm":query,"cursor":cursor,"limit":limit,"threadId":thread});
	let page = client.request("thread/searchOccurrences", params).await?;

	project_page(&page, cursor, Some(thread), limit)
}

#[cfg(test)]
mod tests {
	use crate::agent::task_history::{self};

	#[test]
	fn only_the_exact_visible_final_answer_can_confirm_delivery() {
		let mut reply = serde_json::json!({"terminal":{"turn":{"status":"completed","id":"current"}},
		"threadReadback":{"threadId":"north","turnId":"previous","exactTurnReadback":true,"assistantMessages":[
			{"id":"message","type":"agentMessage","text":"Three at the north pier.","phase":"final_answer"},
			{"id":"progress","type":"agentMessage","text":"Drafting","phase":"commentary"}
		]}});

		assert!(task_history::followup_receipt("north", &reply).is_none());

		reply["threadReadback"]["turnId"] = serde_json::json!("current");

		assert!(task_history::followup_receipt("south", &reply).is_none());

		let result = task_history::followup_receipt("north", &reply).unwrap();

		assert_eq!(result["finalAnswer"], "Three at the north pier.");
		assert!(!result.to_string().contains("Drafting"));

		reply["threadReadback"]["assistantMessages"][0]["truncated"] = serde_json::json!(true);

		assert!(task_history::followup_receipt("north", &reply).is_none());

		reply["terminal"]["turn"]["status"] = serde_json::json!("interrupted");

		assert!(task_history::followup_receipt("north", &reply).unwrap()["finalAnswer"].is_null());
	}

	#[test]
	fn work_history_keeps_public_summaries_and_omits_withheld_text_even_with_outputs() {
		let turn = serde_json::json!({"id":"turn","items":[
			{"id":"hidden","type":"agentMessage","text":"hidden body","moderation":{"moderated":true}},
			{"id":"summary","type":"reasoning","content":["private reasoning"],"summary":["Reviewing sources"]},
			{"id":"public","type":"agentMessage","text":"Public reply"}
		]});

		for outputs in [false, true] {
			let result = task_history::summarize_turn(&turn, outputs);

			assert_eq!(result["items"][0]["id"], "hidden");
			assert!(!result.to_string().contains("hidden body"));
			assert!(!result.to_string().contains("private reasoning"));
			assert_eq!(result["items"][1]["summary"][0], "Reviewing sources");
			assert_eq!(result["items"][2]["text"], "Public reply");
		}
	}

	#[test]
	fn a_long_turn_keeps_the_request_correction_and_result_within_the_same_limit() {
		let mut items = vec![serde_json::json!({"type":"commandExecution"}); 30];

		items[0] = serde_json::json!({"type":"userMessage","content":[{"text":"Write the exhibit labels."}]});
		items[10] = serde_json::json!({"type":"userMessage","content":[{"text":"Use meters for this exhibit."}]});
		items[29] =
			serde_json::json!({"type":"agentMessage","text":"The whale is 12 meters long."});

		let result = task_history::summarize_turn(
			&serde_json::json!({"items":items,"startedAt":1_700_000_000}),
			false,
		);

		assert_eq!(result["items"].as_array().unwrap().len(), 20);
		assert_eq!(result["omittedEarlierItems"], 10);
		assert_eq!(result["items"][0]["content"], items[0]["content"]);
		assert_eq!(result["items"][1]["content"], items[10]["content"]);
		assert_eq!(result["items"][19]["text"], items[29]["text"]);
		assert!(result["localStart"].is_string());
		assert!(result["localEnd"].is_null());
	}

	#[test]
	fn summary_reports_omitted_items_and_unicode_truncation() {
		let items: Vec<_> = (0..25)
			.map(|id| {
				serde_json::json!({"id":id.to_string(),
			"type":"agentMessage","text":"界".repeat(1_100)})
			})
			.collect();
		let result =
			task_history::summarize_turn(&serde_json::json!({"id":"turn","items":items}), false);

		assert_eq!(result["omittedEarlierItems"], 5);
		assert_eq!(result["items"].as_array().unwrap().len(), 20);
		assert_eq!(result["items"][0]["id"], "5");
		assert_eq!(result["items"][19]["id"], "24");
		assert_eq!(result["items"][0]["text"].as_str().unwrap().chars().count(), 1_024);
		assert_eq!(result["items"][0]["truncated"], true);
	}
}
