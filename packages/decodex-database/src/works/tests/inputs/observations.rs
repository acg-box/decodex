use crate::works::tests::{
	self, feedback,
	inputs::{
		self, InputEvidence, InputState, SqliteStore, WorkCommand, WorkFilter, WorkNoticeKind,
		WorkQuery,
	},
};
use decodex_core::work::{Comparison, FeedbackKind};

fn with_feedback(id: &str) -> WorkCommand {
	inputs::check(
		"budget",
		"venue",
		"r1",
		InputEvidence::Result { id: "forecast".into(), feedback_id: Some(id.into()) },
	)
}

async fn compare(s: &SqliteStore, id: &str, verdict: Comparison) {
	let plan = WorkCommand::PlanReview { point: feedback::point(id, "2024-03-31") };

	tests::apply(s, "sage", id, plan).await;

	let key = format!("report-{id}");
	let cmd = WorkCommand::RecordFeedback {
		entry: feedback::finding(&key, feedback::check(id, verdict)),
	};

	tests::apply(s, "sage", &key, cmd.clone()).await;
	tests::apply(s, "sage", &key, cmd).await;
}

#[tokio::test]
async fn a_missed_forecast_only_requires_direct_users_of_this_result_to_recheck_it() {
	let (home, s) = feedback::delivered().await;

	for (id, source, result) in [
		("budget", "venue", Some("forecast")),
		("calendar", "venue", Some("appendix")),
		("notice", "budget", Some("budget-r1")),
		("reading", "venue", None),
	] {
		tests::apply(&s, "iris", id, WorkCommand::Create { work: tests::work(id, "iris") }).await;
		inputs::evidence(&s, id, "iris", "r1").await;
		tests::apply(&s, "iris", &format!("link-{id}"), inputs::link(id, source, result.is_some()))
			.await;

		if let Some(result) = result {
			tests::apply(
				&s,
				"iris",
				&format!("check-{id}"),
				inputs::check(id, source, "r1", inputs::used(result)),
			)
			.await;
		}

		let checks = inputs::checked(&inputs::selected(&s, id).await);

		tests::apply(&s, "iris", &format!("done-{id}"), inputs::finish(id, "r1", checks)).await;
	}

	let before = inputs::selected(&s, "budget").await;

	for verdict in [Comparison::Unknown, Comparison::Met, Comparison::Incomparable] {
		compare(&s, &format!("{verdict:?}"), verdict).await;
	}

	tests::apply(
		&s,
		"sage",
		"style",
		WorkCommand::RecordFeedback { entry: feedback::finding("style", FeedbackKind::Preference) },
	)
	.await;

	assert_eq!(before, inputs::selected(&s, "budget").await);

	compare(&s, "q2", Comparison::Missed).await;
	drop(s);

	let s = SqliteStore::open_test(&home.path().join("work.db")).unwrap();
	let page =
		s.work_page(WorkQuery { filter: WorkFilter::Inputs, ..Default::default() }).await.unwrap();

	assert_eq!(page.works.iter().map(|w| w.id.as_str()).collect::<Vec<_>>(), ["budget"]);

	let p = inputs::selected(&s, "budget").await;

	assert_eq!(p.links[0].state, InputState::Review);
	assert_eq!(p.links[0].changed_feedback_id.as_deref(), Some("report-q2"));
	assert_eq!(p.works, before.works);
	assert_eq!(p.acceptances, before.acceptances);
	assert_eq!(p.input_checks, before.input_checks);
	assert!(p.input_gates[0].check_id.is_none());

	let safe = s.agent_work_portfolio("iris".into(), Some("budget".into())).await.unwrap();

	assert_eq!(safe.input_gates, p.input_gates);
	assert!(safe.feedback.is_empty() && safe.links.is_empty() && safe.input_checks.is_empty());
	assert!(s.list_agent_wake_events("iris".into(), 10).await.unwrap().is_empty());
}

#[tokio::test]
async fn a_check_names_the_latest_received_correction_and_survives_a_duplicate_submission() {
	let (_home, s) = feedback::delivered().await;

	tests::apply(&s, "iris", "budget", WorkCommand::Create { work: tests::work("budget", "iris") })
		.await;
	inputs::evidence(&s, "budget", "iris", "r1").await;
	tests::apply(&s, "iris", "link", inputs::link("budget", "venue", true)).await;

	compare(&s, "q2", Comparison::Missed).await;

	inputs::refuse(
		&s,
		"iris",
		"unseen",
		inputs::check("budget", "venue", "r1", inputs::used("forecast")),
	)
	.await;
	tests::apply(&s, "iris", "saw-q2", with_feedback("report-q2")).await;

	let original = inputs::selected(&s, "budget").await;
	let stale = inputs::finish("budget", "r1", inputs::checked(&original));
	let mut previous = None;

	for (id, date) in [("second", "2024-06-04"), ("third", "2024-05-01")] {
		let mut entry = feedback::finding(id, FeedbackKind::Correction);

		entry.observed_on = date.into();

		tests::apply(&s, "sage", id, WorkCommand::RecordFeedback { entry }).await;

		let status = s.work_status().await.unwrap();
		let action = status.first(WorkNoticeKind::Input).unwrap();

		assert_eq!(action.target, "budget");
		assert_ne!(previous.as_ref(), Some(action));

		previous = Some(action.clone());

		let changed = inputs::selected(&s, "budget").await;

		assert_eq!(changed.links[0].changed_feedback_id.as_deref(), Some(id));
		assert!(changed.input_gates[0].check_id.is_none());
	}

	inputs::refuse(&s, "iris", "stale-open-form", with_feedback("second")).await;
	inputs::refuse(&s, "iris", "old-check", stale.clone()).await;
	tests::apply(&s, "iris", "saw-q2", with_feedback("report-q2")).await;

	assert!(inputs::selected(&s, "budget").await.input_gates[0].check_id.is_none());

	tests::apply(&s, "iris", "checked-new", with_feedback("third")).await;
	tests::apply(&s, "iris", "checked-new", with_feedback("third")).await;

	let updated = inputs::selected(&s, "budget").await;

	assert!(updated.links[0].changed_feedback_id.is_none());
	assert_ne!(inputs::checked(&updated), inputs::checked(&original));
	assert_eq!(updated.input_checks.len(), 2);
	assert_eq!(updated.input_checks[1], original.input_checks[0]);
	assert!(
		matches!(&updated.input_checks[0].evidence,InputEvidence::Result {feedback_id:Some(id),..} if id=="third")
	);

	inputs::refuse(&s, "iris", "wrong-check", stale).await;
	tests::apply(
		&s,
		"iris",
		"accept-new-check",
		inputs::finish("budget", "r1", inputs::checked(&updated)),
	)
	.await;
}

#[tokio::test]
async fn the_latest_correction_remains_available_after_a_full_page_of_preferences() {
	let (_home, s) = feedback::delivered().await;

	compare(&s, "q2", Comparison::Missed).await;

	for n in 1..=100 {
		let id = format!("style-{n}");

		tests::apply(
			&s,
			"sage",
			&id,
			WorkCommand::RecordFeedback { entry: feedback::finding(&id, FeedbackKind::Preference) },
		)
		.await;
	}

	let p = inputs::selected(&s, "venue").await;

	assert!(p.has_more);
	assert_eq!(p.feedback.len(), 100);
	assert_eq!(p.feedback[0].id, "style-100");
	assert_eq!(p.feedback[99].id, "report-q2");
}
