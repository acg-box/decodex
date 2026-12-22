//! Decisions are local user records. Recording an answer never launches the owner.
use super::{
	action, actions, body,
	drafts::{Draft, Form},
	group, heading, note, response,
};
use crate::Client;
use decodex_protocol::{
	AgentActionDto, EntityId,
	work::{Work, WorkCommand, WorkPortfolio, WorkState},
};
use nsh_core::prelude::{Element, ParentElement, Styled, View, px, signal, view, when};
fn submit(client: Client, owner: &EntityId, command: WorkCommand) {
	client.action(AgentActionDto::ManageWork { agent_id: owner.clone(), command });
}

fn form(client: Client, work: &Work, answer_to: Option<String>) -> View {
	let (Ok(owner), work_id, expected_requirements) =
		(EntityId::new(&work.owner_agent_id), work.id.clone(), work.requirements.id.clone())
	else {
		return view();
	};
	let draft = Draft::new(&work_id, &expected_requirements, Form::Decision(answer_to.clone()));
	let value = draft.field("text", String::new());
	let (label, save) = if answer_to.is_some() {
		("Your decision", "Record answer")
	} else {
		("Question to decide", "Save question")
	};
	let over_limit = move || value.with(|s| s.trim().len() > 4096);
	let blocked = move || client.busy.get() || value.with(|s| s.trim().is_empty()) || over_limit();
	let request = crate::request_id();
	view()
		.gap(px(4.))
		.child(response(label, value))
		.child(when(over_limit, || note("Shorten this entry to 4,096 bytes or fewer.")))
		.child(
			actions().child(
				action(save, move || {
					if blocked() {
						return;
					}
					let text = value.get_untracked().trim().to_owned();
					let command = match &answer_to {
						Some(id) => WorkCommand::AnswerDecision {
							id: id.clone(),
							work_id: work_id.clone(),
							expected_requirements: expected_requirements.clone(),
							answer: text,
						},
						None => WorkCommand::AskDecision {
							id: request.clone(),
							work_id: work_id.clone(),
							expected_requirements: expected_requirements.clone(),
							question: text,
						},
					};
					draft.submit(client, &owner, command);
				})
				.disabled(blocked),
			),
		)
}

pub(super) fn current(client: Client, work: &Work, portfolio: &WorkPortfolio) -> Option<View> {
	let mut panel = view().gap(px(8.));
	let open = matches!(work.state, WorkState::Open | WorkState::Blocked);
	let mut any = false;
	for item in portfolio.decisions.iter().filter(|d| d.requirements_id == work.requirements.id) {
		if let Some(answer) = &item.answer {
			panel = panel.child(
				group()
					.child(heading("Recorded decision"))
					.child(note(&item.question).selectable(true))
					.child(body(answer).selectable(true)),
			);
		} else if open {
			panel = panel.child(
				view()
					.gap(px(4.))
					.child(body(&item.question).selectable(true))
					.child(form(client, work, Some(item.id.clone())))
					.child(note("This saves your choice. It does not run or approve an action.")),
			);
		} else {
			continue;
		}
		any = true;
	}
	any.then_some(panel)
}

pub(super) fn panel(client: Client, work: &Work, portfolio: &WorkPortfolio) -> Option<View> {
	let owner = EntityId::new(&work.owner_agent_id).ok()?;
	let current = matches!(work.state, WorkState::Open | WorkState::Blocked);
	let ask = current && !work.user_hold;
	let assistant = client
		.snapshot
		.with_untracked(|s| s.as_ref()?.assistant.agent_id.clone())
		.filter(|id| id != &work.owner_agent_id);
	if !ask && portfolio.decisions.is_empty() && assistant.is_none() {
		return None;
	}
	let mut panel = group();
	for item in &portfolio.decisions {
		let active = current && item.requirements_id == work.requirements.id;
		let label = if item.answer.is_some() {
			"Decision"
		} else if active {
			"Needs your decision"
		} else {
			"Previous question"
		};
		let title = if work.requirements.id == item.requirements_id {
			label.to_owned()
		} else {
			format!("{label} ({})", item.requirements_id)
		};
		panel = panel.child(heading(title)).child(body(&item.question).selectable(true));
		if let Some(answer) = &item.answer {
			panel = panel.child(body(answer).selectable(true));
		} else if active {
			panel = panel
				.child(form(client, work, Some(item.id.clone())))
				.child(note("This saves your choice. It does not run or approve an action."));
		}
	}
	let question = Draft::new(&work.id, &work.requirements.id, Form::Decision(None));
	let add = signal(ask && question.has_text());
	let mut controls = actions();
	if ask {
		controls = controls.child(action(
			move || {
				if add.get() {
					"Hide question"
				} else if question.has_text() {
					"Resume question"
				} else {
					"Add decision"
				}
			},
			move || add.update(|open| *open = !*open),
		));
	}
	let confirm = signal(false);
	if let Some(assistant_id) = assistant {
		let shared = portfolio.overview_grants.iter().any(|g| {
			g.assistant_id == assistant_id
				&& g.work_id == work.id
				&& g.requirements_id == work.requirements.id
		});
		let command = WorkCommand::ShareOverview {
			work_id: work.id.clone(),
			expected_requirements: work.requirements.id.clone(),
			assistant_id,
			shared: !shared,
		};
		let save = move || submit(client, &owner, command.clone());
		if shared {
			controls = controls
				.child(action("Stop sharing status", save).disabled(move || client.busy.get()));
			panel = panel.child(note(
				"The Assistant can see this Work’s title, owner, identifiers and status.",
			));
		} else {
			controls = controls
				.child(action("Share status…", move || confirm.update(|open| *open = !*open)));
			panel=panel.child(when(move||confirm.get(),move||{
                let save=save.clone();
                view().gap(px(6.))
                    .child(note("The Assistant can see the title, owner, identifiers and status for these requirements. Questions, answers and evidence stay private."))
                    .child(actions()
                        .child(action("Share with Assistant",save).disabled(move||client.busy.get()))
                        .child(action("Cancel",move||confirm.set(false))))
            }));
		}
	}
	panel = panel.child(controls);
	if ask {
		let work = work.clone();
		panel = panel.child(when(move || add.get(), move || form(client, &work, None)));
	}
	Some(panel)
}
