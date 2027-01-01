use crate::works::tests::{self, Material, SqliteStore, Value, WorkCommand, WorkState};
use decodex_core::agent_schedule::AgentWake;

const MINUTE: i64 = 60_000_000;

fn check(due: i64) -> AgentWake {
	AgentWake {
		id: "attendance".into(),
		instruction: "Update the forecast when attendance changes".into(),
		review_criteria: None,
		watch_thread_ids: Vec::new(),
		watch_work_id: Some("event".into()),
		authority_event_id: 0,
		due_at_micros: Some(due),
		interval_seconds: Some(60),
	}
}

async fn observe(store: &SqliteStore, id: &str, name: &str) {
	tests::apply(
		store,
		"sage",
		id,
		WorkCommand::AddMaterial {
			material: Material {
				id: id.into(),
				work_id: name.into(),
				title: "Attendance".into(),
				reference: format!("https://example.org/count/{id}"),
				sha256: None,
			},
		},
	)
	.await;
}

async fn pending(store: &SqliteStore) -> Vec<i64> {
	store
		.list_agent_wake_events("sage".into(), 20)
		.await
		.unwrap()
		.into_iter()
		.filter(|e| {
			e.event_kind == "followup_due"
				&& e.delivered_turn_id.is_none()
				&& serde_json::from_str::<Value>(&e.payload).unwrap()["watchWorkId"] == "event"
		})
		.map(|e| e.id)
		.collect()
}

async fn setup(store: &SqliteStore) -> i64 {
	tests::agents(store).await;

	for name in ["event", "other"] {
		tests::apply(store, "sage", name, WorkCommand::Create { work: tests::work(name, "sage") })
			.await;
	}

	let due = crate::unix_micros().unwrap() + MINUTE;

	store.schedule_agent_wake("sage".into(), "save".into(), check(due)).await.unwrap();

	due
}

#[tokio::test]
async fn change_checks_compare_the_saved_baseline_and_combine_only_queued_inputs() {
	let (dir, store) = tests::persistent_store();
	let due = setup(&store).await;

	observe(&store, "irrelevant", "other").await;

	store.enqueue_scheduled_agent_wakes(due).await.unwrap();

	assert!(pending(&store).await.is_empty());

	observe(&store, "one", "event").await;
	drop(store);

	let store = SqliteStore::open_test(&dir.path().join("work.db")).unwrap();

	// Replay of the original request must not replace an old baseline with today's data.
	store.schedule_agent_wake("sage".into(), "save".into(), check(due)).await.unwrap();
	store.enqueue_scheduled_agent_wakes(due + MINUTE).await.unwrap();

	let first = pending(&store).await;

	assert_eq!(first.len(), 1);

	observe(&store, "two", "event").await;
	observe(&store, "three", "event").await;

	store.enqueue_scheduled_agent_wakes(due + 2 * MINUTE).await.unwrap();

	assert_eq!(pending(&store).await, first);

	store.begin_agent_dispatch_with_events("sage".into(), first.clone()).await.unwrap();
	store.enqueue_scheduled_agent_wakes(due + 3 * MINUTE).await.unwrap();

	assert!(pending(&store).await.is_empty());

	observe(&store, "four", "event").await;

	store.enqueue_scheduled_agent_wakes(due + 4 * MINUTE).await.unwrap();

	let later = pending(&store).await;

	assert_eq!(later.len(), 1);
	assert_ne!(later, first);

	store.cancel_agent_wake("sage".into(), "stop".into(), "attendance".into()).await.unwrap();

	assert!(pending(&store).await.is_empty());
	assert_eq!(
		store.get_agent_inbox_event(first[0]).await.unwrap().delivered_turn_id.as_deref(),
		Some("")
	);
}

#[tokio::test]
async fn a_hold_blocks_selection_and_dispatch_and_work_cancellation_retires_the_check() {
	let (_dir, store) = tests::persistent_store();
	let due = setup(&store).await;
	let hold = |held| WorkCommand::SetHold {
		work_id: "event".into(),
		expected_requirements: "r1".into(),
		held,
	};

	observe(&store, "one", "event").await;

	tests::apply(&store, "sage", "pause", hold(true)).await;

	store.enqueue_scheduled_agent_wakes(due).await.unwrap();

	assert!(pending(&store).await.is_empty());

	tests::apply(&store, "sage", "resume", hold(false)).await;

	store.enqueue_scheduled_agent_wakes(due + MINUTE).await.unwrap();

	let inputs = pending(&store).await;

	assert_eq!(inputs.len(), 1);

	tests::apply(&store, "sage", "pause-again", hold(true)).await;

	assert!(pending(&store).await.is_empty());
	assert!(store.begin_agent_dispatch_with_events("sage".into(), inputs.clone()).await.is_err());

	tests::apply(&store, "sage", "release", hold(false)).await;

	assert_eq!(pending(&store).await, inputs);

	tests::apply(
		&store,
		"sage",
		"cancel",
		WorkCommand::SetState {
			work_id: "event".into(),
			expected_requirements: "r1".into(),
			state: WorkState::Cancelled,
			reason: Some("Event cancelled".into()),
			resume_condition: None,
		},
	)
	.await;

	assert!(pending(&store).await.is_empty());
	assert!(
		store
			.agents()
			.await
			.unwrap()
			.into_iter()
			.find(|a| a.id == "sage")
			.unwrap()
			.scheduled_wakes
			.is_empty()
	);
}

#[tokio::test]
async fn a_watch_requires_local_ownership_and_never_suppresses_an_external_check() {
	let (_dir, store) = tests::persistent_store();
	let due = setup(&store).await;

	assert!(store.schedule_agent_wake("iris".into(), "foreign".into(), check(due)).await.is_err());

	let mut once = check(due);

	once.interval_seconds = None;

	assert!(store.schedule_agent_wake("sage".into(), "once".into(), once).await.is_err());

	let mut regular = check(due);

	regular.id = "filing".into();
	regular.instruction = "Check the external filing site".into();
	regular.watch_work_id = None;

	assert!(serde_json::to_value(&regular).unwrap().get("watch_work_id").is_none());

	store.schedule_agent_wake("sage".into(), "external".into(), regular).await.unwrap();
	store.enqueue_scheduled_agent_wakes(due).await.unwrap();

	let events = store.list_agent_wake_events("sage".into(), 10).await.unwrap();

	assert_eq!(events.len(), 1);
	assert!(events[0].payload.contains("filing"));
}

#[tokio::test]
async fn a_replaced_watch_drops_queued_authority_but_survives_an_old_cancel_retry() {
	let (_dir, store) = tests::persistent_store();
	let due = setup(&store).await;

	observe(&store, "one", "event").await;

	store.enqueue_scheduled_agent_wakes(due).await.unwrap();

	assert_eq!(pending(&store).await.len(), 1);

	let cancel = || store.cancel_agent_wake("sage".into(), "stop".into(), "attendance".into());

	cancel().await.unwrap();

	store.schedule_agent_wake("sage".into(), "resume".into(), check(due + MINUTE)).await.unwrap();

	observe(&store, "two", "event").await;

	store.enqueue_scheduled_agent_wakes(due + MINUTE).await.unwrap();

	cancel().await.unwrap();

	assert_eq!(pending(&store).await.len(), 1);

	let mut replacement = check(due + 2 * MINUTE);

	replacement.watch_work_id = Some("other".into());

	store.schedule_agent_wake("sage".into(), "replace".into(), replacement).await.unwrap();

	assert!(pending(&store).await.is_empty());
}

#[tokio::test]
async fn quiet_ticks_keep_one_cursor_without_discarding_the_schedule_or_delivery_history() {
	let (dir, store) = tests::persistent_store();
	let due = setup(&store).await;
	let count = || {
		store.run(|c| {
			Ok(c.query_row(
				"SELECT count(*) FROM agent_inbox_events WHERE work_item_id='sage'
				AND event_kind='agent_internal_wake'",
				[],
				|row| row.get::<_, i64>(0),
			)
			.unwrap())
		})
	};

	for minute in 0..100 {
		store.enqueue_scheduled_agent_wakes(due + minute * MINUTE).await.unwrap();
	}

	assert!(pending(&store).await.is_empty());
	assert_eq!(count().await.unwrap(), 2);

	observe(&store, "count", "event").await;

	store.enqueue_scheduled_agent_wakes(due + 100 * MINUTE - 1).await.unwrap();

	assert!(pending(&store).await.is_empty());

	store.enqueue_scheduled_agent_wakes(due + 100 * MINUTE).await.unwrap();

	let first = pending(&store).await;

	assert_eq!(first.len(), 1);
	assert_eq!(count().await.unwrap(), 2);

	for minute in 101..110 {
		store.enqueue_scheduled_agent_wakes(due + minute * MINUTE).await.unwrap();
	}

	assert_eq!(count().await.unwrap(), 3);

	drop(store);

	let store = SqliteStore::open_test(&dir.path().join("work.db")).unwrap();

	assert_eq!(pending(&store).await, first);

	let wakes =
		store.agents().await.unwrap().into_iter().find(|a| a.id == "sage").unwrap().scheduled_wakes;

	assert_eq!(wakes, [check(due + 110 * MINUTE)]);

	store.schedule_agent_wake("sage".into(), "save".into(), check(due)).await.unwrap();

	assert_eq!(pending(&store).await, first);
}
