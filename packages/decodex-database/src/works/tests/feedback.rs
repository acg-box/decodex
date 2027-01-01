#[path = "method_checks.rs"] mod method_checks;

use crate::works::tests::{
	self, SqliteStore, TempDir, WorkCommand, WorkFilter, WorkPortfolio, WorkQuery, WorkState,
};
use decodex_core::work::{Comparison, FeedbackKind, ReviewPoint, WorkFeedback, WorkNoticeKind};

pub(super) fn point(id: &str, on: &str) -> ReviewPoint {
	ReviewPoint {
		methods: None,
		id: id.into(),
		work_id: "venue".into(),
		requirements_id: "r1".into(),
		result_id: "forecast".into(),
		review_on: on.into(),
		expected: "At least 20% growth in subscriptions in the same quarter.".into(),
	}
}

pub(super) fn check(id: &str, verdict: Comparison) -> FeedbackKind {
	FeedbackKind::Outcome { review_id: id.into(), comparison: verdict }
}

pub(super) fn finding(id: &str, kind: FeedbackKind) -> WorkFeedback {
	WorkFeedback {
		id: id.into(),
		work_id: "venue".into(),
		requirements_id: "r1".into(),
		result_id: "forecast".into(),
		observed_on: "2024-05-21".into(),
		finding: "Comparable subscriber growth was 12%.".into(),
		source: Some("Quarterly report, page 4".into()),
		feedback: kind,
	}
}

pub(super) async fn delivered() -> (TempDir, SqliteStore) {
	let (home, store) = tests::persistent_store();

	tests::agents(&store).await;
	tests::apply(
		&store,
		"sage",
		"create",
		WorkCommand::Create { work: tests::work("venue", "sage") },
	)
	.await;

	for id in ["forecast", "draft", "appendix"] {
		tests::apply(
			&store,
			"sage",
			id,
			WorkCommand::RecordResult { result: tests::result(id, "venue", "r1", "sage", None) },
		)
		.await;
	}

	tests::apply(
		&store,
		"sage",
		"deliver",
		WorkCommand::Complete {
			work_id: "venue".into(),
			expected_requirements: "r1".into(),
			assessment: tests::assessment("r1", &["forecast", "appendix"]),
		},
	)
	.await;

	(home, store)
}

fn cancel(id: &str) -> WorkCommand {
	WorkCommand::CancelReview {
		work_id: "venue".into(),
		requirements_id: "r1".into(),
		review_id: id.into(),
	}
}

fn due() -> WorkQuery {
	WorkQuery { filter: WorkFilter::Due, ..Default::default() }
}

async fn reject(s: &SqliteStore, cmd: WorkCommand) {
	assert!(s.apply_work_command("sage".into(), "reject".into(), cmd, true).await.is_err());
}

async fn selected(s: &SqliteStore) -> WorkPortfolio {
	s.work_portfolio(Some("venue".into())).await.unwrap()
}

#[tokio::test]
async fn a_delivery_survives_a_missed_forecast_and_another_review_after_restart() {
	let (home, s) = delivered().await;
	let original = selected(&s).await;
	let today = s.work_status().await.unwrap().local_day;

	for (id, on) in [("later", "9999-12-30"), ("today", &today[..]), ("past", "2024-02-29")] {
		let cmd = WorkCommand::PlanReview { point: point(id, on) };

		tests::apply(&s, "sage", id, cmd.clone()).await;
		tests::apply(&s, "sage", id, cmd).await;
	}

	let status = s.work_status().await.unwrap();

	assert_eq!(status.first(WorkNoticeKind::Review).unwrap().target, "venue");

	let list = s.work_page(due()).await.unwrap();

	assert_eq!(list.works.len(), 1);
	assert_eq!(list.works[0].review_due_on.as_deref(), Some("2024-02-29"));
	assert_eq!(list.works[0].state, WorkState::Completed);

	let comparison = finding("observed", check("past", Comparison::Missed));
	let cmd = WorkCommand::RecordFeedback { entry: comparison.clone() };

	tests::apply(&s, "sage", "receipt", cmd.clone()).await;
	tests::apply(&s, "sage", "receipt", cmd).await;

	reject(
		&s,
		WorkCommand::RecordFeedback { entry: finding("second", check("past", Comparison::Met)) },
	)
	.await;
	reject(&s, cancel("past")).await;

	assert_ne!(
		s.work_status().await.unwrap().first(WorkNoticeKind::Review),
		status.first(WorkNoticeKind::Review)
	);

	drop(s);

	let s = SqliteStore::open_test(&home.path().join("work.db")).unwrap();
	let saved = selected(&s).await;

	assert_eq!(saved.works, original.works);
	assert_eq!(saved.acceptances, original.acceptances);
	assert_eq!(saved.review_points.len(), 3);
	assert_eq!(saved.review_points[0].point.id, "today");
	assert!(saved.review_points[0].due);
	assert!(!saved.review_points[1].due);
	assert_eq!(saved.review_points[2].point, point("past", "2024-02-29"));
	assert_eq!(saved.review_points[2].feedback_id.as_deref(), Some("observed"));
	assert_eq!(saved.feedback, [comparison]);

	tests::apply(&s, "sage", "cancel", cancel("today")).await;

	reject(
		&s,
		WorkCommand::RecordFeedback {
			entry: finding("too-late", check("today", Comparison::Missed)),
		},
	)
	.await;

	assert!(s.work_status().await.unwrap().first(WorkNoticeKind::Review).is_none());
	assert!(s.work_page(due()).await.unwrap().works.is_empty());
	assert!(s.list_agent_wake_events("sage".into(), 10).await.unwrap().is_empty());
}

#[tokio::test]
async fn only_a_user_can_review_an_exact_accepted_result_with_valid_dates_and_evidence() {
	let (_home, s) = delivered().await;
	let original = point("outcome", "2024-05-21");
	let cmd = WorkCommand::PlanReview { point: original.clone() };

	for (actor, user) in [("iris", true), ("sage", false)] {
		assert!(
			s.apply_work_command(actor.into(), "attempt".into(), cmd.clone(), user).await.is_err()
		);
	}
	for on in ["2025-02-29", "0000-01-01", "2024-1-1", "2024-04-31", "2024-08-0x"] {
		reject(&s, WorkCommand::PlanReview { point: point("outcome", on) }).await;
	}
	for invalid in [
		ReviewPoint { result_id: "draft".into(), ..original.clone() },
		ReviewPoint { expected: " ".into(), ..original.clone() },
		ReviewPoint { requirements_id: "r2".into(), ..original.clone() },
	] {
		reject(&s, WorkCommand::PlanReview { point: invalid }).await;
	}

	tests::apply(&s, "sage", "plan", cmd).await;

	assert!(
		s.apply_work_command("sage".into(), "attempt".into(), cancel("outcome"), false)
			.await
			.is_err()
	);

	let outcome = finding("1", check("outcome", Comparison::Incomparable));

	for invalid in [
		WorkFeedback { result_id: "appendix".into(), ..outcome.clone() },
		WorkFeedback { observed_on: "9999-01-01".into(), ..outcome.clone() },
		WorkFeedback { source: None, ..outcome.clone() },
		WorkFeedback { source: None, ..finding("2", FeedbackKind::Correction) },
		WorkFeedback { source: None, ..finding("3", check("outcome", Comparison::Met)) },
		WorkFeedback {
			source: Some("   ".into()),
			..finding("4", check("outcome", Comparison::Missed))
		},
	] {
		reject(&s, WorkCommand::RecordFeedback { entry: invalid }).await;
	}

	assert!(
		s.apply_work_command(
			"sage".into(),
			"attempt".into(),
			WorkCommand::RecordFeedback { entry: outcome.clone() },
			false
		)
		.await
		.is_err()
	);
	assert!(selected(&s).await.feedback.is_empty());

	tests::apply(
		&s,
		"sage",
		"comparison",
		WorkCommand::RecordFeedback {
			entry: WorkFeedback { finding: "Only revenue was published.".into(), ..outcome },
		},
	)
	.await;

	assert!(s.work_status().await.unwrap().first(WorkNoticeKind::Review).is_none());
}

#[tokio::test]
async fn feedback_stays_with_the_original_delivery_and_does_not_leak_into_a_new_assignment() {
	let (_home, s) = delivered().await;

	tests::apply(
		&s,
		"sage",
		"revise",
		WorkCommand::Revise {
			work_id: "venue".into(),
			expected_requirements: "r1".into(),
			requirements: tests::requirements("r2"),
		},
	)
	.await;
	tests::apply(
		&s,
		"sage",
		"plan",
		WorkCommand::PlanReview { point: point("verify", "2024-05-20") },
	)
	.await;
	tests::apply(
		&s,
		"sage",
		"preference",
		WorkCommand::RecordFeedback {
			entry: WorkFeedback {
				source: None,
				finding: "Show a range next time.".into(),
				..finding("style", FeedbackKind::Preference)
			},
		},
	)
	.await;
	tests::apply(
		&s,
		"sage",
		"correct",
		WorkCommand::RecordFeedback { entry: finding("facts", FeedbackKind::Correction) },
	)
	.await;

	let mut request = tests::transport_request();

	if let WorkCommand::Request { request } = &mut request {
		request.instruction.requirements_id = "r2".into();
		request.required = false;
	}

	tests::apply(&s, "sage", "ask", request).await;

	let v = s.agent_work_portfolio("iris".into(), Some("venue".into())).await.unwrap();

	assert_eq!(v.works.len(), 1);
	assert!(v.review_points.is_empty() && v.feedback.is_empty());
	assert!(s.agent_work_page("iris".into(), due()).await.unwrap().works.is_empty());

	let owner = s.agent_work_portfolio("sage".into(), Some("venue".into())).await.unwrap();

	assert_eq!(owner.feedback.len(), 2);
	assert_eq!(owner.review_points[0].point.requirements_id, "r1");
	assert!(owner.review_points[0].due);
	assert_eq!(s.work_page(due()).await.unwrap().works.len(), 1);

	tests::apply(
		&s,
		"sage",
		"unknown",
		WorkCommand::RecordFeedback {
			entry: WorkFeedback {
				source: None,
				finding: "Publication deferred.".into(),
				..finding("later", check("verify", Comparison::Unknown))
			},
		},
	)
	.await;

	let p = selected(&s).await;

	assert_eq!(p.works[0].requirements.id, "r2");
	assert_eq!(p.works[0].state, WorkState::Open);
	assert_eq!(p.feedback.len(), 3);
	assert!(s.work_page(due()).await.unwrap().works.is_empty());
}
