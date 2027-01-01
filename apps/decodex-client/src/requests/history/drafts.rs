//! Return only unsent answers with an explicit terminal ID. A partial page cannot
//! retire an editor, and a late reply cannot change another thread's draft.
use std::collections::HashSet;

use crate::{Client, requests::history::Question};
use decodex_protocol::{
	AgentAsyncQuestionDto, AgentHistoryResult, DesktopQuestionDraft, MAX_HISTORY_INLINE_BYTES,
	WireText,
};

type Identity = (String, String, String);

const FULL: &str = "Your unsent answers are saved. Shorten the message draft to restore them.";

impl Question {
	pub(super) fn identity(&self, id: &str) -> Identity {
		(self.work.as_str().into(), self.thread.as_str().into(), id.into())
	}

	fn matches(&self, draft: &DesktopQuestionDraft, index: usize) -> bool {
		self.work == draft.work_id
			&& self.thread == draft.thread_id
			&& self.prompts[index].id == draft.question_id.as_str()
	}

	pub(super) fn load(&self, client: Client, index: usize) -> Option<DesktopQuestionDraft> {
		client
			.book
			.questions
			.with(|items| items.iter().find(|item| self.matches(item, index)).cloned())
	}

	pub(super) fn save(
		&self,
		client: Client,
		index: usize,
		text: &str,
		choice: Option<&str>,
		skipped: bool,
	) {
		let Ok(question_id) = WireText::new(&self.prompts[index].id) else {
			return;
		};

		client.book.questions.with(|items| {
			let previous =
				items.iter().position(|item| self.matches(item, index)).map(|at| items.remove(at));

			if !text.is_empty() || skipped {
				let alternative = if choice.is_some() || skipped {
					previous.as_ref().and_then(custom).map(str::to_owned)
				} else {
					None
				};

				items.push(DesktopQuestionDraft {
					work_id: self.work.clone(),
					thread_id: self.thread.clone(),
					question_id,
					text: text.into(),
					custom: alternative,
					selected: choice.map(str::to_owned),
					collapsed: false,
				});
			}
		});

		client.book.save_questions(client, self.work.as_str(), self.thread.as_str(), false);
	}
}

struct Current<'a> {
	work: &'a str,
	thread: &'a str,
	questions: &'a [AgentAsyncQuestionDto],
	expired: &'a [String],
	truncated: bool,
}
impl Current<'_> {
	fn retained(&self, work: &str, thread: &str, id: &str) -> bool {
		work != self.work
			|| thread != self.thread
			|| self.truncated
			|| self.questions.iter().any(|q| q.id == id)
	}

	fn collect(
		&self,
		items: &mut Vec<DesktopQuestionDraft>,
		submitted: &HashSet<Identity>,
		editor: &str,
	) -> Result<Option<String>, ()> {
		let mut recovered = Vec::new();

		for id in self.expired {
			if submitted.contains(&(self.work.into(), self.thread.into(), id.clone())) {
				continue;
			}

			if let Some(answer) = items
				.iter()
				.find(|item| {
					item.work_id.as_str() == self.work
						&& item.thread_id.as_str() == self.thread
						&& item.question_id.as_str() == id
				})
				.and_then(custom)
			{
				recovered.push(answer);
			}
		}

		let restored = if recovered.is_empty() {
			None
		} else {
			let mut text = editor.to_owned();

			for answer in recovered {
				if !text.is_empty() {
					text.push_str("\n\n");
				}
				if text.len() + answer.len() > MAX_HISTORY_INLINE_BYTES {
					return Err(());
				}

				text.push_str(answer);
			}

			Some(text)
		};

		items.retain(|item| {
			let (work, thread, id) =
				(item.work_id.as_str(), item.thread_id.as_str(), item.question_id.as_str());

			self.retained(work, thread, id)
				&& !(work == self.work
					&& thread == self.thread
					&& self.expired.iter().any(|expired| expired == id))
		});

		Ok(restored)
	}
}

pub(crate) fn reconcile_answers(client: Client) {
	let Some(work) = client.selected.get() else { return };
	let Some(history) = client.history.get() else { return };
	let AgentHistoryResult::Available {
		questions,
		expired_question_ids,
		questions_truncated,
		questions_recovering: false,
		misalignment: None,
		..
	} = &*history
	else {
		return;
	};
	let Some(snapshot) = client.snapshot.get() else { return };
	let Some(thread) = snapshot
		.work_items
		.iter()
		.find(|w| w.id == work)
		.and_then(|w| w.codex_thread_id.as_deref())
	else {
		return;
	};

	if !client.connected.get()
		|| snapshot.connection_initializing
		|| snapshot.archived_work_ids.contains(&work)
		|| client.composer.is_composing()
		|| client.pending.get().is_some()
		|| client.busy.get()
	{
		return;
	}

	let current = Current {
		work: &work,
		thread,
		questions,
		expired: expired_question_ids,
		truncated: *questions_truncated,
	};
	let submitted = client.book.submitted.get_untracked();
	let result = client.book.questions.with(|items| {
		let before = items.len();
		let draft = if !items.is_empty() && !expired_question_ids.is_empty() {
			client.draft.get()
		} else {
			String::new()
		};

		current.collect(items, &submitted, &draft).map(|text| (before != items.len(), text))
	});
	let Ok((changed, text)) = result else {
		if !matches!(client.chat_alert.get_untracked(), Some(crate::client::ChatAlert::Error(message)) if message == FULL)
		{
			client.chat_error(FULL.into());
		}

		return;
	};

	if submitted.iter().any(|(w, t, id)| !current.retained(w, t, id)) {
		client.book.submitted.update(|set| set.retain(|(w, t, id)| current.retained(w, t, id)));
	}
	if changed {
		let restored = text.is_some();

		if let Some(text) = text {
			client.draft.set(text);

			if matches!(client.chat_alert.get_untracked(), Some(crate::client::ChatAlert::Error(message)) if message == FULL)
			{
				client.chat_alert.set(None);
			}
		}

		client.book.save_questions(client, &work, thread, restored);
	}
}

fn custom(item: &DesktopQuestionDraft) -> Option<&str> {
	if item.selected.as_deref() != Some(&item.text) && !item.text.trim().is_empty() {
		Some(&item.text)
	} else {
		item.custom.as_deref().filter(|answer| !answer.trim().is_empty())
	}
}

#[cfg(test)]
mod tests {
	use crate::requests::history::drafts::{
		Current, DesktopQuestionDraft, HashSet, MAX_HISTORY_INLINE_BYTES, WireText,
	};
	use decodex_protocol::EntityId;

	fn draft(id: &str, answer: &str) -> DesktopQuestionDraft {
		DesktopQuestionDraft {
			work_id: EntityId::new("notes").unwrap(),
			thread_id: WireText::new("thread").unwrap(),
			question_id: WireText::new(id).unwrap(),
			text: answer.into(),
			selected: None,
			custom: None,
			collapsed: false,
		}
	}

	fn state(expired: &[String]) -> Current<'_> {
		Current { work: "notes", thread: "thread", questions: &[], expired, truncated: false }
	}

	#[test]
	fn expiration_restores_only_unsent_custom_answers_in_terminal_order_once() {
		let mut other = draft("one", "Never mix work");

		other.work_id = EntityId::new("other").unwrap();

		let mut previous = draft("one", "Previous thread");

		previous.thread_id = WireText::new("previous").unwrap();

		let mut second = draft("two", "Preset");

		second.selected = Some(second.text.clone());
		second.custom = Some("第二个回答".into());

		let mut items = vec![
			second,
			draft("one", "First"),
			other,
			previous,
			draft("sent", "do not recover"),
			draft("hidden", "another page"),
		];
		let mut ids = HashSet::new();

		ids.insert(("notes".into(), "thread".into(), "sent".into()));

		let expired = vec!["one".into(), "sent".into(), "two".into()];
		let current = Current { truncated: true, ..state(&expired) };

		assert_eq!(
			current.collect(&mut items, &ids, "Earlier text").unwrap().as_deref(),
			Some("Earlier text\n\nFirst\n\n第二个回答")
		);
		assert_eq!(
			items.iter().map(|item| item.text.as_str()).collect::<Vec<_>>(),
			["Never mix work", "Previous thread", "another page"]
		);
		assert_eq!(current.collect(&mut items, &ids, "Already restored"), Ok(None));
	}

	#[test]
	fn an_overflow_keeps_the_entire_answer_until_the_editor_has_room() {
		let mut items = vec![draft("first", "🌊")];
		let expired = ["first".to_owned()];
		let current = state(&expired);
		let submitted = HashSet::new();
		let full = "x".repeat(MAX_HISTORY_INLINE_BYTES - 5);

		assert!(current.collect(&mut items, &submitted, &full).is_err());
		assert_eq!(items[0].text, "🌊");
		assert_eq!(current.collect(&mut items, &submitted, ""), Ok(Some("🌊".into())));
		assert!(items.is_empty());
	}

	#[test]
	fn omission_or_a_named_choice_is_not_an_unsent_answer() {
		let mut choice = draft("option", "East pier");

		choice.selected = Some(choice.text.clone());

		let mut items = vec![draft("disappeared", "not expired"), choice];
		let expired = ["option".into()];

		assert_eq!(
			state(&expired).collect(&mut items, &HashSet::new(), "Original draft"),
			Ok(None)
		);
		assert!(items.is_empty());
	}
}
