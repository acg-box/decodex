//! Work details stay private to the local user. A check names the exact evidence used.
use nsh_core::prelude::{self, Element as _, ParentElement as _, Signal, Styled as _, View};

use crate::{
	Client,
	work::{
		self,
		drafts::{Draft, Form},
		evidence, feedback,
		inputs::{Disclosure, InputState, Target, WorkLink},
	},
};
use decodex_protocol::work::{
	InputEvidence, WorkCommand, WorkInputCheck, WorkPortfolio, WorkState,
};

pub(super) fn panel(
	client: Client,
	target: &Target,
	link: WorkLink,
	checks: &[WorkInputCheck],
	disclosure: Disclosure,
) -> View {
	let source_id = link.related_work_id.clone();
	let mut controls = work::actions().child(work::action("Open related task", move || {
		work::open_work(client, source_id.clone())
	}));
	let mut panel = prelude::view().gap(prelude::px(6.)).child(work::heading(&link.related_title));

	if !link.downstream {
		if let Some(last) = checks.iter().find(|c| c.link_id == link.id) {
			let label = if link.state == InputState::Checked { "Checked" } else { "Earlier check" };

			panel =
				panel.child(work::note(format!("{label}: {}", last.assessment)).selectable(true));
		}

		if target.editable {
			let confirm = prelude::signal(false);
			let t = target.clone();
			let id = link.id.clone();

			controls = controls
				.child(work::action("Remove link…", move || confirm.update(|v| *v = !*v)));
			panel = panel.child(prelude::when(
				move || confirm.get(),
				move || {
					let target = t.clone();
					let id = id.clone();
					let remove = work::action("Remove link", move || {
						let command = WorkCommand::UnlinkInput {
							work_id: target.id.clone(),
							expected_requirements: target.revision.clone(),
							link_id: id.clone(),
						};

						target.submit(client, command);
					})
					.disabled(move || client.busy.get());
					let hint = work::note(
						"Both tasks and earlier checks stay on record. This link will no longer block progress.",
					);
					let cancel = work::action("Cancel", move || confirm.set(false));

					prelude::view()
						.gap(prelude::px(4.))
						.child(hint)
						.child(work::actions().child(remove).child(cancel))
				},
			));
		}
	}

	panel = panel.child(controls);

	if !link.downstream && link.state == InputState::Review && target.checkable {
		panel = panel.child(review(client, target, link, Some(disclosure)));
	}

	panel
}

pub(super) fn review(
	client: Client,
	target: &Target,
	link: WorkLink,
	disclosure: Option<Disclosure>,
) -> View {
	let input = link.related_work_id.clone();
	let target = target.clone();
	let session = work::source(client);
	let related = prelude::resource(
		move || Some((session.get()?, input.clone(), work::version(client)?)),
		|((profile, _), id, _), _| evidence::load(profile, id),
	);
	// Keep the editor mounted across updates to unrelated Work. Refresh its
	// choices when new evidence changes the result the user is checking.
	let visible = prelude::computed(move || {
		if let Some(error) = related.error() {
			return Err(error);
		}

		related.with(|p| p.cloned().ok_or("Reading the current evidence…"))
	});

	prelude::view().child(prelude::dynamic(move || match visible.get() {
		Err(message) => prelude::view().child(work::note(message)),
		Ok(p) if p.works[0].requirements.id != link.related_requirements_id => prelude::view()
			.child(work::note("The source changed. Refresh tasks to review the new evidence.")),
		Ok(p) => check(client, &target, &link, &p, disclosure),
	}))
}

fn check(
	client: Client,
	target: &Target,
	link: &WorkLink,
	p: &WorkPortfolio,
	disclosure: Option<Disclosure>,
) -> View {
	let chosen = prelude::signal(None::<InputEvidence>);
	let mut panel = prelude::view().gap(prelude::px(6.));
	let options = evidence_options(client, p);

	if options.is_empty() {
		return panel.child(work::note(
			"No current answer or accepted result is available. Refresh tasks and check the source.",
		));
	}

	let draft = Draft::new(
		&target.id,
		&target.revision,
		Form::Input {
			link: link.id.clone(),
			source_revision: link.related_requirements_id.clone(),
			evidence: options.iter().map(|(evidence, _)| evidence.clone()).collect(),
		},
	);
	let label = match options.as_slice() {
		[(InputEvidence::Decision { .. }, _)] => "Use this answer",
		[(InputEvidence::Result { .. }, _)] => "Use this result",
		_ => "Use selected evidence",
	};
	let single = options.len() == 1;

	for (evidence, content) in options {
		if single {
			chosen.set(Some(evidence));

			panel = panel.child(content);
		} else {
			panel = panel.child(option(evidence, content, chosen));
		}
	}

	let reason = draft.field("reason", String::new());
	let over = move || reason.with(|s| s.trim().len() > 4_096);
	let blocked = move || {
		client.busy.get()
			|| over()
			|| chosen.with(|id| id.is_none())
			|| reason.with(|s| s.trim().is_empty())
	};
	let target = target.clone();
	let link = link.clone();
	let scope = format!("Only for “{}”", target.title);
	let confirm = work::primary(label, move || {
		if blocked() {
			return;
		}

		if let Some(evidence) = chosen.get_untracked() {
			if let Some(disclosure) = disclosure {
				disclosure.expanded.set(Some(true));
				disclosure.active.set(Some(link.id.clone()));
			}

			draft.submit(
				client,
				&target.owner,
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
	let limit = prelude::when(over, || work::note("Shorten the check to 4,096 bytes or fewer."));

	panel
		.child(work::heading("How will you use it? (required)"))
		.child(work::response("Explain how it applies", reason))
		.child(limit)
		.child(work::note(scope))
		.child(work::actions().child(confirm))
		.child(work::note("Authorized tasks can resume once all checks pass."))
}

fn evidence_options(client: Client, p: &WorkPortfolio) -> Vec<(InputEvidence, View)> {
	let source = &p.works[0];
	let mut options = Vec::new();

	if source.state == WorkState::Completed
		&& let Some(accepted) = &source.assessment
	{
		for result in p.results.iter().filter(|r| accepted.result_ids.contains(&r.id)) {
			let summary = if result.limits.is_empty() {
				result.summary.clone()
			} else {
				format!("{}\nLimits: {}", result.summary, result.limits)
			};
			let mut content = prelude::view()
				.gap(prelude::px(4.))
				.child(work::body(format!("Result: {summary}")).selectable(true));
			let latest = p.feedback.iter().find(|f| {
				f.requirements_id == source.requirements.id
					&& f.result_id == result.id
					&& f.feedback.requires_input_review()
			});

			if let Some(entry) = latest {
				let original =
					p.review_points.iter().find(|r| r.feedback_id.as_ref() == Some(&entry.id));

				content =
					content.child(feedback::outcome(client, entry, original.map(|r| &r.point)));
			}

			options.push((
				InputEvidence::Result {
					id: result.id.clone(),
					feedback_id: latest.map(|f| f.id.clone()),
				},
				content,
			));
		}
	}

	for item in p.decisions.iter().filter(|d| d.requirements_id == source.requirements.id) {
		if let Some(answer) = &item.answer {
			options.push((
				InputEvidence::Decision { id: item.id.clone() },
				prelude::view()
					.gap(prelude::px(4.))
					.child(work::note(&item.question).selectable(true))
					.child(work::body(answer).selectable(true)),
			));
		}
	}

	options
}

fn option(evidence: InputEvidence, content: View, chosen: Signal<Option<InputEvidence>>) -> View {
	prelude::view().gap(prelude::px(3.)).child(content).child(prelude::dynamic(move || {
		let selected = chosen.with(|v| v.as_ref() == Some(&evidence));
		let value = evidence.clone();

		work::actions().child(
			work::action(if selected { "Selected" } else { "Select evidence" }, move || {
				chosen.set(Some(value.clone()))
			})
			.disabled(selected),
		)
	}))
}
