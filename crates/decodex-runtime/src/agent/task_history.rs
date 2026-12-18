//! Native task evidence under the existing manager ownership boundary.

mod scoped;

use std::time::Duration;

use decodex_codex::app_server_client::AppServerClient;
use reqwest::Url;
use serde_json::{Value, json};
use tokio::time;

use crate::agent::{self, AgentCoordinator, AgentError, AgentWorkItem};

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
	pub(super) async fn read_work_history(
		&self,
		agent: &AgentWorkItem,
		args: &Value,
	) -> Result<Value, AgentError> {
		if !self.is_manager(&agent.id).await? {
			return Err(AgentError::Invalid("history reading requires a manager".into()));
		}
		if args.get("id").is_some() != args.get("threadId").is_some() {
			return Err(AgentError::Invalid("id and threadId must be supplied together".into()));
		}
		if args.get("searchTerm").is_some() && args.get("id").is_none() {
			return self.search_work_history(agent, args).await;
		}

		let id = agent::exact(args, "/id")?;
		let expected = agent::exact(args, "/threadId")?;
		let all = self.store.list_agent_work_items().await?;
		let managers = self.store.agent_manager_ids().await?;
		let work = all
			.iter()
			.find(|item| item.id == id)
			.ok_or_else(|| AgentError::Invalid("referenced work is unavailable".into()))?;
		let managed =
			self.store.managed_conversation_ids(agent.id.clone()).await?.binary_search(&id).is_ok();
		let owned = work.id == agent.id || agent::belongs_to(work, &agent.id, &all, &managers);
		let granted = self
			.store
			.agent_has_task_reference(agent.id.clone(), id.clone(), expected.clone())
			.await?;

		if !owned && !managed && !granted {
			return Err(AgentError::Invalid("work is outside this manager scope".into()));
		}

		let previous =
			if owned { self.store.agent_previous_threads(id.clone()).await? } else { Vec::new() };

		if !granted
			&& work.codex_thread_id.as_deref() != Some(expected.as_str())
			&& !previous.contains(&expected)
		{
			return Err(AgentError::Invalid("work thread changed; refresh agent_list_work".into()));
		}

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

		if args.get("searchTerm").is_some() {
			let page = native_history_search(&self.client, args, &expected).await?;
			let current = self.store.get_agent_work_item(id.clone()).await?;

			if current.codex_thread_id != work.codex_thread_id
				|| (managed
					&& !self.store.managed_conversation_ids(agent.id.clone()).await?.contains(&id))
			{
				return Err(AgentError::Invalid("work thread changed during search".into()));
			}

			return Ok(
				serde_json::json!({"workId":id,"threadId":expected,"occurrences":page["data"],
				"nextCursor":page["nextCursor"],"evidenceOnly":true,"sourceUrl":source_url(&expected)}),
			);
		}

		let native = self.client.thread_history_page(&expected, cursor, limit).await?;
		let current = self.store.get_agent_work_item(id.clone()).await?;

		if current.codex_thread_id != work.codex_thread_id
			|| (managed
				&& !self.store.managed_conversation_ids(agent.id.clone()).await?.contains(&id))
		{
			return Err(AgentError::Invalid("work thread changed during history read".into()));
		}

		let turns: Vec<_> = native["turns"]
			.as_array()
			.ok_or_else(|| AgentError::Invalid("native history has no turns".into()))?
			.iter()
			.map(|turn| summarize_turn(turn, outputs))
			.collect();
		let result = serde_json::json!({"workId":id,"threadId":expected,"turns":turns,
			"order":"newest_first","nextCursor":native["nextCursor"],
			"evidenceOnly":true,"previousThreadIds":previous});

		if result.to_string().len() > 64 * 1_024 {
			return Err(AgentError::Invalid(
				"history summary exceeds budget; reduce turnLimit".into(),
			));
		}

		Ok(result)
	}

	async fn search_work_history(
		&self,
		agent: &AgentWorkItem,
		args: &Value,
	) -> Result<Value, AgentError> {
		let (term, cursor) = search_input(args)?;
		let term = term.trim();
		let archived = match args.get("archived") {
			None => false,
			Some(Value::Bool(value)) => *value,
			_ => return Err(AgentError::Invalid("archived must be boolean".into())),
		};
		let scope = self.store.agent_history_scope(agent.id.clone()).await?;
		let page = time::timeout(Duration::from_secs(20), async {
			if let Some(page) =
				scoped::page(&self.client, &scope, &agent.id, term, archived, cursor).await?
			{
				Ok(page)
			} else {
				native_page(&self.client, term, cursor, None, archived, PAGE_SIZE).await
			}
		})
		.await
		.map_err(|_| AgentError::Invalid("native search timed out".into()))??;

		// A native hit grants no access. A transfer during the search cannot change
		// the owner or grant a result outside the original set.
		let current = self.store.agent_history_scope(agent.id.clone()).await?;
		let mut matches = Vec::new();

		for row in page["data"].as_array().expect("validated search page") {
			let thread = row["threadId"].as_str().expect("validated thread");
			if let Some(work) = scope.get(thread).filter(|work| current.get(thread) == Some(*work))
			{
				matches
					.push(serde_json::json!({"workId":work,"threadId":thread,"title":row["title"],
					"snippet":row["snippet"],"sourceUrl":source_url(thread)}));
			}
		}

		let result = json!({"matches":matches,"nextCursor":page["nextCursor"],"evidenceOnly":true,
			"scope":"current native connection; owned work and user-selected task references",
			"pageMayBeEmptyAfterScopeFilter":true});
		if result.to_string().len() > 64 * 1_024 {
			return Err(AgentError::Invalid(
				"work search result exceeds the history budget".into(),
			));
		}
		Ok(result)
	}
}

fn search_input(args: &Value) -> Result<(&str, Option<&str>), AgentError> {
	let query = args["searchTerm"]
		.as_str()
		.filter(|s| !s.trim().is_empty() && s.len() <= 512)
		.ok_or_else(|| AgentError::Invalid("searchTerm must contain 1 to 512 bytes".into()))?;
	let cursor = match args.get("cursor") {
		None | Some(Value::Null) => None,
		Some(Value::String(s)) if !s.is_empty() && s.len() <= 4_096 => Some(s.as_str()),
		_ => return Err(AgentError::Invalid("invalid search cursor".into())),
	};
	Ok((query, cursor))
}

pub(crate) async fn native_history_search(
	client: &AppServerClient,
	args: &Value,
	thread: &str,
) -> Result<Value, AgentError> {
	let (term, cursor) = search_input(args)?;
	time::timeout(
		Duration::from_secs(20),
		native_page(client, term, cursor, Some(thread), false, PAGE_SIZE),
	)
	.await
	.map_err(|_| AgentError::Invalid("native search timed out".into()))?
}

async fn native_page(
	client: &AppServerClient,
	query: &str,
	cursor: Option<&str>,
	thread: Option<&str>,
	archived: bool,
	limit: usize,
) -> Result<Value, AgentError> {
	let mut params = json!({"searchTerm":query,"cursor":cursor,"limit":limit});
	let method = if let Some(thread) = thread {
		params["threadId"] = json!(thread);
		"thread/searchOccurrences"
	} else {
		params["archived"] = json!(archived);
		params["sortKey"] = json!("recency_at");
		params["sourceKinds"] = json!(SOURCE_KINDS);
		"thread/search"
	};
	let page = client.request(method, params).await?;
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

fn source_url(thread: &str) -> String {
	let mut url = Url::parse("codex://threads/").expect("constant URL");

	url.path_segments_mut().expect("hierarchical URL").pop_if_empty().push(thread);

	url.into()
}

fn summarize_turn(turn: &Value, outputs: bool) -> Value {
	let items = turn["items"].as_array().expect("native page validates items");
	let start = items.len().saturating_sub(20);
	let summarized: Vec<_> =
		items[start..].iter().map(|item| summarize_item(item, outputs)).collect();

	serde_json::json!({"id":turn["id"],"status":turn["status"],"items":summarized,
		"omittedEarlierItems":start,"startedAt":turn["startedAt"],"completedAt":turn["completedAt"]})
}

fn summarize_item(item: &Value, outputs: bool) -> Value {
	let mut result = serde_json::json!({});
	let mut truncated = false;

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

#[cfg(test)]
mod tests {
	use crate::agent::task_history::{self};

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
