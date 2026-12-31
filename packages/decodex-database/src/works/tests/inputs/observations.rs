use super::{
	super::feedback::{check as comparison, delivered, finding, point},
	*,
};
use decodex_core::work::{Comparison, FeedbackKind};

async fn compare(s: &SqliteStore, id: &str, verdict: Comparison) {
	let plan = WorkCommand::PlanReview { point: point(id, "2024-03-31") };
	apply(s, "sage", id, plan).await;
	let key = format!("report-{id}");
	let cmd = WorkCommand::RecordFeedback { entry: finding(&key, comparison(id, verdict)) };
	apply(s, "sage", &key, cmd.clone()).await;
	apply(s, "sage", &key, cmd).await;
}

#[tokio::test]
async fn a_missed_forecast_only_requires_direct_users_of_this_result_to_recheck_it() {
	let (home, s) = delivered().await;
	for (id, source, result) in [
		("budget", "venue", Some("forecast")),
		("calendar", "venue", Some("appendix")),
		("notice", "budget", Some("budget-r1")),
		("reading", "venue", None),
	] {
		apply(&s, "iris", id, WorkCommand::Create { work: work(id, "iris") }).await;
		evidence(&s, id, "iris", "r1").await;
		apply(&s, "iris", &format!("link-{id}"), link(id, source, result.is_some())).await;
		if let Some(result) = result {
			apply(&s, "iris", &format!("check-{id}"), check(id, source, "r1", used(result))).await;
		}
		let checks = checked(&selected(&s, id).await);
		apply(&s, "iris", &format!("done-{id}"), finish(id, "r1", checks)).await;
	}
	let before = selected(&s, "budget").await;
	for verdict in [Comparison::Unknown, Comparison::Met, Comparison::Incomparable] {
		compare(&s, &format!("{verdict:?}"), verdict).await;
	}
	apply(
		&s,
		"sage",
		"style",
		WorkCommand::RecordFeedback { entry: finding("style", FeedbackKind::Preference) },
	)
	.await;
	assert_eq!(before, selected(&s, "budget").await);
	compare(&s, "q2", Comparison::Missed).await;
	drop(s);
	let s = SqliteStore::open_test(&home.path().join("work.db")).unwrap();
	let page =
		s.work_page(WorkQuery { filter: WorkFilter::Inputs, ..Default::default() }).await.unwrap();
	assert_eq!(page.works.iter().map(|w| w.id.as_str()).collect::<Vec<_>>(), ["budget"]);
	let p = selected(&s, "budget").await;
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

fn with_feedback(id: &str) -> WorkCommand {
	check(
		"budget",
		"venue",
		"r1",
		InputEvidence::Result { id: "forecast".into(), feedback_id: Some(id.into()) },
	)
}

#[tokio::test]
async fn a_check_names_the_latest_received_correction_and_survives_a_duplicate_submission() {
	let (_home, s) = delivered().await;
	apply(&s, "iris", "budget", WorkCommand::Create { work: work("budget", "iris") }).await;
	evidence(&s, "budget", "iris", "r1").await;
	apply(&s, "iris", "link", link("budget", "venue", true)).await;
	compare(&s, "q2", Comparison::Missed).await;
	refuse(&s, "iris", "unseen", check("budget", "venue", "r1", used("forecast"))).await;
	apply(&s, "iris", "saw-q2", with_feedback("report-q2")).await;
	let original = selected(&s, "budget").await;
	let stale = finish("budget", "r1", checked(&original));
	let mut previous = None;
	for (id, date) in [("second", "2024-06-04"), ("third", "2024-05-01")] {
		let mut entry = finding(id, FeedbackKind::Correction);
		entry.observed_on = date.into();
		apply(&s, "sage", id, WorkCommand::RecordFeedback { entry }).await;
		let status = s.work_status().await.unwrap();
		let action = status.first(WorkNoticeKind::Input).unwrap();
		assert_eq!(action.target, "budget");
		assert_ne!(previous.as_ref(), Some(action));
		previous = Some(action.clone());
		let changed = selected(&s, "budget").await;
		assert_eq!(changed.links[0].changed_feedback_id.as_deref(), Some(id));
		assert!(changed.input_gates[0].check_id.is_none());
	}
	refuse(&s, "iris", "stale-open-form", with_feedback("second")).await;
	refuse(&s, "iris", "old-check", stale.clone()).await;
	apply(&s, "iris", "saw-q2", with_feedback("report-q2")).await;
	assert!(selected(&s, "budget").await.input_gates[0].check_id.is_none());
	apply(&s, "iris", "checked-new", with_feedback("third")).await;
	apply(&s, "iris", "checked-new", with_feedback("third")).await;
	let updated = selected(&s, "budget").await;
	assert!(updated.links[0].changed_feedback_id.is_none());
	assert_ne!(checked(&updated), checked(&original));
	assert_eq!(updated.input_checks.len(), 2);
	assert_eq!(updated.input_checks[1], original.input_checks[0]);
	assert!(
		matches!(&updated.input_checks[0].evidence,InputEvidence::Result {feedback_id:Some(id),..} if id=="third")
	);
	refuse(&s, "iris", "wrong-check", stale).await;
	apply(&s, "iris", "accept-new-check", finish("budget", "r1", checked(&updated))).await;
}

#[tokio::test]
async fn the_latest_correction_remains_available_after_a_full_page_of_preferences() {
	let (_home, s) = delivered().await;
	compare(&s, "q2", Comparison::Missed).await;
	for n in 1..=100 {
		let id = format!("style-{n}");
		apply(
			&s,
			"sage",
			&id,
			WorkCommand::RecordFeedback { entry: finding(&id, FeedbackKind::Preference) },
		)
		.await;
	}
	let p = selected(&s, "venue").await;
	assert!(p.has_more);
	assert_eq!(p.feedback.len(), 100);
	assert_eq!(p.feedback[0].id, "style-100");
	assert_eq!(p.feedback[99].id, "report-q2");
}
