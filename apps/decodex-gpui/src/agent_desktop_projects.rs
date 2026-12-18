//! Read the local Codex Desktop memberships that predate app-server project IDs.
use std::{collections::HashSet, env, path::Path};

use rusqlite::{Connection, OpenFlags, OptionalExtension, Result};
use serde_json::Value;

use decodex_protocol::{NativeThreadCandidate, NativeThreadProject};

pub(super) fn complete_memberships(threads: &mut [NativeThreadCandidate]) {
	if threads.iter().all(|thread| thread.project.is_some()) {
		return;
	}

	// The local conversation service uses the user's shared Codex home.
	let Some(home) = env::var_os("HOME") else { return };
	let home = Path::new(&home).join(".codex");

	if let Ok(mut db) = Connection::open_with_flags(
		home.join(".codex-global-state.sqlite"),
		OpenFlags::SQLITE_OPEN_READ_ONLY,
	) && let Ok(tx) = db.transaction()
	{
		let _ = apply(&tx, &home, threads);
	}
}

fn apply(db: &Connection, home: &Path, threads: &mut [NativeThreadCandidate]) -> Result<()> {
	let mut setting =
		db.prepare_cached("SELECT value FROM settings WHERE scope = 'global' AND key = ?1")?;
	let mut read = |key: &str| -> Result<Value> {
		let value: Option<String> = setting.query_row([key], |row| row.get(0)).optional()?;

		Ok(value.and_then(|text| serde_json::from_str(&text).ok()).unwrap_or_default())
	};
	let projects = read("local-projects")?;
	let Some(projects) = projects.as_object() else { return Ok(()) };
	let assignments = read("thread-project-assignments")?;
	let host_ids = read("thread-project-membership-host-ids")?;
	let chats = read("projectless-thread-ids")?;
	let chats: HashSet<_> =
		chats.as_array().into_iter().flatten().filter_map(Value::as_str).collect();
	let owner = read("electron-renderer-content-owner")?;
	let hints = match owner.as_str() {
		Some(owner) => read(&format!("electron-owner-value:thread-workspace-root-hints:{owner}"))?,
		None => Value::Null,
	};
	let migrated = read("app-server-project-id-by-legacy-project-id-by-host")?;
	let local_ids = &migrated[format!("local:{}", home.display())];

	for thread in threads.iter_mut().filter(|thread| thread.project.is_none()) {
		let id = thread.thread_id.as_str();

		if chats.contains(id) || host_ids[id].as_str().is_some_and(|host| host != "local") {
			continue;
		}

		let project = match &assignments[id] {
			Value::Null => hints[id].as_str().and_then(|hint| {
				let mut matching = projects.values().filter(|p| {
					p["rootPaths"]
						.as_array()
						.is_some_and(|roots| roots.iter().any(|r| r.as_str() == Some(hint)))
				});
				let first = matching.next()?;

				matching.next().is_none().then_some(first)
			}),
			assignment if assignment["projectKind"] == "local" =>
				assignment["projectId"].as_str().and_then(|id| projects.get(id)),
			_ => None,
		};

		if let Some(project) = project
			&& let (Some(id), Some(name)) = (project["id"].as_str(), project["name"].as_str())
		{
			thread.project = Some(NativeThreadProject {
				id: local_ids[id].as_str().unwrap_or(id).to_owned(),
				name: name.to_owned(),
			});
		}
	}

	Ok(())
}

#[cfg(test)]
mod tests {
	use crate::shell::agent_surface::thread_registration::desktop_projects::{
		self, Connection, NativeThreadCandidate, NativeThreadProject, Path,
	};

	#[test]
	fn legacy_projects_only_complete_visible_local_memberships() {
		let db = Connection::open_in_memory().unwrap();

		db.execute_batch(
			"CREATE TABLE settings (scope TEXT, key TEXT, value TEXT, PRIMARY KEY(scope, key))",
		)
		.unwrap();

		for (key, value) in [
			(
				"local-projects",
				serde_json::json!({"p":{"id":"p","name":"Workshop","rootPaths":["/workshop"]}}),
			),
			(
				"thread-project-assignments",
				serde_json::json!({
					"explicit":{"projectKind":"local","projectId":"p"},
					"native":{"projectKind":"local","projectId":"p"},
					"remote":{"projectKind":"local","projectId":"p"}
				}),
			),
			("electron-renderer-content-owner", serde_json::json!("current")),
			(
				"electron-owner-value:thread-workspace-root-hints:current",
				serde_json::json!({"chat":"/workshop","hint":"/workshop"}),
			),
			(
				"electron-owner-value:thread-workspace-root-hints:other",
				serde_json::json!({"unassigned":"/workshop"}),
			),
			("thread-project-membership-host-ids", serde_json::json!({"remote":"other-host"})),
			("projectless-thread-ids", serde_json::json!(["chat"])),
			(
				"app-server-project-id-by-legacy-project-id-by-host",
				serde_json::json!({"local:/codex":{"p":"new-p"}}),
			),
		] {
			db.execute("INSERT INTO settings VALUES ('global', ?1, ?2)", [key, &value.to_string()])
				.unwrap();
		}

		let mut rows = ["explicit", "hint", "chat", "unassigned", "remote", "native"].map(|id| {
			NativeThreadCandidate {
				thread_id: id.into(),
				title: id.into(),
				updated_at_micros: 0,
				preview: None,
				project: (id == "native")
					.then(|| NativeThreadProject { id: "native-p".into(), name: "Native".into() }),
			}
		});

		desktop_projects::apply(&db, Path::new("/codex"), &mut rows).unwrap();

		assert_eq!(
			rows.each_ref().map(|t| t.project.as_ref().map(|p| p.id.as_str())),
			[Some("new-p"), Some("new-p"), None, None, None, Some("native-p")]
		);
	}
}
