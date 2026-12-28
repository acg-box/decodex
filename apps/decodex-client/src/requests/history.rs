//! History questions have native question IDs and do not own inbox events.
mod drafts;
use decodex_protocol::{
	AgentActionDto, AgentAsyncQuestionDto, AgentHistoryResult, ClientProfile, EntityId,
	HistoryText, WireText, agent_async_question_reply,
};
pub(crate) use drafts::reconcile_answers;
use nsh_core::prelude::{
	Accessible, Element, Interactive, ParentElement, Signal, Stored, Styled, View, element_ref, px,
	rgba, signal, spawn, stored, view,
};

use super::{copy, heading, note, selected_request, tint};
use crate::{Client, composer::TEXT_INSET};

#[derive(Clone, PartialEq)]
pub(crate) struct Question {
	profile: ClientProfile,
	source: Option<EntityId>,
	work: EntityId,
	thread: WireText,
	prompt: AgentAsyncQuestionDto,
}

pub(crate) fn pending_question<'a>(
	client: Client,
	history: &'a AgentHistoryResult,
	item: &decodex_protocol::AgentWorkItemDto,
) -> Option<&'a AgentAsyncQuestionDto> {
	if item.status == decodex_protocol::AgentWorkStatusDto::Resolved {
		return None;
	}
	let thread = item.codex_thread_id.as_ref()?;
	let AgentHistoryResult::Available {
		questions,
		questions_recovering: false,
		expired_question_ids,
		misalignment: None,
		..
	} = history
	else {
		return None;
	};
	client.book.submitted.with(|submitted| {
		questions.iter().find(|question| {
			!expired_question_ids.contains(&question.id)
				&& !submitted.contains(&(item.id.clone(), thread.clone(), question.id.clone()))
		})
	})
}

pub(crate) fn selected(client: Client) -> Option<Question> {
	if !client.connected.get() || selected_request(client).is_some() {
		return None;
	}
	let history = client.history.get()?;
	let selected = client.selected.get()?;
	let snapshot = client.snapshot.get()?;
	if snapshot.connection_initializing || snapshot.archived_work_ids.contains(&selected) {
		return None;
	}
	let item = snapshot.work_items.iter().find(|item| item.id == selected)?;
	let thread = item.codex_thread_id.as_deref()?;
	let prompt = pending_question(client, &history, item)?;
	Some(Question {
		profile: client.profile.get()?,
		source: snapshot.runtime_source.clone(),
		work: EntityId::new(selected).ok()?,
		thread: WireText::new(thread).ok()?,
		prompt: prompt.clone(),
	})
}

/// A mounted answer uses the same keyboard and smooth input as a normal message.
/// It never owns the parked conversation editor or its attachments.
#[derive(Clone, Copy)]
pub(crate) struct Answer {
	client: Client,
	target: Stored<Question>,
	pub text: Signal<String>,
}

impl Answer {
	pub(crate) fn new(client: Client, question: Question) -> Self {
		let text = signal(question.load(client));
		Self { client, target: stored(question), text }
	}

	pub(crate) fn change(self, value: &str) {
		let target = self.target.get();
		if selected(self.client).as_ref() == Some(&target) {
			self.text.set(value.into());
			target.save(self.client, value);
		}
	}

	pub(crate) fn submit(self) {
		let value = self.text.get_untracked();
		if !value.trim().is_empty() {
			self.respond(Some(&value));
		}
	}

	fn respond(self, value: Option<&str>) {
		let client = self.client;
		let target = self.target.get();
		if client.busy.get_untracked()
			|| client.composer.is_composing()
			|| selected(client).as_ref() != Some(&target)
		{
			return;
		}
		match response(&target.work, &target.thread, &target.prompt, value) {
			Ok(reply) => {
				let identity = target.identity();
				client.book.submitted.update(|items| {
					items.insert(identity.clone());
				});
				client.track(reply, move |result| {
					if matches!(result, crate::client::ActionResult::Rejected) {
						client.book.submitted.update(|items| {
							items.remove(&identity);
						});
					}
				});
				if !client.busy.get_untracked() {
					client.book.submitted.update(|items| {
						items.remove(&target.identity());
					});
				}
			},
			Err(message) => client.chat_error(message),
		}
	}

	pub(crate) fn card(self) -> View {
		let question = self.target.get();
		let viewport = element_ref();
		let mut content = view().w_full().gap(px(2.)).child(
			view()
				.flex_row()
				.items_center()
				.gap(px(8.))
				.pl(px(TEXT_INSET))
				.child(
					heading(&question.prompt.title)
						.text_size(px(12.5))
						.selectable(true)
						.flex_1()
						.min_w_0(),
				)
				.child(
					crate::composer::button("Skip question")
						.flex_none()
						.min_h(px(24.))
						.px(px(TEXT_INSET))
						.disabled(move || self.client.busy.get())
						.on_press(move || self.respond(None))
						.child(note("Skip")),
				),
		);
		for (i, option) in question.prompt.options.into_iter().enumerate() {
			let item = element_ref();
			let label = format!("Send: {option}");
			let mut row = view()
				.group_named("question-option")
				.flex_row()
				.gap(px(6.))
				.py(px(4.5))
				.px(px(TEXT_INSET))
				.min_h(px(28.))
				.items_start()
				.rounded(px(8.))
				.hover(|s| s.bg(rgba(tint())))
				.focus_visible(|s| s.bg(rgba(tint())))
				.transition_colors()
				.duration(150.)
				.ease_out()
				.role(nsh_core::prelude::AccessibilityRole::Button)
				.cursor_pointer()
				.focusable(true)
				.label(label)
				.element_ref(&item)
				.child(note((i + 1).to_string()).w(px(14.)))
				.child(copy(&option).text_size(px(12.5)).min_w_0().flex_1())
				.child(
					view()
						.flex_none()
						.opacity(0.)
						.group_hover_named("question-option", |s| s.opacity(1.))
						.child(note("Send")),
				);
			row = row.on_press(move || {
				let option = option.clone();
				spawn(async move {
					let bounds = viewport.measure();
					let frame = item.measure();
					let (Some(visible), Some(row)) = (bounds.await, frame.await) else { return };
					if row.page.y.0 + 0.5 < visible.page.y.0
						|| row.page.y.0 + row.frame.size.height.0
							> visible.page.y.0 + visible.frame.size.height.0 + 0.5
					{
						self.client.chat_error("Review the full answer before sending.".into());
						return;
					}
					self.respond(Some(&option));
				});
			});
			content = content.child(row);
		}
		view()
			.w_full()
			.child(crate::motion::scroll().element_ref(&viewport).max_h(px(240.)).child(content))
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
