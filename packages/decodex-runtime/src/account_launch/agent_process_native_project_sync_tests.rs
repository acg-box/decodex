//! Reconcile retained conversation membership through the actual native Project store.
use std::{collections::HashSet, env, fs, time::Duration};

use tokio::time;

use crate::{
	account_launch::agent_process::native_tests::{NativeSession, ServerEvent, project_work},
	agent::{AgentConfig, AgentCoordinator, AgentError},
};
use decodex_codex::app_server_client::{InitializeCapabilities, NativeTaskPermissions};
use decodex_database::EnqueueAgentEvent;

#[tokio::test]
#[ignore = "requires DECODEX_TEST_CODEX_BINARY; isolated project deletion"]
async fn native_project_delete_keeps_active_and_archived_conversation_history() {
	let (home, mut session, store, mut agent, backend) = project_work::setup(|serial| {
		serde_json::json!({"type":"message","role":"assistant","id":format!("answer-{serial}"),"content":[{"type":"output_text","text":"Keep this answer"}]})
	}).await;
	let outcome = time::timeout(Duration::from_secs(60), async {
		let file = home.path().join("keep.txt");

		fs::write(&file, "Keep project files").unwrap();

		store
			.register_project("market".into(), "Market".into(), home.path().display().to_string())
			.await
			.unwrap();

		let mut threads = Vec::new();

		for id in ["active", "archived"] {
			AgentCoordinator::create_conversation(
				&store,
				id,
				EnqueueAgentEvent {
					source_event_id: format!("{id}-input"),
					work_item_id: id.into(),
					event_kind: "user_message".into(),
					payload: "{\"text\":\"Keep this history\"}".into(),
				},
				Some("market".into()),
			)
			.await
			.unwrap();

			agent.wake_pending().await.unwrap();

			let thread =
				store.get_agent_work_item(id.into()).await.unwrap().codex_thread_id.unwrap();

			project_work::finish(&mut session, &mut agent, &thread).await;

			let before = session.client.thread_history_page(&thread, None, 20).await.unwrap();

			assert!(!before["turns"].as_array().unwrap().is_empty());

			threads.push((id, thread, before["turns"].clone()));
		}

		agent.archive_conversation("archived", &threads[1].1).await.unwrap();

		let native = store.projects().await.unwrap()[0].native_project_id.clone().unwrap();

		AgentCoordinator::delete_project(&store, None, "market").await.unwrap_err();

		assert_eq!(store.projects().await.unwrap().len(), 1);

		AgentCoordinator::delete_project(&store, Some(&session.client), "market").await.unwrap();
		AgentCoordinator::delete_project(&store, Some(&session.client), "market").await.unwrap();

		assert!(store.projects().await.unwrap().is_empty());
		assert!(session.client.read_project(&native).await.is_err());

		for (id, thread, history) in threads {
			let after = session.client.thread_history_page(&thread, None, 20).await.unwrap();

			assert!(after["thread"]["projectId"].is_null());
			assert_eq!(after["turns"], history);
			assert_eq!(
				store.get_agent_work_item(id.into()).await.unwrap().codex_thread_id.as_deref(),
				Some(thread.as_str())
			);
		}

		assert_eq!(fs::read_to_string(file).unwrap(), "Keep project files");
	})
	.await;

	backend.abort();
	outcome.unwrap();
}

#[tokio::test]
#[ignore = "requires DECODEX_TEST_CODEX_BINARY; first-input native Project dispatch"]
async fn native_new_project_conversations_materialize_before_first_input() {
	let (home, mut session, store, mut agent, backend) = project_work::setup(|serial| {
		serde_json::json!({"type":"message","role":"assistant","id":format!("answer-{serial}"),"content":[{"type":"output_text","text":"First Project input received"}]})
	})
	.await;
	let outcome = time::timeout(Duration::from_secs(60), async {
		for id in ["sage", "iris"] {
			let directory = home.path().join(id);

			fs::create_dir(&directory).unwrap();

			store.register_project(id.into(), id.into(), directory.display().to_string()).await.unwrap();

			AgentCoordinator::create_conversation(&store, id, EnqueueAgentEvent {
				source_event_id: format!("{id}-first-input"), work_item_id: id.into(), event_kind: "user_message".into(), payload: "{\"source\":\"user\",\"text\":\"Discuss this Project before creating Work\"}".into(),
			}, Some(id.into())).await.unwrap();
		}

		agent.wake_pending().await.unwrap();

		let mut finished = HashSet::new();

		while finished.len() < 2 {
			let event = session.events.recv().await.unwrap();

			if let ServerEvent::Notification { method, params } = &event
				&& method == "turn/completed"
			{
				finished.insert(params["threadId"].as_str().unwrap().to_owned());
			}

			agent.handle_event(event).await.unwrap();
		}

		for id in ["sage", "iris"] {
			let item = store.get_agent_work_item(id.into()).await.unwrap();
			let thread = item.codex_thread_id.unwrap();

			assert!(finished.contains(&thread));

			let project = store.projects().await.unwrap().into_iter().find(|p| p.id == id).unwrap();
			let read = session.client.thread_read(serde_json::json!({"threadId":thread,"includeTurns":false})).await.unwrap();

			assert_eq!(read["thread"]["projectId"].as_str(), project.native_project_id.as_deref());
			assert_eq!(read["thread"]["name"], item.title);
			assert!(store.list_agent_wake_events(id.into(), 100).await.unwrap().iter().all(|e| e.event_kind != "user_message" || e.delivered_turn_id.is_some()));
		}
	}).await;

	backend.abort();
	outcome.unwrap();
}

#[tokio::test]
#[ignore = "requires DECODEX_TEST_CODEX_BINARY; isolated native Project reconciliation"]
async fn native_project_reconciles_retained_conversation_and_survives_restart() {
	let (home, mut session, store, mut agent, backend) = project_work::setup(|serial| {
		serde_json::json!({"type":"message","role":"assistant","id":format!("answer-{serial}"),"content":[{"type":"output_text","text":"Retained result"}]})
	})
	.await;
	let outcome = time::timeout(Duration::from_secs(60), async {
		let directory = home.path().canonicalize().unwrap().display().to_string();
		let native = session.client.create_project("Market", &directory, "existing-project").await.unwrap();
		let project = native["project"]["id"].as_str().unwrap();

		store.register_project("market".into(), "Old name".into(), directory.clone()).await.unwrap();

		AgentCoordinator::create_conversation(&store, "sage", EnqueueAgentEvent {
			source_event_id: "retained-input".into(),
			work_item_id: "sage".into(),
			event_kind: "user_message".into(),
			payload: "{\"text\":\"Continue the market plan\"}".into(),
		}, Some("market".into())).await.unwrap();

		let started = session.client.thread_start(serde_json::json!({"cwd":directory,"model":"gpt-5.6-sol","approvalPolicy":"never","sandbox":"read-only","historyMode":"paginated"})).await.unwrap();
		let thread = started["thread"]["id"].as_str().unwrap();

		assert!(started["thread"]["projectId"].is_null());

		session.client.name_thread(thread, "Retained conversation").await.unwrap();
		store.bind_agent_thread("sage".into(), thread.into()).await.unwrap();

		let before = NativeTaskPermissions::from_thread_response(&started).unwrap();

		agent.wake_pending().await.unwrap();

		project_work::finish(&mut session, &mut agent, thread).await;

		let read = session.client.thread_read(serde_json::json!({"threadId":thread,"includeTurns":false})).await.unwrap();

		assert_eq!(read["thread"]["projectId"], project, "retained native membership must follow the registered Project");

		let local = store.projects().await.unwrap();

		assert_eq!(local[0].native_project_id.as_deref(), Some(project));
		assert_eq!(local[0].name, "Market");

		let mut config = AgentConfig::new("gpt-5.6-sol".into(), "medium".into(), directory.clone());

		config.sandbox = "read-only".into();

		drop(agent);
		drop(session);

		let binary = env::var_os("DECODEX_TEST_CODEX_BINARY").unwrap();
		let mut session = NativeSession::with_capabilities(&binary, home.path(), InitializeCapabilities::for_agent());
		let mut agent = AgentCoordinator::new(store.clone(), session.client.clone(), config).unwrap();

		agent.send_fixture_input("sage", "Resume after process restart").await.unwrap();

		project_work::finish(&mut session, &mut agent, thread).await;

		let resumed = session.client.thread_resume(serde_json::json!({"threadId":thread,"excludeTurns":true})).await.unwrap();

		assert_eq!(resumed["thread"]["projectId"], project);
		assert_eq!(store.get_agent_work_item("sage".into()).await.unwrap().codex_thread_id.as_deref(), Some(thread));

		let after = NativeTaskPermissions::from_thread_response(&resumed).unwrap();

		assert_eq!(before.cwd, after.cwd);
		assert_eq!(before.sandbox_policy, after.sandbox_policy);
		assert_eq!(before.approval_policy, after.approval_policy);

		let page = session.client.request("project/list", serde_json::json!({"cursor":null,"limit":100})).await.unwrap();

		assert_eq!(page["data"].as_array().unwrap().len(), 1, "reuse the native catalog entry");
		assert_eq!(page["data"][0]["id"], project);

		let other = session.client.create_project("Other", &directory, "external-project").await.unwrap();
		let other_id = other["project"]["id"].as_str().unwrap();

		session.client.assign_thread_project(thread, other_id).await.unwrap();

		let latest = session.client.thread_latest_turn_id(thread).await.unwrap();

		assert!(matches!(agent.send_fixture_input("sage", "Do not overwrite external membership").await, Err(AgentError::ProjectPending(_))));

		agent.enqueue_user_message("sage", "project-conflict", "Keep this request queued").await.unwrap();

		AgentCoordinator::create_conversation(&store, "iris", EnqueueAgentEvent {
			source_event_id: "independent-input".into(), work_item_id: "iris".into(), event_kind: "user_message".into(), payload: "{\"text\":\"Continue independent work\"}".into(),
		}, None).await.unwrap();

		agent.wake_pending().await.unwrap();

		let independent = store.get_agent_work_item("iris".into()).await.unwrap().codex_thread_id.unwrap();

		project_work::finish(&mut session, &mut agent, &independent).await;

		assert_eq!(session.client.thread_latest_turn_id(thread).await.unwrap(), latest);

		let preserved = session.client.thread_read(serde_json::json!({"threadId":thread,"includeTurns":false})).await.unwrap();

		assert_eq!(preserved["thread"]["projectId"], other_id);
	}).await;

	backend.abort();
	outcome.unwrap();
}
