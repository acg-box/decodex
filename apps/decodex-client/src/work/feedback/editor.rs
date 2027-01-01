use nsh_core::{
	Checked,
	prelude::{
		self, AccessibilityState, Element as _, FluentBuilder as _, ParentElement as _, Signal,
		Styled as _, View,
	},
};
use time::{Date, format_description::well_known::Iso8601};

use crate::{
	settings,
	work::{
		self,
		drafts::{Draft, Form},
		feedback::{
			self, Client, Comparison, FeedbackKind, ReviewPoint, SavedReviewPoint, Target,
			WorkCommand, WorkFeedback, methods,
		},
	},
};

#[derive(Clone, Copy, PartialEq)]
enum Kind {
	Observation,
	Correction,
	Preference,
	Outcome(Comparison),
}
impl Kind {
	fn label(self) -> &'static str {
		match self {
			Self::Observation => "Observed outcome",
			Self::Correction => "Factual correction",
			Self::Preference => "Preference",
			Self::Outcome(c) => feedback::verdict(c),
		}
	}

	fn needs_source(self) -> bool {
		!matches!(self, Self::Preference | Self::Outcome(Comparison::Unknown))
	}
}

pub(super) fn calendar(value: &str) -> bool {
	value.len() == 10
		&& value >= "0001-01-01"
		&& Date::parse(value, &Iso8601::DATE).is_ok_and(|d| d.to_string() == value)
}

pub(super) fn today(client: Client) -> String {
	client
		.snapshot
		.with_untracked(|s| s.as_ref().map(|s| s.work_status.local_day.clone()).unwrap_or_default())
}

pub(super) fn invalid(field: Signal<String>) -> bool {
	field.with(|s| s.trim().is_empty() || s.trim().len() > 16_384)
}

pub(super) fn start(client: Client, results: Vec<(Target, String)>) -> View {
	let plan = prelude::signal(None::<bool>);
	let close = move || plan.set(None);

	prelude::view()
		.gap(prelude::px(5.))
		.child(
			work::actions()
				.child(work::action("Add feedback…", move || plan.set(Some(false))))
				.child(work::action("Plan review…", move || plan.set(Some(true)))),
		)
		.child(prelude::dynamic(move || {
			let schedule = plan.get()?;

			if let [(target, _)] = &results[..] {
				return Some(form(client, target.clone(), schedule, close));
			}

			let selected = prelude::signal(None::<usize>);
			let mut choices = prelude::view()
				.gap(prelude::px(5.))
				.child(work::heading("Choose an accepted result"));

			for (index, (_, summary)) in results.iter().enumerate() {
				choices = choices.child(work::body(summary).selectable(true)).child(
					work::actions()
						.child(work::action("Use this result", move || selected.set(Some(index)))),
				);
			}

			let results = results.clone();

			Some(
				choices
					.child(prelude::when(
						move || selected.get().is_none(),
						move || work::actions().child(work::action("Cancel", close)),
					))
					.child(prelude::dynamic(move || {
						let (target, summary) = results.get(selected.get()?)?;

						Some(
							prelude::view()
								.gap(prelude::px(5.))
								.child(
									work::note(format!("Selected result: {summary}"))
										.selectable(true),
								)
								.child(form(client, target.clone(), schedule, close)),
						)
					})),
			)
		}))
}

pub(super) fn compare(
	client: Client,
	target: Target,
	saved: SavedReviewPoint,
	close: impl Fn() + Copy + 'static,
) -> View {
	if let Some(methods) = saved.point.methods {
		return methods::record(
			client,
			target,
			saved.point.id,
			saved.planned_on.unwrap_or_default(),
			methods.scope,
			close,
		);
	}

	observation(client, target, Some(saved.point.id), None, close)
}

pub(super) fn observation(
	client: Client,
	target: Target,
	review: Option<String>,
	proposal: Option<WorkFeedback>,
	close: impl Fn() + Copy + 'static,
) -> View {
	let day = today(client);
	let id = proposal.as_ref().map(|p| p.id.clone());
	let draft = match &id {
		Some(id) => Draft::new(&target.work_id, &target.revision, Form::Proposal(id.clone())),
		None => target.draft(review.clone()),
	};
	let (date, finding, source) = observation_fields(draft, proposal.as_ref(), &day);
	let comparison = review.is_some();
	let initial = initial_kind(comparison, proposal.as_ref());
	let choice = prelude::signal(initial);
	let selected = prelude::computed(move || feedback_kind(choice.get()?, review.as_deref()));
	let invalid_date = move || date.with(|s| !calendar(s.trim()) || s.trim() > day.as_str());
	let error = invalid_date.clone();
	let needs_source = move || choice.get().is_some_and(Kind::needs_source);
	let too_long = move || {
		finding.with(|s| s.trim().len() > 16_384) || source.with(|s| s.trim().len() > 4_096)
	};
	let blocked = move || {
		client.busy.get()
			|| selected.get().is_none()
			|| invalid_date()
			|| invalid(finding)
			|| too_long()
			|| (needs_source() && source.with(|s| s.trim().is_empty()))
	};
	let disabled = blocked.clone();
	let label = if comparison { "Save comparison" } else { "Save feedback" };
	let editing = prelude::signal(
		proposal.is_none() || draft.has_text() || prelude::untracked(error.clone()),
	);
	let save = super::super::primary(label, move || {
		if blocked() {
			return;
		}

		let Some(feedback) = selected.get_untracked() else { return };
		let source = source.get_untracked().trim().to_owned();

		draft.submit(
			client,
			&target.owner,
			WorkCommand::RecordFeedback {
				entry: WorkFeedback {
					id: id.clone().unwrap_or_else(crate::request_id),
					work_id: target.work_id.clone(),
					requirements_id: target.revision.clone(),
					result_id: target.result.clone(),
					observed_on: date.get_untracked().trim().to_owned(),
					finding: finding.get_untracked().trim().to_owned(),
					source: (!source.is_empty()).then_some(source),
					feedback,
				},
			},
		);
	})
	.disabled(disabled);
	let form = move || {
		let error = error.clone();

		prelude::view()
			.gap(prelude::px(5.))
			.child(options(comparison, choice))
			.when(comparison, |v| {
				v.child(work::note(
					"Compare the same measure and period. If they differ, choose “Not comparable”.",
				))
			})
			.child(work::heading("Observation date"))
			.child(work::search("Observation date (YYYY-MM-DD)", date))
			.child(prelude::when(error, || {
				work::note("Enter a valid date on or before today (YYYY-MM-DD).")
			}))
			.child(work::response(
				if comparison { "What did you find?" } else { "What happened or should change?" },
				finding,
			))
			.child(prelude::dynamic(move || {
				work::note(if needs_source() { "Source (required)" } else { "Source (optional)" })
			}))
			.child(work::search("Source or reference", source))
			.child(prelude::when(too_long, || {
				work::note("Limit the finding to 16 KiB and the source to 4 KiB.")
			}))
	};

	prelude::view()
		.gap(prelude::px(8.))
		.child(
			prelude::when(move || editing.get(), form)
				.otherwise(move || preview(choice.get(), date.get(), finding.get(), source.get())),
		)
		.child(prelude::dynamic(move || work::note(scope(selected.get().as_ref()))))
		.child(work::actions().child(save).child(prelude::dynamic(move || {
			if !editing.get() {
				return work::action("Edit…", move || editing.set(true));
			}

			let original = proposal.clone();

			work::action("Cancel", move || {
				draft.discard();

				if let Some(value) = &original {
					date.set(value.observed_on.clone());
					source.set(value.source.clone().unwrap_or_default());
					finding.set(value.finding.clone());
					choice.set(initial);
					editing.set(false);
				} else {
					close();
				}
			})
		})))
}

fn observation_fields(
	draft: Draft,
	proposal: Option<&WorkFeedback>,
	day: &str,
) -> (Signal<String>, Signal<String>, Signal<String>) {
	let date =
		draft.field("date", proposal.map_or_else(|| day.to_owned(), |p| p.observed_on.clone()));
	let finding = draft.field("finding", proposal.map(|p| p.finding.clone()).unwrap_or_default());
	let source = draft.field("source", proposal.and_then(|p| p.source.clone()).unwrap_or_default());

	(date, finding, source)
}

fn initial_kind(comparison: bool, proposal: Option<&WorkFeedback>) -> Option<Kind> {
	(!comparison).then(|| match proposal.map(|p| &p.feedback) {
		Some(FeedbackKind::Correction) => Kind::Correction,
		Some(FeedbackKind::Preference) => Kind::Preference,
		_ => Kind::Observation,
	})
}

fn feedback_kind(kind: Kind, review: Option<&str>) -> Option<FeedbackKind> {
	match kind {
		Kind::Observation => Some(FeedbackKind::Observation),
		Kind::Correction => Some(FeedbackKind::Correction),
		Kind::Preference => Some(FeedbackKind::Preference),
		Kind::Outcome(comparison) =>
			Some(FeedbackKind::Outcome { review_id: review?.to_owned(), comparison }),
	}
}

fn form(client: Client, target: Target, schedule: bool, close: impl Fn() + Copy + 'static) -> View {
	if !schedule {
		return observation(client, target, None, None, close);
	}

	let draft = Draft::new(&target.work_id, &target.revision, Form::Plan(target.result.clone()));
	let expected = draft.field("expected", String::new());
	let date = draft.field("date", today(client));
	let invalid_date = move || date.with(|s| !calendar(s.trim()));
	let blocked = move || client.busy.get() || invalid_date() || invalid(expected);
	let save = work::action("Save review", move || {
		if blocked() {
			return;
		}

		draft.submit(
			client,
			&target.owner,
			WorkCommand::PlanReview {
				point: ReviewPoint {
					methods: None,
					id: crate::request_id(),
					work_id: target.work_id.clone(),
					requirements_id: target.revision.clone(),
					result_id: target.result.clone(),
					review_on: date.get_untracked().trim().to_owned(),
					expected: expected.get_untracked().trim().to_owned(),
				},
			},
		);
	})
	.disabled(blocked);

	prelude::view()
		.gap(prelude::px(5.))
		.child(work::heading("Expected outcome"))
		.child(work::response("What should happen, and how will you check?", expected))
		.child(work::heading("Review date"))
		.child(work::search("Review date (YYYY-MM-DD)", date))
		.child(prelude::when(invalid_date, || work::note("Enter a valid date (YYYY-MM-DD).")))
		.child(prelude::when(
			move || expected.with(|s| s.trim().len() > 16_384),
			|| work::note("Shorten the expectation to 16 KiB or less."),
		))
		.child(work::note(
			"A reminder will appear on this task. You can compare the evidence yourself. No Agent will start.",
		))
		.child(work::actions().child(save).child(work::action("Cancel", move || {
			draft.discard();

			close()
		})))
}

fn options(outcome: bool, choice: Signal<Option<Kind>>) -> View {
	let values: &'static [Kind] = if outcome {
		&[
			Kind::Outcome(Comparison::Met),
			Kind::Outcome(Comparison::Missed),
			Kind::Outcome(Comparison::Unknown),
			Kind::Outcome(Comparison::Incomparable),
		]
	} else {
		&[Kind::Observation, Kind::Correction, Kind::Preference]
	};

	work::actions().children(values.iter().copied().map(move |kind| {
		let selected = move || choice.get() == Some(kind);

		work::action(kind.label(), move || choice.set(Some(kind)))
			.accessibility_state(move || AccessibilityState {
				pressed: Some(if selected() { Checked::True } else { Checked::False }),
				..Default::default()
			})
			.bg(move || {
				prelude::rgba(if selected() {
					settings::accent_fill(0x45)
				} else {
					super::super::tint()
				})
			})
	}))
}

fn preview(kind: Option<Kind>, date: String, finding: String, source: String) -> View {
	let label = match kind {
		Some(Kind::Preference) => "Review preference",
		Some(Kind::Correction) => "Review correction",
		_ => "Review observation",
	};

	prelude::view()
		.gap(prelude::px(6.))
		.child(work::actions().child(work::heading(label)).child(work::note(date)))
		.child(
			work::body(finding)
				.text_size(prelude::px(13.5))
				.line_height(prelude::px(20.))
				.selectable(true),
		)
		.when(!source.trim().is_empty(), |v| {
			v.child(work::note(format!("Source: {source}")).selectable(true))
		})
}

fn scope(kind: Option<&FeedbackKind>) -> &'static str {
	if kind.is_some_and(FeedbackKind::requires_input_review) {
		"Tasks that rely on this result will need a new input check. Completed tasks stay complete. You and the owner can read the feedback."
	} else if matches!(kind, Some(FeedbackKind::Preference)) {
		"You and the owner can read this note. It won’t apply automatically."
	} else {
		"You and the owner can read this feedback. The original delivery stays unchanged."
	}
}

#[cfg(test)]
mod tests {
	use crate::work::feedback::editor::{self, Comparison, FeedbackKind, Kind};
	#[test]
	fn accept_only_calendar_dates_shared_with_work_storage() {
		assert!(editor::calendar("2024-02-29"));

		for value in ["2023-02-29", "0000-01-01", "2026-2-7", "2026-07-04T00:00", "2026-12-32"] {
			assert!(!editor::calendar(value), "{value}");
		}
	}
	#[test]
	fn preferences_and_missing_evidence_do_not_require_a_source() {
		assert!(!Kind::Preference.needs_source());
		assert!(!Kind::Outcome(Comparison::Unknown).needs_source());
		assert!(Kind::Correction.needs_source());
		assert!(Kind::Observation.needs_source());
		assert!(!FeedbackKind::Observation.requires_input_review());

		for v in [Comparison::Met, Comparison::Missed, Comparison::Incomparable] {
			assert!(Kind::Outcome(v).needs_source());
		}
	}
}
