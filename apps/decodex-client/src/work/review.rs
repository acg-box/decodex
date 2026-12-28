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
use nsh_core::prelude::{Element, ParentElement, Styled, View, px, view, when};
fn submit(client: Client, owner: &EntityId, command: WorkCommand) {
	client.action(AgentActionDto::ManageWork { agent_id: owner.clone(), command });
}

fn form(
	client: Client,
	work: &Work,
	answer_to: Option<String>,
	dismiss: Option<super::ButtonElement>,
) -> View {
	let (Ok(owner), work_id, expected_requirements) =
		(EntityId::new(&work.owner_agent_id), work.id.clone(), work.requirements.id.clone())
	else {
		return view();
	};
	let draft = Draft::new(&work_id, &expected_requirements, Form::Decision(answer_to.clone()));
	let value = draft.field("text", String::new());
	let (label, save) = if answer_to.is_some() {
		("Your answer", "Save answer")
	} else {
		("Question to decide", "Save question")
	};
	let over_limit = move || value.with(|s| s.trim().len() > 4096);
	let blocked = move || client.busy.get() || value.with(|s| s.trim().is_empty()) || over_limit();
	let request = crate::request_id();
	view()
		.gap(px(4.))
		.child(response(label, value).auto_focus(answer_to.is_none()))
		.child(when(over_limit, || note("Shorten this entry to 4,096 bytes or fewer.")))
		.child(
			actions()
				.child(
					crate::work::primary(save, move || {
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
				)
				.children(dismiss),
		)
}

// Keep only current, unanswered questions beside the task. Earlier decisions
// remain in the record, separate from any new request.
pub(super) fn questions(client: Client, work: &Work, portfolio: &WorkPortfolio) -> Option<View> {
	if !matches!(work.state, WorkState::Open | WorkState::Blocked) {
		return None;
	}
	let mut questions = portfolio
		.decisions
		.iter()
		.filter(|item| {
			item.work_id == work.id
				&& item.requirements_id == work.requirements.id
				&& item.answer.is_none()
		})
		.peekable();
	questions.peek()?;
	Some(
		view()
			.gap(px(8.))
			.children(questions.map(|item| {
				view().gap(px(4.)).child(body(&item.question).selectable(true)).child(form(
					client,
					work,
					Some(item.id.clone()),
					None,
				))
			}))
			.child(note("Saving an answer does not authorize any action.")),
	)
}

pub(super) fn history(work: &Work, portfolio: &WorkPortfolio) -> Option<View> {
	let current = matches!(work.state, WorkState::Open | WorkState::Blocked);
	let mut panel = group();
	let mut any = false;
	for item in portfolio.decisions.iter().filter(|d| d.work_id == work.id) {
		if current && item.requirements_id == work.requirements.id && item.answer.is_none() {
			continue;
		}
		any = true;
		let label = if item.answer.is_some() { "Decision" } else { "Previous question" };
		let title = if work.requirements.id == item.requirements_id {
			label.to_owned()
		} else {
			format!("{label} ({})", item.requirements_id)
		};
		panel = panel.child(heading(title)).child(body(&item.question).selectable(true));
		if let Some(answer) = &item.answer {
			panel = panel.child(body(answer).selectable(true));
		}
	}
	any.then_some(panel)
}

pub(super) fn ask(client: Client, work: &Work, close: impl Fn() + 'static) -> View {
	view().gap(px(6.)).child(heading("New question")).child(form(
		client,
		work,
		None,
		Some(action("Close", close)),
	))
}

pub(super) fn sharing(
	client: Client,
	work: &Work,
	portfolio: &WorkPortfolio,
) -> Option<WorkCommand> {
	let assistant_id = client
		.snapshot
		.with_untracked(|s| s.as_ref()?.assistant.agent_id.clone())
		.filter(|id| id != &work.owner_agent_id)?;
	let shared = portfolio.overview_grants.iter().any(|g| {
		g.assistant_id == assistant_id
			&& g.work_id == work.id
			&& g.requirements_id == work.requirements.id
	});
	Some(WorkCommand::ShareOverview {
		work_id: work.id.clone(),
		expected_requirements: work.requirements.id.clone(),
		assistant_id,
		shared: !shared,
	})
}

pub(super) fn share(
	client: Client,
	work: &Work,
	command: WorkCommand,
	close: impl Fn() + 'static,
) -> Option<View> {
	let owner = EntityId::new(&work.owner_agent_id).ok()?;
	let grant = matches!(command, WorkCommand::ShareOverview { shared: true, .. });
	let save = if grant { "Share with Assistant" } else { "Stop sharing" };
	let panel = view().gap(px(6.))
		.child(heading(if grant { "Share status with Assistant?" } else { "Stop sharing status with Assistant?" }))
		.child(note(if grant {
			"The Assistant will see the title, owner, identifiers and status for these requirements. Questions, answers and evidence stay private."
		} else {
			"The Assistant can see this task’s title, owner, identifiers and status until you stop sharing."
		}))
		.child(actions()
			.child(super::primary(save, move || submit(client, &owner, command.clone())).disabled(move || client.busy.get()))
			.child(action("Cancel", close)));
	Some(panel)
}
