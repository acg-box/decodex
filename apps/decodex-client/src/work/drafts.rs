//! Unsent Work text belongs to this workspace and evidence revision, not to
//! whichever inspector or reader happens to be mounted. Never cache approvals.
use std::collections::HashMap;

use nsh_core::prelude::{self, Signal, Stored};

use crate::{Client, client::ActionResult};
use decodex_protocol::{
	AgentActionDto, EntityId,
	work::{InputEvidence, WorkCommand},
};

type Fields = HashMap<&'static str, String>;

#[derive(Clone, Debug, Eq, Hash, PartialEq)]
pub(super) enum Form {
	Decision(Option<String>),
	Input { link: String, source_revision: String, evidence: Vec<InputEvidence> },
	Requirements,
	Reuse(String),
	Acceptance(Vec<String>),
	Plan(String),
	Method(String),
	Feedback { result: String, review: Option<String> },
	Proposal(String),
}

#[derive(Clone, Copy)]
pub(super) struct Draft {
	store: Stored<Session>,
	generation: u64,
	key: Stored<Key>,
}
impl Draft {
	pub(super) fn new(work: &str, revision: &str, form: Form) -> Self {
		let store = prelude::use_context::<Drafts>()
			.map_or_else(|| prelude::stored(Session::default()), |d| d.0);
		let key =
			prelude::stored(Key { work: work.to_owned(), revision: revision.to_owned(), form });

		Self { store, key, generation: store.with(|s| s.generation) }
	}

	pub(super) fn has_text(self) -> bool {
		self.store
			.with(|s| s.generation == self.generation && s.entries.contains_key(&self.key.get()))
	}

	pub(super) fn field(self, name: &'static str, initial: String) -> Signal<String> {
		let key = self.key.get();
		let saved = self.store.with(|s| {
			if s.generation != self.generation {
				return None;
			}

			s.entries.get(&key)?.get(name).cloned()
		});
		let value = prelude::signal(saved.unwrap_or_else(|| initial.clone()));

		prelude::effect(move || {
			let text = value.get();

			self.store.with(|s| {
				if s.generation != self.generation {
					return;
				}
				if text != initial {
					s.entries.entry(key.clone()).or_default().insert(name, text);
				} else if let Some(fields) = s.entries.get_mut(&key) {
					fields.remove(name);

					if fields.is_empty() {
						s.entries.remove(&key);
					}
				}
			});
		});

		value
	}

	pub(super) fn discard(self) {
		self.store.with(|s| {
			if self.generation == s.generation {
				s.entries.remove(&self.key.get());
			}
		});
	}

	pub(super) fn submit(self, client: Client, owner: &EntityId, command: WorkCommand) {
		self.submit_then(client, owner, command, || {});
	}

	pub(super) fn submit_then(
		self,
		client: Client,
		owner: &EntityId,
		command: WorkCommand,
		accepted: impl FnOnce() + 'static,
	) {
		// Receipts can arrive after navigation or further edits. Only clear
		// the unchanged draft from the session which sent this command.
		let key = self.key.get();
		let submitted = self.store.with(|s| s.entries.get(&key).cloned());

		client.track(
			AgentActionDto::ManageWork { agent_id: owner.clone(), command },
			move |result| {
				if matches!(result, ActionResult::Accepted(_)) {
					self.store.try_with(|s| s.accepted(self.generation, &key, submitted.as_ref()));

					if let Form::Proposal(id) = &key.form
						&& client
							.feedback_draft
							.with_untracked(|d| d.as_ref().is_some_and(|f| &f.id == id))
					{
						client.feedback_draft.set(None);
					}

					accepted();
				}
			},
		);
	}
}

#[derive(Clone, Debug, Eq, Hash, PartialEq)]
struct Key {
	work: String,
	revision: String,
	form: Form,
}

#[derive(Default)]
struct Session {
	generation: u64,
	entries: HashMap<Key, Fields>,
}
impl Session {
	fn accepted(&mut self, generation: u64, key: &Key, sent: Option<&Fields>) {
		if self.generation == generation && self.entries.get(key) == sent {
			self.entries.remove(key);
		}
	}
}

#[derive(Clone, Copy)]
struct Drafts(Stored<Session>);

pub(super) fn install(client: Client) {
	let source = super::source(client);
	let drafts = prelude::stored(Session::default());

	prelude::effect(move || {
		source.get();
		client.feedback_draft.set(None);

		drafts.with(|s| {
			s.entries.clear();

			s.generation = s.generation.wrapping_add(1);
		});
	});

	prelude::provide_context(Drafts(drafts));
}

#[cfg(test)]
mod tests {
	use crate::work::drafts::{Fields, Form, Key, Session};

	#[test]
	fn receipts_only_clear_unchanged_text_for_the_original_form_and_session() {
		let mut session = Session::default();
		let key = Key { work: "survey".into(), revision: "r1".into(), form: Form::Decision(None) };
		let text = Fields::from([("text", "Who responded?".into())]);

		session.entries.insert(key.clone(), text.clone());

		for other in [
			Key { work: "report".into(), ..key.clone() },
			Key { revision: "r2".into(), ..key.clone() },
			Key { form: Form::Decision(Some("question".into())), ..key.clone() },
		] {
			assert!(!session.entries.contains_key(&other));
		}

		session.accepted(1, &key, Some(&text));
		session.accepted(0, &key, Some(&Fields::from([("text", "Earlier draft".into())])));

		assert_eq!(session.entries.get(&key), Some(&text));

		session.accepted(0, &key, Some(&text));

		assert!(session.entries.is_empty());
	}
}
