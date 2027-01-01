//! Keep paired cases on the delivery that prompted the change.
//! A new case reuses its limits and criterion, never the previous predictions.
use nsh_base::MenuButtonItem;
use nsh_core::prelude::{self, Element as _, ParentElement as _, Signal, Styled as _, View};

use crate::work::{
	self,
	drafts::{Draft, Form},
	feedback::{
		Client, EntityId, FeedbackKind, ReviewPoint, Target, WorkCommand, WorkFeedback,
		WorkPortfolio, editor,
	},
};
use decodex_protocol::work::{MethodCheck, MethodDecision, MethodResult};

const RESULTS: &[(&str, MethodResult)] = &[
	("Current method", MethodResult::Baseline),
	("Proposed method", MethodResult::Proposed),
	("Tie", MethodResult::Tie),
	("Mixed results", MethodResult::Mixed),
	("Not comparable", MethodResult::Incomparable),
	("Missing evidence", MethodResult::Unknown),
];
const DECISIONS: &[(&str, Choice)] = &[
	("Decide later", Choice::Undecided),
	("Keep the change", Choice::Keep),
	("Limit its use", Choice::Narrow),
	("Retire the change", Choice::Retire),
];

#[derive(Clone, Copy, Eq, PartialEq)]
enum Choice {
	Undecided,
	Keep,
	Narrow,
	Retire,
}

pub(super) fn verdict(value: MethodResult) -> &'static str {
	match value {
		MethodResult::Baseline => "Current method worked better",
		MethodResult::Proposed => "Proposed method worked better",
		MethodResult::Tie => "Both performed equally well",
		MethodResult::Mixed => "Mixed results",
		MethodResult::Incomparable => "Not comparable",
		MethodResult::Unknown => "Missing evidence",
	}
}

pub(super) fn summary(m: &MethodCheck, criterion: &str) -> View {
	prelude::view()
		.gap(prelude::px(4.))
		.child(work::heading(&m.case_name).selectable(true))
		.child(work::note(format!("Test scope: {}", m.scope)).selectable(true))
		.child(work::body(format!("Current: {}", m.baseline)).selectable(true))
		.child(work::body(format!("Proposed: {}", m.proposed)).selectable(true))
		.child(work::note(format!("Criterion: {criterion}")).selectable(true))
}

pub(super) fn conclusion(feedback: &FeedbackKind) -> Option<View> {
	let FeedbackKind::Methods { decision, .. } = feedback else { return None };
	let text = match decision {
		MethodDecision::Undecided => "Decision pending".into(),
		MethodDecision::Keep => "Keep the change within this scope.".into(),
		MethodDecision::Retire => "Retire the change for these cases.".into(),
		MethodDecision::Narrow { scope } => format!("Limited to: {scope}"),
	};

	Some(prelude::view().child(work::body(text).selectable(true)))
}

pub(super) fn offer(
	client: Client,
	owner: EntityId,
	entry: &WorkFeedback,
	p: &WorkPortfolio,
) -> View {
	let previous = previous(&entry.id, p);
	let (scope, criterion) = previous.unwrap_or_default();
	let (scope, criterion) = (scope.to_owned(), criterion.to_owned());
	let target = Target {
		owner,
		work_id: entry.work_id.clone(),
		revision: entry.requirements_id.clone(),
		result: entry.result_id.clone(),
	};
	let feedback = entry.id.clone();
	let open = prelude::signal(false);
	let draft = Draft::new(&entry.work_id, &entry.requirements_id, Form::Method(feedback.clone()));
	let label = if draft.has_text() {
		"Resume method check…"
	} else if previous.is_none() {
		"Test a change…"
	} else {
		"Try another case…"
	};

	prelude::view().gap(prelude::px(5.)).child(
		prelude::when(
			move || !open.get(),
			move || work::actions().child(work::action(label, move || open.set(true))),
		)
		.otherwise(move || {
			plan(client, target.clone(), draft, feedback.clone(), (&scope, &criterion), move || {
				open.set(false)
			})
		}),
	)
}

pub(super) fn record(
	client: Client,
	target: Target,
	review_id: String,
	planned_on: String,
	original_scope: String,
	close: impl Fn() + Copy + 'static,
) -> View {
	let draft = target.draft(Some(review_id.clone()));
	let today = editor::today(client);
	let day = draft.field("date", today.clone());
	let finding = draft.field("finding", String::new());
	let source = draft.field("source", String::new());
	let scope = draft.field("scope", String::new());
	let result = prelude::signal(None::<MethodResult>);
	let decision = prelude::signal(Some(Choice::Undecided));
	let comparable = move || is_comparable(result.get());
	let limited = move || comparable() && decision.get() == Some(Choice::Narrow);
	let date_hint = if planned_on == today {
		format!("Use today’s date ({today}).")
	} else {
		format!("Enter a date from {planned_on} through today (YYYY-MM-DD).")
	};
	let date_error = move || {
		day.with(|s| {
			!editor::calendar(s.trim())
				|| s.trim() > today.as_str()
				|| s.trim() < planned_on.as_str()
		})
	};
	let unchanged =
		prelude::computed(move || limited() && scope.with(|s| s.trim() == original_scope.trim()));
	let source_needed = move || result.get() != Some(MethodResult::Unknown);
	let long = move || {
		source.with(|s| s.trim().len() > 4_096)
			|| finding.with(|s| s.trim().len() > 16_384)
			|| (limited() && scope.with(|s| s.trim().len() > 2_048))
	};
	let valid = move || {
		result.get().is_some()
			&& !editor::invalid(finding)
			&& !long()
			&& (!source_needed() || !editor::invalid(source))
			&& (!limited() || !editor::invalid(scope))
			&& !unchanged.get()
	};
	let blocked = date_error.clone();
	let save = move || {
		if client.busy.get_untracked() || !valid() || blocked() {
			return;
		}

		let Some(result) = result.get_untracked() else { return };
		let decision = match decision.get_untracked() {
			Some(Choice::Keep) if comparable() => MethodDecision::Keep,
			Some(Choice::Narrow) if comparable() =>
				MethodDecision::Narrow { scope: scope.get_untracked().trim().into() },
			Some(Choice::Retire) if comparable() => MethodDecision::Retire,
			_ => MethodDecision::Undecided,
		};
		let reference = source.get_untracked().trim().to_owned();

		draft.submit(
			client,
			&target.owner,
			WorkCommand::RecordFeedback {
				entry: WorkFeedback {
					id: crate::request_id(),
					work_id: target.work_id.clone(),
					requirements_id: target.revision.clone(),
					result_id: target.result.clone(),
					observed_on: day.get_untracked().trim().into(),
					finding: finding.get_untracked().trim().into(),
					source: (!reference.is_empty()).then_some(reference),
					feedback: FeedbackKind::Methods {
						review_id: review_id.clone(),
						result,
						decision,
					},
				},
			},
		);
	};
	let invalid = date_error.clone();

	prelude::view()
		.gap(prelude::px(6.))
		.child(choice("Which worked better?", RESULTS, result))
		.child(work::note("Observed result"))
		.child(work::response("Describe the differences you observed", finding))
		.child(prelude::dynamic(move || {
			work::note(if source_needed() { "Source (required)" } else { "Source (optional)" })
		}))
		.child(work::search("Source or reference", source))
		.child(work::note("Observation date"))
		.child(work::search("Observation date (YYYY-MM-DD)", day))
		.child(prelude::when(invalid, move || work::note(date_hint.clone())))
		.child(prelude::when(comparable, move || {
			choice("Use the proposed method?", DECISIONS, decision)
		}))
		.child(prelude::when(limited, move || {
			prelude::view()
				.gap(prelude::px(6.))
				.child(work::note("Use only for"))
				.child(work::response("Enter a smaller group of cases", scope))
		}))
		.child(prelude::when(
			move || unchanged.get(),
			|| work::note("Describe a narrower scope for the change."),
		))
		.child(prelude::when(long, || work::note("Shorten the finding, source or scope.")))
		.child(work::note("Agent instructions stay unchanged."))
		.child(
			work::actions()
				.child(
					work::primary("Save comparison", save)
						.disabled(move || client.busy.get() || date_error() || !valid()),
				)
				.child(work::action("Cancel", move || {
					draft.discard();

					close()
				})),
		)
}

fn is_comparable(result: Option<MethodResult>) -> bool {
	matches!(
		result,
		Some(
			MethodResult::Baseline
				| MethodResult::Proposed
				| MethodResult::Tie
				| MethodResult::Mixed
		)
	)
}

// The list puts pending reviews first. Prefer the latest explicit conclusion
// over a reminder or a later case that did not yield comparable evidence.
fn previous<'a>(feedback_id: &str, p: &'a WorkPortfolio) -> Option<(&'a str, &'a str)> {
	let candidates = || {
		p.review_points.iter().filter_map(|saved| {
			let methods = saved.point.methods.as_ref()?;

			(saved.cancelled_at_micros.is_none() && methods.feedback_id == feedback_id)
				.then_some((saved, methods))
		})
	};

	for entry in &p.feedback {
		let FeedbackKind::Methods { decision, .. } = &entry.feedback else { continue };
		let Some((saved, methods)) =
			candidates().find(|(saved, _)| saved.feedback_id.as_ref() == Some(&entry.id))
		else {
			continue;
		};
		let scope = match decision {
			MethodDecision::Undecided => continue,
			MethodDecision::Retire => return Some(("", "")),
			MethodDecision::Narrow { scope } => scope,
			MethodDecision::Keep => &methods.scope,
		};

		return Some((scope.as_str(), &saved.point.expected));
	}

	candidates()
		.max_by_key(|(s, _)| s.created_at_micros)
		.map(|(saved, m)| (m.scope.as_str(), saved.point.expected.as_str()))
}

fn plan(
	client: Client,
	target: Target,
	draft: Draft,
	feedback_id: String,
	previous: (&str, &str),
	close: impl Fn() + Copy + 'static,
) -> View {
	let case = draft.field("case", String::new());
	let scope = draft.field("scope", previous.0.into());
	let criterion = draft.field("criterion", previous.1.into());
	let baseline = draft.field("baseline", String::new());
	let proposed = draft.field("proposed", String::new());
	let today = editor::today(client);
	let day = draft.field("date", today.clone());
	let long = move || {
		case.with(|s| s.trim().len() > 512)
			|| scope.with(|s| s.trim().len() > 2_048)
			|| [baseline, proposed].iter().any(|v| v.with(|s| s.trim().len() > 4_096))
			|| criterion.with(|s| s.trim().len() > 16_384)
	};
	let valid_date = prelude::computed(move || {
		day.with(|s| editor::calendar(s.trim()) && s.trim() >= today.as_str())
	});
	let disabled = move || {
		client.busy.get()
			|| long()
			|| !valid_date.get()
			|| [case, scope, criterion, baseline, proposed].into_iter().any(editor::invalid)
	};
	let save = move || {
		if disabled() {
			return;
		}

		let field = |v: Signal<String>| v.get_untracked().trim().to_owned();
		let methods = MethodCheck {
			feedback_id: feedback_id.clone(),
			case_name: field(case),
			scope: field(scope),
			baseline: field(baseline),
			proposed: field(proposed),
		};

		draft.submit(
			client,
			&target.owner,
			WorkCommand::PlanReview {
				point: ReviewPoint {
					id: crate::request_id(),
					work_id: target.work_id.clone(),
					requirements_id: target.revision.clone(),
					result_id: target.result.clone(),
					review_on: field(day),
					expected: field(criterion),
					methods: Some(Box::new(methods)),
				},
			},
		);
	};

	prelude::view()
		.gap(prelude::px(6.))
		.child(work::heading("Compare methods on a new case"))
		.child(work::note(
			"Save both predictions before checking the result. You and the owner can read them.",
		))
		.child(work::note("Case or period"))
		.child(work::search("Name the new case or period", case))
		.child(work::note("Test scope"))
		.child(work::search("Which cases are you testing?", scope))
		.child(work::note("Current method"))
		.child(work::response("Describe the current method and its prediction", baseline))
		.child(work::note("Proposed method"))
		.child(work::response("Describe the change and its prediction", proposed))
		.child(work::note("How will you judge both methods?"))
		.child(work::response("Use the same measure and conditions", criterion))
		.child(work::note("Review date"))
		.child(work::search("Review date (YYYY-MM-DD)", day))
		.child(prelude::when(
			move || !valid_date.get(),
			|| work::note("Choose today or a later date (YYYY-MM-DD)."),
		))
		.child(prelude::when(long, || {
			work::note("Shorten the case, scope or prediction before saving.")
		}))
		.child(
			work::actions()
				.child(work::primary("Save comparison plan", save).disabled(disabled))
				.child(work::action("Cancel", move || {
					draft.discard();

					close()
				})),
		)
}

fn choice<T>(
	name: &'static str,
	items: &'static [(&'static str, T)],
	value: Signal<Option<T>>,
) -> View
where
	T: Copy + Eq + 'static,
{
	prelude::view().gap(prelude::px(4.)).child(work::heading(name)).child(work::actions().child(
		prelude::dynamic(move || {
			let current = value.get();
			let label =
				items.iter().find(|(_, v)| Some(*v) == current).map_or("Choose…", |v| v.0);
			let menu = items
				.iter()
				.map(|&(label, item)| {
					MenuButtonItem::new(label, label).checked(Some(item) == current)
				})
				.collect();

			work::filter_menu(name, label, menu, move |id| {
				value.set(items.iter().find(|v| v.0 == id).map(|v| v.1));
			})
		}),
	))
}

#[cfg(test)]
mod tests {
	use crate::work::feedback::methods::{
		self, FeedbackKind, MethodCheck, MethodDecision, MethodResult, ReviewPoint, WorkFeedback,
		WorkPortfolio,
	};
	use decodex_protocol::work::SavedReviewPoint;

	fn point(id: &str, feedback_id: Option<&str>) -> SavedReviewPoint {
		SavedReviewPoint {
			point: ReviewPoint {
				id: id.into(),
				work_id: "report".into(),
				requirements_id: "v1".into(),
				result_id: "table".into(),
				review_on: "2026-08-10".into(),
				expected: "Absolute error".into(),
				methods: Some(Box::new(MethodCheck {
					feedback_id: "source".into(),
					case_name: id.into(),
					scope: "All subscribers".into(),
					baseline: "Use all subscribers".into(),
					proposed: "Exclude cancellations".into(),
				})),
			},
			feedback_id: feedback_id.map(str::to_owned),
			created_at_micros: 42,
			planned_on: Some("2026-08-09".into()),
			due: false,
			cancelled_at_micros: None,
		}
	}

	#[test]
	fn the_inspector_compares_the_only_due_case_and_never_guesses_between_requests() {
		let mut p = WorkPortfolio {
			review_points: vec![point("later", None), point("today", None)],
			..WorkPortfolio::default()
		};
		let selected = super::super::inspector_review;

		assert!(selected(&p).is_none());

		p.review_points[1].due = true;

		assert_eq!(selected(&p).as_deref(), Some("today"));

		p.next = Some(decodex_protocol::work::WorkNext::Decision);

		assert!(selected(&p).is_none());

		p.next = None;
		p.review_points[0].due = true;

		assert!(selected(&p).is_none());
	}

	#[test]
	fn a_new_case_preserves_the_last_explicit_limits_even_with_an_earlier_reminder() {
		let mut p = WorkPortfolio {
			review_points: vec![
				point("pending", None),
				point("new", Some("note")),
				point("old", Some("scope")),
			],
			feedback: vec![
				("note", "new", MethodDecision::Undecided),
				("scope", "old", MethodDecision::Narrow { scope: "Monthly subscribers".into() }),
			]
			.into_iter()
			.map(|(id, review, decision)| WorkFeedback {
				id: id.into(),
				work_id: "report".into(),
				requirements_id: "v1".into(),
				result_id: "table".into(),
				observed_on: "2026-08-10".into(),
				finding: "Compared with counts".into(),
				source: Some("Report".into()),
				feedback: FeedbackKind::Methods {
					review_id: review.into(),
					result: MethodResult::Mixed,
					decision,
				},
			})
			.collect(),
			..WorkPortfolio::default()
		};

		assert_eq!(
			methods::previous("source", &p),
			Some(("Monthly subscribers", "Absolute error"))
		);
		assert_eq!(methods::previous("unrelated", &p), None);

		if let FeedbackKind::Methods { decision, .. } = &mut p.feedback[0].feedback {
			*decision = MethodDecision::Retire;
		}

		assert_eq!(methods::previous("source", &p), Some(("", "")));
	}
}
