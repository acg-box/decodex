//! A comparison must be registered before its outcome. No method choice can
//! replace a delivery, leak evidence to another Agent or release an input gate.
use crate::works::{
	tests,
	tests::feedback::{
		self, Comparison, FeedbackKind, ReviewPoint, SqliteStore, TempDir, WorkCommand,
		WorkFeedback,
	},
};
use decodex_core::work::{MethodCheck, MethodDecision, MethodResult};

fn trial(id: &str, name: &str, today: &str) -> ReviewPoint {
	ReviewPoint {
		expected: "Compare absolute error in percentage points for the same quarter.".into(),
		methods: Some(Box::new(MethodCheck {
			feedback_id: "basis".into(),
			case_name: name.into(),
			scope: "Quarterly plans with separate churn figures".into(),
			baseline: "Use all signed contracts. Estimate 18%.".into(),
			proposed: "Exclude cancellations. Estimate 13%.".into(),
		})),
		..feedback::point(id, today)
	}
}

fn observe(
	review: &str,
	today: &str,
	result: MethodResult,
	decision: MethodDecision,
) -> WorkFeedback {
	WorkFeedback {
		observed_on: today.into(),
		finding: "Reported growth was 14%. The errors were 4 and 1 percentage points.".into(),
		..feedback::finding(
			&format!("observed-{review}"),
			FeedbackKind::Methods { review_id: review.into(), result, decision },
		)
	}
}

fn draft(name: &str, agent: &str, reference: String) -> WorkCommand {
	let mut next = tests::work(name, agent);

	next.requirements.source = reference;
	next.requirements.goal = "Check renewals next quarter".into();
	next.requirements.criteria = "Forecast net renewals using final cancellations".into();

	WorkCommand::Create { work: next }
}

async fn setup() -> (TempDir, SqliteStore, String) {
	let (home, store) = feedback::delivered().await;
	let today = store.work_status().await.unwrap().local_day;

	tests::apply(
		&store,
		"sage",
		"basis",
		WorkCommand::RecordFeedback { entry: feedback::finding("basis", FeedbackKind::Correction) },
	)
	.await;

	(home, store, today)
}

#[tokio::test]
async fn a_fresh_trial_survives_restart_with_a_narrow_conclusion_and_an_inconclusive_case() {
	let (home, s, today) = setup().await;
	let original = feedback::selected(&s).await;
	let planned = trial("next", "Q3 subscriptions", &today);
	let later = trial("later", "Q4 subscriptions", &today);

	for p in [planned.clone(), later] {
		tests::apply(&s, "sage", &p.id.clone(), WorkCommand::PlanReview { point: p }).await;
	}

	assert_eq!(s.work_page(feedback::due()).await.unwrap().works.len(), 1);

	drop(s);

	let s = SqliteStore::open_test(&home.path().join("work.db")).unwrap();
	let before = feedback::selected(&s).await;

	assert!(
		before
			.review_points
			.iter()
			.any(|r| r.point == planned && r.due && r.planned_on.as_ref() == Some(&today))
	);

	let scoped = observe(
		"next",
		&today,
		MethodResult::Proposed,
		MethodDecision::Narrow { scope: "Only renewals with final churn data".into() },
	);
	let mut missing = observe("later", &today, MethodResult::Unknown, MethodDecision::Undecided);

	missing.finding = "No separate figure this quarter.".into();
	missing.source = None;

	for entry in [scoped.clone(), missing.clone()] {
		let id = entry.id.clone();
		let command = WorkCommand::RecordFeedback { entry };

		tests::apply(&s, "sage", &id, command.clone()).await;
		tests::apply(&s, "sage", &id, command).await;
	}

	let data = feedback::selected(&s).await;

	assert_eq!(data.works, original.works);
	assert_eq!(data.results, original.results);
	assert!(data.feedback.contains(&scoped) && data.feedback.contains(&missing));
	assert!(!scoped.feedback.requires_input_review());
	assert!(s.work_page(feedback::due()).await.unwrap().works.is_empty());
	assert!(s.list_agent_wake_events("sage".into(), 100).await.unwrap().is_empty());
	assert_eq!(
		feedback::selected(&s).await.retained_methods[0].scope,
		"Only renewals with final churn data"
	);

	let fresh = s.agent_work_portfolio("sage".into(), Some("venue".into())).await.unwrap();

	assert!(
		fresh.feedback.contains(&scoped) && fresh.review_points.iter().any(|p| p.point == planned)
	);

	let other = s.agent_work_portfolio("iris".into(), Some("venue".into())).await.unwrap();

	assert!(other.feedback.is_empty() && other.review_points.is_empty());
}

#[tokio::test]
async fn only_the_user_can_pair_matching_evidence_and_a_fresh_observation() {
	let (_home, s, today) = setup().await;
	let first = trial("fresh", "New quarter", &today);
	let plan = |point| WorkCommand::PlanReview { point };
	let record = |entry| WorkCommand::RecordFeedback { entry };

	assert!(
		s.apply_work_command("sage".into(), "agent".into(), plan(first.clone()), false)
			.await
			.is_err()
	);

	let mut wrong = first.clone();

	wrong.result_id = "appendix".into();

	feedback::reject(&s, plan(wrong)).await;

	let mut wrong = first.clone();

	wrong.methods.as_mut().unwrap().proposed.clear();

	feedback::reject(&s, plan(wrong)).await;
	feedback::reject(&s, plan(trial("past", "Past quarter", "2000-01-01"))).await;

	let scope = first.methods.as_ref().unwrap().scope.clone();

	tests::apply(&s, "sage", "fresh", plan(first)).await;
	feedback::reject(
		&s,
		record(observe("fresh", &today, MethodResult::Tie, MethodDecision::Narrow { scope })),
	)
	.await;
	feedback::reject(&s, plan(trial("repeat", " New quarter ", &today))).await;
	feedback::reject(&s, record(feedback::finding("f", feedback::check("fresh", Comparison::Met))))
		.await;

	let result = |day: &str| observe("fresh", day, MethodResult::Baseline, MethodDecision::Retire);

	feedback::reject(&s, record(result("2000-01-01"))).await;
	feedback::reject(
		&s,
		record(observe("fresh", &today, MethodResult::Incomparable, MethodDecision::Keep)),
	)
	.await;

	let mut empty = result(&today);

	empty.source = None;

	feedback::reject(&s, record(empty)).await;
	feedback::reject(
		&s,
		record(observe(
			"fresh",
			&today,
			MethodResult::Mixed,
			MethodDecision::Narrow { scope: "  ".into() },
		)),
	)
	.await;

	assert!(
		s.apply_work_command("sage".into(), "close".into(), record(result(&today)), false)
			.await
			.is_err()
	);
	assert_eq!(feedback::selected(&s).await.review_points.len(), 1);

	tests::apply(&s, "sage", "cancel", feedback::cancel("fresh")).await;
	feedback::reject(&s, record(result(&today))).await;

	let mut normal = feedback::point("normal", &today);

	normal.methods = None;

	tests::apply(&s, "sage", "usual", plan(normal)).await;
	feedback::reject(
		&s,
		record(observe("normal", &today, MethodResult::Tie, MethodDecision::Keep)),
	)
	.await;
}

async fn decide(s: &SqliteStore, today: &str, id: &str, choice: MethodDecision) {
	let point = trial(id, id, today);

	tests::apply(s, "sage", id, WorkCommand::PlanReview { point }).await;

	let entry = observe(id, today, MethodResult::Proposed, choice);

	tests::apply(s, "sage", &format!("record-{id}"), WorkCommand::RecordFeedback { entry }).await;
}

#[tokio::test]
async fn reuse_rechecks_the_latest_decision_and_preserves_the_original_review_after_retirement() {
	let (home, s, today) = setup().await;

	assert!(s.retained_methods("sage".into(), None).await.unwrap().is_empty());

	decide(&s, &today, "first", MethodDecision::Keep).await;

	let first = s.retained_methods("sage".into(), None).await.unwrap().pop().unwrap();

	assert_eq!(first.scope, "Quarterly plans with separate churn figures");
	assert!(s.retained_methods("iris".into(), None).await.unwrap().is_empty());
	assert!(s.retained_methods("sage".into(), Some("other".into())).await.unwrap().is_empty());
	assert!(
		s.apply_work_command(
			"iris".into(),
			"copy".into(),
			draft("bad", "iris", first.reference()),
			true
		)
		.await
		.is_err()
	);
	assert!(
		s.apply_work_command(
			"sage".into(),
			"auto".into(),
			draft("auto", "sage", first.reference()),
			false
		)
		.await
		.is_err()
	);

	let mut other = draft("other", "sage", first.reference());

	s.register_project("other".into(), "Other".into(), "/other".into()).await.unwrap();

	if let WorkCommand::Create { work } = &mut other {
		work.project_id = Some("other".into());
	}

	feedback::reject(&s, other).await;

	decide(&s, &today, "limit", MethodDecision::Narrow { scope: "Only final renewals".into() })
		.await;

	feedback::reject(&s, draft("old", "sage", first.reference())).await;

	let current = feedback::selected(&s).await.retained_methods;

	assert_eq!(current.len(), 1);

	let retained = &current[0];

	assert_eq!(retained.scope, "Only final renewals");
	assert!(retained.criterion.contains("absolute error"));
	assert_eq!(retained.source, "Quarterly report, page 4");

	let create = draft("fresh", "sage", retained.reference());

	tests::apply(&s, "sage", "save", create.clone()).await;

	assert!(s.list_agent_wake_events("sage".into(), 10).await.unwrap().is_empty());
	assert!(
		s.agent_work_portfolio("sage".into(), Some("venue".into()))
			.await
			.unwrap()
			.retained_methods
			.is_empty()
	);

	decide(&s, &today, "stop", MethodDecision::Retire).await;
	drop(s);

	let s = SqliteStore::open_test(&home.path().join("work.db")).unwrap();

	assert!(s.retained_methods("sage".into(), None).await.unwrap().is_empty());
	assert!(feedback::selected(&s).await.retained_methods.is_empty());

	feedback::reject(&s, draft("withdrawn", "sage", retained.reference())).await;
	tests::apply(&s, "sage", "save", create).await;

	let saved = s.work_portfolio(Some("fresh".into())).await.unwrap();

	assert_eq!(saved.method_origin.as_ref(), Some(retained));
	assert_eq!(saved.works[0].requirements.goal, "Check renewals next quarter");
	assert!(
		saved.feedback.is_empty() && saved.review_points.is_empty() && saved.results.is_empty()
	);
	assert_eq!(feedback::selected(&s).await.acceptances.len(), 1);
}

#[tokio::test]
async fn new_evidence_against_a_delivery_withdraws_the_suggestion_until_a_fresh_decision() {
	let (_home, s, today) = setup().await;

	decide(&s, &today, "first", MethodDecision::Keep).await;

	let current = feedback::selected(&s).await.retained_methods.pop().unwrap();

	tests::apply(
		&s,
		"sage",
		"correction",
		WorkCommand::RecordFeedback {
			entry: feedback::finding("revised", FeedbackKind::Correction),
		},
	)
	.await;

	assert!(feedback::selected(&s).await.retained_methods.is_empty());

	feedback::reject(&s, draft("stale", "sage", current.reference())).await;

	decide(&s, &today, "fresh", MethodDecision::Keep).await;

	assert_eq!(feedback::selected(&s).await.retained_methods.len(), 1);
}

#[tokio::test]
async fn reusing_a_method_shares_the_new_criteria_without_giving_a_peer_the_previous_case() {
	let (_home, s, today) = setup().await;

	decide(&s, &today, "accept", MethodDecision::Keep).await;

	let method = feedback::selected(&s).await.retained_methods.pop().unwrap();

	tests::apply(&s, "sage", "save", draft("fresh", "sage", method.reference())).await;

	let mut request = tests::transport_request();

	if let WorkCommand::Request { request } = &mut request {
		request.work_id = "fresh".into();
	}

	tests::apply(&s, "sage", "share", request).await;

	let owner = s.agent_work_portfolio("sage".into(), Some("fresh".into())).await.unwrap();

	assert_eq!(owner.method_origin.as_ref(), Some(&method));
	assert!(owner.retained_methods.is_empty());

	let peer = s.agent_work_portfolio("iris".into(), Some("fresh".into())).await.unwrap();

	assert_eq!(peer.works[0].requirements.criteria, owner.works[0].requirements.criteria);
	assert_eq!(peer.works[0].requirements.source, "user");
	assert!(peer.method_origin.is_none() && peer.retained_methods.is_empty());

	tests::apply(&s, "iris", "own", WorkCommand::Create { work: tests::work("other", "iris") })
		.await;

	let all = s.agent_work_portfolio("iris".into(), None).await.unwrap();

	assert_eq!(all.works.len(), 2);

	for visible in [peer, all] {
		let rendered = serde_json::to_string(&visible).unwrap();

		for private in [&method.prior_example, &method.reference(), &method.source] {
			assert!(!rendered.contains(private), "The old case is private to the owner");
		}
	}
}
