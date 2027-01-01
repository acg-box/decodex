//! Work tools enforce user authority and exact artifact identity across Projects.
use std::{fs, iter, path::Path};

use sha2::{Digest as _, Sha256};

use crate::{
	agent::tests::{self, AgentCoordinator, AgentError, EnqueueAgentEvent, Value},
	work_portfolio,
};
use decodex_core::work::{
	Material, NativeContribution, ResultSource, Work, WorkAssessment, WorkCommand,
	WorkRequirements, WorkResult, WorkState,
};

async fn manage(
	agent: &mut AgentCoordinator,
	command_id: &str,
	command: WorkCommand,
) -> Result<Value, AgentError> {
	let caller = agent
		.store
		.get_agent_work_item("sage".into())
		.await
		.expect("Project and Work qualification fixture");

	agent
		.tool(
			&caller,
			"work_manage",
			&serde_json::json!({"commandId":command_id,"command":command}),
		)
		.await
}

#[tokio::test]
async fn first_user_message_can_start_work_and_closed_work_does_not_reactivate_it() {
	let (mut agent, mut sent, _home) = tests::fixture().await;

	AgentCoordinator::create_conversation(
		&agent.store,
		"sage",
		EnqueueAgentEvent {
			source_event_id: "first".into(),
			work_item_id: "sage".into(),
			event_kind: "user_message".into(),
			payload: serde_json::json!({"source":"user","text":"Track the review as Work."})
				.to_string(),
		},
		None,
	)
	.await
	.unwrap();

	agent.wake_pending().await.unwrap();

	let first =
		iter::from_fn(|| sent.try_recv().ok()).find(|r| r["method"] == "turn/start").unwrap();

	assert_eq!(first["params"]["additionalContext"], serde_json::json!({}));

	let caller = agent.store.get_agent_work_item("sage".into()).await.unwrap();
	let context = agent.tool(&caller, "work_read", &serde_json::json!({})).await.unwrap();
	let event = context["decisionEvents"][0]["eventId"].as_i64().unwrap();
	let work = Work {
		id: "review".into(),
		project_id: None,
		owner_agent_id: context["nativeIdentity"]["agentId"].as_str().unwrap().into(),
		title: "Review".into(),
		requirements: WorkRequirements {
			id: "r1".into(),
			goal: "Review the proposal".into(),
			criteria: "Record findings".into(),
			source: format!("event:{event}"),
		},
		state: WorkState::Open,
		reason: None,
		resume_condition: None,
		user_hold: false,
		assessment: None,
	};
	let created = manage(&mut agent, "create", WorkCommand::Create { work }).await.unwrap();

	assert!(created["completion"].is_string());

	for key in ["nativePrompt", "nativeTaskName", "nativeSpawnInstructions"] {
		assert!(created.get(key).is_none());
	}

	let contribution = NativeContribution {
		id: "review-cost".into(),
		work_id: "review".into(),
		requirements_id: "r1".into(),
		instruction: "Check the estimates.".into(),
		child_thread_id: None,
		parent_turn_id: None,
		parent_item_id: None,
	};
	let prepared = manage(
		&mut agent,
		"prepare",
		WorkCommand::PrepareSubagent { contribution: contribution.clone() },
	)
	.await
	.unwrap();

	assert_eq!(prepared["nativePrompt"], contribution.native_prompt());
	assert_eq!(prepared["nativeTaskName"], contribution.native_task_name());
	assert!(prepared["nativeSpawnInstructions"].is_string());

	for input in ["Continue", "Report your progress"] {
		tests::complete(&mut agent, "sage").await;

		agent.enqueue_user_message("sage", input, input).await.unwrap();
		agent.wake_pending().await.unwrap();

		let requests = iter::from_fn(|| sent.try_recv().ok()).collect::<Vec<_>>();
		let turn = requests.iter().find(|r| r["method"] == "turn/start").unwrap();
		let context = &turn["params"]["additionalContext"];
		let overview = &context["decodex_current_work"];
		let headers: Value = serde_json::from_str(overview["value"].as_str().unwrap()).unwrap();

		assert!(requests.iter().all(|r| r["method"] != "thread/inject_items"));
		assert_eq!(turn["params"]["input"][0]["text"], input);
		assert_eq!(context["decodex_agent_work"]["kind"], "application");
		assert_eq!(overview["kind"], "untrusted");
		assert_eq!(headers["works"][0]["id"], "review");
	}

	manage(
		&mut agent,
		"cancel",
		WorkCommand::SetState {
			work_id: "review".into(),
			expected_requirements: "r1".into(),
			state: WorkState::Cancelled,
			reason: Some("No longer required".into()),
			resume_condition: None,
		},
	)
	.await
	.unwrap();

	let (plain, updates) = agent.dispatch_input(&caller, "New question", &[], false).await.unwrap();

	assert_eq!(plain["additionalContext"], serde_json::json!({}));
	assert!(updates.is_empty());
	assert_eq!(
		agent.store.work_portfolio(None).await.unwrap().works[0].state,
		WorkState::Cancelled
	);
}

#[tokio::test]
async fn four_works_in_two_projects_share_an_agent_without_sharing_results() {
	qualify_projects(false).await;
}

#[tokio::test]
#[ignore = "requires the LayerFS CLI in DECODEX_TEST_LAYERFS_BINARY"]
async fn layerfs_pins_inputs_and_results_across_projects_and_recovers_a_missing_export() {
	qualify_projects(true).await;
}

async fn qualify_projects(files: bool) {
	let home = tempfile::tempdir().unwrap();
	let cwd = home.path().canonicalize().unwrap();
	let (mut agent, _sent, service_home) = tests::fixture_with_history(serde_json::json!({
		"opaque thread/1": {"thread":{"id":"opaque thread/1","cwd":cwd,"turns":[
			{"id":"venue-turn","status":"completed","items":[{"id":"venue-note","type":"agentMessage","text":"Public venue evidence","phase":"final_answer"}]}
		]}}
	}))
	.await;

	agent.config.cwd = Some(cwd.display().to_string());

	agent
		.start_agent("sage", "Plan the market and trip")
		.await
		.expect("Project and Work qualification fixture");

	tests::complete(&mut agent, "sage").await;

	agent
		.enqueue_user_message(
			"sage",
			"decision",
			"Prepare four separate outcomes for the market and trip",
		)
		.await
		.expect("Project and Work qualification fixture");
	agent.wake_pending().await.expect("Project and Work qualification fixture");

	let decision = agent
		.store
		.list_agent_events_for_turn(
			"sage".into(),
			agent
				.store
				.get_agent_work_item("sage".into())
				.await
				.expect("Project and Work qualification fixture")
				.active_turn_id
				.expect("Project and Work qualification fixture"),
			100,
		)
		.await
		.expect("Project and Work qualification fixture")
		.into_iter()
		.find(|e| e.event_kind == "user_message")
		.expect("Project and Work qualification fixture");

	// A shared service can subsequently route another Agent from a different directory.
	agent.config.cwd = Some(service_home.path().display().to_string());

	create_four_works(&mut agent, decision.id).await;
	qualify_result_isolation(&mut agent, home.path(), files).await;

	let state =
		agent.store.work_portfolio(None).await.expect("Project and Work qualification fixture");

	assert_eq!(state.works.len(), 4);
	assert_eq!(state.works.iter().filter(|w| w.state == WorkState::Completed).count(), 1);
	assert!(state.works.iter().all(|w| w.owner_agent_id == "sage"));

	let caller = agent
		.store
		.get_agent_work_item("sage".into())
		.await
		.expect("Project and Work qualification fixture");

	for retired in ["agent_create_work", "agent_create_manager", "agent_create_goal"] {
		assert!(agent.tool(&caller, retired, &serde_json::json!({})).await.is_err());
	}

	assert!(
		super::super::tools()
			.as_array()
			.expect("Project and Work qualification fixture")
			.iter()
			.all(|s| !matches!(
				s["name"].as_str(),
				Some(
					"agent_create_work"
						| "agent_continue_worker"
						| "agent_create_manager"
						| "agent_create_goal"
				)
			))
	);
}

async fn create_four_works(agent: &mut AgentCoordinator, decision: i64) {
	for project in ["market", "trip"] {
		agent
			.store
			.register_project(project.into(), project.into(), format!("/{project}"))
			.await
			.expect("Project and Work qualification fixture");
	}
	for (id, project) in
		[("venue", "market"), ("insurance", "market"), ("route", "trip"), ("hotel", "trip")]
	{
		let work = Work {
			id: id.into(),
			project_id: Some(project.into()),
			owner_agent_id: "sage".into(),
			title: id.into(),
			requirements: WorkRequirements {
				id: format!("{id}-r1"),
				goal: format!("Research {id}"),
				criteria: "Return a sourced recommendation, not a purchase".into(),
				source: format!("event:{}", decision),
			},
			state: WorkState::Open,
			reason: None,
			resume_condition: None,
			user_hold: false,
			assessment: None,
		};

		manage(agent, &format!("create-{id}"), WorkCommand::Create { work })
			.await
			.expect("Project and Work qualification fixture");
	}
}

async fn qualify_result_isolation(agent: &mut AgentCoordinator, home: &Path, files: bool) {
	let path = home.join("venue.txt");

	fs::write(&path, "Public venue evidence").expect("Project and Work qualification fixture");

	let digest = Sha256::digest(b"Public venue evidence")
		.iter()
		.map(|b| format!("{b:02x}"))
		.collect::<String>();
	let result = WorkResult {
		id: "venue-result".into(),
		work_id: "venue".into(),
		requirements_id: "venue-r1".into(),
		instruction_id: None,
		native_contribution_id: None,
		agent_id: "sage".into(),
		summary: "A suitable public venue".into(),
		source: if files {
			ResultSource::Artifact { path: path.display().to_string(), sha256: digest.clone() }
		} else {
			ResultSource::NativeItem {
				thread_id: "opaque thread/1".into(),
				turn_id: "venue-turn".into(),
				item_id: "venue-note".into(),
			}
		},
		limits: "Research only; no reservation".into(),
	};
	let foreign_path = Path::new(agent.config.cwd.as_deref().unwrap()).join("foreign-evidence.txt");

	fs::write(&foreign_path, "Public venue evidence").unwrap();

	if files {
		let material = Material {
			id: "leaflet".into(),
			work_id: "venue".into(),
			title: "Public leaflet".into(),
			reference: path.display().to_string(),
			sha256: Some(digest),
		};

		manage(agent, "input", WorkCommand::AddMaterial { material }).await.unwrap();

		let saved = agent.store.work_portfolio(Some("venue".into())).await.unwrap();

		assert_ne!(Path::new(&saved.materials[0].reference), path);

		fs::remove_file(&saved.materials[0].reference).unwrap();
		work_portfolio::read(&agent.store, "venue", None, 0).await;

		assert_eq!(
			fs::read_to_string(&saved.materials[0].reference).unwrap(),
			"Public venue evidence"
		);

		let mut foreign = result.clone();
		let ResultSource::Artifact { path: reference_path, .. } = &mut foreign.source else {
			unreachable!()
		};

		*reference_path = foreign_path.display().to_string();

		assert!(
			manage(agent, "outside", WorkCommand::RecordResult { result: foreign }).await.is_err()
		);
	}

	manage(agent, "record-result", WorkCommand::RecordResult { result: result.clone() })
		.await
		.expect("Project and Work qualification fixture");

	fs::write(path, "Changed venue evidence").expect("Project and Work qualification fixture");

	manage(agent, "record-result", WorkCommand::RecordResult { result: result.clone() })
		.await
		.expect("an exact committed receipt survives a later artifact change");

	if files {
		let mut changed = result;

		changed.id = "changed-result".into();

		assert!(
			manage(agent, "changed-result", WorkCommand::RecordResult { result: changed })
				.await
				.is_err()
		);
	}

	assert!(
		manage(
			agent,
			"foreign-result",
			WorkCommand::Complete {
				work_id: "hotel".into(),
				expected_requirements: "hotel-r1".into(),
				assessment: WorkAssessment {
					input_check_ids: vec![],
					requirements_id: "hotel-r1".into(),
					result_ids: vec!["venue-result".into()],
					summary: "Wrongly reused venue".into(),
					limits: "No hotel proof".into()
				}
			}
		)
		.await
		.is_err()
	);

	fs::write(home.join("venue.txt"), "Public venue evidence")
		.expect("Project and Work qualification fixture");

	review_venue(agent, home, files).await;
}

async fn review_venue(agent: &mut AgentCoordinator, home: &Path, files: bool) {
	let command = WorkCommand::Complete {
		work_id: "venue".into(),
		expected_requirements: "venue-r1".into(),
		assessment: WorkAssessment {
			input_check_ids: vec![],
			requirements_id: "venue-r1".into(),
			result_ids: vec!["venue-result".into()],
			summary: "Venue research meets the request".into(),
			limits: "No reservation".into(),
		},
	};
	let id = "complete-venue";
	let review = manage(agent, id, command.clone()).await.unwrap();

	assert_eq!(review["recorded"], false);
	assert_eq!(review["goal"], "Research venue");
	assert_eq!(review["results"][0]["excerpt"], "Public venue evidence");
	assert_eq!(review["results"][0]["resultId"], "venue-result");
	assert!(review["reviewId"].is_string());

	let caller = agent.store.get_agent_work_item("sage".into()).await.unwrap();
	let mut confirm =
		serde_json::json!({"commandId":id,"command":command,"reviewId":review["reviewId"]});
	let path = home.join("venue.txt");

	fs::write(&path, "Unreviewed file").unwrap();

	if files {
		let original =
			agent.store.work_result("venue".into(), "venue-result".into()).await.unwrap();
		let ResultSource::Artifact { path: export, .. } = &original.source else { unreachable!() };

		assert_ne!(Path::new(export), path);
		assert_eq!(fs::read_to_string(export).unwrap(), "Public venue evidence");

		fs::remove_file(export).unwrap();

		agent.verify_work_result("sage", &original).await.unwrap();

		assert_eq!(fs::read_to_string(export).unwrap(), "Public venue evidence");
	}

	agent
		.store
		.apply_work_command(
			"sage".into(),
			"ask".into(),
			WorkCommand::AskDecision {
				id: "period".into(),
				work_id: "venue".into(),
				expected_requirements: "venue-r1".into(),
				question: "Which month?".into(),
			},
			false,
		)
		.await
		.unwrap();

	assert!(agent.work_tool(&caller, "work_manage", &confirm).await.is_err());

	agent
		.store
		.apply_work_command(
			"sage".into(),
			"answer".into(),
			WorkCommand::AnswerDecision {
				id: "period".into(),
				work_id: "venue".into(),
				expected_requirements: "venue-r1".into(),
				answer: "May".into(),
			},
			true,
		)
		.await
		.unwrap();

	let updated = agent.work_tool(&caller, "work_manage", &confirm).await.unwrap();

	assert_eq!(updated["recorded"], false);
	assert_eq!(updated["changed"], true);
	assert_eq!(updated["decisions"][0]["answer"], "May");
	assert_ne!(review["reviewId"], updated["reviewId"]);
	assert!(agent.store.work_portfolio(Some("venue".into())).await.unwrap().acceptances.is_empty());

	confirm["reviewId"] = updated["reviewId"].clone();
	confirm["command"]["assessment"]["summary"] =
		"The May options meet the cost and capacity criteria.".into();

	assert_eq!(agent.work_tool(&caller, "work_manage", &confirm).await.unwrap()["recorded"], true);

	fs::remove_file(path).unwrap();

	assert_eq!(agent.work_tool(&caller, "work_manage", &confirm).await.unwrap()["recorded"], true);
	assert_eq!(
		agent.store.work_portfolio(Some("venue".into())).await.unwrap().acceptances.len(),
		1
	);
}
