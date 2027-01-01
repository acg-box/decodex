//! Local desktop drafts. The service profile and the original native thread select
//! the editor. Opening a draft never sends input.
mod store;

pub(crate) use store::{Loaded, Writer, open};

use std::{
	collections::{BTreeMap, HashSet},
	mem,
	rc::Rc,
};

use nsh_core::{
	element::desktop,
	prelude::{self, Owner, Signal, Stored},
};
use tokio::sync::oneshot::Receiver;

use crate::{Client, composer::Draft, requests};
use decodex_protocol::{
	AgentActionDto, AgentSnapshotDto, ConversationWorkingDirectory, DesktopComposerDraft,
	DesktopMessage, DesktopMessageState, DesktopNewChatDraft, DesktopProfileDraft,
	DesktopPromptEditDraft, DesktopQuestionDraft, DesktopSavedReply, EntityId, IdempotencyKey,
	WireText,
};
use store::Submission;

#[derive(Clone, Copy)]
pub(crate) struct Book {
	owner: Owner,
	writer: Stored<Option<Writer>>,
	loaded: Stored<Option<DesktopProfileDraft>>,
	ready: Signal<bool>,
	pub saved_replies: Signal<Vec<DesktopSavedReply>>,
	saving_reply: Signal<Option<DesktopSavedReply>>,
	pub questions: Stored<Vec<DesktopQuestionDraft>>,
	pub submitted: Signal<HashSet<(String, String, String)>>,
	pub edits: Signal<BTreeMap<String, Rc<DesktopPromptEditDraft>>>,
	pub messages: Signal<BTreeMap<IdempotencyKey, Rc<DesktopMessage>>>,
}
impl Book {
	pub(crate) fn writer(self) -> Option<Writer> {
		self.writer.get()
	}

	pub(crate) fn new() -> Self {
		Self {
			owner: Owner::current(),
			writer: prelude::stored(None),
			loaded: prelude::stored(None),
			ready: prelude::signal(false),
			saved_replies: prelude::signal(Vec::new()),
			saving_reply: prelude::signal(None),
			questions: prelude::stored(vec![]),
			submitted: prelude::signal(Default::default()),
			edits: prelude::signal(BTreeMap::new()),
			messages: prelude::signal(BTreeMap::new()),
		}
	}

	pub(crate) fn attach(self, client: Client, loaded: Loaded) {
		self.ready.set(false);
		self.saved_replies.set(Vec::new());
		self.saving_reply.set(None);
		self.writer.replace(None);
		self.loaded.replace(None);
		self.questions.replace(vec![]);
		self.submitted.set(Default::default());
		self.messages.set(BTreeMap::new());
		self.edits.set(BTreeMap::new());

		match loaded {
			Ok((writer, profile)) => {
				self.writer.replace(Some(writer));
				self.loaded.replace(Some(profile));
			},
			Err(message) => client.error(message.into()),
		}
	}

	pub(crate) fn restore(self, client: Client, snapshot: &AgentSnapshotDto) {
		let Some(mut profile) = self.loaded.replace(None) else { return };

		self.saved_replies.set(mem::take(&mut profile.saved_replies));
		self.edits.set(
			mem::take(&mut profile.prompt_edits)
				.into_iter()
				.map(|(key, draft)| (key, Rc::new(draft)))
				.collect(),
		);
		self.questions.replace(mem::take(&mut profile.questions));

		let messages = mem::take(&mut profile.messages);

		self.messages.set(
			messages
				.into_iter()
				.map(|(key, mut message)| {
					// A crash between persistence and the reply leaves delivery uncertain.
					if message.state == DesktopMessageState::Sending {
						message.state = DesktopMessageState::Unconfirmed;
					}

					(key, Rc::new(message))
				})
				.collect(),
		);

		for chat in restore_chats(profile, snapshot) {
			client.restore_chat(chat.work, chat.project, chat.text, chat.options);
		}

		client.refresh_parked();
		self.ready.set(true);
		client.check_restored_inputs();
	}

	pub(crate) fn set_reply(self, client: Client, reply: DesktopSavedReply, save: bool) {
		let Some(writer) = self.writer().filter(|_| self.ready.get_untracked()) else {
			client.chat_error(
				"Local storage is unavailable. Reconnect to update saved replies.".into(),
			);

			return;
		};

		if self.saving_reply.with_untracked(Option::is_some) {
			client.chat_confirmation()("Saved replies are still updating. Try again in a moment.");

			return;
		}

		let profile = client.profile.get_untracked();

		self.saving_reply.set(Some(reply.clone()));

		let result = writer.write(store::Change::Reply { reply: Box::new(reply.clone()), save });
		let confirm = client.chat_confirmation();
		let report = client.chat_reporter();

		// Closing the menu must not cancel the confirmation or publish to a new profile.
		self.owner.run(|| {
			drop(prelude::spawn(async move {
				let outcome = result
					.await
					.unwrap_or(Err("Local storage stopped. Reconnect and check saved replies."));

				if client.profile.get_untracked() != profile
					|| self.saving_reply.with_untracked(|current| current.as_ref() != Some(&reply))
				{
					return;
				}

				self.saving_reply.set(None);

				if let Err(message) = outcome {
					report(message.into());

					return;
				}

				self.saved_replies.update(|items| update_reply(items, reply, save));

				confirm(if save {
					"Reply saved in this chat’s Overview."
				} else {
					"Removed from saved replies."
				});
			}))
		});
	}

	pub(crate) fn stage(
		self,
		client: Client,
		key: IdempotencyKey,
		message: DesktopMessage,
		previous: Option<IdempotencyKey>,
	) -> Result<Receiver<Result<(), &'static str>>, &'static str> {
		let writer = self
			.writer()
			.filter(|_| self.ready.get_untracked())
			.ok_or("Local drafts are unavailable. Reconnect before sending.")?;
		let editor = previous.is_none().then(|| {
			let mut options = Draft::default();

			if matches!(message.action, AgentActionDto::Steer { .. }) {
				options.execution = client.composer.current().execution;
			}

			Chat {
				work: client.selected.get_untracked(),
				project: client.project.get_untracked(),
				thread: message.thread_id.as_ref().map(|thread| thread.as_str().to_owned()),
				text: String::new(),
				options,
			}
		});

		Ok(writer.write(store::Change::Stage(Box::new(Submission {
			key,
			message,
			previous,
			editor,
		}))))
	}

	pub(crate) fn resolve(
		self,
		client: Client,
		key: &str,
		failure: Option<(DesktopMessageState, String)>,
	) -> bool {
		let Ok(key) = IdempotencyKey::new(key) else { return false };

		if !self.messages.with_untracked(|all| all.contains_key(&key)) {
			return false;
		}

		self.messages.update(|messages| {
			if let Some((state, reason)) = &failure {
				if let Some(entry) = messages.get_mut(&key) {
					let message = Rc::make_mut(entry);

					message.state = *state;
					message.error = Some(reason.clone());
				}
			} else {
				messages.remove(&key);
			}
		});

		self.write(client, store::Change::Resolve { key, failure });

		true
	}

	pub(crate) fn save_questions(self, client: Client, work: &str, thread: &str, recovered: bool) {
		let answers = self.questions.with(|items| {
			items
				.iter()
				.filter(|item| item.work_id.as_str() == work && item.thread_id.as_str() == thread)
				.cloned()
				.collect()
		});
		// Removing expired questions and appending their text form one draft revision.
		let editor = recovered.then(|| {
			Box::new(Chat {
				work: Some(work.to_owned()),
				thread: Some(thread.to_owned()),
				project: client.project.get_untracked(),
				text: client.draft.get_untracked(),
				options: client.composer.current(),
			})
		});

		self.write(
			client,
			store::Change::Answers {
				work: work.to_owned(),
				thread: thread.to_owned(),
				answers,
				editor,
			},
		);
	}

	pub(crate) fn observe(self, client: Client) {
		prelude::effect(move || {
			if self.ready.get() {
				requests::reconcile_answers(client);
			}
		});

		let current = prelude::computed(move || {
			if !self.ready.get() || client.composer.is_composing() {
				return None;
			}

			let work = client.selected.get();
			let thread = match &work {
				Some(id) => client.snapshot.with(|s| {
					Some(
						s.as_ref()
							.filter(|s| !s.connection_initializing)?
							.work_items
							.iter()
							.find(|w| &w.id == id)?
							.codex_thread_id
							.clone(),
					)
				})?,
				None => None,
			};

			Some(Chat {
				work,
				thread,
				project: client.project.get(),
				text: client.draft.get(),
				options: client.composer.observed(),
			})
		});
		let previous = prelude::stored(None::<Chat>);

		prelude::effect(move || {
			let Some(chat) = current.get() else { return };
			let was = previous.replace(Some(chat.clone()));
			// Loading or navigating to an empty editor is not a deletion.
			let empty = chat.text.is_empty() && chat.options == Draft::default();

			if empty
				&& !was.is_some_and(|old| {
					old.work == chat.work
						&& old.thread == chat.thread
						&& old.project == chat.project
				}) {
				return;
			}

			self.persist(client, chat);
		});
		desktop::on_app_quit(move || {
			let pending = self.writer.get().map(|w| w.write(store::Change::Flush));

			async move {
				if let Some(reply) = pending {
					let _ = reply.await;
				}
			}
		});
	}

	pub(crate) fn bind_new_chat(self, client: Client, work: String, thread: String) {
		self.write(
			client,
			store::Change::BindNew(Box::new(Chat {
				work: Some(work),
				thread: Some(thread),
				project: client.project.get_untracked(),
				text: client.draft.get_untracked(),
				options: client.composer.current(),
			})),
		);
	}

	pub(crate) fn record_current(self, client: Client) {
		let work = client.selected.get_untracked();
		let thread = work.as_ref().and_then(|id| {
			client.snapshot.with_untracked(|s| {
				s.as_ref()?.work_items.iter().find(|w| &w.id == id)?.codex_thread_id.clone()
			})
		});

		self.persist(
			client,
			Chat {
				work,
				thread,
				project: client.project.get_untracked(),
				text: client.draft.get_untracked(),
				options: client.composer.current(),
			},
		);
	}

	pub(crate) fn parked(
		self,
		client: Client,
		work: Option<String>,
		project: Option<String>,
		text: String,
	) {
		let thread = work.as_ref().and_then(|id| {
			client.snapshot.with_untracked(|s| {
				s.as_ref()?.work_items.iter().find(|w| &w.id == id)?.codex_thread_id.clone()
			})
		});
		let options = client.composer.parked(work.clone(), project.clone());

		self.persist(client, Chat { work, project, thread, text, options });
	}

	pub(crate) fn forget(self, client: Client, work: String, thread: Option<String>) {
		self.saved_replies.update(|items| items.retain(|r| r.source.work_id.as_str() != work));

		if self
			.saving_reply
			.with_untracked(|r| r.as_ref().is_some_and(|r| r.source.work_id.as_str() == work))
		{
			self.saving_reply.set(None);
		}

		self.edits.update(|edits| edits.retain(|_, e| e.work_id.as_str() != work));
		self.questions.with(|items| items.retain(|item| item.work_id.as_str() != work));
		self.submitted.update(|ids| ids.retain(|(owner, _, _)| owner != &work));
		self.messages.update(|messages| {
			messages.retain(|_, m| m.owner.as_ref().is_none_or(|id| id.as_str() != work))
		});

		self.loaded.with(|profile| {
			if let Some(p) = profile {
				p.forget_conversation(&work);
			}
		});

		self.write(client, store::Change::Forget { work, thread });
	}

	fn persist(self, client: Client, chat: Chat) {
		self.write(client, store::Change::Chat(Box::new(chat)));
	}

	fn write(self, client: Client, change: store::Change) {
		let Some(writer) = self.writer.get() else { return };
		let reply = writer.write(change);

		prelude::spawn(async move {
			if let Err(message) = reply.await.unwrap_or(Err("Local draft storage stopped.")) {
				client.error(message.into());
			}
		});
	}
}

#[derive(Clone, Default, PartialEq)]
struct Chat {
	project: Option<String>,
	work: Option<String>,
	thread: Option<String>,
	text: String,
	options: Draft,
}
impl Chat {
	fn apply(self, profile: &mut DesktopProfileDraft) {
		let empty = self.text.is_empty() && self.options == Draft::default();
		let work = self.work;
		let content = DesktopComposerDraft {
			work_id: work.as_ref().and_then(|v| EntityId::new(v).ok()),
			thread_id: self.thread.and_then(|v| WireText::new(v).ok()),
			creation: None,
			text: self.text,
			attachments: self.options.attachments,
			references: self.options.references,
		};
		let directory = self.options.cwd.and_then(|v| ConversationWorkingDirectory::new(v).ok());
		let execution = self.options.execution;

		if let Some(id) = work {
			if profile.composer.work_id.as_ref().is_some_and(|v| v.as_str() == id) {
				profile.composer = DesktopComposerDraft::default();
			}
			if empty {
				profile.parked.remove(&id);
			} else {
				profile.parked.insert(id.clone(), content);
			}
			if execution.is_empty() {
				profile.execution.remove(&id);
			} else if !profile.execution.get(&id).is_some_and(|(_, v)| v == &execution) {
				profile.execution_revision = profile.execution_revision.saturating_add(1);

				profile.execution.insert(id.clone(), (profile.execution_revision, execution));
			}

			if let Some(directory) = directory {
				profile.chat_folders.insert(id, directory);
			} else {
				profile.chat_folders.remove(&id);
			}
		} else {
			let project = self.project.unwrap_or_default();

			if empty {
				profile.new_chats.remove(&project);
			} else {
				profile.new_chats.insert(
					project,
					DesktopNewChatDraft { composer: content, directory, execution },
				);
			}
		}
	}

	fn restored(content: DesktopComposerDraft, project: Option<String>, options: Draft) -> Self {
		Self {
			project,
			work: content.work_id.map(|w| w.as_str().to_owned()),
			thread: content.thread_id.map(|t| t.as_str().to_owned()),
			text: content.text,
			options: Draft {
				attachments: content.attachments,
				references: content.references,
				..options
			},
		}
	}
}

/// The same personal Assistant can acquire a fresh native thread. Ordinary rebindings
/// and unconfirmed thread changes must keep their drafts isolated.
pub(crate) fn continuation(
	snapshot: &AgentSnapshotDto,
	work: &str,
	previous: &str,
	current: Option<&str>,
) -> bool {
	snapshot.assistant.is_conversation(work)
		&& current.is_some_and(|next| {
			next != previous
				&& !snapshot.assistant.previous_contexts(work).iter().any(|id| id == next)
		})
		&& snapshot.assistant.previous_contexts(work).iter().any(|id| id == previous)
}

fn restore_chats(mut profile: DesktopProfileDraft, snapshot: &AgentSnapshotDto) -> Vec<Chat> {
	let mut chats = vec![];

	for (project, chat) in profile.new_chats {
		let project = (!project.is_empty()).then_some(project);

		if project.as_ref().is_some_and(|id| !snapshot.projects.iter().any(|p| &p.id == id)) {
			continue;
		}

		chats.push(Chat::restored(
			chat.composer,
			project,
			Draft {
				execution: chat.execution,
				cwd: chat.directory.map(|v| v.as_str().to_owned()),
				..Default::default()
			},
		));
	}

	if let Some(work) = &profile.composer.work_id {
		profile.parked.insert(work.as_str().to_owned(), profile.composer);
	}

	for (id, mut content) in profile.parked {
		let Some(owner) = snapshot.work_items.iter().find(|item| item.id == id) else { continue };
		let thread = owner.codex_thread_id.as_deref();
		let saved = content.thread_id.as_ref().map(WireText::as_str);

		if saved != thread {
			if !saved.is_some_and(|old| continuation(snapshot, &id, old, thread)) {
				continue;
			}

			content.thread_id = thread.and_then(|value| WireText::new(value).ok());
		}

		let project =
			snapshot.projects.iter().find(|p| p.agent_ids.contains(&id)).map(|p| p.id.clone());

		chats.push(Chat::restored(
			content,
			project,
			Draft {
				execution: profile.execution.remove(&id).map(|(_, v)| v).unwrap_or_default(),
				cwd: profile.chat_folders.get(&id).map(|v| v.as_str().to_owned()),
				..Default::default()
			},
		));
	}

	chats
}

fn update_reply(replies: &mut Vec<DesktopSavedReply>, reply: DesktopSavedReply, save: bool) {
	replies.retain(|prior| {
		prior.account_id != reply.account_id
			|| prior.project_id != reply.project_id
			|| prior.source != reply.source
	});

	if save {
		replies.push(reply);
	}
}

#[cfg(test)]
mod tests {
	use crate::{
		client::tests,
		drafts::{self, Chat, DesktopProfileDraft},
	};

	#[test]
	fn a_parked_draft_follows_only_its_assistants_recorded_history_after_restart() {
		let mut profile = DesktopProfileDraft::default();
		let mut state = tests::snapshot(&["personal", "other"]);

		state.assistant.agent_id = Some("personal".into());

		for owner in ["personal", "other"] {
			Chat {
				work: Some(owner.into()),
				thread: Some("retired".into()),
				text: format!("Draft for {owner}"),
				..Default::default()
			}
			.apply(&mut profile);
		}

		assert!(drafts::restore_chats(profile.clone(), &state).is_empty());

		state
			.assistant
			.conversation_history
			.insert("personal".into(), vec!["second".into(), "retired".into()]);

		let chats = drafts::restore_chats(profile.clone(), &state);

		assert_eq!(chats.len(), 1);
		assert_eq!(chats[0].text, "Draft for personal");
		assert_eq!(chats[0].thread.as_deref(), Some("thread-personal"));

		state.work_items[0].codex_thread_id = None;

		assert!(drafts::restore_chats(profile, &state).is_empty());
	}
}
