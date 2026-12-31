//! Register a persisted conversation from the account-visible native catalog.
use std::collections::HashSet;

use serde_json::Value;

use crate::agent::{AgentCoordinator, AgentError, AgentWorkItem};
use decodex_core::work::ThreadRegistration;
use decodex_database::SqliteStore;
use decodex_protocol::{NativeThreadCandidate, NativeThreadPage, NativeThreadProject};

// codex-state PINNED_THREAD_SECTION_ID at the revision in codex-runtime.lock.json.
pub(crate) const PINNED_SECTION: &str = "01984de2-8f74-7c91-a3b2-5c5e937cf318";

impl AgentCoordinator {
	pub(super) async fn admit_native_thread(
		&self,
		thread: &str,
		relation: &ThreadRegistration,
	) -> Result<NativeThreadCandidate, AgentError> {
		let client = &self.client;
		let candidate = find_visible(thread, |cursor| async move {
			page(
				&client
					.request("thread/list", list_params(cursor.as_deref(), None, 100))
					.await
					.ok()?,
			)
		})
		.await
		.ok_or_else(|| {
			AgentError::Rejected("This conversation is unavailable in the current account.".into())
		})?;
		let raw = self.client.thread_read(serde_json::json!({"threadId":thread})).await?;

		validate(&raw["thread"], &candidate, relation)?;

		Ok(candidate)
	}

	pub(crate) async fn register_native_thread(
		&mut self,
		thread: &str,
		relation: ThreadRegistration,
	) -> Result<AgentWorkItem, AgentError> {
		let selected = self.admit_native_thread(thread, &relation).await?;

		Ok(self.store.register_native_thread(selected.thread_id, selected.title, relation).await?)
	}
}

pub(crate) fn pinned_params(cursor: Option<&str>) -> Value {
	serde_json::json!({"sectionId": PINNED_SECTION, "sortKey":"section_position", "sortDirection":"asc",
		"cursor":cursor, "limit":25, "archived":false, "modelProviders":[], "useStateDbOnly":true})
}

pub(crate) fn list_params(cursor: Option<&str>, search: Option<&str>, limit: u32) -> Value {
	let mut params = serde_json::json!({"cursor":cursor,"limit":limit,"currentAccountOnly":true,"archived":false,
        "sourceKinds":["cli","vscode","appServer","exec"],"modelProviders":[],
        "sortKey":"updated_at","sortDirection":"desc","useStateDbOnly":true});

	if let Some(term) = search.filter(|s| !s.is_empty()) {
		params["searchTerm"] = serde_json::json!(term);
	}

	params
}

pub(crate) fn candidate(row: &Value) -> Option<NativeThreadCandidate> {
	if row["ephemeral"] != false
		|| !row["parentThreadId"].is_null()
		|| row["canAcceptDirectInput"] == false
		|| !matches!(row["source"].as_str(), Some("cli" | "vscode" | "appServer" | "exec"))
		// Codex Desktop also creates standalone, user-visible chats via create_thread.
		|| !matches!(row["threadSource"].as_str(), None | Some("user" | "agent_created_thread"))
	{
		return None;
	}

	thread_summary(row)
}

pub(crate) fn thread_summary(row: &Value) -> Option<NativeThreadCandidate> {
	let thread_id = row["id"].as_str()?;

	if thread_id.trim().is_empty()
		|| thread_id.len() > 512
		|| thread_id.chars().any(char::is_control)
	{
		return None;
	}

	let preview = catalog_text(&row["preview"]);
	let name = catalog_text(&row["name"]);
	let title = name
		.as_deref()
		.or(preview.as_deref())
		.and_then(|text| text.lines().next())
		.unwrap_or(thread_id)
		.replace('\t', " ");

	Some(NativeThreadCandidate {
		project: row["projectId"]
			.as_str()
			.filter(|id| !id.is_empty())
			.map(|id| NativeThreadProject { id: id.into(), name: id.into() }),
		thread_id: thread_id.into(),
		updated_at_micros: row["updatedAt"].as_i64().unwrap_or_default().saturating_mul(1_000_000),
		preview: preview.filter(|text| text != &title),
		title,
	})
}

pub(crate) fn page(raw: &Value) -> Option<NativeThreadPage> {
	catalog_page(raw, candidate)
}

pub(crate) fn catalog_page(
	raw: &Value,
	project: fn(&Value) -> Option<NativeThreadCandidate>,
) -> Option<NativeThreadPage> {
	let rows = raw["data"].as_array()?;

	if rows.len() > 100 {
		return None;
	}

	let next_cursor = match raw.get("nextCursor")? {
		Value::Null => None,
		Value::String(s) if !s.is_empty() && s.len() <= 4_096 => Some(s.clone()),
		_ => return None,
	};

	Some(NativeThreadPage { threads: rows.iter().filter_map(project).collect(), next_cursor })
}

/// Resolve names for just the projects referenced on this thread page.
pub(crate) async fn name_projects<F, Fut>(page: &mut NativeThreadPage, fetch: F)
where
	F: Fn(Option<String>) -> Fut,
	Fut: Future<Output = Option<Value>>,
{
	let mut pending: HashSet<_> =
		page.threads.iter().filter_map(|t| t.project.as_ref().map(|p| p.id.clone())).collect();
	let mut seen = HashSet::new();
	let mut cursor = None;

	while !pending.is_empty() {
		let Some(raw) = fetch(cursor).await else { break };
		let Some(projects) = raw["data"].as_array() else { break };

		for project in projects {
			let Some(id) = project["id"].as_str() else { continue };

			if pending.remove(id)
				&& let Some(name) = catalog_text(&project["name"])
			{
				for entry in page
					.threads
					.iter_mut()
					.filter_map(|t| t.project.as_mut())
					.filter(|p| p.id == id)
				{
					entry.name.clone_from(&name);
				}
			}
		}

		let Some(next) = raw["nextCursor"].as_str().filter(|s| !s.is_empty()) else { break };

		if !seen.insert(next.to_owned()) {
			break;
		}

		cursor = Some(next.to_owned());
	}
}

pub(crate) async fn find_visible<F, Fut>(
	thread: &str,
	mut fetch: F,
) -> Option<NativeThreadCandidate>
where
	F: FnMut(Option<String>) -> Fut,
	Fut: Future<Output = Option<NativeThreadPage>>,
{
	let mut cursor = None;
	let mut seen = HashSet::new();

	loop {
		let page = fetch(cursor).await?;

		if let Some(row) = page.threads.into_iter().find(|c| c.thread_id == thread) {
			return Some(row);
		}

		let next = page.next_cursor?;

		if !seen.insert(next.clone()) {
			return None;
		}

		cursor = Some(next);
	}
}

pub(crate) async fn bind(
	store: &SqliteStore,
	row: &Value,
	selected: NativeThreadCandidate,
	relation: ThreadRegistration,
	root_settings: Option<String>,
) -> Result<AgentWorkItem, AgentError> {
	validate(row, &selected, &relation)?;

	Ok(store
		.register_native_thread_with_settings(
			selected.thread_id,
			selected.title,
			relation,
			root_settings,
		)
		.await?)
}

fn catalog_text(field: &Value) -> Option<String> {
	let text = field.as_str()?.trim();

	if text.is_empty() || decodex_core::contains_credential_material(text) {
		return None;
	}

	let bounded = text
		.chars()
		.filter(|c| !c.is_control() || matches!(c, '\n' | '\r' | '\t'))
		.scan(0, |len, c| {
			*len += c.len_utf8();

			(*len <= 1_024).then_some(c)
		})
		.collect::<String>();

	(!bounded.is_empty()).then_some(bounded)
}

fn validate(
	row: &Value,
	selected: &NativeThreadCandidate,
	relation: &ThreadRegistration,
) -> Result<(), AgentError> {
	if row["id"] != selected.thread_id || candidate(row).is_none() {
		return Err(AgentError::Rejected("This conversation cannot accept direct input.".into()));
	}
	if matches!(relation, ThreadRegistration::Promote {}) && row["status"]["type"] == "active" {
		return Err(AgentError::Rejected(
			"Finish the current turn before adopting this conversation into Chats.".into(),
		));
	}

	Ok(())
}

#[cfg(test)]
mod tests {
	use crate::agent::registration::{self, NativeThreadCandidate, NativeThreadPage, Value};

	#[test]
	fn discovery_uses_account_visibility_and_only_lists_interactive_persisted_threads() {
		let query = registration::list_params(Some("next"), Some("release"), 25);

		assert_eq!(query["currentAccountOnly"], true);
		assert_eq!(query["sortKey"], "updated_at");
		assert_eq!(query["archived"], false);
		assert_eq!(query["cursor"], "next");
		assert_eq!(query["searchTerm"], "release");

		let direct = serde_json::json!({"id":"top","source":"appServer","threadSource":"user",
            "ephemeral":false, "preview":"Review the design"});
		let hidden = [
			("ephemeral", serde_json::json!(true)),
			(
				"source",
				serde_json::json!({"subAgent":{"thread_spawn":{"parent_thread_id":"parent"}}}),
			),
			("parentThreadId", serde_json::json!("parent")),
			("canAcceptDirectInput", serde_json::json!(false)),
			("threadSource", serde_json::json!("decodex_assistant")),
		];
		let mut rows = vec![direct.clone()];
		let desktop = serde_json::json!({"id":"desktop","source":"vscode","threadSource":"agent_created_thread",
			"ephemeral":false,"parentThreadId":null,"name":"Desktop chat"});

		assert!(registration::candidate(&desktop).is_some());

		let mut child = desktop;

		child["parentThreadId"] = serde_json::json!("parent");

		assert!(registration::candidate(&child).is_none());

		for (field, value) in hidden {
			let mut row = direct.clone();

			row[field] = value;

			rows.push(row);
		}

		let page =
			registration::page(&serde_json::json!({"data":rows, "nextCursor":"older"})).unwrap();

		assert_eq!(
			page.threads,
			[NativeThreadCandidate {
				project: None,
				updated_at_micros: 0,
				thread_id: "top".into(),
				title: "Review the design".into(),
				preview: None
			}]
		);
		assert_eq!(page.next_cursor.as_deref(), Some("older"));

		let mut named = direct;

		named["name"] = serde_json::json!("Release review");

		assert_eq!(
			registration::candidate(&named).unwrap().preview.as_deref(),
			Some("Review the design")
		);

		named["preview"] =
			serde_json::json!("Authorization: Bearer sk-proj-abcdefghijklmnopqrstuvwxyz0123456789");

		assert_eq!(registration::candidate(&named).unwrap().preview, None);

		named["name"] = Value::Null;

		assert_eq!(registration::candidate(&named).unwrap().title, "top");
	}

	#[test]
	fn native_catalog_preserves_markdown_blocks_in_the_preview() {
		let text = "# Review\n\n- First\n- Second\n\n```rust\n\tlet n = 1;\n```";
		let summary =
			registration::thread_summary(&serde_json::json!({"id":"chat", "preview": text}))
				.unwrap();

		assert_eq!(summary.title, "# Review");
		assert_eq!(summary.preview.as_deref(), Some(text));
	}

	#[tokio::test]
	async fn native_catalog_names_only_visible_projects_across_pages() {
		let mut page = NativeThreadPage {
			threads: [("a", Some("p")), ("b", Some("p")), ("c", None)]
				.map(|(id, project)| {
					registration::thread_summary(&serde_json::json!({"id":id, "projectId":project}))
						.unwrap()
				})
				.to_vec(),
			next_cursor: None,
		};

		registration::name_projects(&mut page, |cursor| async move {
			Some(if cursor.is_none() {
				serde_json::json!({"data":[{"id":"other","name":"Other project"}],"nextCursor":"more"})
			} else {
				serde_json::json!({"data":[{"id":"p","name":"Workshop"}],"nextCursor":null})
			})
		})
		.await;

		assert_eq!(
			page.threads
				.iter()
				.map(|r| r.project.as_ref().map(|p| p.name.as_str()))
				.collect::<Vec<_>>(),
			[Some("Workshop"), Some("Workshop"), None]
		);
	}
}
