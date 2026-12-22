//! Work details stay private to the local user. A check names the exact evidence used.
use super::{InputState, Target, WorkLink, action, actions, body, heading, note};
use crate::{
	Client,
	work::{evidence, open_work, search, source},
};
use decodex_protocol::work::{
	InputEvidence, WorkCommand, WorkInputCheck, WorkPortfolio, WorkState,
};
use nsh_core::prelude::{
	Element, ParentElement, Signal, Styled, View, dynamic, px, resource, signal, view, when,
};

pub(super) fn panel(
	client: Client,
	target: &Target,
	link: WorkLink,
	checks: &[WorkInputCheck],
) -> View {
	let source_id = link.related_work_id.clone();
	let mut controls =
		actions().child(action("Open related Work", move || open_work(client, source_id.clone())));
	let mut panel = view().gap(px(6.)).child(heading(&link.related_title));
	if !link.downstream {
		if let Some(last) = checks.iter().find(|c| c.link_id == link.id) {
			let label = if link.state == InputState::Checked { "Checked" } else { "Earlier check" };
			panel = panel.child(note(format!("{label}: {}", last.assessment)).selectable(true));
		}
		if target.editable {
			let confirm = signal(false);
			let t = target.clone();
			let id = link.id.clone();
			controls =
				controls.child(action("Remove link…", move || confirm.update(|v| *v = !*v)));
			panel = panel.child(when(
				move || confirm.get(),
				move || {
					let target = t.clone();
					let id = id.clone();
					let remove = action("Remove link", move || {
						let command = WorkCommand::UnlinkInput {
							work_id: target.id.clone(),
							expected_requirements: target.revision.clone(),
							link_id: id.clone(),
						};
						target.submit(client, command);
					})
					.disabled(move || client.busy.get());
					let hint = note(
						"Both Works and earlier checks stay on record. This link will no longer block progress.",
					);
					let cancel = action("Cancel", move || confirm.set(false));
					view().gap(px(4.)).child(hint).child(actions().child(remove).child(cancel))
				},
			));
		}
	}
	panel = panel.child(controls);
	if !link.downstream && link.state == InputState::Review && target.checkable {
		let input = link.related_work_id.clone();
		let target = target.clone();
		let session = source(client);
		let related = resource(
			move || Some((session.get()?, input.clone())),
			|((profile, _), id), _| evidence::load(profile, id),
		);
		panel = panel.child(dynamic(move || {
			if related.loading() {
				return view().child(note("Reading the current evidence…"));
			}
			if let Some(error) = related.error() {
				return view().child(note(error));
			}
			related.with(|value| {
				let Some(p) = value else {
					return view();
				};
				if p.works[0].requirements.id != link.related_requirements_id {
					return view().child(note(
						"The source changed. Refresh Work to review the new evidence.",
					));
				}
				check(client, &target, &link, p)
			})
		}));
	}
	panel
}

fn check(client: Client, target: &Target, link: &WorkLink, p: &WorkPortfolio) -> View {
	let chosen = signal(None::<InputEvidence>);
	let mut panel = view().gap(px(6.)).child(heading("Check the input"));
	let source = &p.works[0];
	let mut options = Vec::new();
	let mut add = |evidence: InputEvidence, label: String| {
		options.push((evidence, label));
	};
	if source.state == WorkState::Completed
		&& let Some(accepted) = &source.assessment
	{
		for result in p.results.iter().filter(|r| accepted.result_ids.contains(&r.id)) {
			let summary = if result.limits.is_empty() {
				result.summary.clone()
			} else {
				format!("{}\nLimits: {}", result.summary, result.limits)
			};
			add(InputEvidence::Result { id: result.id.clone() }, format!("Result: {summary}"));
		}
	}
	for item in p.decisions.iter().filter(|d| d.requirements_id == source.requirements.id) {
		if let Some(answer) = &item.answer {
			add(
				InputEvidence::Decision { id: item.id.clone() },
				format!("{}\nDecision: {answer}", item.question),
			);
		}
	}
	if options.is_empty() {
		return panel.child(note(
			"No current answer or accepted result is available. Refresh Work and check the source.",
		));
	}
	let single = options.len() == 1;
	for (evidence, label) in options {
		if single {
			chosen.set(Some(evidence));
			panel = panel.child(body(label).selectable(true));
		} else {
			panel = panel.child(option(evidence, label, chosen));
		}
	}
	let reason = signal(String::new());
	let over = move || reason.with(|s| s.trim().len() > 4096);
	let blocked = move || {
		client.busy.get()
			|| over()
			|| chosen.with(|id| id.is_none())
			|| reason.with(|s| s.trim().is_empty())
	};
	let target = target.clone();
	let link = link.clone();
	let confirm = action("Confirm input", move || {
		if blocked() {
			return;
		}
		if let Some(evidence) = chosen.get_untracked() {
			target.submit(
				client,
				WorkCommand::CheckInput {
					work_id: target.id.clone(),
					expected_requirements: target.revision.clone(),
					link_id: link.id.clone(),
					expected_input_requirements: link.related_requirements_id.clone(),
					evidence,
					assessment: reason.get_untracked().trim().into(),
				},
			);
		}
	})
	.disabled(blocked);
	let hint =
		note("Previously authorized assignments can continue when all required inputs are ready.");
	let limit = when(over, || note("Shorten the check to 4,096 bytes or less."));
	panel
		.child(search("Why does this input apply?", reason))
		.child(limit)
		.child(hint)
		.child(actions().child(confirm))
}

fn option(evidence: InputEvidence, label: String, chosen: Signal<Option<InputEvidence>>) -> View {
	view().gap(px(3.)).child(body(label).selectable(true)).child(dynamic(move || {
		let selected = chosen.with(|v| v.as_ref() == Some(&evidence));
		let value = evidence.clone();
		actions().child(
			action(if selected { "Selected" } else { "Select evidence" }, move || {
				chosen.set(Some(value.clone()))
			})
			.disabled(selected),
		)
	}))
}
