//! History questions have native question IDs and do not own inbox events.
mod drafts;
use decodex_protocol::{
	AgentActionDto, AgentAsyncQuestionDto, AgentHistoryResult, AgentQuestionAnswer, ClientProfile,
	EntityId, HistoryText, WireText, agent_async_question_replies,
};
pub(crate) use drafts::reconcile_answers;
use nsh_core::prelude::{
	Accessible, Element, Interactive, ParentElement, Signal, Stored, Styled, View, element_ref, px,
	rgba, signal, spawn, stored, view, when,
};

use super::{copy, heading, note, selected_request, tint};
use crate::{Client, composer::TEXT_INSET};

#[derive(Clone, PartialEq)]
pub(crate) struct Question {
	profile: ClientProfile,
	source: Option<EntityId>,
	work: EntityId,
	thread: WireText,
	prompts: Vec<AgentAsyncQuestionDto>,
}

pub(crate) fn pending_question<'a>(
	client: Client,
	history: &'a AgentHistoryResult,
	item: &decodex_protocol::AgentWorkItemDto,
) -> Option<&'a AgentAsyncQuestionDto> {
	pending(client, history, item).into_iter().next()
}

fn pending<'a>(
	client: Client,
	history: &'a AgentHistoryResult,
	item: &decodex_protocol::AgentWorkItemDto,
) -> Vec<&'a AgentAsyncQuestionDto> {
	let Some(thread) = item.codex_thread_id.as_ref() else {
		return vec![];
	};
	let AgentHistoryResult::Available {
		questions,
		questions_recovering: false,
		expired_question_ids,
		misalignment: None,
		..
	} = history
	else {
		return vec![];
	};
	if item.status == decodex_protocol::AgentWorkStatusDto::Resolved {
		return vec![];
	}
	client.book.submitted.with(|submitted| {
		questions
			.iter()
			.filter(|question| {
				!expired_question_ids.contains(&question.id)
					&& !submitted.contains(&(item.id.clone(), thread.clone(), question.id.clone()))
			})
			.collect()
	})
}

fn group(questions: Vec<&AgentAsyncQuestionDto>) -> Option<Vec<AgentAsyncQuestionDto>> {
	let first = *questions.first()?;
	let Some(request) = first.request_id() else {
		return Some(vec![first.clone()]);
	};
	Some(
		questions
			.into_iter()
			.filter(|q| q.request_id().as_ref() == Some(&request))
			.cloned()
			.collect(),
	)
}

impl Question {
	pub(crate) fn source_item(&self) -> Option<(String, String)> {
		Some((self.thread.as_str().into(), self.prompts.first()?.request_id()?))
	}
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
	let prompts = group(pending(client, &history, item))?;
	Some(Question {
		profile: client.profile.get()?,
		source: snapshot.runtime_source.clone(),
		work: EntityId::new(selected).ok()?,
		thread: WireText::new(thread).ok()?,
		prompts,
	})
}

/// A mounted answer uses the same keyboard and smooth input as a normal message.
/// It never owns the parked conversation editor or its attachments.
#[derive(Clone, Copy)]
pub(crate) struct Answer {
	client: Client,
	target: Stored<Question>,
	page: Signal<usize>,
	index: usize,
	next: Option<usize>,
	pub text: Signal<String>,
	choice: Signal<Option<String>>,
	skipped: Signal<bool>,
}

impl Answer {
	pub(crate) fn new(
		client: Client,
		question: Question,
		page: Signal<usize>,
		index: usize,
	) -> Self {
		// Only another page can be missing. It cannot change until we navigate.
		let next = if index + 1 < question.prompts.len() {
			Some(index + 1)
		} else {
			(0..index).find(|i| {
				question
					.load(client, *i)
					.is_none_or(|d| !d.text.is_empty() && d.text.trim().is_empty())
			})
		};
		let entry = question.load(client, index);
		let choice = entry.as_ref().and_then(|x| x.selected.clone());
		let skipped = entry.as_ref().is_some_and(|x| x.text.is_empty());
		let text = entry.filter(|_| choice.is_none()).map(|x| x.text).unwrap_or_default();
		Self {
			client,
			target: stored(question),
			page,
			index,
			next,
			text: signal(text),
			choice: signal(choice),
			skipped: signal(skipped),
		}
	}

	fn active(self) -> bool {
		self.page.get_untracked() == self.index
			&& !self.client.busy.get_untracked()
			&& !self.client.composer.is_composing()
			&& selected(self.client).as_ref() == Some(&self.target.get())
	}

	fn go(self, index: usize) {
		if self.active() && index < self.target.get().prompts.len() {
			self.page.set(index);
		}
	}

	pub(crate) fn change(self, value: &str) {
		let target = self.target.get();
		if self.page.get_untracked() == self.index
			&& selected(self.client).as_ref() == Some(&target)
		{
			self.text.set(value.into());
			self.choice.set(None);
			self.skipped.set(false);
			target.save(self.client, self.index, value, None, false);
		}
	}

	pub(crate) fn ready(self) -> bool {
		self.skipped.get()
			|| self.choice.get().is_some()
			|| self.text.with(|text| !text.trim().is_empty())
	}

	pub(crate) fn advances(self) -> bool {
		self.next.is_some()
	}

	pub(crate) fn label(self) -> &'static str {
		if self.advances() {
			"Next question (Enter)"
		} else if self.target.get().prompts.len() > 1 {
			"Send answers (Enter)"
		} else {
			"Send answer (Enter)"
		}
	}

	pub(crate) fn submit(self) {
		if !self.active() || !self.ready() {
			return;
		}
		if let Some(index) = self.next {
			self.page.set(index);
		} else {
			self.respond();
		}
	}

	fn choose(self, option: &str) {
		if !self.active() {
			return;
		}
		let target = self.target.get();
		if self.choice.get_untracked().as_deref() == Some(option) {
			let custom =
				target.load(self.client, self.index).and_then(|d| d.custom).unwrap_or_default();
			self.change(&custom);
			return;
		}
		target.save(self.client, self.index, option, Some(option), false);
		self.choice.set(Some(option.to_owned()));
		self.skipped.set(false);
		self.text.set(String::new());
		if target.prompts.len() == 1 {
			self.respond();
		} else if self.index + 1 < target.prompts.len() {
			self.page.set(self.index + 1);
		}
	}

	fn skip(self) {
		if !self.active() {
			return;
		}
		let target = self.target.get();
		if self.skipped.get_untracked() {
			let custom =
				target.load(self.client, self.index).and_then(|d| d.custom).unwrap_or_default();
			self.change(&custom);
			return;
		}
		target.save(self.client, self.index, "", None, true);
		self.choice.set(None);
		self.skipped.set(true);
		self.text.set(String::new());
		if let Some(next) = self.next {
			self.page.set(next);
		} else if (0..target.prompts.len())
			.all(|i| target.load(self.client, i).is_some_and(|d| d.text.is_empty()))
		{
			self.respond();
		}
	}

	fn respond(self) {
		let client = self.client;
		let target = self.target.get();
		let values: Vec<_> =
			(0..target.prompts.len()).map(|i| target.load(client, i).map(|d| d.text)).collect();
		let reply = match response(&target.work, &target.thread, &target.prompts, &values) {
			Ok(reply) => reply,
			Err(message) => {
				client.chat_error(message);
				return;
			},
		};
		let identities = target.prompts.iter().map(|q| target.identity(&q.id)).collect::<Vec<_>>();
		client.book.submitted.update(|items| items.extend(identities.iter().cloned()));
		let clear = move || {
			client.book.submitted.update(|items| {
				for identity in &identities {
					items.remove(identity);
				}
			})
		};
		let rejected = clear.clone();
		client.track(reply, move |result| {
			if matches!(result, crate::client::ActionResult::Rejected) {
				rejected();
			}
		});
		if !client.busy.get_untracked() {
			clear();
		}
	}

	fn arrow(self, forward: bool, total: usize) -> View {
		let (name, label, index) = if forward {
			("chevron-right", "Next question", self.index + 1)
		} else {
			("chevron-left", "Previous question", self.index.saturating_sub(1))
		};
		let disabled = index == self.index || index >= total;
		crate::composer::button(label)
			.w(px(20.))
			.h(px(24.))
			.disabled(move || disabled || self.client.busy.get())
			.opacity(if disabled { 0.3 } else { 1. })
			.on_press(move || self.go(index))
			.child(crate::icon(name, 12., crate::settings::muted))
	}

	pub(crate) fn card(self) -> View {
		let target = self.target.get();
		let total = target.prompts.len();
		let prompt = target.prompts[self.index].clone();
		let viewport = element_ref();
		let mut header =
			view().flex_row().items_center().gap(px(6.)).pl(px(TEXT_INSET)).child(
				heading(&prompt.title).text_size(px(12.5)).selectable(true).flex_1().min_w_0(),
			);
		if total > 1 {
			header = header.child(
				view()
					.flex_row()
					.items_center()
					.flex_none()
					.child(self.arrow(false, total))
					.child(note(format!("{} of {}", self.index + 1, total)).px(px(2.)))
					.child(self.arrow(true, total)),
			);
		}
		header = header.child(
			crate::composer::button("Skip question")
				.flex_none()
				.label(move || if self.skipped.get() { "Undo skip" } else { "Skip question" })
				.min_h(px(24.))
				.px(px(TEXT_INSET))
				.disabled(move || self.client.busy.get())
				.on_press(move || self.skip())
				.child(
					when(move || self.skipped.get(), || note("Undo skip"))
						.otherwise(|| note("Skip")),
				),
		);
		let mut content = view().w_full().gap(px(2.)).child(header);
		for (i, option) in prompt.options.into_iter().enumerate() {
			let item = element_ref();
			let label =
				if total == 1 { format!("Send: {option}") } else { format!("Select: {option}") };
			let value = option.clone();
			let chosen = move || self.choice.with(|v| v.as_ref() == Some(&value));
			let selected = chosen.clone();
			let mark = chosen.clone();
			let mut row = view()
				.group_named("question-option")
				.flex_row()
				.gap(px(6.))
				.py(px(4.5))
				.px(px(TEXT_INSET))
				.min_h(px(28.))
				.items_start()
				.rounded(px(8.))
				.bg(move || rgba(if chosen() { crate::settings::accent_fill(36) } else { 0 }))
				.hover(|s| s.bg(rgba(tint())))
				.focus_visible(|s| s.bg(rgba(tint())))
				.transition_colors()
				.duration(150.)
				.ease_out()
				.role(nsh_core::prelude::AccessibilityRole::Button)
				.cursor_pointer()
				.focusable(true)
				.label(label)
				.accessibility_state(move || nsh_core::AccessibilityState {
					selected: selected(),
					..Default::default()
				})
				.element_ref(&item)
				.child(note((i + 1).to_string()).w(px(14.)))
				.child(copy(&option).text_size(px(12.5)).min_w_0().flex_1())
				.child(
					when(mark, || crate::icon("confirm", 14., crate::settings::accent)).otherwise(
						move || {
							view()
								.flex_none()
								.opacity(0.)
								.group_hover_named("question-option", |s| s.opacity(1.))
								.child(note(if total == 1 {
									"Send"
								} else if self.index + 1 < total {
									"Next"
								} else {
									"Select"
								}))
						},
					),
				);
			row = row.on_press(move || {
				let option = option.clone();
				spawn(async move {
					let bounds = viewport.measure();
					let frame = item.measure();
					let (Some(visible), Some(row)) = (bounds.await, frame.await) else { return };
					if self.page.try_get() != Some(self.index) {
						return;
					}
					if row.page.y.0 + 0.5 < visible.page.y.0
						|| row.page.y.0 + row.frame.size.height.0
							> visible.page.y.0 + visible.frame.size.height.0 + 0.5
					{
						self.client.chat_error("Review the full answer before sending.".into());
						return;
					}
					self.choose(&option);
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
	prompts: &[AgentAsyncQuestionDto],
	values: &[Option<String>],
) -> Result<AgentActionDto, String> {
	if prompts.is_empty() || prompts.len() != values.len() {
		return Err("Refresh the questions.".into());
	}
	let mut answers = Vec::new();
	let mut entries = Vec::new();
	for (prompt, value) in prompts.iter().zip(values) {
		let question_id = WireText::new(&prompt.id).map_err(|_| "This question is unavailable.")?;
		let text = value.as_deref().ok_or("Answer or skip each question.")?;
		let answer = if text.is_empty() {
			None
		} else {
			entries.push((prompt, text));
			Some(HistoryText::new(text.trim()).map_err(|_| "Shorten your answers and try again.")?)
		};
		answers.push(AgentQuestionAnswer { question_id, answer });
	}
	if !entries.is_empty() {
		agent_async_question_replies(&entries)?;
	}
	Ok(AgentActionDto::AnswerQuestions {
		work_id: work.clone(),
		thread_id: thread.clone(),
		answers,
	})
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn async_batch_keeps_edited_answers_and_does_not_include_a_later_request() {
		let prompts =
			[("first", 0), ("first", 1), ("next", 0)].map(|(id, index)| AgentAsyncQuestionDto {
				id: decodex_protocol::agent_async_question_id(id, index),
				title: "Where?".into(),
				options: vec!["Pier".into()],
				arrived_live: true,
			});
		let grouped = group(prompts.iter().collect()).unwrap();
		assert_eq!(grouped, &prompts[..2]);
		let work = EntityId::new("tour").unwrap();
		let thread = WireText::new("current").unwrap();
		let action = |first: Option<String>| {
			response(&work, &thread, &grouped, &[first, Some("Pier".into())])
		};
		assert!(action(None).is_err());
		let AgentActionDto::AnswerQuestions { answers, .. } =
			action(Some("North gate".into())).unwrap()
		else {
			panic!()
		};
		assert_eq!(answers.len(), 2);
		assert_eq!(answers[0].question_id.as_str(), prompts[0].id);
		assert_eq!(answers[0].answer.as_ref().unwrap().as_str(), "North gate");
		assert_eq!(answers[1].question_id.as_str(), prompts[1].id);
	}
}
