use crate::{
	AgentStoreSnapshot, AgentWorkStatus, SqliteStore,
	agent::{EnqueueAgentEvent, tests},
};

async fn head(store: &SqliteStore) -> Option<(String, bool)> {
	let AgentStoreSnapshot::Complete { mut pending_questions, .. } =
		store.read_agent_snapshot(20, 100).await.unwrap()
	else {
		panic!("small test snapshot")
	};

	pending_questions.remove("agent")
}

#[tokio::test]
async fn only_failed_or_interrupted_turns_expire_questions_without_an_answer() {
	for status in ["completed", "interrupted", "failed"] {
		let directory = tempfile::tempdir().unwrap();
		let store = SqliteStore::open_test(&directory.path().join("questions.sqlite3")).unwrap();

		store.create_agent_work_item(tests::item("agent", None)).await.unwrap();
		store.bind_agent_thread("agent".into(), "thread".into()).await.unwrap();
		store.begin_agent_dispatch("agent".into()).await.unwrap();
		store.acknowledge_agent_dispatch("agent".into(), "turn".into()).await.unwrap();

		queue_questions(&store).await;

		assert_eq!(head(&store).await, Some(("q1".into(), true)));
		assert!(store.expired_agent_async_question_ids("agent".into()).await.unwrap().is_empty());

		store.complete_agent_turn_with_event("agent".into(), "turn".into(), EnqueueAgentEvent {
            source_event_id: "turn-end".into(), work_item_id: "agent".into(), event_kind: "agent_turn_completed".into(),
            payload: serde_json::json!({"terminal":{"threadId":"thread","turn":{"id":"turn","status":status}}}).to_string(),
        }).await.unwrap();

		if status == "completed" {
			assert_eq!(head(&store).await, Some(("q1".into(), true)));
			assert!(
				store.expired_agent_async_question_ids("agent".into()).await.unwrap().is_empty()
			);

			store.resolve_agent_async_questions("thread".into(), vec!["q1".into()]).await.unwrap();

			assert_eq!(head(&store).await, Some(("q2".into(), true)));

			continue;
		}

		assert_eq!(
			store
				.read_agent_async_questions("agent".into())
				.await
				.unwrap()
				.iter()
				.map(|q| q.question_id.as_str())
				.collect::<Vec<_>>(),
			["later"]
		);
		assert_eq!(
			store.expired_agent_async_question_ids("agent".into()).await.unwrap(),
			["q1", "q2"]
		);
		assert_eq!(head(&store).await, Some(("later".into(), true)));

		let questions =
			store.read_agent_collaboration_questions(vec!["agent".into()]).await.unwrap();

		assert_eq!(
			questions
				.into_iter()
				.filter(|q| q.pending)
				.map(|q| q.question.question_id)
				.collect::<Vec<_>>(),
			["later"]
		);

		// Closing the conversation retires every action, but preserves the
		// questions as evidence in the message history.
		store.set_agent_work_status("agent".into(), AgentWorkStatus::Resolved, None).await.unwrap();

		assert!(head(&store).await.is_none());
		assert!(store.read_agent_async_questions("agent".into()).await.unwrap().is_empty());

		let messages =
			store.read_agent_collaboration_questions(vec!["agent".into()]).await.unwrap();

		assert!(messages.iter().any(|m| m.question.question_id == "later"));
		assert!(messages.iter().all(|m| !m.pending));

		store.set_agent_work_status("agent".into(), AgentWorkStatus::Open, None).await.unwrap();
		store.resolve_agent_async_questions("thread".into(), vec!["q1".into()]).await.unwrap();

		assert_eq!(head(&store).await, Some(("later".into(), true)));

		store
			.skip_agent_async_questions("agent".into(), "thread".into(), vec!["later".into()])
			.await
			.unwrap();

		assert!(head(&store).await.is_none());
		assert_eq!(store.expired_agent_async_question_ids("agent".into()).await.unwrap(), ["q2"]);

		store.create_agent_work_item(tests::item("other", None)).await.unwrap();
		store.bind_agent_thread("other".into(), "other-thread".into()).await.unwrap();

		assert!(store.expired_agent_async_question_ids("other".into()).await.unwrap().is_empty());
	}
}

async fn queue_questions(store: &SqliteStore) {
	for (turn, id, live) in [
		("turn", "q1", true),
		("turn", "q2", true),
		("turn", "replay", false),
		("next", "later", true),
	] {
		let questions = vec![(
			id.into(),
			serde_json::json!({"id":id,"title":"Question","options":[]}).to_string(),
		)];

		if live {
			store
				.record_live_agent_async_questions(
					"thread".into(),
					turn.into(),
					id.into(),
					questions,
				)
				.await
				.unwrap();
		} else {
			store
				.record_agent_async_questions("thread".into(), turn.into(), id.into(), questions)
				.await
				.unwrap();
		}
	}
}
