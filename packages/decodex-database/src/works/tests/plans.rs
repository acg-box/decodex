use crate::works::tests::{self, SqliteStore, WorkCommand, WorkNext, WorkRequirements};
use decodex_core::work::{
	InputState, PlanChoice, PlanStep, WorkCard, WorkMapQuery, WorkNoticeKind, WorkPlan, WorkQuery,
	WorkScope,
};

pub(super) fn example() -> WorkPlan {
	let step = |key: &str, needs: &[&str]| PlanStep {
		key: key.into(),
		title: key.into(),
		goal: format!("Prepare {key}"),
		criteria: "Use confirmed costs only".into(),
		depends_on: needs.iter().map(|id| id.to_string()).collect(),
	};

	WorkPlan {
		title: "Community event".into(),
		project_id: None,
		source: "explicit user request".into(),
		steps: vec![step("Room", &[]), step("Food", &[]), step("Budget", &["Room", "Food"])],
	}
}

fn proposal() -> WorkCommand {
	WorkCommand::ProposePlan { plan: example() }
}
fn resolve(choice: PlanChoice) -> WorkCommand {
	WorkCommand::ResolvePlan { proposal_id: "offer".into(), expected_project_id: None, choice }
}

#[tokio::test]
async fn proposing_never_dispatches_and_only_the_user_can_start_the_exact_plan_once() {
	let (temp, store) = tests::persistent_store();

	tests::agents(&store).await;

	let wake = |actor: &str| store.list_agent_wake_events(actor.into(), 100);

	assert!(
		store.apply_work_command("sage".into(), "pretend".into(), proposal(), false).await.is_err()
	);

	tests::apply(&store, "sage", "offer", proposal()).await;

	assert!(store.work_status().await.unwrap().first(WorkNoticeKind::Plan).is_some());

	let map = store.work_map(WorkMapQuery::default()).await.unwrap();

	assert!(map.matches_query(&WorkMapQuery::default()));
	assert_eq!(map.proposals[0].title, example().title);
	assert!(map.draft.is_none());

	let selected = WorkMapQuery { scope: WorkScope::Plan("offer".into()), after: None };
	let exact = store.work_map(selected.clone()).await.unwrap();

	assert!(exact.matches_query(&selected));

	let draft = exact.draft.unwrap();

	assert!(map.proposals[0].matches(&draft));
	assert_eq!(draft.plan, example());
	assert!(map.page.works.is_empty() && map.links.is_empty());
	assert!(wake("sage").await.unwrap().is_empty());
	assert!(
		!map.matches_query(&WorkMapQuery { scope: WorkScope::Owner("iris".into()), after: None })
	);
	assert!(
		store
			.work_map(WorkMapQuery { scope: WorkScope::Owner("iris".into()), after: None })
			.await
			.unwrap()
			.proposals
			.is_empty()
	);

	for (agent, user) in [("sage", false), ("iris", true)] {
		assert!(
			store
				.apply_work_command(agent.into(), "review".into(), resolve(PlanChoice::Start), user)
				.await
				.is_err()
		);
	}

	assert!(wake("sage").await.unwrap().is_empty());

	drop(store);

	let store = SqliteStore::open_test(&temp.path().join("work.db")).unwrap();

	for _ in 0..2 {
		tests::apply(&store, "sage", "review", resolve(PlanChoice::Start)).await;
	}

	assert!(
		store
			.apply_work_command("sage".into(), "twice".into(), resolve(PlanChoice::Save), true)
			.await
			.is_err()
	);
	assert!(store.work_status().await.unwrap().first(WorkNoticeKind::Plan).is_none());

	let graph = store.work_map(WorkMapQuery::default()).await.unwrap();

	assert!(graph.proposals.is_empty());
	assert_eq!(graph.links.len(), 2);
	assert!(graph.links.iter().all(|l| l.state == InputState::Waiting));

	let cards = graph.page.works;

	assert_eq!(cards.len(), 3);

	let budget = cards.iter().find(|c| c.title == "Budget").unwrap();

	assert_eq!(budget.next, WorkNext::Waiting);
	assert!(graph.links.iter().all(|e| e.work_id == budget.id));

	let eligible = store.list_agent_wake_events("sage".into(), 100).await.unwrap();

	assert_eq!(eligible.len(), 2);
	assert!(eligible.iter().all(|e| !e.payload.contains("Budget")));
	assert!(store.list_agent_wake_events("iris".into(), 100).await.unwrap().is_empty());
}

#[tokio::test]
async fn save_and_dismiss_do_not_wake_the_owner() {
	for choice in [PlanChoice::Save, PlanChoice::Dismiss] {
		let (_home, store) = tests::persistent_store();

		tests::agents(&store).await;
		tests::apply(&store, "sage", "offer", proposal()).await;
		tests::apply(&store, "sage", "resolve", resolve(choice)).await;

		let map = store.work_map(WorkMapQuery::default()).await.unwrap();

		assert!(map.proposals.is_empty());
		assert_eq!(map.page.works.len(), if choice == PlanChoice::Save { 3 } else { 0 });
		assert!(store.list_agent_wake_events("sage".into(), 100).await.unwrap().is_empty());
	}
}

#[tokio::test]
async fn unknown_repeated_or_circular_inputs_never_become_a_reviewable_plan() {
	let (_home, store) = tests::persistent_store();

	tests::agents(&store).await;

	for mutator in [
		(|p: &mut WorkPlan| p.steps[0].depends_on.push("Budget".into())) as fn(&mut WorkPlan),
		|p| p.steps[2].depends_on.push("Food".into()),
		|p| p.steps[2].depends_on.push("Unknown".into()),
		|p| p.steps[1].key = "Room".into(),
		|p| p.steps[1].criteria.clear(),
		|p| p.steps.truncate(1),
		|p| p.project_id = Some("unrelated".into()),
	] {
		let mut plan = example();

		mutator(&mut plan);

		assert!(
			store
				.apply_work_command(
					"sage".into(),
					"invalid".into(),
					WorkCommand::ProposePlan { plan },
					true
				)
				.await
				.is_err()
		);
	}

	assert!(store.work_map(WorkMapQuery::default()).await.unwrap().proposals.is_empty());
}

#[tokio::test]
async fn a_saved_plan_step_cannot_bypass_plan_review() {
	let (_home, store) = tests::persistent_store();

	tests::agents(&store).await;
	tests::apply(&store, "sage", "offer", proposal()).await;
	tests::apply(&store, "sage", "save", resolve(PlanChoice::Save)).await;

	let page = store.work_page(Default::default()).await.unwrap();

	for step in page.works {
		let command = WorkCommand::Start {
			work_id: step.id,
			expected_requirements: step.requirements_id,
			reply: None,
		};

		assert!(
			store
				.apply_work_command("sage".into(), "skip-plan-review".into(), command, true)
				.await
				.is_err()
		);
	}

	assert!(store.list_agent_wake_events("sage".into(), 10).await.unwrap().is_empty());
}

#[tokio::test]
async fn saved_plan_reopens_by_title_and_assigns_only_current_instructions_once() {
	let (home, store) = tests::persistent_store();

	tests::agents(&store).await;
	tests::apply(&store, "sage", "offer", proposal()).await;
	tests::apply(&store, "sage", "save", resolve(PlanChoice::Save)).await;

	assert!(store.work_status().await.unwrap().first(WorkNoticeKind::Plan).is_none());

	drop(store);

	let store = SqliteStore::open_test(&home.path().join("work.db")).unwrap();
	let query = WorkQuery { search: "community EVENT".into(), ..Default::default() };
	let list = store.work_page(query.clone()).await.unwrap();

	assert_eq!(list.works.len(), 3);
	assert!(list.matches_query(&query));

	let room = list.works.iter().find(|w| w.title == "Room").unwrap();
	let label = room.plan.clone().unwrap();

	assert_eq!(label.id, "offer");
	assert!(!label.started);
	assert_eq!(room.next, decodex_core::work::WorkNext::Saved);
	assert_eq!(
		store.work_portfolio(Some(room.id.clone())).await.unwrap().plan,
		Some(label.clone())
	);

	for actor in ["iris", "sage"] {
		assert!(
			store
				.agent_work_page(actor.into(), WorkQuery::default())
				.await
				.unwrap()
				.works
				.is_empty()
		);
	}

	let pick = WorkMapQuery { scope: WorkScope::Plan(label.id.clone()), after: None };
	let preview = store.work_map(pick.clone()).await.unwrap();

	assert!(preview.matches_query(&pick));
	assert!(!preview.matches_query(&WorkMapQuery::default()));
	assert!(
		!preview
			.matches_query(&WorkMapQuery { scope: WorkScope::Plan("other".into()), after: None })
	);

	let old = preview.start.unwrap();

	assert_eq!(old.assignments.len(), 3);

	let start = |revision| WorkCommand::StartPlan {
		proposal_id: label.id.clone(),
		expected_project_id: None,
		expected_revision: revision,
	};

	revise_room_capacity(&store, room).await;

	assert!(
		store
			.apply_work_command("sage".into(), "old".into(), start(old.revision), true)
			.await
			.is_err()
	);

	let current = store.work_map(pick.clone()).await.unwrap().start.unwrap();

	assert!(current.assignments.iter().any(|a| a.goal == "Check capacity for 80"));

	let command = start(current.revision);

	for (agent, user) in [("sage", false), ("iris", true)] {
		assert!(
			store
				.apply_work_command(agent.into(), "wrong".into(), command.clone(), user)
				.await
				.is_err()
		);
	}

	assert!(store.list_agent_wake_events("sage".into(), 100).await.unwrap().is_empty());

	for _ in 0..2 {
		tests::apply(&store, "sage", "start", command.clone()).await;
	}

	let map = store.work_map(pick.clone()).await.unwrap();

	assert!(map.start.is_none() && map.matches_query(&pick));
	assert_eq!(
		map.page.works.iter().filter(|c| c.next == decodex_core::work::WorkNext::Assigned).count(),
		2
	);
	assert!(map.page.works.iter().all(|w| w.plan.as_ref().unwrap().started));

	let queued = store.list_agent_wake_events("sage".into(), 100).await.unwrap();

	assert_eq!(queued.len(), 2);
	assert!(queued.iter().any(|e| e.payload.contains("Check capacity for 80")));
	assert!(
		!queued.iter().any(|e| e.payload.contains("Budget") || e.payload.contains("Prepare Room"))
	);
	assert!(
		store
			.apply_work_command(
				"sage".into(),
				"again".into(),
				start(store.work_status().await.unwrap().revision),
				true
			)
			.await
			.is_err()
	);
	assert!(store.agent_work_page("sage".into(), query).await.unwrap().works.is_empty());
}

async fn revise_room_capacity(store: &SqliteStore, room: &WorkCard) {
	tests::apply(
		store,
		"sage",
		"change",
		WorkCommand::Revise {
			work_id: room.id.clone(),
			expected_requirements: room.requirements_id.clone(),
			requirements: WorkRequirements {
				id: "r2".into(),
				goal: "Check capacity for 80".into(),
				criteria: "Use the fire code limit.".into(),
				source: "updated attendance".into(),
			},
		},
	)
	.await;
}

#[tokio::test]
async fn removing_a_project_keeps_its_plans_without_inheriting_scope_or_stale_approval() {
	let (temp, store) = tests::persistent_store();

	tests::agents(&store).await;

	for (project, owner) in [("meeting", "sage"), ("tour", "iris")] {
		store
			.register_project(project.into(), project.into(), format!("/{project}"))
			.await
			.unwrap();
		store.set_project_lead(project.into(), owner.into()).await.unwrap();
	}

	let draft = |project: &str| WorkCommand::ProposePlan {
		plan: WorkPlan { project_id: Some(project.into()), ..example() },
	};
	let project_view =
		|id: &str| WorkMapQuery { scope: WorkScope::Project(id.into()), after: None };
	let by_id = WorkMapQuery { scope: WorkScope::Plan("food".into()), after: None };
	let save = |id: &str, project: Option<&str>| WorkCommand::ResolvePlan {
		proposal_id: id.into(),
		expected_project_id: project.map(str::to_string),
		choice: PlanChoice::Save,
	};

	assert!(
		store
			.apply_work_command("iris".into(), "other".into(), draft("meeting"), true)
			.await
			.is_err()
	);

	tests::apply(&store, "sage", "food", draft("meeting")).await;
	tests::apply(&store, "sage", "room", draft("meeting")).await;
	tests::apply(&store, "iris", "trip", draft("tour")).await;
	tests::apply(&store, "sage", "saved", save("food", Some("meeting"))).await;

	let before = store.work_map(project_view("meeting")).await.unwrap();

	assert!(before.matches_query(&project_view("meeting")));
	assert_eq!(before.proposals.len(), 1);
	assert_eq!(before.proposals[0].id, "room");
	assert_eq!(before.page.works.len(), 3);

	let stamp = store.work_map(by_id.clone()).await.unwrap().start.unwrap().revision;
	let start = |project: Option<&str>| WorkCommand::StartPlan {
		proposal_id: "food".into(),
		expected_project_id: project.map(str::to_string),
		expected_revision: stamp,
	};

	store.delete_project("meeting".into(), None).await.unwrap();

	drop(store);

	let store = SqliteStore::open_test(&temp.path().join("work.db")).unwrap();

	store.register_project("meeting".into(), "Other".into(), "/other".into()).await.unwrap();
	store.set_project_lead("meeting".into(), "sage".into()).await.unwrap();

	let empty = store.work_map(project_view("meeting")).await.unwrap();

	assert!(empty.page.works.is_empty() && empty.proposals.is_empty());

	let unaffected = store.work_map(project_view("tour")).await.unwrap();

	assert_eq!(unaffected.proposals.len(), 1);
	assert_eq!(unaffected.proposals[0].id, "trip");

	let all = store.work_map(Default::default()).await.unwrap();

	assert!(all.proposals.iter().any(|p| p.id == "room" && p.project_id.is_none()));

	let saved = store.work_map(by_id.clone()).await.unwrap();

	assert!(saved.matches_query(&by_id));
	assert!(saved.page.works.iter().all(|c| c.project_id.is_none()));

	for old in [save("room", Some("meeting")), start(Some("meeting"))] {
		assert!(store.apply_work_command("sage".into(), "stale".into(), old, true).await.is_err());
	}

	assert!(store.list_agent_wake_events("sage".into(), 100).await.unwrap().is_empty());

	tests::apply(&store, "sage", "detached", start(None)).await;
	tests::apply(&store, "sage", "another", save("room", None)).await;

	assert_eq!(store.list_agent_wake_events("sage".into(), 100).await.unwrap().len(), 2);
	assert!(store.list_agent_wake_events("iris".into(), 100).await.unwrap().is_empty());
}

#[tokio::test]
async fn plan_reminders_read_only_headers_and_open_the_exact_draft_even_with_many_pending() {
	let (_home, store) = tests::persistent_store();

	tests::agents(&store).await;

	let last = 7;

	for i in 0..=last {
		tests::apply(&store, "sage", &format!("offer-{i}"), proposal()).await;
	}

	let all = store.work_map(WorkMapQuery::default()).await.unwrap();

	assert_eq!(all.proposals.len(), last + 1);
	assert!(all.draft.is_none());
	assert!(!serde_json::to_string(&all).unwrap().contains("Use confirmed costs only"));

	let status = store.work_status().await.unwrap();
	let target = status.notices.last().unwrap();

	assert_eq!(target.kind, WorkNoticeKind::Plan);
	assert_eq!(target.target, format!("offer-{last}"));

	let query = WorkMapQuery { scope: WorkScope::Plan(target.target.clone()), after: None };
	let exact = store.work_map(query.clone()).await.unwrap();

	assert!(exact.matches_query(&query));
	assert!(exact.proposals.is_empty());
	assert_eq!(exact.draft.as_ref().unwrap().id, target.target);
	assert!(all.proposals[last].matches(exact.draft.as_ref().unwrap()));
	assert!(exact.page.works.is_empty() && exact.start.is_none());
	assert!(
		!exact
			.matches_query(&WorkMapQuery { scope: WorkScope::Plan("offer-0".into()), after: None })
	);
	assert_eq!(store.work_status().await.unwrap(), status);
}
