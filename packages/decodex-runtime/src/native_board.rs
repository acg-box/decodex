//! Read the locked Codex local Board. Only Codex publishes posts, recovers trees and deletes data.
//! Code Mode can complete a native post without emitting a public timeline item.
//! The read contract is the v1 posts table in Codex f8cc658d46, message-board/src/local/pool.rs.
use std::path::{Path, PathBuf};

use rusqlite::{Connection, OpenFlags, Result};
use serde_json::Value;
use tokio::task;

use decodex_codex::app_server_client::AppServerClient;
use decodex_protocol::{NativeBoardPage, NativeBoardPost};

pub(crate) async fn read(
	client: &AppServerClient,
	root: &str,
	after: i64,
) -> Option<NativeBoardPage> {
	let home = client.native_home()?;
	let thread = client.thread_read(serde_json::json!({"threadId":root})).await.ok()?;

	if thread["thread"]["id"] != root {
		return None;
	}

	let cwd = thread["thread"]["cwd"].as_str()?;
	let response = client
		.request("config/read", serde_json::json!({"cwd":cwd,"includeLayers":false}))
		.await
		.ok()?;
	let database = local_board(home, response.get("config")?)?;
	let root = root.to_owned();

	task::spawn_blocking(move || {
		let db = Connection::open_with_flags(database, OpenFlags::SQLITE_OPEN_READ_ONLY).ok()?;

		page(&db, &root, after).ok()
	})
	.await
	.ok()
	.flatten()
}

// Codex selects the backend in agent-message-board-host. Only read the local
// backend selected by our launch. A stale file must not stand in for another board.
fn local_board(home: &Path, config: &Value) -> Option<PathBuf> {
	let features = config.get("features")?;
	let v2 = features.get("multi_agent_v2")?;

	if !features.get("agent_message_board")?.as_bool()?
		|| features.get("agent_message_board_mcp")?.as_bool()?
		|| v2.get("message_board_in_memory")?.as_bool()?
		|| v2.get("enabled").is_some_and(|value| value != true)
		|| v2.get("message_board_remote").is_some_and(|remote| !remote.is_null())
	{
		return None;
	}

	// The supervised process has a clean environment. Never create, migrate
	// or search for a Codex database.
	let directory = match config.get("sqlite_home") {
		None | Some(Value::Null) => home,
		Some(value) => Path::new(value.as_str()?),
	};

	directory.is_absolute().then(|| directory.join("agent_message_board_1.sqlite"))
}

fn page(db: &Connection, root: &str, after: i64) -> Result<NativeBoardPage> {
	const PAGE_SIZE: usize = 12;

	// Query within one tree. Use the native append sequence, so a reply to an old
	// topic arrives on the next page even when nothing changed in the main chat.
	let mut query = db.prepare("SELECT seq, id, root, channel, author,
        json_extract(payload, '$.metadata.created_at'), substr(json_extract(payload, '$.text'), 1, 512),
        length(json_extract(payload, '$.text')) > 512, request_id
        FROM posts WHERE board = ?1 AND seq > ?2 ORDER BY seq LIMIT ?3")?;
	let mut rows = query.query(rusqlite::params![root, after, (PAGE_SIZE + 1) as i64])?;
	let mut result = NativeBoardPage { root: root.into(), after, more: false, posts: Vec::new() };

	while let Some(row) = rows.next()? {
		if result.posts.len() == PAGE_SIZE {
			result.more = true;

			break;
		}

		let request: String = row.get(8)?;
		// Native post request keys are scoped by the publishing Codex thread.
		let posted_by_thread = request.split_once(':').map(|(thread, _)| thread.to_owned());

		result.posts.push(NativeBoardPost {
			message_id: row.get(1)?,
			thread_id: row.get(2)?,
			channel_name: row.get(3)?,
			author: row.get(4)?,
			created_at: row.get(5)?,
			text: row.get(6)?,
			truncated: row.get(7)?,
			posted_by_thread,
		});

		result.after = row.get(0)?;
	}

	Ok(result)
}

#[cfg(test)]
mod tests {
	use crate::native_board::{self, Connection, OpenFlags};

	#[test]
	fn a_stale_local_board_cannot_stand_in_for_another_backend() {
		let home = std::path::Path::new("/home/fixture");
		let config = serde_json::json!({"features":{
			"agent_message_board":true, "agent_message_board_mcp":false,
			"multi_agent_v2":{"message_board_in_memory":false}
		}});
		let file = "agent_message_board_1.sqlite";

		assert_eq!(native_board::local_board(home, &config), Some(home.join(file)));

		let mut custom = config.clone();

		custom["sqlite_home"] = "/state".into();

		assert_eq!(
			native_board::local_board(home, &custom),
			Some(std::path::Path::new("/state").join(file))
		);

		custom["sqlite_home"] = "relative".into();

		assert!(native_board::local_board(home, &custom).is_none());

		for (path, value) in [
			("/features/agent_message_board", false.into()),
			("/features/agent_message_board_mcp", true.into()),
			("/features/multi_agent_v2/message_board_in_memory", true.into()),
			("/features/multi_agent_v2", serde_json::Value::Null),
		] {
			let mut other = config.clone();

			*other.pointer_mut(path).unwrap() = value;

			assert!(native_board::local_board(home, &other).is_none());
		}
		for (key, value) in
			[("enabled", false.into()), ("message_board_remote", serde_json::json!({}))]
		{
			let mut other = config.clone();

			other["features"]["multi_agent_v2"][key] = value;

			assert!(native_board::local_board(home, &other).is_none());
		}
	}

	#[test]
	fn board_cursor_survives_a_reopen_and_excludes_other_trees() {
		let dir = tempfile::tempdir().unwrap();
		let path = dir.path().join("board.sqlite");
		let db = Connection::open(&path).unwrap();

		db.execute_batch("CREATE TABLE posts (seq INTEGER PRIMARY KEY, board TEXT, id TEXT, root TEXT, channel TEXT, author TEXT, payload TEXT, request_id TEXT)").unwrap();

		for i in 1..=15 {
			let opener = i == 1;
			let tree = if i == 2 { "other" } else { "tree" };
			let writer = if opener { "asker" } else { "responder" };
			let text = if opener { "How many?".into() } else { "午".repeat(513) };

			db.execute("INSERT INTO posts VALUES (?1, ?2, ?3, '1', 'lunch', ?4, ?5, ?6)",
                rusqlite::params![i, tree, i.to_string(), writer, serde_json::json!({"metadata":{"created_at":"2026-01-01T00:00:00Z"},"text":text}).to_string(), format!("{writer}:turn:tool")]).unwrap();
		}

		let first = native_board::page(&db, "tree", 0).unwrap();

		assert!(first.more);
		assert_eq!(first.after, 13);
		assert_eq!(first.posts[0].text, "How many?");
		assert!(!first.posts.iter().any(|p| p.message_id == "2"));

		drop(db);

		let db = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
		let next = native_board::page(&db, "tree", first.after).unwrap();

		assert!(!next.more);
		assert_eq!(next.posts.len(), 2);

		let reply = &next.posts[0];

		assert_eq!(reply.thread_id, first.posts[0].message_id);
		assert_eq!(reply.posted_by_thread.as_deref(), Some("responder"));
		assert_eq!(reply.text.chars().count(), 512);
		assert!(reply.truncated);
		assert!(native_board::page(&db, "tree", next.after).unwrap().posts.is_empty());
	}
}
