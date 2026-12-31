//! Cross-process archive observations through the retained bridge and a local Responses fixture.
//! Native reference: openai/codex 33d306d457a4632b22bebf214e0c25d91f90f6e8,
//! thread/list useStateDbOnly and thread/archive, thread/unarchive and thread/delete.
use std::{
	collections::HashSet,
	env,
	fs::{self, FileTimes, OpenOptions},
	path::Path,
	sync::{Arc, atomic::AtomicUsize},
	time::{Duration, Instant, SystemTime},
};

use rusqlite::Connection;
use tokio::{net::TcpListener, sync::Mutex, time};

use crate::{
	AgentConfig, AgentCoordinator,
	account_launch::agent_process::native_tests::{self, NativeSession, ServerEvent},
	agent_visibility::{self, ArchiveVisibility},
};
use decodex_core::DecodexRoot;
use decodex_database::{
	AgentDispatchState, AgentWorkItem, AgentWorkKind, AgentWorkStatus, EnqueueAgentEvent,
	SqliteStore,
};
use decodex_protocol::{
	AgentDispatchStateDto, AgentSnapshotDto, AgentWorkItemDto, AgentWorkKindDto, AgentWorkStatusDto,
};

fn seed_unrelated_archive(home: &Path, source: &str, count: usize) {
	let mut db =
		Connection::open(home.join("state_5.sqlite")).expect("open isolated native database");

	db.busy_timeout(Duration::from_secs(5)).expect("set isolated database timeout");

	let columns: Vec<String> = db
		.prepare("PRAGMA table_info(threads)")
		.expect("prepare native column inspection")
		.query_map([], |row| row.get(1))
		.expect("read native columns")
		.collect::<Result<_, _>>()
		.expect("collect native columns");
	let values = columns
		.iter()
		.map(|column| match column.as_str() {
			"id" => "?1".to_owned(),
			"archived" => "1".to_owned(),
			"archived_at" => "1".to_owned(),
			_ => format!("\"{column}\""),
		})
		.collect::<Vec<_>>()
		.join(",");
	let sql = format!("INSERT INTO threads SELECT {values} FROM threads WHERE id=?2");
	let transaction = db.transaction().expect("start isolated archive seed");

	for index in 0..count {
		let id = format!("10000000-0000-4000-8000-{index:012}");

		assert_eq!(
			transaction
				.execute(&sql, rusqlite::params![id, source])
				.expect("insert unrelated fixture archive"),
			1
		);
	}

	transaction.commit().expect("commit isolated archive seed");
}

fn snapshot(ids: &[String]) -> AgentSnapshotDto {
	let work_items = ["main", "archivable", "child"]
		.into_iter()
		.enumerate()
		.map(|(index, id)| AgentWorkItemDto {
			id: id.into(),
			parent_goal_id: match index {
				0 => None,
				1 => Some("main".into()),
				_ => Some("archivable".into()),
			},
			kind: AgentWorkKindDto::Goal,
			title: id.into(),
			codex_thread_id: Some(ids[index].clone()),
			active_turn_id: None,
			dispatch_state: AgentDispatchStateDto::Idle,
			status: AgentWorkStatusDto::Open,
			next_check_at_micros: None,
			created_at_micros: 1,
			updated_at_micros: 1,
		})
		.collect();

	AgentSnapshotDto {
		agents: Default::default(),
		assistant: Default::default(),
		guardian: Default::default(),
		work_status: Default::default(),
		pending_questions: Default::default(),
		archived_work_ids: Default::default(),
		side_chat_sources: Default::default(),
		agent_slots: Default::default(),
		conversation_titles: Default::default(),
		assignment_previews: Default::default(),
		active_chat_requests: Default::default(),
		unread_threads: Default::default(),
		context_references: Default::default(),
		connection_initializing: false,
		runtime_source: None,
		model_catalog_revision: None,
		projects: vec![],
		work_items,
		pending_events: vec![],
	}
}

#[tokio::test]
#[ignore = "requires DECODEX_TEST_CODEX_BINARY; isolated cross-process archive qualification"]
async fn installed_native_archive_roundtrip_refreshes_without_restarting_either_process() {
	let binary = env::var_os("DECODEX_TEST_CODEX_BINARY").expect("explicit native binary");
	let home = tempfile::tempdir().unwrap();
	let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
	let address = listener.local_addr().unwrap();
	let requests = Arc::new(AtomicUsize::new(0));
	let backend = tokio::spawn(native_tests::serve(listener, requests.clone()));

	fs::write(home.path().join("config.toml"), format!("model=\"gpt-5.6-sol\"\nmodel_provider=\"fixture\"\n[model_providers.fixture]\nname=\"Archive fixture\"\nbase_url=\"http://{address}\"\nwire_api=\"responses\"\nrequires_openai_auth=false\nsupports_websockets=false\n")).unwrap();

	let mut actor = NativeSession::start(&binary, home.path());
	let mut ids = Vec::new();

	for _ in 0..3 {
		let response = actor
			.client
			.thread_start(serde_json::json!({
				"cwd":home.path(),"historyMode":"paginated","approvalPolicy":"never","sandbox":"read-only"
			}))
			.await
			.unwrap();
		let id = response["thread"]["id"].as_str().unwrap().to_owned();

		actor
			.client
			.turn_start(
				serde_json::json!({"threadId":id,"input":[{"type":"text","text":"Archive fixture"}]}),
			)
			.await
			.unwrap();

		wait_for_completion(&mut actor, &id).await;

		ids.push(id);
	}

	seed_unrelated_archive(home.path(), &ids[0], 10_300);

	let observer = NativeSession::start(&binary, home.path());
	let process_ids = (observer.child.0.id(), actor.child.0.id());
	let threads: HashSet<_> = ids.iter().cloned().collect();
	let initial = observer.client.observe_thread_archives(&threads).await;

	assert_eq!(initial.len(), 3);
	assert!(
		initial
			.values()
			.all(|state| *state == decodex_codex::app_server_client::ThreadArchiveState::Active)
	);

	let original = snapshot(&ids);
	let cache = Arc::new(Mutex::new(ArchiveVisibility::default()));

	for archived in [true, false, true, false] {
		actor
			.client
			.request(
				if archived { "thread/archive" } else { "thread/unarchive" },
				serde_json::json!({"threadId":ids[1]}),
			)
			.await
			.unwrap();

		let start = Instant::now();

		time::timeout(Duration::from_secs(12), async {
			loop {
				ArchiveVisibility::refresh(
					&cache,
					"same-process",
					observer.client.clone(),
					threads.clone(),
				)
				.await;

				if cache.lock().await.archived.contains(&ids[1]) == archived {
					break;
				}

				time::sleep(Duration::from_millis(20)).await;
			}
		})
		.await
		.expect("archive projection must converge without restarting");

		let mut visible = original.clone();

		agent_visibility::retain_active(&mut visible, &cache.lock().await.archived);

		assert!(visible.is_valid());

		if archived {
			assert_eq!(visible.work_items.len(), 2);
			assert_eq!(visible.work_items[1].id, "child");
			// Active children become independent roots until their retained parent returns.
			assert_eq!(visible.work_items[1].parent_goal_id, None);
		} else {
			assert_eq!(visible, original, "restore original identities and hierarchy");
		}

		assert_eq!(process_ids, (observer.child.0.id(), actor.child.0.id()));
		eprintln!("native archive={archived}: projection updated in {:?}", start.elapsed());
	}

	assert_eq!(
		requests.load(std::sync::atomic::Ordering::Acquire),
		3,
		"archive observations must not start additional turns"
	);

	backend.abort();
}

#[tokio::test]
#[ignore = "requires DECODEX_TEST_CODEX_BINARY; isolated native catalog timestamp ties"]
async fn installed_native_archive_catalog_pages_every_timestamp_tie() {
	let binary = env::var_os("DECODEX_TEST_CODEX_BINARY").expect("explicit native binary");
	let home = tempfile::tempdir_in("/tmp").expect("isolated catalog home");
	let listener = TcpListener::bind("127.0.0.1:0").await.expect("catalog fixture listener");
	let address = listener.local_addr().expect("catalog fixture address");
	let requests = Arc::new(AtomicUsize::new(0));
	let backend = tokio::spawn(native_tests::serve(listener, requests.clone()));

	fs::write(home.path().join("config.toml"), format!("model=\"gpt-5.6-sol\"\nmodel_provider=\"fixture\"\n[model_providers.fixture]\nname=\"Catalog fixture\"\nbase_url=\"http://{address}\"\nwire_api=\"responses\"\nrequires_openai_auth=false\nsupports_websockets=false\n")).expect("catalog fixture configuration");

	let mut session = NativeSession::start(&binary, home.path());
	let source = session.client.thread_start(serde_json::json!({"cwd":home.path(),"historyMode":"paginated","approvalPolicy":"never","sandbox":"read-only"})).await.expect("catalog source")["thread"]["id"].as_str().expect("source identity").to_owned();

	session
		.client
		.turn_start(
			serde_json::json!({"threadId":source,"input":[{"type":"text","text":"Catalog seed"}]}),
		)
		.await
		.expect("persist catalog source");

	wait_for_completion(&mut session, &source).await;
	seed_unrelated_archive(home.path(), &source, 7);

	let expected: HashSet<_> =
		(0..7).map(|index| format!("10000000-0000-4000-8000-{index:012}")).collect();

	for key in ["created_at", "updated_at"] {
		for direction in ["asc", "desc"] {
			let mut cursor = None;
			let mut cursors = HashSet::new();
			let mut seen = HashSet::new();

			for _ in 0..5 {
				let page = session.client.request("thread/list", serde_json::json!({"archived":true,"useStateDbOnly":true,"limit":2,"sortKey":key,"sortDirection":direction,"cursor":cursor})).await.expect("read tied catalog page");

				for thread in page["data"].as_array().expect("catalog page") {
					assert!(
						seen.insert(thread["id"].as_str().expect("catalog identity").to_owned()),
						"duplicate catalog identity"
					);
				}

				cursor = page["nextCursor"].as_str().map(str::to_owned);

				let Some(next) = cursor.as_ref() else { break };

				assert!(cursors.insert(next.clone()), "catalog cursor repeated");
			}

			assert!(cursor.is_none(), "catalog did not reach its end");
			assert_eq!(seen, expected, "timestamp ties lost catalog entries: {key} {direction}");
		}
	}

	assert_eq!(
		requests.load(std::sync::atomic::Ordering::Acquire),
		1,
		"catalog reads must not infer"
	);

	backend.abort();
}

#[tokio::test]
#[ignore = "requires DECODEX_TEST_CODEX_BINARY; isolated native permanent deletion"]
async fn installed_native_delete_cleans_local_history_and_context_lineage() {
	let binary = env::var_os("DECODEX_TEST_CODEX_BINARY").expect("explicit native binary");
	let home = tempfile::tempdir().unwrap();
	let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
	let address = listener.local_addr().unwrap();
	let requests = Arc::new(AtomicUsize::new(0));
	let backend = tokio::spawn(native_tests::serve(listener, requests.clone()));

	fs::write(home.path().join("config.toml"),format!("model=\"gpt-5.6-sol\"\nmodel_provider=\"fixture\"\n[model_providers.fixture]\nname=\"Delete fixture\"\nbase_url=\"http://{address}\"\nwire_api=\"responses\"\nrequires_openai_auth=false\nsupports_websockets=false\n")).unwrap();

	let mut actor = NativeSession::start(&binary, home.path());
	let mut ids = Vec::new();

	for _ in 0..3 {
		let response=actor.client.thread_start(serde_json::json!({"cwd":home.path(),"historyMode":"paginated","approvalPolicy":"never","sandbox":"read-only"})).await.unwrap();
		let id = response["thread"]["id"].as_str().unwrap().to_owned();

		actor
			.client
			.turn_start(
				serde_json::json!({"threadId":id,"input":[{"type":"text","text":"Isolated deletion fixture"}]}),
			)
			.await
			.unwrap();

		wait_for_completion(&mut actor, &id).await;

		ids.push(id);
	}

	let current = ids[2].clone();

	actor.client.request("thread/archive", serde_json::json!({"threadId":current})).await.unwrap();

	let root = DecodexRoot::new(home.path().canonicalize().unwrap().join("product")).unwrap();

	root.paths().ensure_layout().unwrap();

	let store = SqliteStore::open(&root.paths()).unwrap();

	for (name, thread) in [("deleted", &current), ("kept", &ids[1])] {
		store
			.create_agent_work_item(AgentWorkItem {
				id: name.into(),
				parent_goal_id: None,
				kind: AgentWorkKind::Goal,
				title: name.into(),
				instructions: "Local private conversation".into(),
				codex_thread_id: None,
				status: AgentWorkStatus::Open,
				dispatch_state: AgentDispatchState::Idle,
				active_turn_id: None,
				next_check_at_micros: None,
				created_at_micros: 1,
				updated_at_micros: 1,
			})
			.await
			.unwrap();
		store.bind_agent_thread(name.into(), thread.clone()).await.unwrap();
	}

	Connection::open(store.path()).unwrap().execute("INSERT INTO agent_thread_revisions(work_id,old_thread_id,new_thread_id,created_at_micros) VALUES('deleted',?1,?2,1)",rusqlite::params![ids[0],current]).unwrap();

	store
		.enqueue_agent_event(EnqueueAgentEvent {
			source_event_id: "private-input".into(),
			work_item_id: "deleted".into(),
			event_kind: "user_message".into(),
			payload: serde_json::json!({"text":"Private local copy"}).to_string(),
		})
		.await
		.unwrap();

	let mut coordinator = AgentCoordinator::new(
		store.clone(),
		actor.client.clone(),
		AgentConfig::new("gpt-5.6-sol".into(), "high".into(), home.path().display().to_string()),
	)
	.unwrap();

	// Sidebar deletion starts from an active conversation and must preserve
	// the existing complete native/local deletion plan.
	actor.client.thread_unarchive(&current).await.unwrap();
	coordinator.delete_conversation("deleted", &current).await.unwrap();

	assert!(store.get_agent_work_item("deleted".into()).await.is_err());
	assert_eq!(store.get_agent_work_item("kept".into()).await.unwrap().title, "kept");
	assert!(store.agent_thread_is_deleted("deleted".into(), current.clone()).await.unwrap());

	drop(coordinator);
	drop(actor);

	let observer = NativeSession::start(&binary, home.path());

	assert!(observer.client.archived_thread_absent(&ids[0]).await.unwrap());
	assert!(observer.client.archived_thread_absent(&current).await.unwrap());
	assert_eq!(
		observer.client.thread_archive_state(&ids[1]).await.unwrap(),
		decodex_codex::app_server_client::ThreadArchiveState::Active
	);

	let kept = observer
		.client
		.thread_read(serde_json::json!({"threadId":ids[1],"includeTurns":true}))
		.await
		.unwrap();

	assert!(!kept["thread"]["turns"].as_array().unwrap().is_empty());
	assert_eq!(
		requests.load(std::sync::atomic::Ordering::Acquire),
		3,
		"archive and deletion must not start another turn"
	);

	backend.abort();
}

#[tokio::test]
#[ignore = "requires DECODEX_TEST_CODEX_BINARY; isolated compressed archive qualification"]
async fn installed_native_compressed_archives_preserve_history_restore_and_delete() {
	let binary = env::var_os("DECODEX_TEST_CODEX_BINARY").expect("explicit native binary");
	let home = tempfile::tempdir().unwrap();
	let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
	let address = listener.local_addr().unwrap();
	let requests = Arc::new(AtomicUsize::new(0));
	let backend = tokio::spawn(native_tests::serve(listener, requests.clone()));

	fs::write(home.path().join("config.toml"),format!("model=\"gpt-5.6-sol\"\nmodel_provider=\"fixture\"\n[features]\nlocal_thread_store_compression=false\n[model_providers.fixture]\nname=\"Compression fixture\"\nbase_url=\"http://{address}\"\nwire_api=\"responses\"\nrequires_openai_auth=false\nsupports_websockets=false\n")).unwrap();

	let mut actor = NativeSession::start(&binary, home.path());
	let mut fixtures = Vec::new();

	for mode in ["legacy", "paginated"] {
		for restore in [false, true] {
			let response = actor
				.client
				.thread_start(serde_json::json!({
					"cwd":home.path(),"historyMode":mode,"approvalPolicy":"never","sandbox":"read-only"
				}))
				.await
				.unwrap();

			assert_eq!(response["thread"]["historyMode"], mode);

			let id = response["thread"]["id"].as_str().unwrap().to_owned();

			actor
				.client
				.turn_start(serde_json::json!({
					"threadId":id,"input":[{"type":"text","text":"Archive compression fixture"}]
				}))
				.await
				.unwrap();

			wait_for_completion(&mut actor, &id).await;

			let original = actor.client.thread_markdown_transcript(&id).await.unwrap();

			assert!(
				original.contains("Archive compression fixture"),
				"real user history is required"
			);

			actor
				.client
				.request("thread/archive", serde_json::json!({"threadId":id}))
				.await
				.unwrap();

			let path = fs::read_dir(home.path().join("archived_sessions"))
				.unwrap()
				.map(|entry| entry.unwrap().path())
				.find(|path| path.file_name().unwrap().to_string_lossy().contains(&id))
				.unwrap();

			OpenOptions::new()
				.append(true)
				.open(&path)
				.unwrap()
				.set_times(
					FileTimes::new()
						.set_modified(SystemTime::UNIX_EPOCH + Duration::from_secs(1_700_000_000)),
				)
				.unwrap();

			fixtures.push((mode, restore, id, original, path));
		}
	}

	drop(actor);

	let config = home.path().join("config.toml");

	fs::write(
		&config,
		fs::read_to_string(&config)
			.unwrap()
			.replace("local_thread_store_compression=false", "local_thread_store_compression=true"),
	)
	.unwrap();

	// Use Codex's own startup maintenance. The Agent connection intentionally
	// does not expose global rollout/compress operations.
	let actor = NativeSession::start(&binary, home.path());

	time::timeout(Duration::from_secs(20), async {
		while fixtures
			.iter()
			.any(|(_, _, _, _, path)| path.exists() || !path.with_extension("jsonl.zst").exists())
		{
			time::sleep(Duration::from_millis(10)).await;
		}
	})
	.await
	.expect("all isolated archives must actually be compressed");

	for (mode, restore, id, original, path) in fixtures {
		verify_native_thread_deletion(&actor, mode, restore, &id, original).await;

		assert!(actor.client.archived_thread_absent(&id).await.unwrap());
		assert!(!path.exists() && !path.with_extension("jsonl.zst").exists());
	}

	assert_eq!(
		requests.load(std::sync::atomic::Ordering::Acquire),
		4,
		"only the four local fixture turns may use the mock model"
	);

	backend.abort();
}

async fn verify_native_thread_deletion(
	actor: &NativeSession,
	mode: &str,
	restore: bool,
	id: &String,
	original: String,
) {
	assert_eq!(
		actor.client.thread_archive_state(id).await.expect("read archive state"),
		decodex_codex::app_server_client::ThreadArchiveState::Archived
	);
	assert_eq!(
		actor.client.thread_markdown_transcript(id).await.expect("read the archived transcript"),
		original,
		"compressed {mode} history"
	);

	if mode == "paginated" {
		let page =
			actor.client.thread_saved_history_page(id, None, 1).await.expect("read saved history");
		let turn = page["data"][0]["turnId"].as_str().expect("archived item turn");

		assert_eq!(page["turns"][turn]["status"], "completed");
	}
	if restore {
		actor.client.thread_unarchive(id).await.expect("unarchive the thread");
		actor
			.client
			.thread_resume(serde_json::json!({"threadId":*id}))
			.await
			.expect("resume the thread");

		assert_eq!(
			actor
				.client
				.thread_markdown_transcript(id)
				.await
				.expect("read the restored transcript"),
			original,
			"restored {mode} history"
		);

		actor
			.client
			.request("thread/archive", serde_json::json!({"threadId":*id}))
			.await
			.expect("archive the thread");
	}

	actor.client.thread_delete(id).await.expect("delete the test thread");
}

async fn wait_for_completion(session: &mut NativeSession, id: &str) {
	time::timeout(Duration::from_secs(20), async {
		loop {
			if let ServerEvent::Notification { method, params } =
				session.events.recv().await.expect("native fixture event stream")
				&& method == "turn/completed"
				&& params["threadId"] == id
			{
				assert_eq!(params["turn"]["status"], "completed");

				break;
			}
		}
	})
	.await
	.expect("native fixture turn must complete");
}
