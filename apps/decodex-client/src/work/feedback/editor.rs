use super::{
	super::{
		drafts::{Draft, Form},
		response, search,
	},
	Client, Comparison, FeedbackKind, ReviewPoint, SavedReviewPoint, Target, WorkCommand,
	WorkFeedback, action, actions, body, heading, note, verdict,
};
use nsh_core::prelude::{
	AccessibilityState, Element, FluentBuilder, ParentElement, Signal, Styled, View, computed,
	dynamic, px, rgba, signal, view, when,
};
use time::{Date, format_description::well_known::Iso8601};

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
	let plan = signal(None::<bool>);
	let close = move || plan.set(None);
	view()
		.gap(px(5.))
		.child(
			actions()
				.child(action("Add feedback…", move || plan.set(Some(false))))
				.child(action("Plan review…", move || plan.set(Some(true)))),
		)
		.child(dynamic(move || {
			let schedule = plan.get()?;
			if let [(target, _)] = &results[..] {
				return Some(form(client, target.clone(), schedule, close));
			}
			let selected = signal(None::<usize>);
			let mut choices = view().gap(px(5.)).child(heading("Choose an accepted result"));
			for (index, (_, summary)) in results.iter().enumerate() {
				choices = choices.child(body(summary).selectable(true)).child(
					actions().child(action("Use this result", move || selected.set(Some(index)))),
				);
			}
			let results = results.clone();
			Some(
				choices
					.child(when(
						move || selected.get().is_none(),
						move || actions().child(action("Cancel", close)),
					))
					.child(dynamic(move || {
						let (target, summary) = results.get(selected.get()?)?;
						Some(
							view()
								.gap(px(5.))
								.child(note(format!("Selected result: {summary}")).selectable(true))
								.child(form(client, target.clone(), schedule, close)),
						)
					})),
			)
		}))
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
	let save = action("Save review", move || {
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
	view()
		.gap(px(5.))
		.child(heading("Expected outcome"))
		.child(response("What should happen, and how will you check?", expected))
		.child(heading("Review date"))
		.child(search("Review date (YYYY-MM-DD)", date))
		.child(when(invalid_date, || note("Enter a valid date (YYYY-MM-DD).")))
		.child(when(
			move || expected.with(|s| s.trim().len() > 16_384),
			|| note("Shorten the expectation to 16 KiB or less."),
		))
		.child(note(
			"A reminder will appear on this task. You can compare the evidence yourself. No Agent will start.",
		))
		.child(actions().child(save).child(action("Cancel", move || {
			draft.discard();
			close()
		})))
}

pub(super) fn compare(
	client: Client,
	target: Target,
	saved: SavedReviewPoint,
	close: impl Fn() + Copy + 'static,
) -> View {
	if let Some(methods) = saved.point.methods {
		return super::methods::record(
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
			Self::Outcome(c) => verdict(c),
		}
	}

	fn needs_source(self) -> bool {
		!matches!(self, Self::Preference | Self::Outcome(Comparison::Unknown))
	}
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
	actions().children(values.iter().copied().map(move |kind| {
		let selected = move || choice.get() == Some(kind);
		action(kind.label(), move || choice.set(Some(kind)))
			.accessibility_state(move || AccessibilityState {
				pressed: Some(if selected() {
					nsh_core::Checked::True
				} else {
					nsh_core::Checked::False
				}),
				..Default::default()
			})
			.bg(move || {
				rgba(if selected() {
					crate::settings::accent_fill(0x45)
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
	view()
		.gap(px(6.))
		.child(actions().child(heading(label)).child(note(date)))
		.child(body(finding).text_size(px(13.5)).line_height(px(20.)).selectable(true))
		.when(!source.trim().is_empty(), |v| {
			v.child(note(format!("Source: {source}")).selectable(true))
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
	let date = draft
		.field("date", proposal.as_ref().map_or_else(|| day.clone(), |p| p.observed_on.clone()));
	let finding =
		draft.field("finding", proposal.as_ref().map(|p| p.finding.clone()).unwrap_or_default());
	let source =
		draft.field("source", proposal.as_ref().and_then(|p| p.source.clone()).unwrap_or_default());
	let comparison = review.is_some();
	let initial = (!comparison).then(|| match proposal.as_ref().map(|p| &p.feedback) {
		Some(FeedbackKind::Correction) => Kind::Correction,
		Some(FeedbackKind::Preference) => Kind::Preference,
		_ => Kind::Observation,
	});
	let choice = signal(initial);
	let selected = computed(move || match choice.get()? {
		Kind::Observation => Some(FeedbackKind::Observation),
		Kind::Correction => Some(FeedbackKind::Correction),
		Kind::Preference => Some(FeedbackKind::Preference),
		Kind::Outcome(comparison) =>
			Some(FeedbackKind::Outcome { review_id: review.clone()?, comparison }),
	});
	let invalid_date = move || date.with(|s| !calendar(s.trim()) || s.trim() > day.as_str());
	let error = invalid_date.clone();
	let needs_source = move || choice.get().is_some_and(Kind::needs_source);
	let too_long =
		move || finding.with(|s| s.trim().len() > 16_384) || source.with(|s| s.trim().len() > 4096);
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
	let editing = signal(
		proposal.is_none() || draft.has_text() || nsh_core::prelude::untracked(error.clone()),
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
		view()
			.gap(px(5.))
			.child(options(comparison, choice))
			.when(comparison, |v| {
				v.child(note(
					"Compare the same measure and period. If they differ, choose “Not comparable”.",
				))
			})
			.child(heading("Observation date"))
			.child(search("Observation date (YYYY-MM-DD)", date))
			.child(when(error, || note("Enter a valid date on or before today (YYYY-MM-DD).")))
			.child(response(
				if comparison { "What did you find?" } else { "What happened or should change?" },
				finding,
			))
			.child(dynamic(move || {
				note(if needs_source() { "Source (required)" } else { "Source (optional)" })
			}))
			.child(search("Source or reference", source))
			.child(when(too_long, || note("Limit the finding to 16 KiB and the source to 4 KiB.")))
	};
	view()
		.gap(px(8.))
		.child(
			when(move || editing.get(), form)
				.otherwise(move || preview(choice.get(), date.get(), finding.get(), source.get())),
		)
		.child(dynamic(move || note(scope(selected.get().as_ref()))))
		.child(actions().child(save).child(dynamic(move || {
			if !editing.get() {
				return action("Edit…", move || editing.set(true));
			}
			let original = proposal.clone();
			action("Cancel", move || {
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

#[cfg(test)]
mod tests {
	use super::*;
	#[test]
	fn accept_only_calendar_dates_shared_with_work_storage() {
		assert!(calendar("2024-02-29"));
		for value in ["2023-02-29", "0000-01-01", "2026-2-7", "2026-07-04T00:00", "2026-12-32"] {
			assert!(!calendar(value), "{value}");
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
