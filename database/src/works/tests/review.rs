use super::*;

async fn assistant(store: &SqliteStore) {
	store
		.create_assistant(AgentWorkItem {
			id: "assistant".into(),
			parent_goal_id: None,
			kind: AgentWorkKind::Goal,
			title: "Assistant".into(),
			instructions: "Keep the user informed".into(),
			codex_thread_id: None,
			active_turn_id: None,
			status: AgentWorkStatus::Wait,
			dispatch_state: AgentDispatchState::Idle,
			next_check_at_micros: None,
			created_at_micros: 1,
			updated_at_micros: 1,
		})
		.await
		.unwrap();
}

fn share(agent: &str, shared: bool) -> WorkCommand {
	WorkCommand::ShareOverview {
		work_id: "venue".into(),
		expected_requirements: "r1".into(),
		assistant_id: agent.into(),
		shared,
	}
}
fn ask() -> WorkCommand {
	WorkCommand::AskDecision {
		id: "capacity".into(),
		work_id: "venue".into(),
		expected_requirements: "r1".into(),
		question: "Should we include the 20 additional campers?".into(),
	}
}
fn answer() -> WorkCommand {
	WorkCommand::AnswerDecision {
		id: "capacity".into(),
		work_id: "venue".into(),
		expected_requirements: "r1".into(),
		answer: "Include all 80 campers.".into(),
	}
}
fn decisions() -> WorkQuery {
	WorkQuery { filter: WorkFilter::Decision, ..Default::default() }
}

#[tokio::test]
async fn assistant_grants_are_revision_bound_header_only_and_never_injected_into_chat() {
	let (_home, store) = persistent_store();
	agents(&store).await;
	assistant(&store).await;
	for i in 0..102 {
		let id = format!("other-{i}");
		apply(&store, "iris", &id, WorkCommand::Create { work: work(&id, "iris") }).await;
	}
	apply(&store, "sage", "venue", WorkCommand::Create { work: work("venue", "sage") }).await;
	apply(
		&store,
		"sage",
		"venue-block",
		WorkCommand::SetState {
			work_id: "venue".into(),
			expected_requirements: "r1".into(),
			state: WorkState::Blocked,
			reason: Some("Personal contact information".into()),
			resume_condition: Some("Get family details".into()),
		},
	)
	.await;
	apply(&store, "sage", "ask", ask()).await;
	let page = || store.assistant_work_page("assistant".into(), WorkQuery::default());
	assert!(page().await.unwrap().works.is_empty());
	for (actor, grant, user) in
		[("sage", "assistant", false), ("iris", "assistant", true), ("sage", "iris", true)]
	{
		assert!(
			store
				.apply_work_command(actor.into(), "share".into(), share(grant, true), user)
				.await
				.is_err()
		);
	}
	apply(&store, "sage", "share", share("assistant", true)).await;
	let shared = page().await.unwrap();
	assert_eq!(shared.works.len(), 1);
	assert!(shared.next_after.is_none());
	let card = &shared.works[0];
	assert_eq!(card.next, WorkNext::Decision);
	assert_eq!(card.title, "venue");
	assert!(
		card.reason.is_none()
			&& card.question.is_none()
			&& card.resume_condition.is_none()
			&& card.result_id.is_none()
	);
	assert!(
		store
			.agent_work_page("assistant".into(), WorkQuery::default())
			.await
			.unwrap()
			.works
			.is_empty()
	);
	let detail =
		store.agent_work_portfolio("assistant".into(), Some("venue".into())).await.unwrap();
	assert!(detail.works.is_empty() && detail.decisions.is_empty() && detail.materials.is_empty());
	let turn = store.agent_turn_work("assistant".into(), &[]).await.unwrap().unwrap();
	assert!(turn.works.is_empty() && turn.decisions.is_empty());
	let local = store.work_portfolio(Some("venue".into())).await.unwrap();
	assert_eq!(local.overview_grants[0].assistant_id, "assistant");
	assert_eq!(store.work_page(WorkQuery::default()).await.unwrap().works[0].id, "venue");
	let owner = store.agent_work_portfolio("sage".into(), Some("venue".into())).await.unwrap();
	assert!(owner.overview_grants.is_empty());
	assert_eq!(owner.decisions.len(), 1);
	apply(&store, "sage", "unshare", share("assistant", false)).await;
	assert!(page().await.unwrap().works.is_empty());
	// Replaying the old grant receipt cannot restore a revoked permission.
	apply(&store, "sage", "share", share("assistant", true)).await;
	assert!(page().await.unwrap().works.is_empty());
	apply(&store, "sage", "share-again", share("assistant", true)).await;
	apply(
		&store,
		"sage",
		"revision",
		WorkCommand::Revise {
			work_id: "venue".into(),
			expected_requirements: "r1".into(),
			requirements: requirements("r2"),
		},
	)
	.await;
	assert!(page().await.unwrap().works.is_empty());
	assert!(store.work_page(decisions()).await.unwrap().works.is_empty());
	assert!(store.apply_work_command("sage".into(), "stale".into(), answer(), true).await.is_err());
	let current = store.work_portfolio(Some("venue".into())).await.unwrap();
	assert!(current.overview_grants.is_empty());
	assert_eq!(current.decisions[0].requirements_id, "r1");
}

#[tokio::test]
async fn only_the_user_can_answer_and_the_answer_does_not_complete_or_dispatch() {
	let (home, store) = persistent_store();
	agents(&store).await;
	apply(&store, "sage", "venue", WorkCommand::Create { work: work("venue", "sage") }).await;
	apply(
		&store,
		"sage",
		"receipt",
		WorkCommand::RecordResult { result: result("itinerary", "venue", "r1", "sage", None) },
	)
	.await;
	store.apply_work_command("sage".into(), "ask".into(), ask(), false).await.unwrap();
	let finish = WorkCommand::Complete {
		work_id: "venue".into(),
		expected_requirements: "r1".into(),
		assessment: assessment("r1", &["itinerary"]),
	};
	assert!(
		store
			.apply_work_command("sage".into(), "finish".into(), finish.clone(), false)
			.await
			.is_err()
	);
	assert!(
		store.apply_work_command("sage".into(), "answer".into(), answer(), false).await.is_err()
	);
	assert!(
		store.apply_work_command("iris".into(), "answer".into(), answer(), true).await.is_err()
	);
	assert!(store.agent_work_page("iris".into(), decisions()).await.unwrap().works.is_empty());
	drop(store);
	let store = SqliteStore::open_test(&home.path().join("work.db")).unwrap();
	let pending = store.work_page(decisions()).await.unwrap();
	assert!(pending.works[0].question.as_ref().unwrap().contains("20 additional"));
	apply(&store, "sage", "answer", answer()).await;
	apply(&store, "sage", "answer", answer()).await;
	assert!(
		store.apply_work_command("sage".into(), "different".into(), answer(), true).await.is_err()
	);
	let current = store.agent_work_portfolio("sage".into(), Some("venue".into())).await.unwrap();
	assert_eq!(current.works[0].state, WorkState::Open);
	assert_eq!(current.decisions.len(), 1);
	assert_eq!(current.decisions[0].answer.as_deref(), Some("Include all 80 campers."));
	assert!(store.work_page(decisions()).await.unwrap().works.is_empty());
	assert!(store.list_agent_wake_events("sage".into(), 100).await.unwrap().is_empty());
	apply(&store, "sage", "finish", finish).await;
}

#[tokio::test]
async fn keeping_a_response_is_user_only_atomic_and_never_dispatches() {
	use decodex_core::work::KeptResponse;
	let (_home, store) = persistent_store();
	agents(&store).await;
	let source = KeptResponse {
		id: "response".into(),
		project_id: None,
		title: "Review venue".into(),
		criteria: "Check the seating plan".into(),
		thread_id: "sage".into(),
		turn_id: "turn".into(),
		item_id: "answer".into(),
		excerpt: "The hall has 78 seats".into(),
	};
	let command = || WorkCommand::KeepResponse { response: source.clone() };
	assert!(
		store
			.apply_work_command("sage".into(), "automatic".into(), command(), false)
			.await
			.is_err()
	);
	assert!(
		store.apply_work_command("iris".into(), "other".into(), command(), true).await.is_err()
	);
	assert!(
		store
			.apply_work_command(
				"sage".into(),
				"wrong-project".into(),
				WorkCommand::KeepResponse {
					response: KeptResponse { project_id: Some("other".into()), ..source.clone() }
				},
				true
			)
			.await
			.is_err()
	);
	assert!(store.work_page(WorkQuery::default()).await.unwrap().works.is_empty());
	apply(&store, "sage", "keep", command()).await;
	apply(&store, "sage", "keep", command()).await;
	let view = store.work_portfolio(Some("response".into())).await.unwrap();
	assert_eq!(view.works.len(), 1);
	assert_eq!(view.results.len(), 1);
	assert_eq!(view.awaiting_assessment, ["response"]);
	assert_eq!(view.results[0].summary, source.excerpt);
	assert!(store.list_agent_wake_events("sage".into(), 10).await.unwrap().is_empty());
	// Force a Result ID collision after the Work insert. The insert must roll back too.
	apply(
		&store,
		"sage",
		"old-result",
		WorkCommand::RecordResult { result: result("occupied", "response", "r1", "sage", None) },
	)
	.await;
	assert!(
		store
			.apply_work_command(
				"sage".into(),
				"collision".into(),
				WorkCommand::KeepResponse {
					response: KeptResponse { id: "occupied".into(), ..source }
				},
				true
			)
			.await
			.is_err()
	);
	assert!(store.work_portfolio(Some("occupied".into())).await.unwrap().works.is_empty());
}
