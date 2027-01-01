use crate::{
	EnqueueAgentEvent,
	works::tests::{
		self, ResultSource, SqliteStore, WorkCommand, WorkQuery, WorkResult, feedback, plans,
	},
};
use decodex_core::work::{Comparison, FeedbackKind, PlanChoice, WorkFeedback, WorkTurnLink};

async fn begin(store: &SqliteStore, turn: &str) {
	store.begin_agent_dispatch("sage".into()).await.unwrap();
	store.acknowledge_agent_dispatch("sage".into(), turn.into()).await.unwrap();
}

async fn finish(store: &SqliteStore, turn: &str) {
	store.complete_agent_turn_with_event("sage".into(),turn.into(),EnqueueAgentEvent {
        source_event_id:serde_json::json!(["turn/completed","sage",turn]).to_string(),
        work_item_id:"sage".into(),
        event_kind:"agent_turn_completed".into(),
        payload:serde_json::json!({"terminal":{"threadId":"sage","turn":{"id":turn,"status":"completed"}}}).to_string(),
    }).await.unwrap();
}

async fn links(store: &SqliteStore, turn: &str) -> Vec<WorkTurnLink> {
	let rows = store
		.read_agent_turn_metrics("sage".into(), "sage".into(), vec![turn.into()])
		.await
		.unwrap();

	assert_eq!(rows.len(), 1);

	serde_json::from_str(&rows[0].work_links_json).unwrap()
}

#[tokio::test]
async fn a_proposal_opens_the_saved_plan_and_a_dismissed_one_leaves_no_action() {
	let (_home, store) = tests::persistent_store();

	tests::agents(&store).await;

	let input = store
		.enqueue_agent_event(EnqueueAgentEvent {
			source_event_id: "plan-request".into(),
			event_kind: "user_message".into(),
			work_item_id: "sage".into(),
			payload: serde_json::json!({"source":"user","text":"Plan the event."}).to_string(),
		})
		.await
		.unwrap();

	store.begin_agent_dispatch_with_events("sage".into(), vec![input.id]).await.unwrap();
	store.acknowledge_agent_dispatch("sage".into(), "reply".into()).await.unwrap();

	let mut plan = plans::example();

	plan.source = format!("event:{}", input.id);

	for proposal in ["one", "two"] {
		store
			.apply_work_command(
				"sage".into(),
				proposal.into(),
				WorkCommand::ProposePlan { plan: plan.clone() },
				false,
			)
			.await
			.unwrap();
	}

	finish(&store, "reply").await;

	let link = |name: &str, saved| WorkTurnLink::Plan {
		plan_id: name.into(),
		title: plan.title.clone(),
		saved,
	};

	assert_eq!(links(&store, "reply").await, [link("one", false), link("two", false)]);

	for (proposal, choice) in [("one", PlanChoice::Save), ("two", PlanChoice::Dismiss)] {
		tests::apply(
			&store,
			"sage",
			&format!("decide-{proposal}"),
			WorkCommand::ResolvePlan {
				proposal_id: proposal.into(),
				expected_project_id: None,
				choice,
			},
		)
		.await;
	}

	assert_eq!(links(&store, "reply").await, [link("one", true)]);
}

#[tokio::test]
async fn reply_links_only_the_confirmed_delivery_and_preserves_unrelated_turns() {
	let (_home, store) = tests::persistent_store();

	tests::agents(&store).await;

	begin(&store, "delivery").await;

	for id in ["theatre", "hotel"] {
		tests::apply(&store, "sage", id, WorkCommand::Create { work: tests::work(id, "sage") })
			.await;

		let evidence = format!("{id}-result");

		tests::apply(
			&store,
			"sage",
			&evidence,
			WorkCommand::RecordResult { result: tests::result(&evidence, id, "r1", "sage", None) },
		)
		.await;

		let complete = WorkCommand::Complete {
			work_id: id.into(),
			expected_requirements: "r1".into(),
			assessment: tests::assessment("r1", &[&evidence]),
		};
		let review = store.work_delivery("sage".into(), complete.clone()).await.unwrap();

		if id == "theatre" {
			store
				.accept_work_delivery(
					"sage".into(),
					format!("{id}-accepted"),
					complete,
					review.version,
				)
				.await
				.unwrap();
		}
	}

	finish(&store, "delivery").await;
	begin(&store, "delivery2").await;
	finish(&store, "delivery2").await;

	assert_eq!(
		links(&store, "delivery").await,
		[WorkTurnLink::Delivery {
			work_id: "theatre".into(),
			title: "theatre".into(),
			draft: None,
			feedback_saved: false
		}]
	);
	assert!(links(&store, "delivery2").await.is_empty());
	assert!(
		store
			.read_agent_turn_metrics("iris".into(), "sage".into(), vec!["delivery".into()])
			.await
			.unwrap()
			.is_empty()
	);
}

#[tokio::test]
async fn feedback_drafts_keep_their_original_order_and_do_not_silently_displace_each_other() {
	let (_home, store) = feedback::delivered().await;

	begin(&store, "reply").await;

	let propose = |id: usize| {
		let name = format!("observed-{id}");
		let mut entry = feedback::finding(&name, FeedbackKind::Observation);

		entry.finding = format!("Counted {id} campers");

		store.propose_work_feedback("sage".into(), "sage".into(), "reply".into(), name, entry)
	};

	for id in 0..8 {
		propose(id).await.unwrap();
	}

	assert!(propose(8).await.is_err());

	propose(1).await.unwrap();
	finish(&store, "reply").await;

	let cards = links(&store, "reply").await;

	assert_eq!(cards.len(), 8);

	let detail = store.work_portfolio(Some("venue".into())).await.unwrap();

	assert_eq!(detail.feedback_drafts.len(), cards.len());

	for (id, card) in cards.iter().enumerate() {
		assert!(matches!(card, WorkTurnLink::Delivery { draft: Some(note), .. }
				if note.id == format!("observed-{id}") && **note == detail.feedback_drafts[id]));
	}

	let query = |n| WorkQuery { search: format!("{n} CAMPERS"), ..Default::default() };

	assert!(store.work_page(query(1)).await.unwrap().works.is_empty());

	let latest = store.work_page(query(7)).await.unwrap();

	assert!(latest.matches_query(&query(7)));
	assert_eq!(latest.works.len(), 1);
	assert_eq!(latest.works[0].search_excerpt.as_deref(), Some("Counted 7 campers"));
	assert_eq!(latest.works[0].search_excerpt, latest.works[0].draft_preview);
	assert!(store.agent_work_page("sage".into(), query(7)).await.unwrap().works.is_empty());
}

#[tokio::test]
async fn a_reply_can_prepare_an_editable_note_but_only_the_user_can_save_feedback() {
	let (_home, store) = feedback::delivered().await;
	let note = feedback::finding("new-fact", FeedbackKind::Observation);
	let propose = |entry: WorkFeedback| {
		store.propose_work_feedback(
			"sage".into(),
			"sage".into(),
			"reply".into(),
			"propose".into(),
			entry,
		)
	};

	assert!(propose(note.clone()).await.is_err());

	begin(&store, "reply").await;

	for entry in [
		WorkFeedback { result_id: "draft".into(), ..note.clone() },
		WorkFeedback { requirements_id: "r2".into(), ..note.clone() },
		WorkFeedback { source: None, ..note.clone() },
		feedback::finding("review", feedback::check("missing", Comparison::Met)),
	] {
		assert!(propose(entry).await.is_err());
	}

	reject_feedback_from_other_turn_or_agent(&store, &note).await;

	let baseline = store.work_status().await.unwrap();

	propose(note.clone()).await.unwrap();

	let linked = store.work_status().await.unwrap();

	assert!(linked.latest_reply_link > baseline.latest_reply_link);
	assert_eq!(linked.revision, baseline.revision);

	propose(note.clone()).await.unwrap();

	assert_eq!(store.work_status().await.unwrap().latest_reply_link, linked.latest_reply_link);

	let edit = WorkFeedback { finding: "First quarter growth was 12%.".into(), ..note.clone() };

	assert!(propose(edit.clone()).await.is_err());

	finish(&store, "reply").await;
	check_unsaved_delivery(&store, &note).await;

	let save = WorkCommand::RecordFeedback { entry: edit.clone() };

	assert!(
		store
			.apply_work_command("sage".into(), "model-save".into(), save.clone(), false)
			.await
			.is_err()
	);

	let read = || store.work_portfolio(Some("venue".into()));
	let before = read().await.unwrap();

	assert!(before.feedback.is_empty());
	assert_eq!(before.feedback_drafts, [note]);

	let list = store.work_page(Default::default()).await.unwrap();
	let row = list.works.iter().find(|w| w.id == "venue").unwrap();

	assert_eq!(row.draft_preview.as_deref(), Some(before.feedback_drafts[0].finding.as_str()));
	assert_eq!(
		row.delivery_preview.as_deref(),
		Some(before.acceptances[0].assessment.summary.as_str())
	);

	let agent = store.agent_work_page("sage".into(), Default::default()).await.unwrap();

	assert!(agent.works.iter().all(|w| w.draft_preview.is_none() && w.delivery_preview.is_none()));
	assert!(store.work_portfolio(None).await.unwrap().feedback_drafts.is_empty());

	let owner = store.agent_work_portfolio("sage".into(), Some("venue".into())).await.unwrap();

	assert!(owner.feedback_drafts.is_empty());

	tests::apply(&store, "sage", "confirm", save).await;

	assert_eq!(
		links(&store, "reply").await,
		[WorkTurnLink::Delivery {
			work_id: "venue".into(),
			title: "venue".into(),
			draft: None,
			feedback_saved: true
		}]
	);

	let after = read().await.unwrap();

	assert_eq!(after.works, before.works);
	assert_eq!(after.feedback, [edit]);
	assert!(after.feedback_drafts.is_empty());

	let list = store.work_page(Default::default()).await.unwrap();

	assert!(list.works.iter().all(|w| w.draft_preview.is_none()));

	let query = WorkQuery { search: "subscriber growth".into(), ..Default::default() };

	assert!(store.work_page(query).await.unwrap().works.is_empty());
	assert!(after.retained_methods.is_empty());
}

async fn check_unsaved_delivery(store: &SqliteStore, note: &WorkFeedback) {
	assert_eq!(
		links(store, "reply").await,
		[WorkTurnLink::Delivery {
			work_id: "venue".into(),
			title: "venue".into(),
			feedback_saved: false,
			draft: Some(Box::new(note.clone()))
		}]
	);

	let (events, _) = store.read_agent_transcript("sage".into(), None, 30).await.unwrap();

	assert!(events.iter().all(|e| e.event_kind != "assistant_internal_work_link"));
}

async fn reject_feedback_from_other_turn_or_agent(store: &SqliteStore, note: &WorkFeedback) {
	assert!(
		store
			.propose_work_feedback(
				"sage".into(),
				"sage".into(),
				"other".into(),
				"propose".into(),
				note.clone()
			)
			.await
			.is_err()
	);
	assert!(
		store
			.propose_work_feedback(
				"iris".into(),
				"sage".into(),
				"reply".into(),
				"propose".into(),
				note.clone()
			)
			.await
			.is_err()
	);
}

#[tokio::test]
async fn pending_results_follow_their_delivery_turn_even_after_a_late_writer_or_recovery() {
	let (_home, store) = tests::persistent_store();

	tests::agents(&store).await;
	tests::apply(
		&store,
		"sage",
		"create",
		WorkCommand::Create { work: tests::work("exhibit", "sage") },
	)
	.await;

	begin(&store, "guide").await;

	let first = tests::result("caption", "exhibit", "r1", "sage", None);

	store
		.apply_work_command(
			"sage".into(),
			"caption".into(),
			WorkCommand::RecordResult { result: first.clone() },
			false,
		)
		.await
		.unwrap();

	finish(&store, "guide").await;
	begin(&store, "other").await;

	let mut files = vec![];

	for id in ["east", "west"] {
		let mut r = tests::result(id, "exhibit", "r1", "sage", None);

		r.source =
			ResultSource::Artifact { path: format!("/museum/{id}.md"), sha256: "a".repeat(64) };

		files.push(r);
	}

	let restore = |item: WorkResult| ("sage".into(), "guide".into(), item);

	store
		.record_draft_files("sage".into(), "guide".into(), "sage".into(), files.clone())
		.await
		.unwrap();

	let old = store.work_status().await.unwrap().latest_reply_link;
	let mut changed = files[1].clone();

	changed.summary = "Different version".into();

	store
		.restore_draft_links(vec![
			restore(files[0].clone()),
			restore(changed),
			("iris".into(), "guide".into(), files[1].clone()),
		])
		.await
		.unwrap();

	assert_eq!(store.work_status().await.unwrap().latest_reply_link, old);

	finish(&store, "other").await;

	assert!(links(&store, "other").await.is_empty());

	let expected = |id: &str| WorkTurnLink::Review {
		work_id: "exhibit".into(),
		requirements_id: "r1".into(),
		result_id: id.into(),
		file_version: id == "east",
	};

	assert_eq!(links(&store, "guide").await, [expected("east")]);

	let command = WorkCommand::Complete {
		work_id: "exhibit".into(),
		expected_requirements: "r1".into(),
		assessment: tests::assessment("r1", &["east", "west"]),
	};

	begin(&store, "confirmation").await;

	let review = store.work_delivery("sage".into(), command.clone()).await.unwrap();

	store
		.accept_work_delivery("sage".into(), "approve".into(), command, review.version)
		.await
		.unwrap();

	finish(&store, "confirmation").await;

	assert!(links(&store, "confirmation").await.is_empty());
	assert_eq!(links(&store, "guide").await, [expected("east")]);
	assert_eq!(
		store.work_portfolio(Some("exhibit".into())).await.unwrap().acceptances[0]
			.assessment
			.result_ids,
		["east", "west"]
	);
}
