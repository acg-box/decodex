//! History questions have native question IDs and do not own inbox events.
use decodex_protocol::{
	AgentActionDto, AgentAsyncQuestionDto, AgentHistoryResult, ClientProfile, EntityId,
	HistoryText, WireText, agent_async_question_reply,
};
use nsh_core::prelude::{
	ParentElement, Stored, Styled, View, effect, px, rgba, signal, stored, view, when,
};

use super::{control, field, heading, note, row, selected_request, surface};
use crate::Client;

#[derive(Clone, PartialEq)]
pub(super) struct Question {
	profile: ClientProfile,
	source: Option<EntityId>,
	work: EntityId,
	thread: WireText,
	prompt: AgentAsyncQuestionDto,
}

pub(super) type Drafts = Vec<(Question, String)>;

pub(super) fn drafts(client: Client) -> Stored<Drafts> {
	let drafts = stored(Drafts::new());
	effect(move || {
		let (Some(work), Some(history)) = (client.selected.get(), client.history.get()) else {
			return;
		};
		let AgentHistoryResult::Available {
			questions,
			questions_recovering: false,
			questions_truncated: false,
			misalignment: None,
			..
		} = &*history
		else {
			return;
		};
		drafts.with(|items| {
			items.retain(|(q, _)| q.work.as_str() != work || questions.contains(&q.prompt));
		});
	});
	drafts
}

pub(super) fn selected(client: Client) -> Option<Question> {
	if !client.connected.get() {
		return None;
	}
	let history = client.history.get()?;
	let AgentHistoryResult::Available {
		questions,
		questions_recovering: false,
		expired_question_ids,
		misalignment: None,
		..
	} = &*history
	else {
		return None;
	};
	let prompt = questions.iter().find(|question| !expired_question_ids.contains(&question.id))?;
	let selected = client.selected.get()?;
	let snapshot = client.snapshot.get()?;
	if snapshot.connection_initializing || snapshot.archived_work_ids.contains(&selected) {
		return None;
	}
	let item = snapshot.work_items.iter().find(|item| item.id == selected)?;
	Some(Question {
		profile: client.profile.get()?,
		source: snapshot.runtime_source.clone(),
		work: EntityId::new(selected).ok()?,
		thread: WireText::new(item.codex_thread_id.as_deref()?).ok()?,
		prompt: prompt.clone(),
	})
}

impl Question {
	pub(super) fn render(self, client: Client, drafts: Stored<Drafts>) -> View {
		let text = drafts.with(|items| {
			items
				.iter()
				.find(|(q, _)| q == &self)
				.map(|(_, answer)| answer.clone())
				.unwrap_or_default()
		});
		let input = signal(text);
		let owner = self.clone();
		effect(move || {
			let answer = input.get();
			drafts.with(|items| {
				items.retain(|(q, _)| q != &owner);
				if !answer.is_empty() {
					items.push((owner.clone(), answer));
				}
			});
		});

		let sent = signal(false);
		let action = |label, skip: bool| {
			let target = self.clone();
			control(label, move || {
				if client.busy.get_untracked()
					|| sent.get_untracked()
					|| selected_request(client).is_some()
					|| selected(client).as_ref() != Some(&target)
				{
					return;
				}
				let value = (!skip).then(|| input.get_untracked());
				match response(&target.work, &target.thread, &target.prompt, value.as_deref()) {
					Ok(reply) => {
						client.action(reply);
						sent.set(client.busy.get_untracked());
					},
					Err(message) => client.error(message),
				}
			})
			.disabled(move || client.busy.get() || sent.get())
		};
		let mut body = view().gap(px(7.)).child(heading(&self.prompt.title));
		for option in &self.prompt.options {
			let selected = option.clone();
			let value = option.clone();
			body = body.child(
				control(option, move || input.set(value.clone()))
					.selected(move || input.get() == selected)
					.selected_style(|s| s.bg(rgba(0xe49a7045))),
			);
		}
		surface(
			body.child(field(&self.prompt.title, input, false))
				.child(row().child(action("Send answer", false)).child(action("Skip", true)))
				.child(when(
					move || sent.get() && !client.busy.get(),
					move || {
						row()
							.child(note("Check the conversation before replying again."))
							.child(control("Review answer", move || sent.set(false)))
					},
				)),
		)
	}
}

pub(super) fn response(
	work: &EntityId,
	thread: &WireText,
	prompt: &AgentAsyncQuestionDto,
	answer: Option<&str>,
) -> Result<AgentActionDto, String> {
	let question_id = WireText::new(&prompt.id).map_err(|_| "This question is unavailable.")?;
	let work_id = work.clone();
	let Some(text) = answer else {
		return Ok(AgentActionDto::SkipQuestion {
			work_id,
			thread_id: thread.clone(),
			question_id,
		});
	};
	// Validate the entire native envelope, then send only the user's answer.
	agent_async_question_reply(prompt, text)?;
	let answer = HistoryText::new(text.trim()).map_err(|_| "Shorten the answer and try again.")?;
	Ok(AgentActionDto::AnswerQuestion { work_id, question_id, answer })
}
