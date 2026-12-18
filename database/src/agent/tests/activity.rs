use std::collections::BTreeSet;

use rusqlite::Connection;
use serde_json::Value;
use tempfile::TempDir;

use crate::{
	AgentAutomationOutcome, AgentScheduledFollowupKind, SqliteStore,
	agent::{AgentDispatchState, AgentWorkStatus, EnqueueAgentEvent, tests},
};

async fn scheduled_followup_store() -> (TempDir, SqliteStore) {
	let directory = tempfile::tempdir().unwrap();
	let path = directory.path().join("followup.sqlite3");
	let store = SqliteStore::open_test(&path).unwrap();

	store.create_agent_work_item(tests::item("agent", None)).await.unwrap();
	store.create_agent_work_item(tests::item("child", Some("agent"))).await.unwrap();
	store.create_agent_work_item(tests::item("foreign", None)).await.unwrap();
	store.bind_agent_thread("agent".into(), "thread".into()).await.unwrap();

	store.with_connection(|connection| {
		for (kind, origin, delivery, turn, resolved) in [
			("followup_due", "agent", "agent", "own", true),
			("followup_due", "child", "agent", "routed", false),
			("followup_due", "agent", "agent", "older", false),
			("followup_due", "agent", "agent", "off-page", false),
			("followup_due", "foreign", "foreign", "foreign", false),
			("followup_due", "agent", "agent", "with-user", false),
			("user_message", "agent", "agent", "with-user", true),
			("followup_due", "agent", "agent", "with-answer", false),
			("async_question_answer", "agent", "agent", "with-answer", true),
			("followup_due", "agent", "agent", "retry", false),
			("automation_result", "agent", "agent", "different-automation", false),
		] {
			let task = if matches!(turn, "routed" | "older") { "task-own".into() } else { format!("task-{turn}") };
			let due = if turn == "older" { 2 } else { 1 };
			let (source, payload) = if kind == "followup_due" {
				(
					serde_json::json!(["agent_wake_due", origin, task, due]).to_string(),
					serde_json::json!({"wakeId":task,"dueAtMicros":due,"instruction":"Check progress"}).to_string(),
				)
			} else {
				(format!("{kind}:{turn}"), "{}".to_owned())
			};

			connection.execute(
				"INSERT INTO agent_inbox_events(
					source_event_id, work_item_id, event_kind, payload, created_at_micros,
					disposition, disposition_note, disposed_at_micros, delivery_work_item_id, delivered_turn_id
				) VALUES(?1,?2,?3,?4,1,?5,?6,?7,?8,?9)",
				rusqlite::params![
					source, origin, kind, payload, resolved.then_some("resolved"),
					resolved.then_some("Handled"), resolved.then_some(2), delivery, turn
				],
			).map_err(crate::error::sqlite_error)?;
		}
		for (source, payload, turn) in [
			(r#"["assistant_wake_due","agent","task-own",1]"#, r#"{"wakeId":"task-own","dueAtMicros":1,"instruction":"Inspect the result"}"#, "own"),
			(r#"["followup_due","agent",3]"#, r#"{"dueAtMicros":3}"#, "work-wait"),
			(r#"["work_assigned","assigned-work"]"#, r#"{"instruction":"Act now"}"#, "assignment"),
			("[", "{", "malformed"),
			(r#"["agent_wake_due","agent","task",4]"#, r#"{"wakeId":"task","dueAtMicros":5}"#, "wrong-due"),
		] {
			connection.execute(
				"INSERT INTO agent_inbox_events(source_event_id,work_item_id,event_kind,payload,created_at_micros,delivery_work_item_id,delivered_turn_id)
				VALUES(?1,'agent','followup_due',?2,1,'agent',?3)",
				rusqlite::params![source,payload,turn],
			).map_err(crate::error::sqlite_error)?;
		}

		connection.execute(
			"INSERT INTO agent_capacity_retries(event_id,work_item_id,failed_turn_id,attempt,due_at_micros,state,retry_turn_id)
			 VALUES((SELECT id FROM agent_inbox_events WHERE event_kind='followup_due' AND delivered_turn_id='retry'),
				'agent','failed',1,1,'submitted','retry')",
			[],
		).map_err(crate::error::sqlite_error)?;

		for (thread, turn, status) in [
			("retired", "older", "failed"),
			("thread", "own", "completed"),
			("thread", "routed", "interrupted"),
			("thread", "with-user", "completed"),
			("thread", "with-answer", "completed"),
			("thread", "retry", "completed"),
			("thread", "off-page", "completed"),
		] {
			connection.execute(
				"INSERT INTO agent_inbox_events(source_event_id,work_item_id,event_kind,payload,created_at_micros)
				 VALUES(json_array('turn/completed',?1,?2),'agent','agent_turn_completed',
				 json_object('terminal',json_object('threadId',?1,'turn',json_object('id',?2,'status',?3))),1)",
				rusqlite::params![thread, turn, status],
			).map_err(crate::error::sqlite_error)?;
		}

		connection.execute(
			"INSERT INTO agent_inbox_events(source_event_id,work_item_id,event_kind,payload,created_at_micros)
			 VALUES
				(json_array('turn_execution','agent','thread','work-wait'),'agent','turn_execution',
				 json_object('threadId','thread','turnId','work-wait'),1),
				(json_array('turn_execution','agent','other','off-page'),'agent','turn_execution',
				 json_object('threadId','other','turnId','off-page'),1),
				(json_array('agent_wake_due','agent','task-own',1) || ':advance','agent','agent_internal_wake',
				 json_object('id','task-own','value',json_object('id','task-own','interval_seconds',86400)),2),
				('cancelled-duty','agent','agent_internal_wake',json_object('id','task-own','value',NULL),3)",
			[],
		).map_err(crate::error::sqlite_error)?;

		Ok(())
	}).unwrap();

	(directory, store)
}

#[tokio::test]
async fn scheduled_followup_sources_use_exact_deliveries_and_native_turns() {
	let (_directory, store) = scheduled_followup_store().await;
	let requested: BTreeSet<_> = [
		"own",
		"routed",
		"foreign",
		"with-user",
		"with-answer",
		"retry",
		"different-automation",
		"work-wait",
		"assignment",
		"malformed",
		"wrong-due",
	]
	.into_iter()
	.map(str::to_owned)
	.collect();

	assert_eq!(
		store
			.read_agent_scheduled_followup_turns("agent".into(), "thread".into(), requested)
			.await
			.unwrap(),
		["own".into(), "routed".into(), "work-wait".into()].into(),
	);
	assert_eq!(
		store
			.read_agent_scheduled_followup_turns(
				"agent".into(),
				"retired".into(),
				["older".into(), "own".into()].into()
			)
			.await
			.unwrap(),
		["older".into()].into(),
	);
	assert!(
		store
			.read_agent_scheduled_followup_turns(
				"agent".into(),
				"other".into(),
				["own".into()].into()
			)
			.await
			.unwrap()
			.is_empty()
	);
}

#[tokio::test]
async fn followup_occurrences_keep_the_original_schedule_and_thread() {
	let (_directory, store) = scheduled_followup_store().await;
	let first = store
		.read_agent_scheduled_followup_occurrences(
			"agent".into(),
			"thread".into(),
			"own".into(),
			None,
			1,
		)
		.await
		.unwrap()
		.pop()
		.unwrap();

	assert_eq!(first.task_id.as_deref(), Some("task-own"));
	assert_eq!(first.owner_id, "agent");
	assert_eq!(first.kind, AgentScheduledFollowupKind::Agent);
	assert_eq!(first.due_at_micros, 1);
	assert_eq!(first.interval_seconds, Some(86_400));
	assert_eq!(first.instruction.as_deref(), Some("Check progress"));

	let next = store
		.read_agent_scheduled_followup_occurrences(
			"agent".into(),
			"thread".into(),
			"own".into(),
			Some(first.occurrence_id),
			2,
		)
		.await
		.unwrap();

	assert_eq!(next.len(), 1);
	assert_eq!(next[0].task_id.as_deref(), Some("task-own"));
	assert_eq!(next[0].owner_id, "agent");
	assert_eq!(next[0].kind, AgentScheduledFollowupKind::Assistant);
	assert!(next[0].interval_seconds.is_none());
	assert!(next[0].occurrence_id > first.occurrence_id);

	let routed = store
		.read_agent_scheduled_followup_occurrences(
			"agent".into(),
			"thread".into(),
			"routed".into(),
			None,
			1,
		)
		.await
		.unwrap()
		.pop()
		.unwrap();

	assert_eq!(routed.task_id.as_deref(), Some("task-own"));
	assert_eq!(routed.owner_id, "child");
	assert_eq!(routed.kind, AgentScheduledFollowupKind::Agent);

	let timed_check = store
		.read_agent_scheduled_followup_occurrences(
			"agent".into(),
			"thread".into(),
			"work-wait".into(),
			None,
			1,
		)
		.await
		.unwrap()
		.pop()
		.unwrap();

	assert_eq!(timed_check.due_at_micros, 3);
	assert_eq!(timed_check.owner_id, "agent");
	assert_eq!(timed_check.kind, AgentScheduledFollowupKind::WorkCheck);
	assert!(timed_check.task_id.is_none() && timed_check.instruction.is_none());

	let wrong_thread = store
		.read_agent_scheduled_followup_occurrences(
			"agent".into(),
			"thread".into(),
			"older".into(),
			None,
			1,
		)
		.await
		.unwrap();

	assert!(
		wrong_thread.is_empty(),
		"a current work binding cannot disclose an earlier thread's turn"
	);
}

#[tokio::test]
async fn automation_history_pages_by_occurrence_and_schedule_owner() {
	let (_directory, store) = scheduled_followup_store().await;
	let mut history = store.read_agent_automation_history(None, 2).await.unwrap();

	assert_eq!(history.len(), 2);

	let before = history.last().unwrap().occurrence.occurrence_id;

	history.extend(store.read_agent_automation_history(Some(before), 10).await.unwrap());

	assert!(
		history
			.windows(2)
			.all(|pair| { pair[0].occurrence.occurrence_id > pair[1].occurrence.occurrence_id })
	);
	assert_eq!(
		history
			.iter()
			.map(|r| (r.turn_id.as_str(), r.thread_id.as_str(), r.status))
			.collect::<Vec<_>>(),
		[
			("work-wait", "thread", AgentAutomationOutcome::Delivered),
			("own", "thread", AgentAutomationOutcome::Completed),
			("older", "retired", AgentAutomationOutcome::Failed),
			("routed", "thread", AgentAutomationOutcome::Interrupted),
			("own", "thread", AgentAutomationOutcome::Completed),
		]
	);
	assert_eq!(history[3].occurrence.owner_id, "child");
	assert_eq!(history[4].occurrence.interval_seconds, Some(86_400));
	assert!(store.read_agent_automation_history(Some(0), 10).await.is_err());

	let first = store
		.read_agent_automation_schedule_history(
			AgentScheduledFollowupKind::Agent,
			"agent".into(),
			Some("task-own".into()),
			None,
			1,
		)
		.await
		.unwrap()
		.pop()
		.unwrap();

	assert_eq!((first.turn_id.as_str(), first.thread_id.as_str()), ("older", "retired"));

	let older = store
		.read_agent_automation_schedule_history(
			AgentScheduledFollowupKind::Agent,
			"agent".into(),
			Some("task-own".into()),
			Some(first.occurrence.occurrence_id),
			2,
		)
		.await
		.unwrap();

	assert_eq!(older.len(), 1);
	assert_eq!(older[0].turn_id, "own");

	let original_owner = store
		.read_agent_automation_schedule_history(
			AgentScheduledFollowupKind::Agent,
			"child".into(),
			Some("task-own".into()),
			None,
			2,
		)
		.await
		.unwrap();

	assert_eq!(original_owner.len(), 1);
	assert_eq!(original_owner[0].turn_id, "routed");
	assert_eq!(original_owner[0].work_id, "agent");

	let work_check = store
		.read_agent_automation_schedule_history(
			AgentScheduledFollowupKind::WorkCheck,
			"agent".into(),
			None,
			None,
			2,
		)
		.await
		.unwrap();

	assert_eq!(work_check.len(), 1);
	assert_eq!(work_check[0].turn_id, "work-wait");
}

#[tokio::test]
async fn activity_is_idempotent_turn_bound_and_never_wakes_work() {
	let directory = tempfile::tempdir().unwrap();
	let path = directory.path().join("activity.sqlite3");
	let store = SqliteStore::open_test(&path).unwrap();

	store.create_agent_work_item(tests::item("agent", None)).await.unwrap();
	store.bind_agent_thread("agent".into(), "thread".into()).await.unwrap();
	store.begin_agent_dispatch("agent".into()).await.unwrap();
	store.acknowledge_agent_dispatch("agent".into(), "turn".into()).await.unwrap();

	let payload = serde_json::json!({"turn_id":"turn","item_id":"item"}).to_string();

	for thread in ["other", "thread"] {
		for _ in 0..2 {
			store
				.record_agent_activity(
					thread.into(),
					"turn".into(),
					"item".into(),
					false,
					payload.clone(),
				)
				.await
				.unwrap();
		}
	}

	let (events, _) = store.read_agent_transcript("agent".into(), None, 32).await.unwrap();

	assert_eq!(events.len(), 1);
	assert_eq!(events[0].event_kind, "activity_started");
	assert_eq!(
		store
			.read_agent_activity_observations("agent".into(), "thread".into(), vec!["turn".into()])
			.await
			.unwrap()
			.len(),
		1
	);
	assert!(store.list_agent_wake_events("agent".into(), 32).await.unwrap().is_empty());

	store
		.record_agent_activity(
			"thread".into(),
			"stale".into(),
			"other".into(),
			true,
			payload.clone(),
		)
		.await
		.unwrap();
	store
		.record_agent_activity("thread".into(), "turn".into(), "item".into(), true, payload)
		.await
		.unwrap();

	drop(store);

	let store = SqliteStore::open_test(&path).unwrap();
	let (events, _) = store.read_agent_transcript("agent".into(), None, 32).await.unwrap();

	assert_eq!(events.len(), 1);
	assert_eq!(events[0].event_kind, "activity_completed");

	let observations = store
		.read_agent_activity_observations("agent".into(), "thread".into(), vec!["turn".into()])
		.await
		.unwrap();

	assert!(observations.is_empty(), "completed observations belong to native history");
	assert!(
		store
			.read_agent_activity_observations("agent".into(), "other".into(), vec!["turn".into()])
			.await
			.unwrap()
			.is_empty()
	);
	assert!(
		store
			.read_agent_activity_observations("agent".into(), "thread".into(), vec!["stale".into()])
			.await
			.unwrap()
			.is_empty()
	);

	let work = store.get_agent_work_item("agent".into()).await.unwrap();

	assert_eq!(work.dispatch_state, AgentDispatchState::Running);
	assert_eq!(work.status, AgentWorkStatus::Open);
}

#[tokio::test]
async fn failed_mcp_durations_survive_reopen_and_repair_legacy_reads() {
	let directory = tempfile::tempdir().unwrap();
	let path = directory.path().join("activity.sqlite3");
	let store = SqliteStore::open_test(&path).unwrap();

	store.create_agent_work_item(tests::item("agent", None)).await.unwrap();
	store.bind_agent_thread("agent".into(), "thread".into()).await.unwrap();
	store.begin_agent_dispatch("agent".into()).await.unwrap();
	store.acknowledge_agent_dispatch("agent".into(), "turn".into()).await.unwrap();

	for (item, measured, expected) in [("firecrawl", 0, 3_012), ("github", 620, 620)] {
		for completed in [false, true] {
			let value = serde_json::json!({
				"kind":"mcpToolCall", "status": if completed { "failed" } else { "running" },
				"turn_id":"turn", "item_id":item, "duration_ms":completed.then_some(measured),
				"native_timestamp_ms":if completed { 4_012 } else { 1_000 }
			});

			store
				.record_agent_activity(
					"thread".into(),
					"turn".into(),
					item.into(),
					completed,
					value.to_string(),
				)
				.await
				.unwrap();
		}

		let durations = store
			.read_agent_activity_durations(
				"agent".into(),
				"thread".into(),
				vec![("turn".into(), item.into())],
			)
			.await
			.unwrap();

		assert_eq!(durations, vec![("turn".into(), item.into(), expected)]);
	}

	drop(store);

	// Recreate an immutable receipt written by a previous version.
	let legacy = Connection::open(&path).unwrap();
	let source =
		serde_json::json!(["activity", "agent", "turn", "legacy", "completed"]).to_string();

	for (stage, duration) in [("started", None), ("completed", Some(0))] {
		let old = serde_json::json!(["activity", "agent", "turn", "firecrawl", stage]).to_string();
		let new = serde_json::json!(["activity", "agent", "turn", "legacy", stage]).to_string();

		assert_eq!(legacy.execute(
			"INSERT INTO agent_inbox_events(source_event_id,work_item_id,event_kind,payload,created_at_micros,disposition,disposition_note,disposed_at_micros,delivery_work_item_id,delivered_turn_id)
			 SELECT ?2,work_item_id,event_kind,json_set(payload,'$.item_id','legacy','$.duration_ms',?3),created_at_micros,disposition,disposition_note,disposed_at_micros,delivery_work_item_id,delivered_turn_id
			 FROM agent_inbox_events WHERE source_event_id=?1",rusqlite::params![old,new,duration]).unwrap(),1);
	}

	let store = SqliteStore::open_test(&path).unwrap();
	let (events, _) = store.read_agent_transcript("agent".into(), None, 32).await.unwrap();
	let done = events.iter().find(|event| event.source_event_id == source).unwrap();

	assert_eq!(serde_json::from_str::<Value>(&done.payload).unwrap()["duration_ms"], 3_012);

	let items = vec![("turn".into(), "legacy".into()), ("other-turn".into(), "legacy".into())];

	assert!(
		store
			.read_agent_activity_durations("agent".into(), "other-thread".into(), items.clone())
			.await
			.unwrap()
			.is_empty()
	);
	assert_eq!(
		store.read_agent_activity_durations("agent".into(), "thread".into(), items).await.unwrap(),
		vec![("turn".into(), "legacy".into(), 3_012)]
	);

	let raw: i64 = legacy
		.query_row(
			"SELECT json_extract(payload,'$.duration_ms') FROM agent_inbox_events WHERE source_event_id=?1",
			[source],
			|row| row.get(0),
		)
		.unwrap();

	assert_eq!(raw, 0);
}

#[tokio::test]
async fn checklist_observations_keep_latest_aba_and_survive_restart_without_wake() {
	let directory = tempfile::tempdir().unwrap();
	let path = directory.path().join("checklist.sqlite3");
	let store = SqliteStore::open_test(&path).unwrap();

	store.create_agent_work_item(tests::item("agent", None)).await.unwrap();
	store.bind_agent_thread("agent".into(), "thread".into()).await.unwrap();
	store.begin_agent_dispatch("agent".into()).await.unwrap();
	store.acknowledge_agent_dispatch("agent".into(), "turn".into()).await.unwrap();
	store
		.record_agent_checklist("other".into(), "turn".into(), "Wrong".into(), None)
		.await
		.unwrap();
	store
		.record_agent_checklist("thread".into(), "wrong".into(), "Wrong".into(), None)
		.await
		.unwrap();

	for text in ["A", "A", "B", "A"] {
		store
			.record_agent_checklist("thread".into(), "turn".into(), text.into(), None)
			.await
			.unwrap();
	}

	let (entries, _) = store.read_agent_transcript("agent".into(), None, 32).await.unwrap();

	assert_eq!(entries.len(), 1);

	let latest_id = entries[0].id;

	assert_eq!(serde_json::from_str::<Value>(&entries[0].payload).unwrap()["text"], "A");
	assert!(
		store
			.read_agent_transcript("agent".into(), Some(latest_id), 32)
			.await
			.unwrap()
			.0
			.is_empty()
	);
	assert!(store.list_agent_wake_events("agent".into(), 32).await.unwrap().is_empty());

	drop(store);

	let store = SqliteStore::open_test(&path).unwrap();
	let (saved, _) = store.read_agent_transcript("agent".into(), None, 32).await.unwrap();

	assert_eq!(saved[0].id, latest_id);

	for index in 0..125 {
		store
			.record_agent_checklist("thread".into(), "turn".into(), index.to_string(), None)
			.await
			.unwrap();
	}

	store.record_agent_checklist("thread".into(), "turn".into(), "124".into(), None).await.unwrap();

	let (unchanged, _) = store.read_agent_transcript("agent".into(), None, 32).await.unwrap();

	assert_eq!(serde_json::from_str::<Value>(&unchanged[0].payload).unwrap()["text"], "124");

	for index in 0..140 {
		store
			.record_agent_checklist("thread".into(), "turn".into(), index.to_string(), None)
			.await
			.unwrap();
	}

	let (saved, _) = store.read_agent_transcript("agent".into(), None, 32).await.unwrap();

	assert_eq!(saved.len(), 1);
	assert!(saved[0].payload.contains("limit reached"));
	assert!(store.list_agent_wake_events("agent".into(), 32).await.unwrap().is_empty());
}

#[tokio::test]
async fn delayed_activity_keeps_terminal_turn_without_changing_current_dispatch() {
	for kind in ["mcpToolCall", "commandExecution"] {
		check_delayed_activity(kind).await;
	}
}

async fn check_delayed_activity(kind: &str) {
	let directory = tempfile::tempdir().unwrap();
	let path = directory.path().join("late-activity.sqlite3");
	let store = SqliteStore::open_test(&path).unwrap();

	store.create_agent_work_item(tests::item("agent", None)).await.unwrap();
	store.bind_agent_thread("agent".into(), "thread".into()).await.unwrap();
	store.begin_agent_dispatch("agent".into()).await.unwrap();
	store.acknowledge_agent_dispatch("agent".into(), "old".into()).await.unwrap();
	store.complete_agent_turn_with_event("agent".into(),"old".into(), EnqueueAgentEvent {
        source_event_id: serde_json::json!(["turn/completed","thread","old"]).to_string(),
        work_item_id:"agent".into(), event_kind:"agent_turn_completed".into(),
        payload:serde_json::json!({"terminal":{"threadId":"thread","turn":{"id":"old","status":"interrupted"}}}).to_string(),
    }).await.unwrap();
	store.begin_agent_dispatch("agent".into()).await.unwrap();
	store.acknowledge_agent_dispatch("agent".into(), "current".into()).await.unwrap();

	let wakes = store.list_agent_wake_events("agent".into(), 32).await.unwrap().len();

	for (thread, turn, payload_turn) in [
		("other", "old", "old"),
		("thread", "unknown", "unknown"),
		("thread", "old", "wrong"),
		("thread", "old", "old"),
		("thread", "old", "old"),
	] {
		for completed in [false, true] {
			store
				.record_agent_activity(
					thread.into(),
					turn.into(),
					"item".into(),
					completed,
					serde_json::json!({"kind":kind,"turn_id":payload_turn,"item_id":"item",
                    "status":if completed {"failed"} else {"running"},
                    "label":"Tool attempt","detail":"Exit code -1","duration_ms":0})
					.to_string(),
				)
				.await
				.unwrap();
		}
	}

	drop(store);

	let store = SqliteStore::open_test(&path).unwrap();
	let (events, _) = store.read_agent_transcript("agent".into(), None, 32).await.unwrap();
	let activity =
		events.iter().filter(|event| event.event_kind == "activity_completed").collect::<Vec<_>>();

	assert_eq!(activity.len(), 1, "{kind}");
	assert_eq!(activity[0].delivered_turn_id.as_deref(), Some("old"));

	let payload: Value = serde_json::from_str(&activity[0].payload).unwrap();

	assert_eq!(payload["status"], "failed");
	assert_eq!(payload["detail"], "Exit code -1");
	assert_eq!(payload["duration_ms"].as_u64(), (kind != "mcpToolCall").then_some(0));

	let work = store.get_agent_work_item("agent".into()).await.unwrap();

	assert_eq!(work.active_turn_id.as_deref(), Some("current"));
	assert_eq!(work.dispatch_state, AgentDispatchState::Running);
	assert_eq!(store.list_agent_wake_events("agent".into(), 32).await.unwrap().len(), wakes);
}
