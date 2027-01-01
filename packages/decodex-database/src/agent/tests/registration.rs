use crate::{
	AgentDispatchState, AgentWorkItem, AgentWorkStatus, DatabaseError, EnqueueAgentEvent,
	SqliteStore, StoreError, agent::tests,
};
use decodex_core::work::{
	AgentThreadCommand, ThreadInstructionWork,
	ThreadRegistration::{self, Assign, Promote},
	WorkCommand,
};

fn assign(agent: &str) -> ThreadRegistration {
	Assign { agent_id: agent.into() }
}

async fn change(
	store: &SqliteStore,
	relation: ThreadRegistration,
) -> Result<AgentWorkItem, StoreError> {
	store.register_native_thread("thread".into(), "Shared history".into(), relation).await
}

#[tokio::test]
async fn permanently_deleted_assistant_managed_threads_cannot_be_registered_again() {
	let dir = tempfile::tempdir().unwrap();
	let store = SqliteStore::open_test(&dir.path().join("registration.sqlite3")).unwrap();
	let mut assistant = tests::item("assistant", None);

	assistant.status = AgentWorkStatus::Wait;

	store.create_assistant(assistant).await.unwrap();

	let registered = change(&store, assign("assistant")).await.unwrap();

	assert!(store.assistant_settings(registered.id.clone()).await.unwrap().is_none());

	store.request_agent_thread_deletion(registered.id.clone(), "thread".into()).await.unwrap();

	assert!(change(&store, Promote {}).await.is_err());

	store.confirm_agent_thread_deletion("thread".into()).await.unwrap();

	assert!(store.managed_conversation_ids("assistant".into()).await.unwrap().is_empty());
	assert!(change(&store, Promote {}).await.is_err());
}

#[tokio::test]
async fn first_registration_saves_its_connection_configuration_in_the_same_transaction() {
	let dir = tempfile::tempdir().unwrap();
	let store = SqliteStore::open_test(&dir.path().join("registration.sqlite3")).unwrap();
	let apply = |settings: &str| {
		store.register_native_thread_with_settings(
			"first".into(),
			"First".into(),
			Promote {},
			Some(settings.to_owned()),
		)
	};

	assert!(apply("invalid").await.is_err());
	assert!(store.agent_work_item_for_thread("first".into()).await.unwrap().is_none());

	let work = apply(r#"{"model":"fixture"}"#).await.unwrap();

	assert_eq!(store.agent_connection_root().await.unwrap().unwrap().id, work.id);
	assert_eq!(
		store.read_agent_root_settings(&work.id).await.unwrap().as_deref(),
		Some(r#"{"model":"fixture"}"#)
	);
	assert_eq!(apply(r#"{"model":"fixture"}"#).await.unwrap(), work);
	assert!(apply(r#"{"model":"different"}"#).await.is_err());
}

#[tokio::test]
async fn superseded_scoped_instructions_stay_unsent_and_release_the_conversation() {
	for change_kind in ["revise", "cancel", "hold", "owner_changed"] {
		let dir = tempfile::tempdir().unwrap();
		let store = SqliteStore::open_test(&dir.path().join("instruction.sqlite3")).unwrap();

		for id in ["actor", "peer"] {
			store.create_agent_manager(tests::item(id, None)).await.unwrap();
			store.bind_agent_thread(id.into(), format!("native-{id}")).await.unwrap();
		}

		change(&store, assign("actor")).await.unwrap();

		store.begin_agent_dispatch("actor".into()).await.unwrap();
		store.acknowledge_agent_dispatch("actor".into(), "actor-turn".into()).await.unwrap();

		let requirements = |id| serde_json::json!({"id":id,"goal":"Check the result","criteria":"Record the outcome","source":"user"});
		let create:WorkCommand=serde_json::from_value(serde_json::json!({"operation":"create","work":{"id":"job","owner_agent_id":"actor","title":"Check","state":"open","user_hold":false,"requirements":requirements("r1")}})).unwrap();

		store.apply_work_command("actor".into(), "create".into(), create, true).await.unwrap();

		let send = |key: &str, scoped: bool| {
			store.apply_agent_thread_command(
				"actor".into(),
				"actor-turn".into(),
				key.into(),
				AgentThreadCommand::MessageThread {
					expected_revision: None,
					criteria: None,
					decision_quote: None,
					thread_id: "thread".into(),
					text: key.into(),
					work: scoped.then(|| ThreadInstructionWork {
						work_id: "job".into(),
						requirements_id: "r1".into(),
					}),
				},
			)
		};

		send("sent", true).await.unwrap();

		let sent = store.list_agent_wake_events("thread".into(), 2).await.unwrap().remove(0);

		store.begin_agent_dispatch_with_events("thread".into(), vec![sent.id]).await.unwrap();
		store.acknowledge_agent_dispatch("thread".into(), "already-sent".into()).await.unwrap();
		store.complete_agent_turn("thread".into(), "already-sent".into()).await.unwrap();

		let sent = store.get_agent_inbox_event(sent.id).await.unwrap();

		send("now-stale", true).await.unwrap();
		send("ordinary", false).await.unwrap();

		let batch = store.list_agent_wake_events("thread".into(), 10).await.unwrap();
		let (stale, ordinary) = (batch[0].id, batch[1].id);

		if change_kind == "owner_changed" {
			// Retained input can predate current validation. The claim itself must recheck the
			// owner.
			store
				.with_connection(|db| {
					db.execute("UPDATE works SET owner_agent_id='peer' WHERE id='job'", [])
						.unwrap();

					Ok(())
				})
				.unwrap();
		} else {
			let update = match change_kind {
				"revise" =>
					serde_json::json!({"operation":"revise","work_id":"job","expected_requirements":"r1","requirements":requirements("r2")}),
				"cancel" =>
					serde_json::json!({"operation":"set_state","work_id":"job","expected_requirements":"r1","state":"cancelled","reason":"Withdrawn"}),
				_ =>
					serde_json::json!({"operation":"set_hold","work_id":"job","expected_requirements":"r1","held":true}),
			};

			store
				.apply_work_command(
					"actor".into(),
					"change".into(),
					serde_json::from_value(update).unwrap(),
					true,
				)
				.await
				.unwrap();

			assert_eq!(
				store.list_agent_wake_events("thread".into(), 10).await.unwrap()[0].id,
				ordinary
			);
		}

		assert!(matches!(
			store.begin_agent_dispatch_with_events("thread".into(), vec![stale, ordinary]).await,
			Err(StoreError::AgentInstructionSuperseded)
		));

		let stale = store.get_agent_inbox_event(stale).await.unwrap();

		assert!(stale.disposition.is_some() && stale.delivered_turn_id.is_none());
		assert_eq!(store.get_agent_inbox_event(sent.id).await.unwrap(), sent);
		assert_eq!(store.list_agent_wake_events("thread".into(), 10).await.unwrap().len(), 1);

		store.begin_agent_dispatch_with_events("thread".into(), vec![ordinary]).await.unwrap();
		store.acknowledge_agent_dispatch("thread".into(), "ordinary-turn".into()).await.unwrap();
		store.complete_agent_turn("thread".into(), "ordinary-turn".into()).await.unwrap();
	}
}

#[tokio::test]
async fn only_the_assigned_manager_sees_a_request_flag_without_private_details() {
	let dir = tempfile::tempdir().unwrap();
	let store = SqliteStore::open_test(&dir.path().join("requests.sqlite3")).unwrap();

	for agent in ["editor", "other"] {
		store.create_agent_manager(tests::item(agent, None)).await.unwrap();
		store.bind_agent_thread(agent.into(), format!("primary-{agent}")).await.unwrap();
	}

	let target = change(&store, assign("editor")).await.unwrap();

	for kind in ["permission_pending", "user_input_pending", "server_request_pending"] {
		let request = store
			.enqueue_agent_event(EnqueueAgentEvent {
				source_event_id: kind.into(),
				work_item_id: target.id.clone(),
				event_kind: kind.into(),
				payload: serde_json::json!({"question":"Private approval details"}).to_string(),
			})
			.await
			.unwrap();
		let rows = store.managed_conversation_activity("editor".into()).await.unwrap();

		assert_eq!(rows.len(), 1);
		assert_eq!(rows[0]["requestPending"], true);
		assert!(!rows[0].to_string().contains("Private approval details"));
		assert!(store.managed_conversation_activity("other".into()).await.unwrap().is_empty());

		store.acknowledge_agent_request_event(request.id).await.unwrap();

		assert_eq!(
			store.managed_conversation_activity("editor".into()).await.unwrap()[0]["requestPending"],
			false
		);
	}
}

#[tokio::test]
async fn competing_adoptions_commit_one_permanent_owner() {
	let dir = tempfile::tempdir().unwrap();
	let path = dir.path().join("adoption.sqlite3");
	let store = SqliteStore::open_test(&path).unwrap();

	for agent in ["one", "two"] {
		store.create_agent_manager(tests::item(agent, None)).await.unwrap();
		store.bind_agent_thread(agent.into(), format!("primary-{agent}")).await.unwrap();
	}

	let (one, two) = tokio::join!(change(&store, assign("one")), change(&store, assign("two")));

	assert_ne!(one.is_ok(), two.is_ok());

	let owner = if one.is_ok() { "one" } else { "two" };
	let registered = one.or(two).unwrap();

	drop(store);

	let store = SqliteStore::open_test(&path).unwrap();

	assert_eq!(change(&store, assign(owner)).await.unwrap(), registered);
	assert!(change(&store, Promote {}).await.is_err());
	assert!(
		store
			.request_agent_thread_deletion(owner.into(), format!("primary-{owner}"))
			.await
			.is_err()
	);
	assert_eq!(store.managed_conversation_ids(owner.into()).await.unwrap(), ["thread"]);

	store.request_agent_thread_deletion("thread".into(), "thread".into()).await.unwrap();
	store.confirm_agent_thread_deletion("thread".into()).await.unwrap();
	store.request_agent_thread_deletion(owner.into(), format!("primary-{owner}")).await.unwrap();

	assert!(store.register_native_thread("new".into(), "New".into(), assign(owner)).await.is_err());
}

#[tokio::test]
async fn registration_protects_existing_bindings_and_refuses_busy_changes() {
	let dir = tempfile::tempdir().unwrap();
	let store = SqliteStore::open_test(&dir.path().join("bindings.sqlite3")).unwrap();

	store.create_agent_manager(tests::item("existing", None)).await.unwrap();
	store.bind_agent_thread("existing".into(), "primary".into()).await.unwrap();

	let existing = store
		.register_native_thread("primary".into(), "New title".into(), Promote {})
		.await
		.unwrap();

	assert_eq!(existing.id, "existing");
	assert_eq!(existing.title, "existing");
	assert!(
		store
			.register_native_thread("existing".into(), "Collision".into(), Promote {})
			.await
			.is_err()
	);
	assert!(change(&store, assign("missing")).await.is_err());
	assert!(store.get_agent_work_item("thread".into()).await.is_err());

	store.with_connection(|c| {
		c.execute("INSERT INTO agent_thread_revisions(work_id,old_thread_id,new_thread_id,created_at_micros) VALUES('existing','retired','primary',1)", []).unwrap();

		Ok(())
	}).unwrap();

	assert!(
		store
			.register_native_thread("retired".into(), "Old assistant".into(), Promote {})
			.await
			.is_err()
	);

	store.create_agent_manager(tests::item("other", None)).await.unwrap();

	change(&store, assign("other")).await.unwrap();

	let event = store
		.enqueue_agent_event(EnqueueAgentEvent {
			source_event_id: "user-input".into(),
			work_item_id: "thread".into(),
			event_kind: "user_message".into(),
			payload: r#"{"text":"Continue"}"#.into(),
		})
		.await
		.unwrap();

	assert!(matches!(
		change(&store, Promote {}).await,
		Err(StoreError::Database(DatabaseError::Conflict))
	));

	let claim =
		store.begin_agent_dispatch_with_events("thread".into(), vec![event.id]).await.unwrap();

	assert_eq!(claim.dispatch_state, AgentDispatchState::Dispatching);
	assert!(matches!(
		change(&store, assign("existing")).await,
		Err(StoreError::Database(DatabaseError::Conflict))
	));
	assert_eq!(change(&store, assign("other")).await.unwrap(), claim);
}
