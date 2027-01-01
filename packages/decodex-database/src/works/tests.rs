mod feedback;
mod inputs;
mod plans;
mod reply;
mod review;
mod wakes;

use serde_json::Value;
use tempfile::TempDir;

use crate::{
	AgentDispatchState, AgentStoreSnapshot, AgentWorkItem, AgentWorkKind, AgentWorkStatus,
	SqliteStore,
	works::{WORK_PAGE_SIZE, overview},
};
use decodex_core::{
	guardian::ReviewDetails,
	work::{
		CollaborationInstruction, CollaborationRequest, CollaborationState, Material,
		NativeContribution, NativeWorkDelivery, ResultSource, Work, WorkAssessment, WorkCommand,
		WorkFilter, WorkNext, WorkPortfolio, WorkQuery, WorkRequirements, WorkResult, WorkState,
	},
};

fn requirements(id: &str) -> WorkRequirements {
	WorkRequirements {
		id: id.into(),
		goal: "Prepare an accessible plan".into(),
		criteria: "Sources and costs are checked".into(),
		source: "explicit-user-decision".into(),
	}
}

fn work(id: &str, owner: &str) -> Work {
	Work {
		id: id.into(),
		project_id: None,
		owner_agent_id: owner.into(),
		title: id.into(),
		requirements: requirements("r1"),
		state: WorkState::Open,
		reason: None,
		resume_condition: None,
		user_hold: false,
		assessment: None,
	}
}

fn result(
	id: &str,
	work: &str,
	revision: &str,
	actor: &str,
	instruction: Option<&str>,
) -> WorkResult {
	WorkResult {
		id: id.into(),
		work_id: work.into(),
		requirements_id: revision.into(),
		instruction_id: instruction.map(str::to_owned),
		native_contribution_id: None,
		agent_id: actor.into(),
		summary: "Checked the requested plan".into(),
		source: ResultSource::NativeItem {
			thread_id: actor.into(),
			turn_id: "turn".into(),
			item_id: "item".into(),
		},
		limits: "Fixture evidence; no actual reservation".into(),
	}
}

fn assessment(revision: &str, ids: &[&str]) -> WorkAssessment {
	WorkAssessment {
		input_check_ids: vec![],
		requirements_id: revision.into(),
		result_ids: ids.iter().map(|s| (*s).into()).collect(),
		summary: "The current criteria are met".into(),
		limits: "Planning only, not a booking".into(),
	}
}

fn instruction(id: &str) -> CollaborationInstruction {
	CollaborationInstruction {
		id: id.into(),
		requirements_id: "r1".into(),
		text: "Compare public accessible transport routes".into(),
		material_ids: vec![],
		event_id: None,
		delivered_turn_id: None,
	}
}

fn assert_repaired_request(p: &WorkPortfolio) {
	assert_eq!(p.collaborations[0].id, "transport");
	assert_eq!(p.collaborations[0].instruction.id, "i2");
	assert_eq!(p.collaborations[0].state, CollaborationState::Pending);
	assert_eq!(p.results.len(), 2);
}

fn persistent_store() -> (TempDir, SqliteStore) {
	let home = tempfile::tempdir().unwrap();
	let store = SqliteStore::open_test(&home.path().join("work.db")).unwrap();

	(home, store)
}

fn transport_request() -> WorkCommand {
	WorkCommand::Request {
		request: CollaborationRequest {
			id: "transport".into(),
			work_id: "venue".into(),
			recipient_agent_id: "iris".into(),
			instruction: instruction("i1"),
			state: CollaborationState::Pending,
			required: true,
			outcome: None,
			note: None,
		},
	}
}

async fn agents(store: &SqliteStore) {
	for id in ["sage", "iris"] {
		store
			.create_agent_work_item(AgentWorkItem {
				id: id.into(),
				parent_goal_id: None,
				kind: AgentWorkKind::Goal,
				title: id.into(),
				instructions: "Help within the user mandate".into(),
				codex_thread_id: None,
				active_turn_id: None,
				status: AgentWorkStatus::Open,
				dispatch_state: AgentDispatchState::Idle,
				next_check_at_micros: None,
				created_at_micros: 1,
				updated_at_micros: 1,
			})
			.await
			.unwrap();
		store.bind_agent_thread(id.into(), id.into()).await.unwrap();
	}
}

async fn apply(store: &SqliteStore, actor: &str, id: &str, command: WorkCommand) {
	store.apply_work_command(actor.into(), id.into(), command, true).await.unwrap();
}

#[tokio::test]
async fn a_saved_goal_queues_only_the_reviewed_ready_revision_once() {
	let (_home, store) = persistent_store();

	agents(&store).await;
	apply(&store, "sage", "save", WorkCommand::Create { work: work("venue", "sage") }).await;

	let pending = || store.list_agent_wake_events("sage".into(), 10);
	let start = |id: &str, who: &str, rev: &str, user| {
		store.apply_work_command(
			who.into(),
			id.into(),
			WorkCommand::Start {
				work_id: "venue".into(),
				expected_requirements: rev.into(),
				reply: None,
			},
			user,
		)
	};

	assert!(pending().await.unwrap().is_empty());
	assert!(start("agent", "sage", "r1", false).await.is_err());
	assert!(start("other", "iris", "r1", true).await.is_err());

	let hold = |held| WorkCommand::SetHold {
		work_id: "venue".into(),
		expected_requirements: "r1".into(),
		held,
	};

	apply(&store, "sage", "pause", hold(true)).await;

	assert!(start("held", "sage", "r1", true).await.is_err());

	apply(&store, "sage", "resume", hold(false)).await;
	start("send", "sage", "r1", true).await.unwrap();
	start("send", "sage", "r1", true).await.unwrap();

	assert!(start("double", "sage", "r1", true).await.is_err());
	assert_eq!(pending().await.unwrap().len(), 1);
	assert_eq!(
		store.work_page(Default::default()).await.unwrap().works[0].next,
		WorkNext::Assigned
	);

	let mut updated = requirements("r2");

	updated.goal = "Check the south entrance".into();

	apply(
		&store,
		"sage",
		"revise",
		WorkCommand::Revise {
			work_id: "venue".into(),
			expected_requirements: "r1".into(),
			requirements: updated,
		},
	)
	.await;

	assert!(pending().await.unwrap().is_empty());
	assert!(start("stale", "sage", "r1", true).await.is_err());

	start("updated", "sage", "r2", true).await.unwrap();

	let queued = pending().await.unwrap();

	assert_eq!(queued.len(), 1);
	assert!(queued[0].payload.contains("Check the south entrance"));
	assert_eq!(store.work_portfolio(None).await.unwrap().works.len(), 1);
}

#[tokio::test]
async fn assigning_the_same_work_after_restart_wakes_its_owner_only_once() {
	let root = tempfile::tempdir().unwrap();
	let path = root.path().join("assign.db");
	let store = SqliteStore::open_test(&path).unwrap();

	agents(&store).await;

	let command = WorkCommand::Assign { work: work("update-digest", "sage") };

	assert!(
		store
			.apply_work_command("sage".into(), "review".into(), command.clone(), false)
			.await
			.is_err()
	);

	apply(&store, "sage", "review", command.clone()).await;
	drop(store);

	let store = SqliteStore::open_test(&path).unwrap();

	apply(&store, "sage", "review", command).await;

	assert_eq!(store.work_portfolio(None).await.unwrap().works.len(), 1);

	let events = store.list_agent_wake_events("sage".into(), 10).await.unwrap();

	assert_eq!(
		events
			.iter()
			.filter(|e| e.event_kind == "followup_due" && e.payload.contains("update-digest"))
			.count(),
		1
	);

	let assigned = |thread: &str| {
		store.assigned_work_goals("sage".into(), thread.into(), ["dispatch".into()].into())
	};

	assert!(assigned("sage").await.unwrap().is_empty());

	store.begin_agent_dispatch_with_events("sage".into(), vec![events[0].id]).await.unwrap();
	store.acknowledge_agent_dispatch("sage".into(), "dispatch".into()).await.unwrap();

	assert_eq!(
		assigned("sage").await.unwrap(),
		[("dispatch".into(), "Prepare an accessible plan".into())]
	);
	assert!(assigned("iris").await.unwrap().is_empty());
}

#[tokio::test]
async fn agent_scope_precedes_work_and_material_page_limits() {
	let home = tempfile::tempdir().unwrap();
	let store = SqliteStore::open_test(&home.path().join("scope.db")).unwrap();

	agents(&store).await;

	for i in 0..100 {
		let id = format!("other-{i:03}");

		apply(&store, "sage", &id, WorkCommand::Create { work: work(&id, "sage") }).await;
	}

	apply(&store, "iris", "iris-work", WorkCommand::Create { work: work("z-iris", "iris") }).await;
	apply(&store, "sage", "shared-work", WorkCommand::Create { work: work("shared", "sage") })
		.await;

	for i in 0..101 {
		let id = if i == 0 { "shared-material".into() } else { format!("private-{i}") };

		apply(
			&store,
			"sage",
			&format!("material-{i}"),
			WorkCommand::AddMaterial {
				material: Material {
					id,
					work_id: "shared".into(),
					title: "Evidence".into(),
					reference: "https://example.com/evidence".into(),
					sha256: None,
				},
			},
		)
		.await;
	}

	apply(
		&store,
		"sage",
		"request",
		WorkCommand::Request {
			request: CollaborationRequest {
				id: "request".into(),
				work_id: "shared".into(),
				recipient_agent_id: "iris".into(),
				instruction: CollaborationInstruction {
					id: "instruction".into(),
					requirements_id: "r1".into(),
					text: "Inspect only the selected evidence".into(),
					material_ids: vec!["shared-material".into()],
					event_id: None,
					delivered_turn_id: None,
				},
				state: CollaborationState::Pending,
				required: true,
				outcome: None,
				note: None,
			},
		},
	)
	.await;

	let overview = overview::headers(store.work_page(Default::default()).await.unwrap());

	assert!(overview.summary_only && overview.has_more);
	assert_eq!(overview.works.len(), 100);
	assert_eq!(overview.works[0].id, "other-000");
	assert_eq!(overview.works[99].id, "other-099");
	assert!(overview.works.iter().all(|work| work.owner_agent_id == "sage"
		&& work.state == WorkState::Open
		&& work.requirements.id == "r1"
		&& work.requirements.goal.is_empty()
		&& work.requirements.criteria.is_empty()
		&& work.requirements.source.is_empty()
		&& work.assessment.is_none()));

	let visible = store.agent_work_portfolio("iris".into(), None).await.unwrap();

	assert!(
		visible.works.iter().any(|w| w.id == "z-iris"),
		"unrelated Work cannot consume this Agent's page"
	);
	assert_eq!(visible.works.len(), 2);
	assert_eq!(visible.materials.len(), 1, "private evidence cannot consume the granted page");
	assert_eq!(visible.materials[0].id, "shared-material");
	assert!(!visible.has_more);

	// An unrelated duty must not cause a queued request to arrive on a user turn.
	let current = store.agent_turn_work("iris".into(), &[]).await.unwrap().unwrap();

	assert_eq!(current.works.len(), 1);
	assert_eq!(current.works[0].id, "z-iris");
	assert!(current.collaborations.is_empty());

	let event = visible.collaborations[0].instruction.event_id.unwrap();
	let delivered = store.agent_turn_work("iris".into(), &[event]).await.unwrap().unwrap();

	assert_eq!(delivered.works.len(), 2);
	assert_eq!(delivered.collaborations[0].id, "request");
	assert!(delivered.summary_only && delivered.materials.is_empty());
	assert_eq!(store.list_agent_wake_events("iris".into(), 10).await.unwrap().len(), 1);
}

#[tokio::test]
async fn a_peer_request_does_not_grant_later_requirements() {
	let (_home, store) = persistent_store();

	agents(&store).await;
	apply(&store, "sage", "venue", WorkCommand::Create { work: work("venue", "sage") }).await;
	apply(&store, "sage", "request", transport_request()).await;
	apply(
		&store,
		"sage",
		"revise",
		WorkCommand::Revise {
			work_id: "venue".into(),
			expected_requirements: "r1".into(),
			requirements: requirements("r2"),
		},
	)
	.await;

	let scope = || store.agent_work_portfolio("iris".into(), Some("venue".into()));

	assert!(scope().await.unwrap().works.is_empty());

	apply(
		&store,
		"sage",
		"repair",
		WorkCommand::Repair {
			request_id: "transport".into(),
			expected_instruction: "i1".into(),
			instruction: CollaborationInstruction {
				requirements_id: "r2".into(),
				..instruction("i2")
			},
		},
	)
	.await;

	assert_eq!(scope().await.unwrap().works[0].requirements.id, "r2");
}

#[tokio::test]
async fn results_cannot_complete_another_work_or_stale_requirements() {
	let home = tempfile::tempdir().unwrap();
	let store = SqliteStore::open_test(&home.path().join("work.db")).unwrap();

	agents(&store).await;

	for id in ["venue", "budget"] {
		apply(&store, "sage", id, WorkCommand::Create { work: work(id, "sage") }).await;
	}

	apply(
		&store,
		"sage",
		"result",
		WorkCommand::RecordResult { result: result("e1", "venue", "r1", "sage", None) },
	)
	.await;

	assert!(
		store
			.apply_work_command(
				"sage".into(),
				"wrong-work".into(),
				WorkCommand::Complete {
					work_id: "budget".into(),
					expected_requirements: "r1".into(),
					assessment: assessment("r1", &["e1"])
				},
				true
			)
			.await
			.is_err()
	);

	apply(
		&store,
		"sage",
		"revise",
		WorkCommand::Revise {
			work_id: "venue".into(),
			expected_requirements: "r1".into(),
			requirements: requirements("r2"),
		},
	)
	.await;

	assert!(
		store
			.apply_work_command(
				"sage".into(),
				"stale".into(),
				WorkCommand::Complete {
					work_id: "venue".into(),
					expected_requirements: "r2".into(),
					assessment: assessment("r2", &["e1"])
				},
				true
			)
			.await
			.is_err()
	);

	apply(
		&store,
		"sage",
		"recheck",
		WorkCommand::ReuseResult {
			work_id: "venue".into(),
			expected_requirements: "r2".into(),
			result_id: "e1".into(),
			assessment: "Unchanged route remains valid for the larger venue".into(),
		},
	)
	.await;
	apply(
		&store,
		"sage",
		"complete",
		WorkCommand::Complete {
			work_id: "venue".into(),
			expected_requirements: "r2".into(),
			assessment: assessment("r2", &["e1"]),
		},
	)
	.await;

	let p = store.work_portfolio(None).await.unwrap();

	assert_eq!(p.works.iter().find(|w| w.id == "venue").unwrap().state, WorkState::Completed);
	assert_eq!(p.works.iter().find(|w| w.id == "budget").unwrap().state, WorkState::Open);
	assert_eq!(p.results[0].requirements_id, "r1");

	let current = store.agent_turn_work("sage".into(), &[]).await.unwrap().unwrap();

	assert_eq!(current.works.len(), 1);
	assert_eq!(current.works[0].id, "budget");
	assert!(current.results.is_empty());
}

#[tokio::test]
async fn busy_request_and_lost_ack_survive_restart_without_false_acceptance() {
	let (home, store) = persistent_store();
	let path = home.path().join("work.db");

	agents(&store).await;
	apply(&store, "sage", "venue", WorkCommand::Create { work: work("venue", "sage") }).await;

	let command = transport_request();

	apply(&store, "sage", "request", command.clone()).await;
	apply(&store, "sage", "request", command).await;

	let events = store.list_agent_wake_events("iris".into(), 100).await.unwrap();

	assert_eq!(events.len(), 1);

	assert_unadmitted_response_fails(&store).await;

	assert!(store.agent_turn_work("sage".into(), &[]).await.unwrap().is_some());
	assert!(store.agent_turn_work("iris".into(), &[]).await.unwrap().is_none());

	store.begin_agent_dispatch_with_events("iris".into(), vec![events[0].id]).await.unwrap();

	drop(store);

	let store = SqliteStore::open_test(&path).unwrap();

	assert_eq!(
		store.work_portfolio(None).await.unwrap().collaborations[0].state,
		CollaborationState::Pending
	);
	assert!(
		store.begin_agent_dispatch_with_events("iris".into(), vec![events[0].id]).await.is_err()
	);

	store.reconcile_agent_dispatch("iris".into(), "exact-turn".into()).await.unwrap();

	assert!(store.agent_turn_work("iris".into(), &[]).await.unwrap().is_some());

	apply(
		&store,
		"iris",
		"accept",
		WorkCommand::Respond {
			request_id: "transport".into(),
			instruction_id: "i1".into(),
			accept: true,
			note: "Will compare public routes".into(),
		},
	)
	.await;
	apply(
		&store,
		"iris",
		"return",
		WorkCommand::RecordResult { result: result("routes", "venue", "r1", "iris", Some("i1")) },
	)
	.await;

	assert!(store.agent_turn_work("iris".into(), &[]).await.unwrap().is_none());

	let owner = store.agent_turn_work("sage".into(), &[]).await.unwrap().unwrap();

	assert_eq!(owner.collaborations[0].state, CollaborationState::Returned);
	assert_eq!(owner.awaiting_assessment, ["venue"]);

	apply(
		&store,
		"sage",
		"repair",
		WorkCommand::Repair {
			request_id: "transport".into(),
			expected_instruction: "i1".into(),
			instruction: instruction("i2"),
		},
	)
	.await;
	apply(
		&store,
		"iris",
		"late",
		WorkCommand::RecordResult {
			result: result("late-routes", "venue", "r1", "iris", Some("i1")),
		},
	)
	.await;
	assert_repaired_request(&store.work_portfolio(None).await.unwrap());
	check_cancel_after_lost_ack(&store).await;
}

async fn check_cancel_after_lost_ack(store: &SqliteStore) {
	assert!(
		store
			.apply_work_command(
				"sage".into(),
				"unfinished".into(),
				WorkCommand::Complete {
					work_id: "venue".into(),
					expected_requirements: "r1".into(),
					assessment: assessment("r1", &["routes"])
				},
				true
			)
			.await
			.is_err()
	);

	apply(
		store,
		"sage",
		"cancel",
		WorkCommand::SetState {
			work_id: "venue".into(),
			expected_requirements: "r1".into(),
			state: WorkState::Cancelled,
			reason: Some("User cancelled venue research".into()),
			resume_condition: None,
		},
	)
	.await;

	assert_eq!(
		store.get_agent_work_item("iris".into()).await.unwrap().active_turn_id.as_deref(),
		Some("exact-turn")
	);
}

#[tokio::test]
async fn user_holds_and_scoped_materials_do_not_grant_private_history() {
	let home = tempfile::tempdir().unwrap();
	let store = SqliteStore::open_test(&home.path().join("work.db")).unwrap();

	agents(&store).await;
	apply(&store, "sage", "work", WorkCommand::Create { work: work("venue", "sage") }).await;

	for id in ["public", "private"] {
		apply(
			&store,
			"sage",
			id,
			WorkCommand::AddMaterial {
				material: Material {
					id: id.into(),
					work_id: "venue".into(),
					title: id.into(),
					reference: format!("decision:{id}"),
					sha256: None,
				},
			},
		)
		.await;
	}

	let mut i = instruction("i1");

	i.material_ids = vec!["public".into()];

	apply(
		&store,
		"sage",
		"request",
		WorkCommand::Request {
			request: CollaborationRequest {
				id: "transport".into(),
				work_id: "venue".into(),
				recipient_agent_id: "iris".into(),
				instruction: i,
				state: CollaborationState::Pending,
				required: false,
				outcome: None,
				note: None,
			},
		},
	)
	.await;

	let p = store.agent_work_portfolio("iris".into(), None).await.unwrap();

	assert_eq!(p.materials.len(), 1);
	assert_eq!(p.materials[0].id, "public");
	assert!(
		store.agent_task_reference_target("iris".into(), "sage".into()).await.unwrap().is_none()
	);

	apply(
		&store,
		"sage",
		"hold",
		WorkCommand::SetHold {
			work_id: "venue".into(),
			expected_requirements: "r1".into(),
			held: true,
		},
	)
	.await;

	assert!(store.agent_turn_work("sage".into(), &[]).await.unwrap().is_some());
	assert!(
		store
			.apply_work_command(
				"sage".into(),
				"auto-resume".into(),
				WorkCommand::SetState {
					work_id: "venue".into(),
					expected_requirements: "r1".into(),
					state: WorkState::Open,
					reason: None,
					resume_condition: None,
				},
				false
			)
			.await
			.is_err()
	);
}

#[tokio::test]
async fn native_binding_and_completion_intents_stay_separate_after_restart() {
	let home = tempfile::tempdir().unwrap();
	let path = home.path().join("work.db");
	let store = SqliteStore::open_test(&path).unwrap();

	agents(&store).await;
	apply(&store, "sage", "work", WorkCommand::Create { work: work("venue", "sage") }).await;
	apply(
		&store,
		"sage",
		"intent",
		WorkCommand::PrepareSubagent {
			contribution: NativeContribution {
				id: "native-routes".into(),
				work_id: "venue".into(),
				requirements_id: "r1".into(),
				instruction: "Check the accessible route".into(),
				child_thread_id: None,
				parent_turn_id: None,
				parent_item_id: None,
			},
		},
	)
	.await;

	store
		.record_native_work_dispatch(
			"native-routes".into(),
			"sage".into(),
			"parent-turn".into(),
			"spawn".into(),
		)
		.await
		.unwrap();

	drop(store);

	let store = SqliteStore::open_test(&path).unwrap();
	let p = store.work_portfolio(None).await.unwrap();

	assert!(p.native_contributions[0].child_thread_id.is_none());
	assert_eq!(p.works[0].state, WorkState::Open);
	assert!(store.native_work_delivery("native-routes".into()).await.unwrap().is_none());

	let previews = |owner: &str, thread: &str, turn: &str| {
		store.native_assignment_previews(owner.into(), thread.into(), [turn.into()].into())
	};

	assert_eq!(
		previews("sage", "sage", "parent-turn").await.unwrap(),
		[(
			"parent-turn".into(),
			p.native_contributions[0].native_task_name(),
			"Check the accessible route".into()
		)]
	);
	assert!(previews("iris", "sage", "parent-turn").await.unwrap().is_empty());
	assert!(previews("sage", "other", "parent-turn").await.unwrap().is_empty());
	assert!(previews("sage", "sage", "other").await.unwrap().is_empty());

	let delivery = NativeWorkDelivery {
		parent_thread_id: "sage".into(),
		parent_turn_id: "parent-turn".into(),
		child_thread_id: "child".into(),
		child_turn_id: "child-turn".into(),
		message_id: "native-message".into(),
		assignment_proof: Default::default(),
	};

	for _ in 0..2 {
		store.record_native_work_delivery("native-routes".into(), delivery.clone()).await.unwrap();
	}

	let mut changed = delivery.clone();

	changed.child_turn_id = "another-turn".into();

	assert!(store.record_native_work_delivery("native-routes".into(), changed).await.is_err());

	drop(store);

	let store = SqliteStore::open_test(&path).unwrap();

	assert_eq!(store.native_work_delivery("native-routes".into()).await.unwrap(), Some(delivery));
	assert!(
		store.native_contribution("native-routes".into()).await.unwrap().child_thread_id.is_none()
	);

	apply(
		&store,
		"sage",
		"binding",
		WorkCommand::BindSubagent {
			contribution_id: "native-routes".into(),
			parent_turn_id: "parent-turn".into(),
			parent_item_id: "spawn".into(),
			child_thread_id: "child".into(),
		},
	)
	.await;

	let mut r = result("native-result", "venue", "r1", "sage", None);

	r.native_contribution_id = Some("native-routes".into());

	apply(&store, "sage", "returned", WorkCommand::RecordResult { result: r }).await;
	drop(store);

	let store = SqliteStore::open_test(&path).unwrap();
	let p = store.work_portfolio(None).await.unwrap();

	assert_eq!(p.results.len(), 1);
	assert_eq!(p.works[0].state, WorkState::Open);
	assert_eq!(p.native_contributions[0].child_thread_id.as_deref(), Some("child"));
}

#[tokio::test]
async fn review_observation_opt_out_survives_restart() {
	let home = tempfile::tempdir().unwrap();
	let path = home.path().join("work.db");
	let store = SqliteStore::open_test(&path).unwrap();

	agents(&store).await;

	store.set_review_details(1, true).await.unwrap();

	drop(store);

	let store = SqliteStore::open_test(&path).unwrap();

	assert!(store.guardian_settings().await.unwrap().review_details);

	let details = ReviewDetails {
		parent_thread_id: Some("sage".into()),
		truncated: false,
		reviewer_thread_id: "private".into(),
		reviewer_turn_id: "review-turn".into(),
		item_id: "output".into(),
		review_id: None,
		record: "{\"text\":\"synthetic review\"}".into(),
	};

	store.record_review_details(Some("sage".into()), details.clone()).await.unwrap();
	store.record_review_details(Some("sage".into()), details.clone()).await.unwrap();

	assert_eq!(store.guardian_state().await.unwrap().details.len(), 1);

	store.set_review_details(2, false).await.unwrap();

	let mut other = details;

	other.item_id = "later".into();

	store.record_review_details(Some("sage".into()), other).await.unwrap();

	assert_eq!(store.guardian_state().await.unwrap().details.len(), 1);
}

async fn assert_unadmitted_response_fails(store: &SqliteStore) {
	assert!(
		store
			.apply_work_command(
				"iris".into(),
				"early".into(),
				WorkCommand::Respond {
					request_id: "transport".into(),
					instruction_id: "i1".into(),
					accept: true,
					note: "Ready".into()
				},
				false
			)
			.await
			.is_err()
	);
}

#[tokio::test]
async fn collaboration_history_keeps_repair_cycles_and_exact_native_delivery_sources() {
	let (home, store) = persistent_store();

	agents(&store).await;
	apply(&store, "sage", "venue", WorkCommand::Create { work: work("venue", "sage") }).await;
	apply(
		&store,
		"sage",
		"request",
		WorkCommand::Request {
			request: CollaborationRequest {
				id: "transport".into(),
				work_id: "venue".into(),
				recipient_agent_id: "iris".into(),
				instruction: instruction("i1"),
				state: CollaborationState::Pending,
				required: true,
				outcome: None,
				note: None,
			},
		},
	)
	.await;

	let event = store.list_agent_wake_events("iris".into(), 100).await.unwrap()[0].id;
	let previews = async || {
		let AgentStoreSnapshot::Complete { assignment_previews, .. } =
			store.read_agent_snapshot(100, 100).await.unwrap()
		else {
			panic!("snapshot")
		};

		assignment_previews
	};

	store.begin_agent_dispatch_with_events("iris".into(), vec![event]).await.unwrap();

	assert!(previews().await.is_empty());

	store.reconcile_agent_dispatch("iris".into(), "receiving-turn".into()).await.unwrap();

	let delivered = previews().await;

	assert_eq!(delivered.len(), 1);
	assert_eq!(delivered["iris"], instruction("i1").text);

	apply(
		&store,
		"sage",
		"repair",
		WorkCommand::Repair {
			request_id: "transport".into(),
			expected_instruction: "i1".into(),
			instruction: instruction("i2"),
		},
	)
	.await;

	assert!(previews().await.is_empty(), "the approved instruction has changed");

	apply(
		&store,
		"sage",
		"cancel",
		WorkCommand::CloseRequest {
			request_id: "transport".into(),
			instruction_id: "i2".into(),
			outcome: "cancelled".into(),
			note: "Scope changed".into(),
		},
	)
	.await;
	drop(store);

	let store = SqliteStore::open_test(&home.path().join("work.db")).unwrap();
	let records =
		store.read_agent_collaboration(vec!["sage".into(), "iris".into()], None).await.unwrap();

	assert_eq!(records.len(), 2);

	let earlier = records.iter().find(|r| r.peer.as_ref().unwrap().instruction_id == "i1").unwrap();

	assert!(!earlier.peer.as_ref().unwrap().current);
	assert_eq!(earlier.event.delivered_turn_id.as_deref(), Some("receiving-turn"));

	let payload: Value = serde_json::from_str(&earlier.event.payload).unwrap();

	assert!(payload.get("threadId").is_none(), "original request source remains immutable");
	assert_eq!(earlier.peer.as_ref().unwrap().delivery_thread.as_deref(), Some("iris"));

	let current = records.iter().find(|r| r.peer.as_ref().unwrap().current).unwrap();

	assert_eq!(current.peer.as_ref().unwrap().outcome.as_deref(), Some("cancelled"));
	assert_eq!(store.work_portfolio(None).await.unwrap().works[0].state, WorkState::Open);

	let older =
		store.read_agent_collaboration(vec!["iris".into()], Some(current.event.id)).await.unwrap();

	assert_eq!(older[0].event.id, earlier.event.id);
}

#[tokio::test]
async fn local_search_finds_the_current_goal_and_file_without_exposing_private_paths() {
	let (_home, store) = persistent_store();

	agents(&store).await;

	let mut goal = work("gallery", "sage");

	goal.requirements.goal = format!("{} NOAA 9414290", "展签".repeat(81));
	goal.requirements.criteria = "Explain local time".into();

	apply(&store, "sage", "goal", WorkCommand::Create { work: goal }).await;

	let mut record = result("bay", "gallery", "r1", "sage", None);

	record.source = ResultSource::Artifact {
		path: "/private-folder/Harbor-Label.md".into(),
		sha256: "a".repeat(64),
	};

	apply(&store, "sage", "result", WorkCommand::RecordResult { result: record }).await;

	let query = |s: &str| WorkQuery { search: s.into(), ..WorkQuery::default() };

	for term in ["9414290", "harbor-label.md", "LOCAL TIME"] {
		let page = store.work_page(query(term)).await.unwrap();

		assert!(page.matches_query(&query(term)));
		assert!(!page.matches_query(&query("absent")));
		assert_eq!(page.works.len(), 1);

		let hit = page.works[0].search_excerpt.as_deref().unwrap();

		assert!(!hit.contains("private-folder"));
		assert!(store.agent_work_page("sage".into(), query(term)).await.unwrap().works.is_empty());
	}

	assert!(store.work_page(query("private-folder")).await.unwrap().works.is_empty());
	assert!(store.work_page(query("gallery")).await.unwrap().works[0].search_excerpt.is_none());
}

#[tokio::test]
async fn local_search_pages_current_delivery_previews_with_title_matches() {
	let (_home, store) = persistent_store();

	agents(&store).await;

	for i in 0..WORK_PAGE_SIZE {
		let id = format!("caterer-{i}");

		apply(&store, "sage", &id, WorkCommand::Create { work: work(&id, "sage") }).await;
	}

	apply(&store, "sage", "venue", WorkCommand::Create { work: work("venue", "sage") }).await;
	apply(
		&store,
		"sage",
		"quote",
		WorkCommand::RecordResult { result: result("quote", "venue", "r1", "sage", None) },
	)
	.await;

	let mut delivery = assessment("r1", &["quote"]);

	delivery.summary = format!("The caterer confirmed lunch. {}unlisted", "席".repeat(192));

	apply(
		&store,
		"sage",
		"accept",
		WorkCommand::Complete {
			work_id: "venue".into(),
			expected_requirements: "r1".into(),
			assessment: delivery,
		},
	)
	.await;

	let query = WorkQuery { search: "CATERER".into(), ..Default::default() };
	let first = store.work_page(query.clone()).await.unwrap();

	assert!(first.matches_query(&query));
	assert!(first.next_after.is_some());

	let next = WorkQuery { after: first.next_after, ..query.clone() };
	let second = store.work_page(next.clone()).await.unwrap();

	assert!(second.matches_query(&next));
	assert!(second.next_after.is_none());
	assert_eq!(second.works.len(), 1);

	let row = &second.works[0];

	assert_eq!(row.id, "venue");
	assert_eq!(row.search_excerpt, row.delivery_preview);
	assert!(row.search_excerpt.as_ref().unwrap().contains("caterer"));

	let completed = WorkQuery { filter: WorkFilter::Completed, ..query };

	assert_eq!(store.work_page(completed.clone()).await.unwrap(), second);
	assert!(store.agent_work_page("sage".into(), completed).await.unwrap().works.is_empty());

	let hidden = WorkQuery { search: "unlisted".into(), ..Default::default() };

	assert!(store.work_page(hidden).await.unwrap().works.is_empty());

	apply(
		&store,
		"sage",
		"revise",
		WorkCommand::Revise {
			work_id: "venue".into(),
			expected_requirements: "r1".into(),
			requirements: requirements("r2"),
		},
	)
	.await;

	assert!(store.work_page(next).await.unwrap().works.is_empty());
}

#[tokio::test]
async fn focus_and_search_precede_paging_and_each_page_rechecks_the_viewer() {
	let (_home, store) = persistent_store();

	agents(&store).await;

	for i in 0..103 {
		let id = format!("open-{i:03}");

		apply(&store, "sage", &id, WorkCommand::Create { work: work(&id, "sage") }).await;
	}

	let mut goal = work("z-festival", "sage");

	goal.title = "夏季计划 München".into();

	apply(&store, "sage", "festival", WorkCommand::Create { work: goal }).await;
	apply(
		&store,
		"sage",
		"block",
		WorkCommand::SetState {
			work_id: "z-festival".into(),
			expected_requirements: "r1".into(),
			state: WorkState::Blocked,
			reason: Some("The city moved the date.".into()),
			resume_condition: Some("Confirm the new venue.".into()),
		},
	)
	.await;
	apply(
		&store,
		"sage",
		"hold",
		WorkCommand::SetHold {
			work_id: "z-festival".into(),
			expected_requirements: "r1".into(),
			held: true,
		},
	)
	.await;
	apply(
		&store,
		"sage",
		"review",
		WorkCommand::RecordResult { result: result("report", "open-102", "r1", "sage", None) },
	)
	.await;

	let first = store.work_page(Default::default()).await.unwrap();

	assert_eq!(first.works.len(), 100);
	assert_eq!(first.works[0].next, WorkNext::Paused);
	assert_eq!(first.works[0].resume_condition.as_deref(), Some("Confirm the new venue."));
	assert_eq!(first.works[1].next, WorkNext::Review);
	assert_eq!(first.works[1].result_id.as_deref(), Some("report"));

	let query = WorkQuery { after: first.next_after.clone(), ..Default::default() };
	let second = store.work_page(query.clone()).await.unwrap();

	assert!(second.next_after.is_none());
	assert_eq!(second.works.len(), 4);
	assert!(second.works.iter().all(|row| !first.works.contains(row)));
	assert!(store.agent_work_page("iris".into(), query).await.is_err());

	let search = WorkQuery { search: "计划 MÜNCHEN".into(), ..Default::default() };

	assert_eq!(store.work_page(search.clone()).await.unwrap().works, [first.works[0].clone()]);
	assert_eq!(store.agent_work_page("iris".into(), search).await.unwrap(), Default::default());

	let query =
		WorkQuery { filter: WorkFilter::Ready, search: "open-101".into(), ..Default::default() };

	assert_eq!(store.work_page(query).await.unwrap().works[0].id, "open-101");

	let overview = store.agent_turn_work("sage".into(), &[]).await.unwrap().unwrap();

	assert_eq!(overview.awaiting_assessment, ["open-102"]);
	assert!(overview.works.iter().all(|w| w.reason.is_none() && w.resume_condition.is_none()));
}

#[tokio::test]
async fn a_second_request_never_restores_a_revoked_material_or_a_closed_instruction() {
	let (home, store) = persistent_store();

	agents(&store).await;
	apply(&store, "sage", "venue", WorkCommand::Create { work: work("venue", "sage") }).await;
	apply(
		&store,
		"sage",
		"quote",
		WorkCommand::AddMaterial {
			material: Material {
				id: "quote".into(),
				work_id: "venue".into(),
				title: "Supplier quote".into(),
				reference: "https://example.org/offer".into(),
				sha256: None,
			},
		},
	)
	.await;

	let WorkCommand::Request { mut request } = transport_request() else { unreachable!() };

	request.instruction.material_ids = vec!["quote".into()];

	apply(&store, "sage", "grant", WorkCommand::Request { request }).await;

	let read = |store: SqliteStore| async move {
		store.agent_work_portfolio("iris".into(), Some("venue".into())).await.unwrap()
	};
	let p = read(store.clone()).await;

	assert_eq!(p.materials.len(), 1);

	let event = p.collaborations[0].instruction.event_id.unwrap();

	apply(
		&store,
		"sage",
		"withdraw",
		WorkCommand::CloseRequest {
			request_id: "transport".into(),
			instruction_id: "i1".into(),
			outcome: "cancelled".into(),
			note: "New supplier".into(),
		},
	)
	.await;
	drop(store);

	let store = SqliteStore::open_test(&home.path().join("work.db")).unwrap();

	assert_eq!(
		store.agent_work_page("iris".into(), Default::default()).await.unwrap(),
		Default::default()
	);
	assert!(read(store.clone()).await.works.is_empty());
	assert!(store.agent_turn_work("iris".into(), &[event]).await.unwrap().is_none());

	let WorkCommand::Request { mut request } = transport_request() else { unreachable!() };

	request.id = "seating".into();
	request.instruction.id = "i2".into();

	apply(&store, "sage", "new-grant", WorkCommand::Request { request }).await;

	let p = read(store.clone()).await;

	assert_eq!(p.works.len(), 1);
	assert_eq!(p.collaborations.len(), 1);
	assert_eq!(p.collaborations[0].id, "seating");
	assert!(p.materials.is_empty());

	let owner = store.agent_work_portfolio("sage".into(), Some("venue".into())).await.unwrap();

	assert_eq!(owner.collaborations.len(), 2);
	assert_eq!(owner.materials.len(), 1);
}

#[tokio::test]
async fn pausing_a_selected_assignment_fences_dispatch_and_keeps_the_external_blocker() {
	let (_home, store) = persistent_store();

	agents(&store).await;
	apply(&store, "sage", "start", WorkCommand::Assign { work: work("venue", "sage") }).await;

	let pending = || store.list_agent_wake_events("sage".into(), 10);
	let id = pending().await.unwrap()[0].id;
	let hold = |held| WorkCommand::SetHold {
		work_id: "venue".into(),
		expected_requirements: "r1".into(),
		held,
	};

	apply(&store, "sage", "pause", hold(true)).await;

	assert!(pending().await.unwrap().is_empty());
	assert!(store.begin_agent_dispatch_with_events("sage".into(), vec![id]).await.is_err());
	assert!(
		store
			.apply_work_command("sage".into(), "agent-release".into(), hold(false), false)
			.await
			.is_err()
	);

	// An in-flight receipt can return during a pause. It cannot complete the Work.
	apply(
		&store,
		"sage",
		"returned",
		WorkCommand::RecordResult { result: result("booking", "venue", "r1", "sage", None) },
	)
	.await;

	assert_eq!(
		store.work_page(WorkQuery::default()).await.unwrap().works[0].next,
		WorkNext::Paused
	);
	assert!(
		store
			.apply_work_command(
				"sage".into(),
				"new-result".into(),
				WorkCommand::Complete {
					work_id: "venue".into(),
					expected_requirements: "r1".into(),
					assessment: assessment("r1", &["booking"]),
				},
				true
			)
			.await
			.is_err()
	);

	apply(&store, "sage", "resume", hold(false)).await;

	assert_eq!(pending().await.unwrap()[0].id, id);

	apply(
		&store,
		"sage",
		"block",
		WorkCommand::SetState {
			work_id: "venue".into(),
			expected_requirements: "r1".into(),
			state: WorkState::Blocked,
			reason: Some("Venue limit is 60".into()),
			resume_condition: Some("Confirm seats for 80".into()),
		},
	)
	.await;
	apply(&store, "sage", "pause-blocked", hold(true)).await;
	apply(&store, "sage", "release-blocked", hold(false)).await;

	let current = store.work_page(WorkQuery::default()).await.unwrap().works.remove(0);

	assert_eq!(current.next, WorkNext::Blocked);
	assert_eq!(current.reason.as_deref(), Some("Venue limit is 60"));
	assert_eq!(current.resume_condition.as_deref(), Some("Confirm seats for 80"));
	assert!(pending().await.unwrap().is_empty());

	apply(
		&store,
		"sage",
		"revise",
		WorkCommand::Revise {
			work_id: "venue".into(),
			expected_requirements: "r1".into(),
			requirements: requirements("r2"),
		},
	)
	.await;

	assert!(pending().await.unwrap().is_empty());
	assert!(
		store
			.apply_work_command("sage".into(), "stale-hold".into(), hold(true), true)
			.await
			.is_err()
	);

	let revised = store.work_page(WorkQuery::default()).await.unwrap().works.remove(0);

	assert_eq!(revised.next, WorkNext::Ready);
	assert!(revised.reason.is_none() && revised.resume_condition.is_none());
}

#[tokio::test]
async fn a_late_collaboration_receipt_stays_visible_without_waking_a_paused_owner() {
	let (_home, store) = persistent_store();

	agents(&store).await;
	apply(&store, "sage", "create", WorkCommand::Create { work: work("venue", "sage") }).await;
	apply(&store, "sage", "request", transport_request()).await;

	let pending = |id: &str| store.list_agent_wake_events(id.to_owned(), 10);
	let id = pending("iris").await.unwrap()[0].id;
	let hold = |held| WorkCommand::SetHold {
		work_id: "venue".into(),
		expected_requirements: "r1".into(),
		held,
	};

	apply(&store, "sage", "pause", hold(true)).await;

	assert!(pending("iris").await.unwrap().is_empty());
	assert!(store.begin_agent_dispatch_with_events("iris".into(), vec![id]).await.is_err());

	apply(&store, "sage", "resume", hold(false)).await;

	store.begin_agent_dispatch_with_events("iris".into(), vec![id]).await.unwrap();
	store.reconcile_agent_dispatch("iris".into(), "routes-turn".into()).await.unwrap();

	apply(&store, "sage", "pause-again", hold(true)).await;
	apply(
		&store,
		"iris",
		"returned",
		WorkCommand::RecordResult { result: result("routes", "venue", "r1", "iris", Some("i1")) },
	)
	.await;

	assert!(pending("sage").await.unwrap().is_empty());
	assert_eq!(store.work_result("venue".into(), "routes".into()).await.unwrap().id, "routes");

	apply(&store, "sage", "release", hold(false)).await;

	let events = pending("sage").await.unwrap();

	assert_eq!(events.len(), 1);

	apply(&store, "sage", "pause-owner", hold(true)).await;

	assert!(
		store.begin_agent_dispatch_with_events("sage".into(), vec![events[0].id]).await.is_err()
	);
}
