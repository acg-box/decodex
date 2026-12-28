//! Review the exact evidence before accepting delivery or changing the criteria.
use super::{
	action, actions, body,
	drafts::{Draft, Form},
	group, heading, note, search,
};
use crate::Client;
use decodex_protocol::{
	EntityId,
	work::{
		CollaborationState, Work, WorkAssessment, WorkCommand, WorkNext, WorkPortfolio,
		WorkRequirements, WorkResult, WorkState,
	},
};
use nsh_core::prelude::{
	ComponentBuilder, Element, FluentBuilder, ParentElement, Signal, Styled, View, computed,
	dynamic, px, rgba, signal, view, when,
};
use std::collections::BTreeSet;

pub(super) fn acceptance_label(by_user: bool, at: i64) -> String {
	let date = crate::catalog::timestamp(at);
	if by_user { format!("Accepted by you on {date}") } else { format!("Accepted on {date}") }
}

#[derive(Clone)]
struct Target {
	owner: EntityId,
	work_id: String,
	revision: String,
}
impl Target {
	fn new(work: &Work) -> Option<Self> {
		Some(Self {
			owner: EntityId::new(&work.owner_agent_id).ok()?,
			work_id: work.id.clone(),
			revision: work.requirements.id.clone(),
		})
	}
}

fn too_long(value: Signal<String>) -> bool {
	value.with(|s| s.trim().len() > 16_384)
}

fn empty(value: Signal<String>) -> bool {
	value.with(|s| s.trim().is_empty())
}

pub(super) fn revise(client: Client, work: &Work, close: impl Fn() + 'static) -> Option<View> {
	if work.state == WorkState::Cancelled {
		return None;
	}
	let target = Target::new(work)?;
	let previous = work.requirements.clone();
	let draft = Draft::new(&work.id, &previous.id, Form::Requirements);
	let goal = draft.field("goal", previous.goal.clone());
	let criteria = draft.field("criteria", previous.criteria.clone());
	let original = previous.clone();
	let blocked = move || {
		client.busy.get()
			|| empty(goal)
			|| empty(criteria)
			|| too_long(goal)
			|| too_long(criteria)
			|| (goal.with(|s| s.trim() == original.goal.trim())
				&& criteria.with(|s| s.trim() == original.criteria.trim()))
	};
	let disabled = blocked.clone();
	let save = super::primary("Save revision", move || {
		if blocked() {
			return;
		}
		let requirements = WorkRequirements {
			id: crate::request_id(),
			goal: goal.get_untracked().trim().into(),
			criteria: criteria.get_untracked().trim().into(),
			source: "user".into(),
		};
		draft.submit(
			client,
			&target.owner,
			WorkCommand::Revise {
				work_id: target.work_id.clone(),
				expected_requirements: target.revision.clone(),
				requirements,
			},
		);
	})
	.disabled(disabled);
	let cancel = action("Cancel", move || {
		goal.set(previous.goal.clone());
		criteria.set(previous.criteria.clone());
		close();
	});
	let explanation = note(match work.state {
		WorkState::Completed =>
			"Saving reopens this task. Earlier decisions and accepted results stay on record.",
		WorkState::Blocked =>
			"Saving clears the current blocker. Earlier decisions and results stay on record.",
		_ => "Earlier decisions and results stay on record. Review them before reuse.",
	});
	let limit = when(
		move || too_long(goal) || too_long(criteria),
		|| note("Shorten each entry to 16 KiB or less."),
	);
	Some(
		view()
			.gap(px(6.))
			.child(heading("Goal"))
			.child(search("Updated goal", goal).auto_focus(true))
			.child(heading("Completion criteria"))
			.child(search("Updated criteria", criteria))
			.child(explanation)
			.child(limit)
			.child(actions().child(save).child(cancel)),
	)
}

pub(super) fn applies(work: &Work, p: &WorkPortfolio, r: &WorkResult) -> bool {
	r.work_id == work.id
		&& (r.requirements_id == work.requirements.id
			|| p.reuses.iter().any(|check| {
				check.work_id == work.id
					&& check.result_id == r.id
					&& check.requirements_id == work.requirements.id
			}))
}

fn active(w: &Work) -> bool {
	w.state == WorkState::Open && !w.user_hold
}

/// Keep delivery and later observations separate. Never present a rejected draft
/// or a result from an earlier revision as the accepted evidence.
pub(super) fn preview(client: Client, w: &Work, p: &WorkPortfolio) -> Option<View> {
	if active(w) && p.next == Some(WorkNext::Review) {
		let result = p.results.iter().find(|r| applies(w, p, r))?;
		return Some(
			group()
				.child(heading("Result to review"))
				.child(body(&result.summary).number_of_lines(5).selectable(true))
				.when(!result.limits.is_empty(), |v| {
					v.child(
						note(format!("Limits: {}", result.limits))
							.number_of_lines(3)
							.selectable(true),
					)
				}),
		);
	}
	let accepted = w
		.assessment
		.as_ref()
		.filter(|a| w.state == WorkState::Completed && a.requirements_id == w.requirements.id)?;
	let entry = p.feedback.iter().find(|f| {
		f.work_id == w.id
			&& f.requirements_id == accepted.requirements_id
			&& accepted.result_ids.contains(&f.result_id)
	});
	Some(
		group()
			.child(heading("Accepted delivery"))
			.child(body(&accepted.summary).number_of_lines(5).selectable(true))
			.when(!accepted.limits.is_empty(), |v| {
				v.child(
					note(format!("Limits: {}", accepted.limits))
						.number_of_lines(3)
						.selectable(true),
				)
			})
			.when_some(entry, |v, f| {
				let original =
					p.review_points.iter().find(|r| r.feedback_id.as_ref() == Some(&f.id));
				v.child(super::feedback::outcome(client, f, original.map(|r| &r.point)))
			}),
	)
}

pub(super) fn earlier(
	client: Client,
	work: &Work,
	p: &WorkPortfolio,
	r: &WorkResult,
) -> Option<View> {
	if r.requirements_id == work.requirements.id || r.work_id != work.id {
		return None;
	}
	if let Some(check) = p.reuses.iter().find(|c| {
		c.work_id == work.id && c.requirements_id == work.requirements.id && c.result_id == r.id
	}) {
		return Some(
			view().child(note(format!("Checked again: {}", check.assessment)).selectable(true)),
		);
	}
	let label = view().gap(px(5.)).child(note("Result from earlier requirements"));
	if !active(work) {
		return Some(label);
	}
	let target = Target::new(work)?;
	let id = r.id.clone();
	let draft = Draft::new(&work.id, &work.requirements.id, Form::Reuse(r.id.clone()));
	let show = signal(draft.has_text());
	let reason = draft.field("reason", String::new());
	let blocked = move || client.busy.get() || empty(reason) || too_long(reason);
	Some(
		label
			.child(actions().child(action("Check for reuse…", move || show.update(|v| *v = !*v))))
			.child(when(
				move || show.get(),
				move || {
					let target = target.clone();
					let id = id.clone();
					view()
						.gap(px(5.))
						.child(search("Why does this result still apply?", reason))
						.child(when(
							move || too_long(reason),
							|| note("Shorten the reason to 16 KiB or less."),
						))
						.child(
							actions()
								.child(
									action("Use for these requirements", move || {
										if blocked() {
											return;
										}
										draft.submit(
											client,
											&target.owner,
											WorkCommand::ReuseResult {
												work_id: target.work_id.clone(),
												expected_requirements: target.revision.clone(),
												result_id: id.clone(),
												assessment: reason.get_untracked().trim().into(),
											},
										);
									})
									.disabled(blocked),
								)
								.child(action("Cancel", move || {
									reason.set(String::new());
									show.set(false);
								})),
						)
				},
			)),
	)
}

pub(super) fn checks(w: &Work, p: &WorkPortfolio) -> Result<Vec<String>, &'static str> {
	let Some(checks) = p
		.input_gates
		.iter()
		.filter(|g| g.work_id == w.id)
		.map(|g| g.check_id.clone())
		.collect::<Option<Vec<_>>>()
	else {
		return Err("Check the required inputs before accepting these results.");
	};
	if p.decisions
		.iter()
		.any(|q| q.work_id == w.id && q.requirements_id == w.requirements.id && q.answer.is_none())
	{
		return Err("Record your decision before accepting these results.");
	}
	if p.collaborations
		.iter()
		.any(|c| c.work_id == w.id && c.required && c.state != CollaborationState::Closed)
	{
		return Err("Review the required contributions before accepting these results.");
	}
	Ok(checks)
}

pub(super) fn review(client: Client, w: &Work, p: &WorkPortfolio) -> Option<View> {
	if !active(w) {
		return None;
	}
	let target = Target::new(w)?;
	let eligible = p
		.results
		.iter()
		.filter(|r| applies(w, p, r))
		.map(|r| r.id.clone())
		.collect::<BTreeSet<_>>();
	let mut options = Vec::new();
	let mut seen = BTreeSet::new();
	let mut drafts = p.file_drafts.iter().collect::<Vec<_>>();
	drafts.sort_by_key(|draft| draft.sources.is_empty());
	for draft in drafts {
		if draft.result_ids.is_empty() || !draft.result_ids.iter().all(|id| eligible.contains(id)) {
			continue;
		}
		seen.extend(draft.result_ids.iter().cloned());
		let title = if draft.files.len() > 1 {
			format!("{} ({} files)", draft.title, draft.files.len())
		} else {
			draft.title.clone()
		};
		options.push((draft.result_ids.clone(), title));
	}
	for result in p.results.iter().filter(|r| eligible.contains(&r.id) && !seen.contains(&r.id)) {
		options.push((vec![result.id.clone()], result.summary.clone()));
	}
	if options.is_empty() {
		return None;
	}
	let checks = match checks(w, p) {
		Ok(checks) => checks,
		Err(message) => return Some(view().child(note(message))),
	};
	let draft = Draft::new(&w.id, &w.requirements.id, Form::Acceptance(checks.clone()));
	let edit = signal(draft.has_text());
	let summary = draft.field("summary", String::new());
	let limits = draft.field("limits", String::new());
	let initial: BTreeSet<_> =
		if options.len() == 1 { options[0].0.iter().cloned().collect() } else { BTreeSet::new() };
	let chosen = signal(initial.clone());
	let blocked = move || {
		client.busy.get()
			|| chosen.with(BTreeSet::is_empty)
			|| empty(summary)
			|| too_long(summary)
			|| too_long(limits)
	};
	let panel = move || {
		let target = target.clone();
		let initial = initial.clone();
		let input_check_ids = checks.clone();
		let mut form = group().child(heading("Accept delivery")).child(note(
			"Select the evidence you checked. This records delivery without authorizing any other action.",
		));
		for (id, text) in &options {
			form = form.child(choice(chosen, id.clone(), text.clone()));
		}
		let save = action("Mark complete", move || {
			if blocked() {
				return;
			}
			let assessment = WorkAssessment {
				input_check_ids: input_check_ids.clone(),
				requirements_id: target.revision.clone(),
				result_ids: chosen.get_untracked().into_iter().collect(),
				summary: summary.get_untracked().trim().into(),
				limits: limits.get_untracked().trim().into(),
			};
			draft.submit(
				client,
				&target.owner,
				WorkCommand::Complete {
					work_id: target.work_id.clone(),
					expected_requirements: target.revision.clone(),
					assessment,
				},
			);
		})
		.disabled(blocked);
		let cancel = action("Cancel", move || {
			summary.set(String::new());
			limits.set(String::new());
			chosen.set(initial.clone());
			edit.set(false);
		});
		form.child(search("How does this meet the criteria?", summary))
			.child(search("Limits or open risks (optional)", limits))
			.child(when(
				move || too_long(summary) || too_long(limits),
				|| note("Shorten each entry to 16 KiB or less."),
			))
			.child(actions().child(save).child(cancel))
	};
	Some(editor("Review results…", edit, panel))
}

fn editor(label: &'static str, edit: Signal<bool>, panel: impl Fn() -> View + 'static) -> View {
	let toggle = action(label, move || edit.update(|v| *v = !*v));
	view().gap(px(6.)).child(actions().child(toggle)).child(when(move || edit.get(), panel))
}

fn choice(chosen: Signal<BTreeSet<String>>, ids: Vec<String>, text: String) -> View {
	let selected = ids.clone();
	let checked =
		computed(move || chosen.with(|picked| selected.iter().all(|id| picked.contains(id))));
	view().child(
		nsh_base::checkbox()
			.checked(move || checked.get())
			.accessibility_label(Some(text.clone().into()))
			.on_change(move |&on: &bool| {
				chosen.update(|picked| {
					for id in &ids {
						if on {
							picked.insert(id.clone());
						} else {
							picked.remove(id);
						}
					}
				})
			})
			.cursor_pointer()
			.flex_row()
			.items_center()
			.min_h(px(28.))
			.gap(px(8.))
			.rounded(px(6.))
			.px(px(6.))
			.hover(|s| s.bg(|| rgba(crate::settings::palette().hover_fill())))
			.focus_visible(crate::overlay::focus_choice)
			.child(
				view()
					.size(px(15.))
					.items_center()
					.justify_center()
					.rounded(px(4.))
					.border_1()
					.border_color(|| rgba(crate::settings::accent_fill(0x90)))
					.child(when(checked, || crate::icon("confirm", 12., super::accent))),
			)
			.child(body(text).min_w_0().flex_1().number_of_lines(2)),
	)
}

pub(super) fn earlier_deliveries(
	client: Client,
	data: &std::sync::Arc<WorkPortfolio>,
) -> Option<View> {
	let w = &data.works[0];
	if !data.acceptances.iter().any(|a| a.work_id == w.id && a.requirements.id != w.requirements.id)
	{
		return None;
	}
	let p = data.clone();
	let open = p
		.feedback_drafts
		.iter()
		.any(|f| f.work_id == w.id && f.requirements_id != w.requirements.id)
		|| client.feedback_draft.with(|v| {
			v.as_ref().is_some_and(|f| f.work_id == w.id && f.requirements_id != w.requirements.id)
		});
	Some(super::disclosure("Earlier deliveries", open, move || {
		let w = &p.works[0];
		let mut page = view().gap(px(10.));
		for accepted in p
			.acceptances
			.iter()
			.filter(|a| a.work_id == w.id && a.requirements.id != w.requirements.id)
		{
			let stamp = acceptance_label(accepted.by_user, accepted.accepted_at_micros);
			let r = &accepted.requirements;
			page = page.child(
				group()
					.child(heading(stamp))
					.child(body(&r.goal).selectable(true))
					.when(r.criteria.trim() != r.goal.trim(), |v| {
						v.child(
							note(format!("Completion criteria: {}", r.criteria)).selectable(true),
						)
					})
					.child(summary(&accepted.assessment))
					.when_some(super::feedback::delivery(client, w, &p, accepted), |v, panel| {
						v.child(panel)
					}),
			);
		}
		page
	}))
}

fn summary(value: &WorkAssessment) -> View {
	let mut ids = format!(
		"Requirements: {}\nResults: {}",
		value.requirements_id,
		value.result_ids.join(", ")
	);
	if !value.input_check_ids.is_empty() {
		ids.push_str(&format!("\nInput checks: {}", value.input_check_ids.join(", ")));
	}
	view()
		.gap(px(4.))
		.child(body(&value.summary).selectable(true))
		.when(!value.limits.is_empty(), |v| {
			v.child(note(format!("Limits: {}", value.limits)).selectable(true))
		})
		.child(identities("Evidence identifiers", ids))
}

pub(super) fn identities(label: &'static str, data: String) -> View {
	let open = signal(false);
	view()
		.gap(px(4.))
		.child(actions().child(dynamic(move || {
			action(if open.get() { "Hide details" } else { label }, move || {
				open.update(|v| *v = !*v)
			})
		})))
		.child(when(move || open.get(), move || note(&data).selectable(true)))
}
