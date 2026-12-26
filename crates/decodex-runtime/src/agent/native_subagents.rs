//! Resolve native child requests without granting local manager tool authority.

use std::{collections::HashSet, time::Duration};

use serde_json::Value;
use tokio::time;

use crate::agent::{
	self, AgentCoordinator, AgentError, AgentWorkItem, AppServerClient, SqliteStore,
};

impl AgentCoordinator {
	pub(super) async fn request_owner(&self, thread: &str) -> Result<AgentWorkItem, AgentError> {
		request_owner(&self.store, &self.client, thread).await
	}
}

pub(crate) async fn request_owner(
	store: &SqliteStore,
	client: &AppServerClient,
	thread: &str,
) -> Result<AgentWorkItem, AgentError> {
	resolve_owner(store, client, thread, false).await.map(|(owner, _)| owner)
}

/// Retain the exact metadata that proved a child's parent relationship.
pub(crate) async fn input_metadata(
	store: &SqliteStore,
	client: &AppServerClient,
	work: &str,
	thread: &str,
) -> Result<Value, AgentError> {
	let (owner, metadata) = resolve_owner(store, client, thread, false).await?;

	if owner.id != work {
		return Err(AgentError::Invalid("request for unowned native thread".into()));
	}

	match metadata {
		Some(value) => Ok(value),
		None => Ok(client.thread_read(serde_json::json!({"threadId":thread})).await?),
	}
}

/// Resolve preserved ancestry for read-only Result evidence. This grants no input authority.
pub(crate) async fn history_owner(
	store: &SqliteStore,
	client: &AppServerClient,
	thread: &str,
) -> Result<AgentWorkItem, AgentError> {
	resolve_owner(store, client, thread, true).await.map(|(owner, _)| owner)
}

async fn resolve_owner(
	store: &SqliteStore,
	client: &AppServerClient,
	thread: &str,
	history: bool,
) -> Result<(AgentWorkItem, Option<Value>), AgentError> {
	let work = store.list_agent_work_items().await?;
	let resolve = async {
		let mut current = thread.to_owned();
		let mut visited = HashSet::new();
		let mut metadata = None;

		for _ in 0..32 {
			if !visited.insert(current.clone()) {
				break;
			}

			if let Some(owner) =
				work.iter().find(|item| item.codex_thread_id.as_ref() == Some(&current))
			{
				return Ok((owner.clone(), metadata));
			}

			if history {
				for candidate in &work {
					if store.agent_previous_threads(candidate.id.clone()).await?.contains(&current)
					{
						return Ok((candidate.clone(), metadata));
					}
				}
			}

			let native = client.thread_read(serde_json::json!({"threadId":current})).await?;

			if native["thread"]["id"] != current {
				break;
			}

			let parent =
				agent::exact(&native, "/thread/source/subAgent/thread_spawn/parent_thread_id")?;

			// Forks and independently created workers do not establish native child authority.
			if native["thread"]["parentThreadId"].as_str() != Some(&parent) {
				break;
			}
			if current == thread {
				metadata = Some(native);
			}

			current = parent;
		}

		Err(AgentError::Invalid("request for unowned native thread".into()))
	};

	time::timeout(Duration::from_secs(10), resolve)
		.await
		.map_err(|_| AgentError::Invalid("native request ownership lookup timed out".into()))?
}
