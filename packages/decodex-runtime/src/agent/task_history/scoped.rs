//! List recent conversations or search visible native messages in a manager's current scope.
use std::{
	cmp::Reverse,
	collections::{BTreeMap, HashSet},
};

use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use futures_util::{StreamExt as _, stream::FuturesOrdered};
use serde_json::Value;
use sha2::{Digest as _, Sha256};

use crate::{
	agent::task_history::{self, AgentError, PAGE_SIZE, SOURCE_KINDS},
	native_agents,
};
use decodex_codex::app_server_client::{AppServerClient, ClientError};
use decodex_database::bounded_conversation_title;

const CURSOR_PREFIX: &str = "work-search-v1:";
// ThreadListParams.includedThreadIds accepts up to 100 IDs. The service may also
// own previous revisions and user-selected references beyond the current Work list.
const ID_LIMIT: usize = 100;
const PARALLEL_READS: usize = 4;

struct Candidate {
	slot: usize,
	id: String,
	title: Option<String>,
	project: Option<String>,
	recency: i64,
	status: Option<String>,
}

pub(super) async fn page(
	client: &AppServerClient,
	scope: &BTreeMap<String, String>,
	manager: &str,
	term: Option<&str>,
	archived: bool,
	cursor: Option<&str>,
) -> Result<Option<Value>, AgentError> {
	if cursor.is_some_and(|c| !c.starts_with(CURSOR_PREFIX)) {
		return Ok(None);
	}

	let encode = |visited: &[u8]| {
		let bits = URL_SAFE_NO_PAD.encode(visited);
		let key = Sha256::digest(
			serde_json::json!([manager, term, archived, scope, bits]).to_string().as_bytes(),
		);

		format!("{CURSOR_PREFIX}{}:{bits}", URL_SAFE_NO_PAD.encode(key))
	};
	let mut visited = progress(cursor, scope.len(), encode)?;
	let Some(threads) = candidates(client, scope, archived, &visited, term.is_some()).await? else {
		return if cursor.is_some() { Err(changed()) } else { Ok(None) };
	};
	let mut data = Vec::new();
	let mut remaining = threads.iter();
	let mut reads = FuturesOrdered::new();

	// Wait for the earliest outstanding match first. Even a page of hits must
	// preserve recency order without queuing work for the next page.
	while data.len() < PAGE_SIZE {
		let Some(term) = term else {
			let Some(thread) = remaining.next() else { break };

			data.push(serde_json::json!({
				"threadId":thread.id,"title":thread.title,"status":thread.status,"projectId":thread.project,
				"recencyAt":thread.recency,"localRecency":task_history::local_time(thread.recency)
			}));

			continue;
		};

		while reads.len() < PARALLEL_READS.min(PAGE_SIZE - data.len()) {
			let Some(thread) = remaining.next() else { break };

			reads.push_back(first_match(client, term, thread));
		}

		let Some(hit) = reads.next().await else { break };

		match hit {
			Ok(Some(row)) => data.push(row),
			Ok(None) => {},
			Err(AgentError::Transport(ClientError::Remote(error)))
				if error.code == -32_601 && cursor.is_none() =>
				return Ok(None),
			Err(e) => return Err(e),
		}
	}

	let next = if remaining.len() > 0 {
		for row in &threads[..threads.len() - remaining.len()] {
			visited[row.slot / 8] |= 1 << (row.slot % 8);
		}

		let cursor = encode(&visited);

		if cursor.len() > 4_096 {
			return Err(AgentError::Invalid(
				"Work search cursor exceeds the history budget.".into(),
			));
		}

		Some(cursor)
	} else {
		None
	};

	Ok(Some(serde_json::json!({"data":data,"nextCursor":next})))
}

/// Verify a whole change check against one bounded native list response.
pub(super) async fn verify_projects(
	client: &AppServerClient,
	expected: &BTreeMap<String, Option<String>>,
) -> Result<(), AgentError> {
	let scope = expected.keys().map(|id| (id.clone(), String::new())).collect();
	let visited = vec![0; expected.len().div_ceil(8)];
	let rows = candidates(client, &scope, false, &visited, false).await?.ok_or_else(changed)?;

	if rows.len() != expected.len()
		|| rows.iter().any(|row| expected.get(&row.id) != Some(&row.project))
	{
		return Err(changed());
	}

	Ok(())
}

pub(super) async fn active_status(
	client: &AppServerClient,
	thread: &str,
	project: Option<&str>,
) -> Result<String, AgentError> {
	let scope = BTreeMap::from([(thread.to_owned(), String::new())]);

	candidates(client, &scope, false, &[0], false)
		.await?
		.and_then(|mut rows| rows.pop())
		.filter(|row| row.project.as_deref() == project)
		.and_then(|row| row.status)
		.ok_or_else(|| {
			AgentError::Invalid("Chat no longer available. Check recent conversations.".into())
		})
}

fn changed() -> AgentError {
	AgentError::Invalid(
		"The conversation list or query changed. Search again without a cursor.".into(),
	)
}

fn invalid() -> AgentError {
	AgentError::Invalid("Invalid native conversation list for history search.".into())
}

// Recent replies can reorder the catalog between pages. Mark the IDs already
// checked, not a position in the changing results. One bit per ID in the sorted
// scope keeps the continuation short and does not store or transmit message text.
fn progress(
	cursor: Option<&str>,
	count: usize,
	encode: impl Fn(&[u8]) -> String,
) -> Result<Vec<u8>, AgentError> {
	let bytes = count.div_ceil(8);
	let Some(cursor) = cursor else { return Ok(vec![0; bytes]) };
	let (_, bits) = cursor.rsplit_once(':').ok_or_else(changed)?;
	let visited = URL_SAFE_NO_PAD.decode(bits).map_err(|_| changed())?;

	if visited.len() != bytes || encode(&visited) != cursor {
		return Err(changed());
	}

	Ok(visited)
}

async fn candidates(
	client: &AppServerClient,
	scope: &BTreeMap<String, String>,
	archived: bool,
	visited: &[u8],
	search: bool,
) -> Result<Option<Vec<Candidate>>, AgentError> {
	let ids: Vec<_> =
		scope.keys().enumerate().filter(|(i, _)| visited[i / 8] & (1 << (i % 8)) == 0).collect();
	let mut threads = Vec::new();

	for batch in ids.chunks(ID_LIMIT) {
		let requested: Vec<_> = batch.iter().map(|(_, id)| id.as_str()).collect();
		let params = serde_json::json!({
			"includedThreadIds":requested, "archived":archived, "useStateDbOnly":true,
			"modelProviders":[], "sourceKinds":SOURCE_KINDS, "sortKey":"recency_at",
			"sortDirection":"desc", "limit":ID_LIMIT
		});
		let page = client.request("thread/list", params).await?;
		let rows =
			page["data"].as_array().filter(|rows| rows.len() <= batch.len()).ok_or_else(invalid)?;

		if !page["nextCursor"].is_null() {
			return Err(invalid());
		}

		let mut seen = HashSet::new();

		for row in rows {
			let id = row["id"].as_str().ok_or_else(invalid)?;
			let index = requested.binary_search(&id).map_err(|_| invalid())?;

			if !seen.insert(id) {
				return Err(invalid());
			}
			// Legacy threads cannot answer searchOccurrences. Keep native search
			// and its cursor for the whole query instead of dropping older results.
			if search && row["historyMode"] != "paginated" {
				return Ok(None);
			}

			let name = row["name"].as_str();
			let title = if search {
				name.filter(|s| s.len() <= 4_096).map(str::to_owned)
			} else {
				// Without a search snippet, use the same bounded title as a new chat.
				name.filter(|s| !matches!(s.trim(), "" | "New Agent" | "New conversation"))
					.or_else(|| row["preview"].as_str())
					.map(bounded_conversation_title)
			};

			threads.push(Candidate {
				slot: batch[index].0,
				id: id.to_owned(),
				project: row["projectId"].as_str().map(str::to_owned),
				title,
				status: (!search).then(|| native_agents::observed_status(row)),
				recency: row["recencyAt"]
					.as_i64()
					.or_else(|| row["updatedAt"].as_i64())
					.ok_or_else(invalid)?,
			});
		}
	}

	// Preserve native order for ties within each batch.
	if ids.len() > ID_LIMIT {
		threads.sort_by_key(|row| Reverse(row.recency));
	}

	Ok(Some(threads))
}

async fn first_match(
	client: &AppServerClient,
	term: &str,
	thread: &Candidate,
) -> Result<Option<Value>, AgentError> {
	let page = task_history::occurrences(client, term, None, &thread.id, 1).await?;

	Ok(page["data"].get(0).map(
		|row| serde_json::json!({"threadId":thread.id,"title":thread.title,"snippet":row["snippet"]}),
	))
}
