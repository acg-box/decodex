//! Ordinary conversations keep one decision, one return and a bounded correction.
use std::collections::BTreeMap;

use serde_json::Value;

use crate::{
	AgentStoreSnapshot,
	assistant::tests::{self, AssistantCommand, AssistantWake, EnqueueAgentEvent, SqliteStore},
};
use decodex_core::work::{AgentThreadCommand, ReplyVerdict};

fn assess(receipt_id: i64, verdict: ReplyVerdict, reason: &str) -> AgentThreadCommand {
	AgentThreadCommand::ReviewReply { receipt_id, verdict, reason: reason.into() }
}

async fn deliver(store: &SqliteStore, chat: &str, turn: &str, events: Vec<i64>) {
	store.begin_agent_dispatch_with_events(chat.into(), events).await.unwrap();
	store.acknowledge_agent_dispatch(chat.into(), turn.into()).await.unwrap();
}

async fn public_answer(store: &SqliteStore, chat: &str, turn: &str, answer: &str) {
	store.complete_agent_turn_with_event(chat.into(),turn.into(),EnqueueAgentEvent{
		work_item_id:chat.into(),source_event_id:format!("finished-{chat}-{turn}"),event_kind:"agent_turn_completed".into(),
		payload:serde_json::json!({"terminal":{"threadId":chat,"turn":{"id":turn,"status":"completed"}},
			"threadReadback":{"threadId":chat,"turnId":turn,"exactTurnReadback":true,
			"assistantMessages":[{"type":"agentMessage","id":"answer","phase":"final_answer","text":answer}]}
		}).to_string()
	}).await.unwrap();
}

async fn pending(store: &SqliteStore, chat: &str, kind: &str) -> Vec<i64> {
	store
		.list_agent_wake_events(chat.into(), 100)
		.await
		.unwrap()
		.into_iter()
		.filter(|e| e.event_kind == kind && e.delivered_turn_id.is_none())
		.map(|e| e.id)
		.collect()
}

async fn commission(store: &SqliteStore) {
	tests::seed_chats(store).await;

	for id in ["north", "south", "press"] {
		public_answer(store, id, "draft", "When do doors open?").await;
	}

	let mut shared = tests::message("assistant", "shared");

	shared.payload =
		serde_json::json!({"source":"user","text":"Both at 16:00. The press office has another budget."})
			.to_string();

	let request = store.enqueue_agent_event(shared).await.unwrap();

	deliver(store, "assistant", "decide", vec![request.id]).await;

	let mut chats = store.assistant_chats("assistant".into(), "decide".into(), None).await.unwrap();

	for id in ["north", "south"] {
		let chat = chats.remove(id).unwrap();
		let revision = chat.revision.unwrap();
		let fabricated = AgentThreadCommand::MessageThread {
			thread_id: id.into(),
			expected_revision: Some(revision.clone()),
			decision_quote: Some("Both at 17:00.".into()),
			criteria: None,
			text: "Draft the invitation.".into(),
			work: None,
		};

		assert!(
			store
				.apply_agent_thread_command(
					"assistant".into(),
					"decide".into(),
					format!("bad-{id}"),
					fabricated
				)
				.await
				.is_err()
		);
		assert!(pending(store, id, "work_instruction").await.is_empty());

		store
			.apply_agent_thread_command(
				"assistant".into(),
				"decide".into(),
				format!("send-{id}"),
				AgentThreadCommand::MessageThread {
					thread_id: id.into(),
					expected_revision: Some(revision),
					decision_quote: Some("Both at 16:00.".into()),
					criteria: Some(format!("Include 16:00 and the {id} pier.")),
					text: "Doors open at 16:00.".into(),
					work: None,
				},
			)
			.await
			.unwrap();

		let queued = pending(store, id, "work_instruction").await;

		assert_eq!(queued.len(), 1);

		deliver(store, id, "first", queued).await;
	}

	assert!(pending(store, "press", "work_instruction").await.is_empty());

	store.complete_agent_turn("assistant".into(), "decide".into()).await.unwrap();
}

#[tokio::test]
async fn one_decision_repairs_only_the_incomplete_project_and_stops_on_no_change() {
	let (_dir, store, _) = tests::setup().await;

	commission(&store).await;

	let live = async || {
		let AgentStoreSnapshot::Complete { active_chat_requests, .. } =
			store.read_agent_snapshot(100, 100).await.unwrap()
		else {
			panic!("expected a complete snapshot")
		};

		*active_chat_requests
	};

	assert_eq!(
		live().await,
		[("north".into(), "decide".into()), ("south".into(), "decide".into())].into()
	);

	public_answer(&store, "north", "first", "Doors open at 16:00.").await;

	assert_eq!(live().await, [("south".into(), "decide".into())].into());

	let first = pending(&store, "assistant", "assistant_result").await[0];

	assert!(store.has_running_review_peer("assistant".into(), first).await.unwrap());

	public_answer(&store, "south", "first", "South pier at 16:00.").await;

	assert!(live().await.is_empty());
	assert!(!store.has_running_review_peer("assistant".into(), first).await.unwrap());

	let receipts = pending(&store, "assistant", "assistant_result").await;

	assert_eq!(receipts.len(), 2);

	let mut review_ids = BTreeMap::new();

	for &event in &receipts {
		let answer = store.assistant_reply("assistant".into(), event).await.unwrap().unwrap();
		let review = answer.review.unwrap();

		assert_eq!(review.remaining_repairs, 2);
		assert!(review.criteria.contains(&answer.thread_id));

		review_ids.insert(answer.thread_id, event);
	}

	let north = review_ids["north"];
	let south = review_ids["south"];

	deliver(&store, "assistant", "read", receipts).await;

	assert_eq!(
		store.chat_wake_kind("assistant".into(), "read".into()).await.unwrap().as_deref(),
		Some("assistant_result")
	);

	let send = |id: &str, command| {
		store.apply_agent_thread_command("assistant".into(), "read".into(), id.into(), command)
	};
	let repair = assess(north, ReplyVerdict::Repair, "Add the missing north pier.");

	send("first", repair.clone()).await.unwrap();
	send("retry", repair).await.unwrap();

	assert!(send("overwrite", assess(north, ReplyVerdict::Accept, "Accept it.")).await.is_err());

	send("second", assess(south, ReplyVerdict::Accept, "The time and pier match.")).await.unwrap();

	assert!(send("retry-two", assess(south, ReplyVerdict::Repair, "Ask again.")).await.is_err());
	assert!(
		store.assistant_chats("assistant".into(), "read".into(), None).await.unwrap().is_empty()
	);
	assert!(pending(&store, "south", "work_instruction").await.is_empty());

	let corrections = pending(&store, "north", "work_instruction").await;

	assert_eq!(corrections.len(), 1);

	let correction: Value =
		serde_json::from_str(&store.get_agent_inbox_event(corrections[0]).await.unwrap().payload)
			.unwrap();

	assert_eq!(correction["assistantOrigin"], "repair");
	assert_eq!(correction["review"]["decisionQuote"], "Both at 16:00.");
	assert!(!correction.to_string().contains("press office"));
	assert_eq!(correction["text"], "Add the missing north pier.");
	assert!(!correction.to_string().contains("south"));

	store.complete_agent_turn("assistant".into(), "read".into()).await.unwrap();

	deliver(&store, "north", "second", corrections).await;
	public_answer(&store, "north", "second", "Doors open at 16:00.").await;

	let events = pending(&store, "assistant", "assistant_result").await;

	assert_eq!(events.len(), 1);

	let id = events[0];
	let result = store.assistant_reply("assistant".into(), id).await.unwrap().unwrap();

	assert_eq!(result.review.unwrap().remaining_repairs, 0);

	deliver(&store, "assistant", "again", events).await;

	let retry = |verdict| {
		store.apply_agent_thread_command(
			"assistant".into(),
			"again".into(),
			"next".into(),
			assess(id, verdict, "Missing the pier."),
		)
	};

	assert!(retry(ReplyVerdict::Repair).await.is_err());

	retry(ReplyVerdict::Blocked).await.unwrap();
}

#[tokio::test]
async fn a_new_user_message_on_the_target_invalidates_the_pending_review() {
	let (_dir, store, _) = tests::setup().await;

	commission(&store).await;
	public_answer(&store, "north", "first", "16:00").await;

	let events = pending(&store, "assistant", "assistant_result").await;
	let event = events[0];

	deliver(&store, "assistant", "assess", events).await;

	store.enqueue_agent_event(tests::message("north", "change-time")).await.unwrap();

	let answer = store
		.delivered_assistant_reply("assistant".into(), event, "assess".into())
		.await
		.unwrap()
		.unwrap();

	assert!(answer.superseded && answer.review.is_none());
	assert!(
		store
			.apply_agent_thread_command(
				"assistant".into(),
				"assess".into(),
				"stale".into(),
				assess(event, ReplyVerdict::Repair, "Send the earlier time.")
			)
			.await
			.is_err()
	);
	assert!(pending(&store, "north", "work_instruction").await.is_empty());
}

#[tokio::test]
async fn explicit_watch_after_restart_corrects_one_new_answer_without_echo_or_authority_after_cancel()
 {
	let (dir, store, _) = tests::setup().await;

	tests::seed_chats(&store).await;

	let due = register_explicit_watch(&store).await;

	drop(store);

	let store = SqliteStore::open_test(&dir.path().join("assistant.sqlite3")).unwrap();

	store.enqueue_scheduled_agent_wakes(due).await.unwrap();

	assert!(pending(&store, "assistant", "assistant_result").await.is_empty());

	public_answer(&store, "north", "draft", "Doors open at four.").await;
	public_answer(&store, "press", "draft", "This chat is outside the duty.").await;

	store.enqueue_scheduled_agent_wakes(due + 60_000_000).await.unwrap();

	let ids = pending(&store, "assistant", "assistant_result").await;

	assert_eq!(ids.len(), 1);

	let event = ids[0];
	let answer = store.assistant_reply("assistant".into(), event).await.unwrap().unwrap();

	assert_eq!(answer.thread_id, "north");
	assert_eq!(answer.review.unwrap().criteria, "Include the pier.");

	deliver(&store, "assistant", "check", ids).await;

	store
		.apply_agent_thread_command(
			"assistant".into(),
			"check".into(),
			"review".into(),
			assess(event, ReplyVerdict::Repair, "Add the north pier."),
		)
		.await
		.unwrap();
	store.complete_agent_turn("assistant".into(), "check".into()).await.unwrap();

	deliver(&store, "north", "corrected", pending(&store, "north", "work_instruction").await).await;
	public_answer(&store, "north", "corrected", "North pier at four.").await;

	store.enqueue_scheduled_agent_wakes(due + 2 * 60_000_000).await.unwrap();

	let events = pending(&store, "assistant", "assistant_result").await;

	assert_eq!(events.len(), 1);
	assert!(pending(&store, "assistant", "followup_due").await.is_empty());

	let reply = events[0];

	deliver(&store, "assistant", "recheck", events).await;

	let answer = store
		.delivered_assistant_reply("assistant".into(), reply, "recheck".into())
		.await
		.unwrap()
		.unwrap();

	assert_eq!(answer.review.unwrap().remaining_repairs, 1);

	store
		.apply_assistant_command(
			"assistant".into(),
			"cancel".into(),
			AssistantCommand::CancelWake { wake_id: "visits".into() },
			true,
		)
		.await
		.unwrap();

	assert!(
		store
			.apply_agent_thread_command(
				"assistant".into(),
				"recheck".into(),
				"late".into(),
				assess(reply, ReplyVerdict::Repair, "Repeat the answer.")
			)
			.await
			.is_err()
	);

	public_answer(&store, "south", "draft", "Cancelled").await;

	store.enqueue_scheduled_agent_wakes(due + 3 * 60_000_000).await.unwrap();

	assert!(pending(&store, "assistant", "assistant_result").await.is_empty());
}

async fn register_explicit_watch(store: &SqliteStore) -> i64 {
	let input = store.enqueue_agent_event(tests::message("assistant", "watch")).await.unwrap();

	deliver(store, "assistant", "watch", vec![input.id]).await;

	let due = crate::unix_micros().unwrap() + 60_000_000;
	let wake = AssistantWake {
		id: "visits".into(),
		authority_event_id: input.id,
		instruction: "Check updated labels.".into(),
		watch_thread_ids: vec!["north".into(), "south".into()],
		review_criteria: Some("Include the pier.".into()),
		due_at_micros: Some(due),
		interval_seconds: Some(60),
		watch_work_id: None,
	};
	let save = |key: &str, wake| {
		store.apply_assistant_command(
			"assistant".into(),
			key.into(),
			AssistantCommand::Schedule { wake },
			false,
		)
	};
	let mut invalid = wake.clone();

	invalid.watch_thread_ids.clear();

	assert!(save("no-scope", invalid).await.is_err());

	save("watch", wake).await.unwrap();

	store.complete_agent_turn("assistant".into(), "watch".into()).await.unwrap();

	due
}

#[tokio::test]
async fn direct_amendment_updates_only_the_selected_check_and_cancellation_retires_the_return() {
	let (_dir, store, _) = tests::setup().await;

	commission(&store).await;

	let request = store
		.enqueue_agent_event(tests::message("assistant", "move-north-drop-south"))
		.await
		.unwrap();

	deliver(&store, "assistant", "update", vec![request.id]).await;

	let amend = |id: &str, command| {
		store.apply_agent_thread_command("assistant".into(), "update".into(), id.into(), command)
	};

	for target in ["north", "south"] {
		let chat = store
			.assistant_chats("assistant".into(), "update".into(), Some(target.into()))
			.await
			.unwrap()
			.remove(target)
			.unwrap();
		let scope = serde_json::to_value(chat).unwrap();

		assert!(scope.get("revision").is_none());

		let instruction_id = scope["pendingReview"]["instructionId"].as_i64().unwrap();
		let send = |id: &str, criteria: Option<&str>, cancel| {
			amend(
				id,
				AgentThreadCommand::AmendReview {
					thread_id: target.into(),
					instruction_id,
					criteria: criteria.map(str::to_string),
					decision_quote: None,
					cancel,
				},
			)
		};

		assert!(send("invalid", None, false).await.is_err());

		if target == "north" {
			send("update", Some("Now 17:00 at the north pier."), false).await.unwrap();
		} else {
			send("stop", None, true).await.unwrap();
		}

		public_answer(&store, target, "first", "The original time was 16:00.").await;
	}

	store.complete_agent_turn("assistant".into(), "update".into()).await.unwrap();

	let events = pending(&store, "assistant", "assistant_result").await;

	assert_eq!(events.len(), 1);

	let answer = store.assistant_reply("assistant".into(), events[0]).await.unwrap().unwrap();

	assert_eq!(answer.thread_id, "north");

	let review = answer.review.unwrap();

	assert_eq!(review.criteria, "Now 17:00 at the north pier.");
	assert!(review.decision_quote.is_none());
	assert_eq!(review.request_id, request.id);
	assert_eq!(review.remaining_repairs, 2);
}

#[tokio::test]
async fn user_input_before_the_send_fence_retires_a_repair_and_keeps_scoped_feedback() {
	let (_dir, store, _) = tests::setup().await;

	commission(&store).await;
	public_answer(&store, "north", "first", "Meet at 16:00.").await;

	let receipt = pending(&store, "assistant", "assistant_result").await[0];

	deliver(&store, "assistant", "review", vec![receipt]).await;

	store
		.apply_agent_thread_command(
			"assistant".into(),
			"review".into(),
			"fix-north".into(),
			assess(receipt, ReplyVerdict::Repair, "Include north pier."),
		)
		.await
		.unwrap();

	let instructions = pending(&store, "north", "work_instruction").await;

	assert_eq!(instructions.len(), 1);

	let edit = store.enqueue_agent_event(tests::message("north", "new-direction")).await.unwrap();

	assert!(matches!(
		store.begin_agent_dispatch_with_events("north".into(), instructions).await,
		Err(crate::StoreError::AgentInstructionSuperseded)
	));
	assert!(pending(&store, "north", "work_instruction").await.is_empty());

	let notes = |owner: &str, turn: &str, project: Option<String>, answer: &str| {
		store.assistant_review_notes(
			owner.into(),
			turn.into(),
			"north".into(),
			project,
			vec![answer.into()],
		)
	};

	assert!(notes("assistant", "review", None, "first").await.unwrap().is_empty());

	store.complete_agent_turn("assistant".into(), "review".into()).await.unwrap();

	let user = store.enqueue_agent_event(tests::message("assistant", "recall")).await.unwrap();

	deliver(&store, "assistant", "look-back", vec![user.id]).await;

	let chat = store
		.assistant_chats("assistant".into(), "look-back".into(), Some("north".into()))
		.await
		.unwrap()
		.remove("north")
		.unwrap();
	let project = chat.project_id;
	let checks = notes("assistant", "look-back", project.clone(), "first").await.unwrap();

	assert_eq!(
		checks,
		vec![
			serde_json::json!({"turnId":"first","verdict":"repair","reason":"Include north pier."})
		]
	);
	assert!(
		notes("assistant", "look-back", Some("moved".into()), "first").await.unwrap().is_empty()
	);
	assert!(notes("assistant", "look-back", project.clone(), "draft").await.unwrap().is_empty());

	deliver(&store, "north", "private", vec![edit.id]).await;

	assert!(notes("north", "private", project, "first").await.unwrap().is_empty());
}
