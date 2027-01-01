mod observations;

use crate::works::tests::{
	self, SqliteStore, WorkCommand, WorkFilter, WorkNext, WorkPortfolio, WorkQuery, WorkState,
};
use decodex_core::work::{
	InputEvidence, InputState, WORK_PAGE_SIZE, WorkMapQuery, WorkNoticeKind, WorkPage, WorkScope,
};

fn link(target: &str, source: &str, required: bool) -> WorkCommand {
	WorkCommand::LinkInput {
		id: format!("{target}-{source}"),
		work_id: target.into(),
		expected_requirements: "r1".into(),
		input_work_id: source.into(),
		expected_input_requirements: "r1".into(),
		required,
	}
}

fn check(target: &str, source: &str, revision: &str, evidence: InputEvidence) -> WorkCommand {
	WorkCommand::CheckInput {
		work_id: target.into(),
		expected_requirements: "r1".into(),
		link_id: format!("{target}-{source}"),
		expected_input_requirements: revision.into(),
		evidence,
		assessment: format!("Checked {source} against the required capacity."),
	}
}

fn used(id: &str) -> InputEvidence {
	InputEvidence::Result { id: id.into(), feedback_id: None }
}

fn finish(id: &str, revision: &str, checks: Vec<String>) -> WorkCommand {
	let mut a = tests::assessment(revision, &[&format!("{id}-{revision}")]);

	a.input_check_ids = checks;

	WorkCommand::Complete {
		work_id: id.into(),
		expected_requirements: revision.into(),
		assessment: a,
	}
}

fn checked(p: &WorkPortfolio) -> Vec<String> {
	p.input_gates.iter().map(|gate| gate.check_id.clone().unwrap()).collect()
}

async fn evidence(store: &SqliteStore, id: &str, actor: &str, revision: &str) {
	let result = tests::result(&format!("{id}-{revision}"), id, revision, actor, None);

	tests::apply(
		store,
		actor,
		&format!("record-{id}-{revision}"),
		WorkCommand::RecordResult { result },
	)
	.await;
}

async fn selected(store: &SqliteStore, id: &str) -> WorkPortfolio {
	store.work_portfolio(Some(id.into())).await.unwrap()
}

async fn refuse(store: &SqliteStore, actor: &str, id: &str, cmd: WorkCommand) {
	assert!(
		store.apply_work_command(actor.into(), id.into(), cmd, true).await.is_err(),
		"accepted {id}"
	);
}

#[tokio::test]
async fn work_map_limits_to_the_authorized_scope_before_paging_and_never_invents_an_edge() {
	let (_home, store) = tests::persistent_store();

	tests::agents(&store).await;

	for i in 0..101 {
		let id = format!("article-{i:03}");

		tests::apply(&store, "iris", &id, WorkCommand::Create { work: tests::work(&id, "iris") })
			.await;
	}
	for id in ["survey", "text", "charts"] {
		tests::apply(&store, "sage", id, WorkCommand::Create { work: tests::work(id, "sage") })
			.await;
	}

	tests::apply(&store, "sage", "use-data", link("charts", "survey", true)).await;
	tests::apply(&store, "sage", "context", link("text", "survey", false)).await;
	tests::apply(&store, "sage", "other-source", link("charts", "article-000", true)).await;

	let query = WorkMapQuery { scope: WorkScope::Owner("sage".into()), after: None };
	let map = store.work_map(query.clone()).await.unwrap();

	assert!(map.matches_query(&query));
	assert_eq!(map.page.works.len(), 3);
	assert_eq!(map.page.next_after, None);
	assert_eq!(map.links.len(), 2);
	assert_eq!(map.links[0].input_work_id, "survey");
	assert_eq!(map.links[0].work_id, "charts");
	assert_eq!(map.links[0].state, InputState::Waiting);
	assert_eq!(map.links[1].state, InputState::Reference);
	assert!(map.more_links);
	assert!(!serde_json::to_string(&map).unwrap().contains("article-"));

	let by_project = WorkMapQuery { scope: WorkScope::Project("elsewhere".into()), after: None };

	assert!(store.work_map(by_project.clone()).await.unwrap().page.works.is_empty());
	assert!(!map.matches_query(&by_project));

	let first = store.work_map(Default::default()).await.unwrap();

	assert_eq!(first.page.works.len(), 100);
	// Show the active chain before unrelated ready items, but don't change
	// the user's regular list or promote optional references.
	assert_eq!(first.links.len(), 2);
	assert!(first.links.iter().all(|link| link.state == InputState::Waiting));
	assert!(first.page.works.iter().any(|w| w.id == "charts"));
	assert!(!first.page.works.iter().any(|w| w.id == "text"));

	let ordinary = store.work_page(Default::default()).await.unwrap();

	assert!(!ordinary.works.iter().any(|w| w.id == "charts"));
	assert!(first.more_links);

	let rest = WorkMapQuery { scope: WorkScope::All, after: first.page.next_after };
	let second = store.work_map(rest.clone()).await.unwrap();

	assert!(second.matches_query(&rest));
	assert_eq!(second.page.works.len(), 4);
	assert!(second.more_links);
	assert!(second.links.is_empty());
	assert!(
		store
			.work_map(WorkMapQuery { after: Some("unknown".into()), ..query.clone() })
			.await
			.is_err()
	);

	let mut invalid = map.clone();

	invalid.links.push(map.links[0].clone());

	assert!(!invalid.matches_query(&query));

	let mut invalid = map;

	invalid.links[0].input_work_id = "missing".into();

	assert!(!invalid.matches_query(&query));
}

#[tokio::test]
async fn a_required_input_blocks_a_selected_assignment_until_the_user_checks_an_exact_answer() {
	let (_home, s) = tests::persistent_store();
	let id = prepare_blocked_assignment(&s).await;
	let pending = || s.list_agent_wake_events("sage".into(), 10);
	let q = WorkCommand::AskDecision {
		id: "people".into(),
		work_id: "capacity".into(),
		expected_requirements: "r1".into(),
		question: "Number of attendees?".into(),
	};

	tests::apply(&s, "iris", "ask", q).await;

	let status = s.work_status().await.unwrap();

	assert_eq!(status.first(WorkNoticeKind::Decision).unwrap().target, "capacity");
	assert!(status.first(WorkNoticeKind::Input).is_none());

	let use_answer =
		check("venue", "capacity", "r1", InputEvidence::Decision { id: "people".into() });

	refuse(&s, "sage", "not-answered", use_answer.clone()).await;

	tests::apply(
		&s,
		"iris",
		"answer",
		WorkCommand::AnswerDecision {
			id: "people".into(),
			work_id: "capacity".into(),
			expected_requirements: "r1".into(),
			answer: "60".into(),
		},
	)
	.await;

	assert!(pending().await.unwrap().is_empty());

	let status = s.work_status().await.unwrap();

	assert!(status.first(WorkNoticeKind::Decision).is_none());

	let notice = status.first(WorkNoticeKind::Input).unwrap();

	assert_eq!(notice.target, "venue");
	assert!(notice.sequence > 0);
	assert!(!serde_json::to_string(&status).unwrap().contains("capacity"));

	let p = selected(&s, "venue").await;

	assert_eq!(p.links[0].state, InputState::Review);

	let map = s.work_map(Default::default()).await.unwrap();

	assert_eq!(map.links[0].state, InputState::Review);
	assert_eq!(map.page.works[0].next, WorkNext::Inputs);

	refuse(
		&s,
		"sage",
		"wrong-answer",
		check("venue", "capacity", "r1", InputEvidence::Decision { id: "other".into() }),
	)
	.await;

	tests::apply(&s, "sage", "confirm", use_answer).await;

	assert!(s.work_status().await.unwrap().first(WorkNoticeKind::Input).is_none());
	assert_eq!(pending().await.unwrap()[0].id, id);
	assert!(selected(&s, "capacity").await.links[0].downstream);

	let p = selected(&s, "venue").await;

	assert_eq!(p.links[0].state, InputState::Checked);
	assert_eq!(s.work_map(Default::default()).await.unwrap().links[0].state, InputState::Checked);
	assert_eq!(p.input_checks[0].id, checked(&p)[0]);

	let private = s.agent_work_portfolio("sage".into(), Some("venue".into())).await.unwrap();

	assert!(
		private.links.is_empty() && private.input_checks.is_empty() && private.decisions.is_empty()
	);
	assert_eq!(private.input_gates, p.input_gates);
	assert!(!serde_json::to_string(&private).unwrap().contains("capacity"));

	tests::apply(
		&s,
		"iris",
		"hold",
		WorkCommand::SetHold {
			work_id: "capacity".into(),
			expected_requirements: "r1".into(),
			held: true,
		},
	)
	.await;

	assert!(pending().await.unwrap().is_empty());
	assert_eq!(selected(&s, "venue").await.links[0].state, InputState::Waiting);
}

async fn prepare_blocked_assignment(s: &SqliteStore) -> i64 {
	tests::agents(s).await;
	tests::apply(
		s,
		"iris",
		"capacity",
		WorkCommand::Create { work: tests::work("capacity", "iris") },
	)
	.await;
	tests::apply(s, "sage", "venue", WorkCommand::Assign { work: tests::work("venue", "sage") })
		.await;

	let pending = || s.list_agent_wake_events("sage".into(), 10);
	let id = pending().await.unwrap()[0].id;
	let dependency = link("venue", "capacity", true);

	assert!(
		s.apply_work_command("sage".into(), "tool".into(), dependency.clone(), false)
			.await
			.is_err()
	);

	refuse(s, "iris", "other-actor", dependency.clone()).await;

	tests::apply(s, "sage", "require", dependency.clone()).await;
	tests::apply(s, "sage", "require", dependency).await;

	assert!(pending().await.unwrap().is_empty());
	assert!(s.begin_agent_dispatch_with_events("sage".into(), vec![id]).await.is_err());

	let p = selected(s, "venue").await;

	assert_eq!(p.links.len(), 1);
	assert_eq!(p.links[0].state, InputState::Waiting);
	assert!(p.input_gates[0].check_id.is_none());

	let private = s.agent_work_portfolio("sage".into(), Some("venue".into())).await.unwrap();

	assert!(private.links.is_empty() && private.input_checks.is_empty());
	assert_eq!(private.input_gates, p.input_gates);

	id
}

async fn prepare_event_dependencies(s: &SqliteStore) {
	tests::agents(s).await;

	for id in ["people", "venue", "food", "budget", "notice", "music"] {
		tests::apply(s, "sage", id, WorkCommand::Create { work: tests::work(id, "sage") }).await;

		evidence(s, id, "sage", "r1").await;
	}
	for (target, source) in [
		("venue", "people"),
		("food", "people"),
		("budget", "venue"),
		("budget", "food"),
		("notice", "budget"),
	] {
		tests::apply(s, "sage", &format!("link-{target}-{source}"), link(target, source, true))
			.await;
	}
}

#[tokio::test]
async fn check_only_direct_consumers_and_keep_other_deliveries_and_private_sources_after_restart() {
	let (home, s) = tests::persistent_store();
	let (both, notice) = complete_event_dependencies(&s).await;
	let mut changed = tests::requirements("r2");

	changed.goal = "Plan for 80 attendees instead of 60".into();

	tests::apply(
		&s,
		"sage",
		"more people",
		WorkCommand::Revise {
			work_id: "people".into(),
			expected_requirements: "r1".into(),
			requirements: changed,
		},
	)
	.await;

	drop(s);

	let s = SqliteStore::open_test(&home.path().join("work.db")).unwrap();
	let affected = || s.work_page(WorkQuery { filter: WorkFilter::Inputs, ..Default::default() });
	let ids = |p: WorkPage| p.works.into_iter().map(|w| w.id).collect::<Vec<_>>();
	let waiting = affected().await.unwrap();

	assert!(waiting.works.iter().all(|w| w.next == WorkNext::Waiting));
	assert_eq!(ids(waiting), ["food", "venue"]);

	let notices = s.work_status().await.unwrap().notices;

	assert!(!notices.iter().any(|n| n.target == "food" || n.target == "venue"));

	let venue = selected(&s, "venue").await;

	assert_eq!(venue.works[0].state, WorkState::Completed);
	assert_eq!(venue.links[0].state, InputState::Waiting);
	assert_eq!(venue.acceptances[0].assessment.input_check_ids[0], venue.input_checks[0].id);
	assert_eq!(checked(&selected(&s, "budget").await), both);
	assert_eq!(selected(&s, "music").await.links[0].state, InputState::Reference);

	refuse(&s, "sage", "old receipt", check("venue", "people", "r1", used("people-r1"))).await;
	evidence(&s, "people", "sage", "r2").await;

	tests::apply(&s, "sage", "people-r2", finish("people", "r2", vec![])).await;

	assert!(affected().await.unwrap().works.iter().all(|w| w.next == WorkNext::Inputs));

	let notices = s.work_status().await.unwrap().notices;

	assert_eq!(notices.iter().filter(|n| n.kind == WorkNoticeKind::Input).count(), 2);

	refuse(&s, "sage", "old result", check("venue", "people", "r2", used("people-r1"))).await;

	tests::apply(&s, "sage", "checked-r2", check("venue", "people", "r2", used("people-r2"))).await;

	assert_eq!(ids(affected().await.unwrap()), ["food"]);

	let venue = selected(&s, "venue").await;

	assert_eq!(venue.input_checks.len(), 2);
	assert_eq!(venue.acceptances.len(), 1);
	assert_ne!(venue.acceptances[0].assessment.input_check_ids, checked(&venue));
	assert_eq!(checked(&selected(&s, "budget").await), both);

	tests::apply(
		&s,
		"sage",
		"new-menu",
		WorkCommand::Revise {
			work_id: "food".into(),
			expected_requirements: "r1".into(),
			requirements: tests::requirements("new"),
		},
	)
	.await;

	// Food can be checked now. Budget is affected, but needs the new menu first.
	let mixed = affected().await.unwrap();

	assert_eq!(mixed.works[0].next, WorkNext::Inputs);
	assert_eq!(mixed.works[1].next, WorkNext::Waiting);
	assert_eq!(ids(mixed), ["food", "budget"]);

	let actions = s.work_status().await.unwrap().notices;

	assert!(actions.iter().any(|n| n.target == "food" && n.kind == WorkNoticeKind::Input));
	assert!(!actions.iter().any(|n| n.target == "budget"));
	assert_eq!(checked(&selected(&s, "notice").await), notice);

	let events = s.list_agent_wake_events("sage".into(), 10).await.unwrap();

	assert!(events.is_empty());
}

async fn complete_event_dependencies(s: &SqliteStore) -> (Vec<String>, Vec<String>) {
	prepare_event_dependencies(s).await;
	refuse(s, "sage", "long cycle", link("people", "notice", true)).await;
	refuse(s, "sage", "self", link("venue", "venue", false)).await;

	tests::apply(s, "sage", "ref", link("music", "people", false)).await;
	tests::apply(s, "sage", "loop", link("people", "music", false)).await;

	refuse(s, "sage", "unchecked", finish("venue", "r1", vec![])).await;
	refuse(s, "sage", "unaccepted", check("venue", "people", "r1", used("people-r1"))).await;

	tests::apply(s, "sage", "done-people", finish("people", "r1", vec![])).await;
	tests::apply(s, "sage", "done-music", finish("music", "r1", vec![])).await;

	for target in ["venue", "food"] {
		refuse(s, "sage", "other", check(target, "people", "r1", used("music-r1"))).await;

		tests::apply(
			s,
			"sage",
			&format!("use-people-{target}"),
			check(target, "people", "r1", used("people-r1")),
		)
		.await;

		let checked = checked(&selected(s, target).await);

		tests::apply(s, "sage", &format!("done-{target}"), finish(target, "r1", checked)).await;
	}

	tests::apply(s, "sage", "use-venue", check("budget", "venue", "r1", used("venue-r1"))).await;

	let budget = selected(s, "budget").await;

	assert_eq!(budget.links.len(), 3);

	let one = vec![budget.input_checks[0].id.clone()];

	refuse(s, "sage", "only one", finish("budget", "r1", one.clone())).await;

	tests::apply(s, "sage", "use-food", check("budget", "food", "r1", used("food-r1"))).await;

	refuse(s, "sage", "during review", finish("budget", "r1", one)).await;

	let both = checked(&selected(s, "budget").await);
	let sources = s
		.work_input_results("sage".into(), "budget".into(), "r1".into(), both.clone())
		.await
		.unwrap();

	assert_eq!(sources.len(), 2);
	assert!(
		s.work_input_results("iris".into(), "budget".into(), "r1".into(), both.clone())
			.await
			.is_err()
	);

	tests::apply(s, "sage", "approve", finish("budget", "r1", both.clone())).await;
	tests::apply(s, "sage", "check-notice", check("notice", "budget", "r1", used("budget-r1")))
		.await;

	let notice = checked(&selected(s, "notice").await);

	tests::apply(s, "sage", "done-notice", finish("notice", "r1", notice.clone())).await;

	assert!(
		s.work_page(WorkQuery { filter: WorkFilter::Inputs, ..Default::default() })
			.await
			.unwrap()
			.works
			.is_empty()
	);

	(both, notice)
}

#[tokio::test]
async fn accepted_results_are_newest_first_even_when_the_map_spans_several_pages() {
	let (_home, s) = tests::persistent_store();

	tests::agents(&s).await;

	let limit = WORK_PAGE_SIZE;

	for i in 0..=limit {
		let id = format!("study-{i:03}");

		tests::apply(&s, "sage", &id, WorkCommand::Create { work: tests::work(&id, "sage") }).await;

		evidence(&s, &id, "sage", "r1").await;

		tests::apply(&s, "sage", &format!("done-{i}"), finish(&id, "r1", vec![])).await;
	}

	let first = s.work_map(Default::default()).await.unwrap();
	let status = s.work_status().await.unwrap();

	assert_eq!(status.notices.len(), limit);
	assert_eq!(first.page.works.len(), limit);
	assert_eq!(first.page.works[0].id, format!("study-{limit:03}"));

	for (row, notice) in first.page.works.iter().zip(status.notices) {
		assert_eq!(notice.kind, WorkNoticeKind::Delivery);
		assert_eq!(notice.target, row.id);
		assert!(row.accepted_at_micros.is_some());
	}

	let rest = s
		.work_map(WorkMapQuery { after: first.page.next_after, ..Default::default() })
		.await
		.unwrap();

	assert_eq!(rest.page.works.len(), 1);
	assert_eq!(rest.page.works[0].id, "study-000");
	assert!(rest.page.works[0].accepted_at_micros.is_some());
}

#[tokio::test]
async fn replacing_a_link_invalidates_stale_forms_and_does_not_reuse_earlier_checks() {
	let (_home, s) = tests::persistent_store();

	tests::agents(&s).await;

	for id in ["a", "b"] {
		tests::apply(&s, "sage", id, WorkCommand::Create { work: tests::work(id, "sage") }).await;

		evidence(&s, id, "sage", "r1").await;
	}

	tests::apply(&s, "sage", "first", link("a", "b", true)).await;
	tests::apply(&s, "sage", "done", finish("b", "r1", vec![])).await;
	tests::apply(&s, "sage", "checked", check("a", "b", "r1", used("b-r1"))).await;

	let old = checked(&selected(&s, "a").await);
	let remove = WorkCommand::UnlinkInput {
		work_id: "a".into(),
		expected_requirements: "r1".into(),
		link_id: "a-b".into(),
	};

	assert!(
		s.apply_work_command("sage".into(), "tool".into(), remove.clone(), false).await.is_err()
	);

	tests::apply(&s, "sage", "remove", remove.clone()).await;

	refuse(&s, "sage", "stale-completion", finish("a", "r1", old.clone())).await;

	let mut fresh = link("a", "b", true);

	if let WorkCommand::LinkInput { id, .. } = &mut fresh {
		*id = "new-link".into();
	}

	tests::apply(&s, "sage", "second", fresh).await;

	refuse(&s, "sage", "wrong link", remove).await;
	refuse(&s, "sage", "stale", finish("a", "r1", old)).await;

	let p = selected(&s, "a").await;

	assert_eq!(p.links[0].state, InputState::Review);
	assert!(p.input_gates[0].check_id.is_none());
	assert_eq!(p.input_checks.len(), 1);
}
