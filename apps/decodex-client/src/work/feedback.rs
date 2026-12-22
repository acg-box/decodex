//! User-requested follow-up on accepted evidence. No tool, network or scheduling side effect.
mod editor;

use super::{action, actions, body, group, heading, note};
use crate::Client;
use decodex_protocol::{
	AgentActionDto, EntityId,
	work::{
		Comparison, FeedbackKind, ReviewPoint, Work, WorkAcceptance, WorkCommand, WorkFeedback,
		WorkPortfolio,
	},
};
use nsh_core::prelude::{
	ClipboardWrite, Element, FluentBuilder, ParentElement, Signal, Styled, View, dynamic, px,
	set_clipboard_text, signal, spawn, view, when,
};

#[derive(Clone)]
struct Target {
	owner: EntityId,
	work_id: String,
	revision: String,
	result: String,
}
impl Target {
	fn submit(&self, client: Client, command: WorkCommand) {
		client.action(AgentActionDto::ManageWork { agent_id: self.owner.clone(), command });
	}
}

fn verdict(value: Comparison) -> &'static str {
	match value {
		Comparison::Met => "Met expectation",
		Comparison::Missed => "Missed expectation",
		Comparison::Unknown => "Missing evidence",
		Comparison::Incomparable => "Not comparable",
	}
}

fn preference(client: Client, value: String) -> View {
	let copied = signal(false);
	actions()
		.child(dynamic(move || {
			let value = value.clone();
			action(if copied.get() { "Copied" } else { "Copy preference" }, move || {
				let value = value.clone();
				spawn(async move {
					match set_clipboard_text(value).await {
						ClipboardWrite::Written => {
							copied.set(true);
							nsh_core::prelude::set_timeout(
								std::time::Duration::from_millis(1200),
								move || copied.set(false),
							);
						},
						ClipboardWrite::Failed => client.error(
							"Could not copy the preference. Select its text to copy it.".into(),
						),
						ClipboardWrite::Requested => {},
					}
				});
			})
		}))
		.child(note("Saved for this result only. Paste it into a future request to reuse it."))
}

pub(super) fn outcome(
	client: Client,
	entry: &WorkFeedback,
	original: Option<&ReviewPoint>,
) -> View {
	let label = match entry.feedback {
		FeedbackKind::Outcome { comparison, .. } => verdict(comparison),
		FeedbackKind::Correction => "Factual correction",
		FeedbackKind::Preference => "Preference",
	};
	view()
		.gap(px(3.))
		.child(heading(format!("{label} ({})", entry.observed_on)))
		.when_some(original, |v, p| {
			v.child(note(format!("Review planned for {}", p.review_on)))
				.child(note(format!("Expected: {}", p.expected)).selectable(true))
		})
		.child(body(&entry.finding).selectable(true))
		.when(entry.feedback == FeedbackKind::Preference, |v| {
			v.child(preference(client, entry.finding.clone()))
		})
		.when_some(entry.source.as_deref(), |v, s| {
			v.child(note(format!("Source: {s}")).selectable(true))
		})
}

pub(super) fn delivery(
	client: Client,
	w: &Work,
	p: &WorkPortfolio,
	accepted: &WorkAcceptance,
) -> Option<View> {
	let owner = EntityId::new(&w.owner_agent_id).ok()?;
	let revision = &accepted.requirements.id;
	let mut panel =
		view().gap(px(6.)).when(p.feedback.iter().any(|f| &f.requirements_id == revision), |v| {
			v.child(heading("Review history"))
		});
	for f in p.feedback.iter().filter(|f| &f.requirements_id == revision) {
		let original = p.review_points.iter().find(|r| r.feedback_id.as_ref() == Some(&f.id));
		panel = panel.child(outcome(client, f, original.map(|r| &r.point)));
	}
	for item in p
		.review_points
		.iter()
		.filter(|r| &r.point.requirements_id == revision && r.cancelled_at_micros.is_some())
	{
		panel = panel.child(
			note(format!("Cancelled review ({}): {}", item.point.review_on, item.point.expected))
				.selectable(true),
		);
	}
	let results = accepted
		.assessment
		.result_ids
		.iter()
		.filter_map(|id| {
			let result = p.results.iter().find(|r| r.id == *id)?;
			Some((
				Target {
					owner: owner.clone(),
					work_id: w.id.clone(),
					revision: revision.clone(),
					result: id.clone(),
				},
				result.summary.clone(),
			))
		})
		.collect::<Vec<_>>();
	if results.is_empty() {
		return Some(panel);
	}
	Some(panel.child(editor::start(client, results)))
}

// Put every pending check in reach, even when the original acceptance is older than the detail
// page.
pub(super) fn pending(client: Client, w: &Work, p: &WorkPortfolio) -> Option<View> {
	let owner = EntityId::new(&w.owner_agent_id).ok()?;
	let mut panel = group();
	let mut visible = false;
	let open = signal(None::<String>);
	for saved in p
		.review_points
		.iter()
		.filter(|r| r.feedback_id.is_none() && r.cancelled_at_micros.is_none())
	{
		visible = true;
		let point = &saved.point;
		let label = if saved.due { "Review due" } else { "Review on" };
		let mut row = view()
			.gap(px(4.))
			.child(heading(format!("{label} {}", point.review_on)))
			.child(body(&point.expected).selectable(true));
		if point.requirements_id != w.requirements.id {
			row = row.child(note("This review applies to an earlier delivery."));
		}
		if let Some(r) = p.results.iter().find(|r| r.id == point.result_id) {
			row = row.child(
				note(format!("Original result: {}", r.summary)).number_of_lines(3).selectable(true),
			);
		} else {
			row = row.child(note(
				"The original result is outside this page. Check the original evidence before comparing.",
			));
		}
		let target = Target {
			owner: owner.clone(),
			work_id: w.id.clone(),
			revision: point.requirements_id.clone(),
			result: point.result_id.clone(),
		};
		panel = panel.child(row.child(check(client, target, point.clone(), open)));
	}
	visible.then_some(panel)
}

fn check(client: Client, target: Target, point: ReviewPoint, open: Signal<Option<String>>) -> View {
	let id = point.id.clone();
	let toggle = id.clone();
	let cancel = id.clone();
	let confirming = signal(false);
	let save = target.clone();
	view()
		.gap(px(4.))
		.child(
			actions()
				.child(action("Compare outcome…", move || {
					confirming.set(false);
					open.set(Some(toggle.clone()));
				}))
				.child(action("Cancel review…", move || {
					confirming.set(true);
					open.set(Some(cancel.clone()));
				})),
		)
		.child(when(
			move || open.with(|key| key.as_ref() == Some(&id)),
			move || {
				let target = target.clone();
				let save = save.clone();
				let review_id = point.id.clone();
				let close = move || open.set(None);
				let edit = point.clone();
				view()
					.child(when(
						move || !confirming.get(),
						move || editor::compare(client, target.clone(), edit.clone(), close),
					))
					.child(when(
						move || confirming.get(),
						move || {
							let save = save.clone();
							let review_id = review_id.clone();
							view()
								.gap(px(5.))
								.child(note(
									"This removes the reminder and keeps the original expectation on record.",
								))
								.child(
									actions().child(action("Keep review", close)).child(
										action("Cancel review", move || {
											save.submit(
												client,
												WorkCommand::CancelReview {
													work_id: save.work_id.clone(),
													requirements_id: save.revision.clone(),
													review_id: review_id.clone(),
												},
											)
										})
										.disabled(move || client.busy.get()),
									),
								)
						},
					))
			},
		))
}
