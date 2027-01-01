//! Serialize draft snapshots off the AppKit thread. A confirmed write is also the
//! durability barrier before an irreversible history change or a model send.
use std::{env, path::PathBuf, sync::mpsc, thread::Builder, time::Duration};

use tokio::sync::oneshot::{self, Receiver};

use crate::drafts::{Chat, DesktopPromptEditDraft};
use decodex_protocol::{
	ClientDraftError, ClientDraftStore, ClientProfile, DesktopDraftDocument, DesktopMessage,
	DesktopMessageState, DesktopProfileDraft, DesktopQuestionDraft, DesktopSavedReply,
	IdempotencyKey,
};

pub(crate) type Loaded = Result<(Writer, DesktopProfileDraft), &'static str>;

type Saved = Result<(), &'static str>;

type Job = (Change, oneshot::Sender<Saved>);

pub(super) struct Submission {
	pub key: IdempotencyKey,
	pub message: DesktopMessage,
	pub previous: Option<IdempotencyKey>,
	pub editor: Option<Chat>,
}
impl Submission {
	fn apply(self, profile: &mut DesktopProfileDraft) -> Result<(), &'static str> {
		if profile.messages.contains_key(&self.key) {
			return Err("This message is already saved.");
		}

		if let Some(previous) = self.previous {
			if !profile.messages.get(&previous).is_some_and(|prior| {
				prior.state == DesktopMessageState::Failed
					&& prior.action == self.message.action
					&& prior.owner == self.message.owner
					&& prior.thread_id == self.message.thread_id
			}) {
				return Err("The original message changed. Check its delivery status.");
			}

			profile.messages.remove(&previous);
		}
		if let Some(editor) = self.editor {
			editor.apply(profile);
		}

		profile.messages.insert(self.key, self.message);

		Ok(())
	}
}

#[derive(Clone)]
pub(crate) struct Writer(mpsc::Sender<Job>);
impl Writer {
	pub(super) fn write(&self, change: Change) -> Receiver<Saved> {
		let (sender, receiver) = oneshot::channel();
		let _ = self.0.send((change, sender));

		receiver
	}

	pub(crate) fn typing(&self, draft: DesktopPromptEditDraft) -> Receiver<Saved> {
		self.write(Change::Edit { old: None, new: Some(Box::new(draft)), barrier: false })
	}

	pub(crate) fn dismiss_preview(&self, token: String) -> Receiver<Saved> {
		self.write(Change::Edit { old: Some(token), new: None, barrier: true })
	}

	pub(crate) async fn edit(
		&self,
		old: Option<String>,
		new: Option<DesktopPromptEditDraft>,
	) -> Saved {
		self.write(Change::Edit { old, new: new.map(Box::new), barrier: true })
			.await
			.map_err(|_| "Local draft storage stopped.")?
	}
}

pub(super) enum Change {
	Stage(Box<Submission>),
	Resolve {
		key: IdempotencyKey,
		failure: Option<(DesktopMessageState, String)>,
	},
	Chat(Box<Chat>),
	Reply {
		reply: Box<DesktopSavedReply>,
		save: bool,
	},
	BindNew(Box<Chat>),
	Answers {
		work: String,
		thread: String,
		answers: Vec<DesktopQuestionDraft>,
		editor: Option<Box<Chat>>,
	},
	Edit {
		old: Option<String>,
		new: Option<Box<DesktopPromptEditDraft>>,
		barrier: bool,
	},
	Forget {
		work: String,
		thread: Option<String>,
	},
	Flush,
}
impl Change {
	fn apply(
		self,
		profile: &mut DesktopProfileDraft,
		deleted: &mut std::collections::HashSet<String>,
	) -> Result<bool, &'static str> {
		let thread = match &self {
			Self::Chat(chat) | Self::BindNew(chat) => chat.thread.as_deref(),
			Self::Reply { reply, .. } => Some(reply.source.thread_id.as_str()),
			Self::Answers { thread, .. } => Some(thread.as_str()),
			Self::Stage(job) => job.message.thread_id.as_ref().map(|t| t.as_str()),
			Self::Edit { new: Some(d), .. } => Some(d.thread_id.as_str()),
			_ => None,
		};

		// A late edit must never recreate a deleted draft.
		if thread.is_some_and(|id| deleted.contains(id)) {
			return Err("This conversation has been deleted.");
		}

		match self {
			Self::Stage(job) => job.apply(profile)?,
			Self::Resolve { key, failure } => {
				let Some(saved) = profile.messages.get_mut(&key) else { return Ok(false) };

				if let Some((state, reason)) = failure {
					saved.state = state;
					saved.error = Some(reason);
				} else {
					profile.messages.remove(&key);
				}
			},
			Self::Chat(chat) => chat.apply(profile),
			Self::Reply { reply, save } =>
				super::update_reply(&mut profile.saved_replies, *reply, save),
			Self::BindNew(chat) => {
				// Remove the project slot and save the bound editor in the same write.
				profile.new_chats.remove(chat.project.as_deref().unwrap_or_default());
				chat.apply(profile);
			},
			Self::Answers { work, thread, answers, editor } => {
				profile.questions.retain(|item| {
					item.work_id.as_str() != work || item.thread_id.as_str() != thread
				});
				profile.questions.extend(answers);

				if let Some(editor) = editor {
					editor.apply(profile);
				}
			},
			Self::Edit { old, new, .. } => {
				if let Some(old) = old {
					profile.prompt_edits.remove(&old);
				}
				if let Some(new) = new {
					profile.prompt_edits.insert(new.review_token.as_str().to_owned(), *new);
				}
			},
			Self::Forget { work, thread } => {
				deleted.extend(thread);
				profile.forget_conversation(&work);
			},
			Self::Flush => return Ok(false),
		}

		Ok(true)
	}
}

pub(crate) fn open(profile: &ClientProfile) -> Loaded {
	let store = match env::var_os("DECODEX_CLIENT_PROFILE").map(PathBuf::from) {
		Some(root) => ClientDraftStore::open_at(&root),
		None => ClientDraftStore::open_default(),
	}
	.map_err(|_| "Local drafts are unavailable. Check the profile directory.")?;

	start(store, profile.draft_scope_key())
}

fn start(store: ClientDraftStore, scope: String) -> Loaded {
	let snapshot =
		store.load().map_err(|_| "Could not read local drafts. The saved file is unchanged.")?;
	let mut revision = snapshot.revision;
	let mut document = if snapshot.payload.is_empty() {
		DesktopDraftDocument::default()
	} else {
		DesktopDraftDocument::decode(&snapshot.payload)?
	};
	let initial = document.profiles.get(&scope).cloned().unwrap_or_default();
	let (sender, receiver) = mpsc::channel::<Job>();

	Builder::new()
		.name("decodex-drafts".into())
		.spawn(move || {
			let mut dirty = false;
			let mut deleted_threads = std::collections::HashSet::new();

			while let Ok(job) = receiver.recv() {
				let mut waiting = Vec::new();
				let mut rollback = None;
				let mut next = job;

				loop {
					let (change, reply) = next;
					let profile = document.profiles.entry(scope.clone()).or_default();
					let defer = matches!(
						change,
						Change::Chat(_)
							| Change::Answers { editor: None, .. }
							| Change::Edit { barrier: false, .. }
					);

					// A failed confirmation must not be committed by a later autosave.
					// A barrier ends the batch. Keep all preceding edits on rollback.
					if matches!(
						change,
						Change::Stage(_)
							| Change::Reply { .. }
							| Change::Edit { barrier: true, .. }
					) {
						rollback = Some((profile.clone(), dirty));
					}

					match change.apply(profile, &mut deleted_threads) {
						Ok(changed) => {
							waiting.push(reply);

							dirty |= changed;
						},
						Err(reason) => {
							let _ = reply.send(Err(reason));

							break;
						},
					}

					if !defer || waiting.len() >= 32 {
						break;
					}

					let Ok(job) = receiver.recv_timeout(Duration::from_millis(120)) else { break };

					next = job;
				}

				let result = if dirty {
					document.encode().and_then(|bytes| {
						revision = store.save(revision, &bytes).map_err(|error| match error {
							ClientDraftError::Conflict =>
								"Drafts changed in another window. Copy your draft and restart Decodex.",
							_ => "Could not save drafts. Check disk space and restart Decodex.",
						})?;
						dirty = false;

						Ok(())
					})
				} else {
					Ok(())
				};

				if result.is_err()
					&& let Some((profile, was_dirty)) = rollback
				{
					document.profiles.insert(scope.clone(), profile);

					dirty = was_dirty;
				}

				for reply in waiting {
					let _ = reply.send(result);
				}
			}
		})
		.map_err(|_| "Could not start local draft storage.")?;

	Ok((Writer(sender), initial))
}

#[cfg(test)]
mod tests {
	use std::slice;

	use crate::drafts::store::{
		self, Change, Chat, ClientDraftStore, DesktopMessage, DesktopMessageState,
		DesktopProfileDraft, IdempotencyKey, Submission,
	};
	use decodex_core::DecodexRoot;
	use decodex_protocol::{
		AgentTaskReferenceDto, DesktopSavedReply, EntityId, ItemContextRequest, WireText,
	};

	fn chat(project: Option<&str>, text: &str) -> Change {
		Change::Chat(Box::new(Chat {
			project: project.map(str::to_owned),
			text: text.into(),
			..Default::default()
		}))
	}

	#[test]
	fn binding_the_editor_moves_only_the_exact_project_in_one_write() {
		let mut profile = DesktopProfileDraft::default();
		let mut deleted = Default::default();

		chat(None, "Other").apply(&mut profile, &mut deleted).unwrap();
		chat(Some("coast"), "Next").apply(&mut profile, &mut deleted).unwrap();

		let bind = || {
			Change::BindNew(Box::new(Chat {
				project: Some("coast".into()),
				work: Some("new".into()),
				thread: Some("new-thread".into()),
				text: "Next sentence".into(),
				..Default::default()
			}))
		};
		let mut tombstones = std::collections::HashSet::from(["new-thread".to_owned()]);

		assert!(bind().apply(&mut profile, &mut tombstones).is_err());
		assert_eq!(profile.new_chats["coast"].composer.text, "Next");
		assert!(bind().apply(&mut profile, &mut deleted).unwrap());
		assert_eq!(profile.new_chats[""].composer.text, "Other");
		assert!(!profile.new_chats.contains_key("coast"));

		let saved = &profile.parked["new"];

		assert_eq!(saved.text, "Next sentence");
		assert_eq!(saved.thread_id.as_ref().unwrap().as_str(), "new-thread");
	}

	fn staged(key: &str, previous: Option<&str>, input: &DesktopMessage) -> Change {
		Change::Stage(Box::new(Submission {
			key: IdempotencyKey::new(key).unwrap(),
			previous: previous.map(|k| IdempotencyKey::new(k).unwrap()),
			message: input.clone(),
			editor: previous.is_none().then(Chat::default),
		}))
	}

	fn message() -> DesktopMessage {
		let text = "Compare both tide estimates.".to_owned();
		let action = crate::service::Message {
			text: text.clone(),
			attachments: vec![decodex_protocol::AgentAttachmentDto {
				path: decodex_protocol::ConversationWorkingDirectory::new("/tmp/note.md").unwrap(),
				image: false,
				skill_name: None,
			}],
			..Default::default()
		}
		.into_action()
		.unwrap();

		DesktopMessage {
			action,
			text,
			owner: None,
			thread_id: None,
			error: None,
			state: DesktopMessageState::Sending,
		}
	}

	#[tokio::test]
	async fn the_receipt_owns_the_sent_editor_and_a_retry_never_owns_the_next_one() {
		let dir = tempfile::tempdir().unwrap();
		let root = DecodexRoot::from_home(dir.path().canonicalize().unwrap()).unwrap();
		let load = || {
			store::start(ClientDraftStore::open_at(root.as_path()).unwrap(), "a".repeat(64))
				.ok()
				.unwrap()
		};
		let (writer, _) = load();
		let message = message();
		let first = IdempotencyKey::new("first").unwrap();

		drop(writer.write(chat(None, &message.text)));

		writer.write(staged("first", None, &message)).await.unwrap().unwrap();

		let stored = load().1;

		assert_eq!(stored.messages[&first], message);
		assert!(!stored.new_chats.contains_key(""));

		drop(writer.write(chat(None, "Newer text")));

		for state in [DesktopMessageState::Unconfirmed, DesktopMessageState::Failed] {
			writer
				.write(Change::Resolve {
					key: first.clone(),
					failure: Some((state, "Check the service".into())),
				})
				.await
				.unwrap()
				.unwrap();

			let retry = writer.write(staged("second", Some("first"), &message)).await.unwrap();

			assert_eq!(retry.is_ok(), state == DesktopMessageState::Failed);
			assert_eq!(load().1.new_chats[""].composer.text, "Newer text");
		}

		let second = IdempotencyKey::new("second").unwrap();
		let stored = load().1;

		assert_eq!(stored.messages.len(), 1);
		assert_eq!(stored.messages[&second], message);

		writer
			.write(Change::Resolve {
				key: first,
				failure: Some((DesktopMessageState::Failed, "Late refusal".into())),
			})
			.await
			.unwrap()
			.unwrap();
		writer.write(Change::Resolve { key: second, failure: None }).await.unwrap().unwrap();

		let stored = load().1;

		assert!(stored.messages.is_empty());
		assert_eq!(stored.new_chats[""].composer.text, "Newer text");
	}

	#[tokio::test]
	async fn a_second_writer_reports_a_conflict_and_cannot_publish_its_message() {
		let dir = tempfile::tempdir().unwrap();
		let root = DecodexRoot::from_home(dir.path().canonicalize().unwrap()).unwrap();
		let load = || {
			store::start(ClientDraftStore::open_at(root.as_path()).unwrap(), "b".repeat(64))
				.ok()
				.unwrap()
		};
		let (first, _) = load();
		let (other, _) = load();

		first.write(chat(None, "Museum route")).await.unwrap().unwrap();

		let error = other.write(staged("late", None, &message())).await.unwrap().unwrap_err();

		assert!(error.starts_with("Drafts changed"));

		let saved = load().1;

		assert!(saved.messages.is_empty());
		assert_eq!(saved.new_chats[""].composer.text, "Museum route");
	}

	#[tokio::test]
	async fn a_failed_barrier_restores_the_editor_without_leaving_a_phantom_message() {
		let dir = tempfile::tempdir().unwrap();
		let root = DecodexRoot::from_home(dir.path().canonicalize().unwrap()).unwrap();
		let load = || {
			store::start(ClientDraftStore::open_at(root.as_path()).unwrap(), "f".repeat(64))
				.ok()
				.unwrap()
		};
		let (writer, _) = load();
		let mut input = message();

		drop(writer.write(chat(None, &input.text)));

		input.error = Some("!".repeat(32 * 1_024));

		assert!(writer.write(staged("invalid", None, &input)).await.unwrap().is_err());

		writer.write(Change::Flush).await.unwrap().unwrap();

		let saved = load().1;

		assert!(saved.messages.is_empty());
		assert_eq!(saved.new_chats[""].composer.text, input.text);
	}

	#[tokio::test]
	async fn saved_replies_survive_restart_without_changing_the_draft_or_staging_a_send() {
		let dir = tempfile::tempdir().unwrap();
		let root = DecodexRoot::from_home(dir.path().canonicalize().unwrap()).unwrap();
		let open = |key: &str| {
			store::start(ClientDraftStore::open_at(root.as_path()).unwrap(), key.repeat(64))
				.ok()
				.unwrap()
		};
		let reply = DesktopSavedReply {
			account_id: EntityId::new("guide").unwrap(),
			project_id: None,
			label: "Compare the two museums".into(),
			source: ItemContextRequest {
				work_id: EntityId::new("trip").unwrap(),
				thread_id: EntityId::new("thread-trip").unwrap(),
				turn_id: WireText::new("turn").unwrap(),
				item_id: WireText::new("answer").unwrap(),
				before: false,
				cursor: None,
			},
		};
		let change = |save| Change::Reply { reply: Box::new(reply.clone()), save };
		let (writer, _) = open("a");

		drop(writer.write(chat(None, "Recheck the opening hours.")));

		for _ in 0..2 {
			writer.write(change(true)).await.unwrap().unwrap();
		}

		drop(writer);

		assert!(open("b").1.saved_replies.is_empty());

		let (writer, saved) = open("a");

		assert_eq!(saved.saved_replies.as_slice(), slice::from_ref(&reply));
		assert_eq!(saved.new_chats[""].composer.text, "Recheck the opening hours.");
		assert!(saved.messages.is_empty());
		assert!(!saved.has_unconfirmed_delivery());

		writer.write(change(false)).await.unwrap().unwrap();

		assert!(open("a").1.saved_replies.is_empty());

		let mut invalid = reply.clone();

		invalid.source.cursor = Some(WireText::new("another-page").unwrap());

		assert!(
			writer
				.write(Change::Reply { reply: Box::new(invalid), save: true })
				.await
				.unwrap()
				.is_err()
		);

		writer.write(Change::Flush).await.unwrap().unwrap();

		assert!(open("a").1.saved_replies.is_empty());

		writer.write(change(true)).await.unwrap().unwrap();
		writer
			.write(Change::Forget { work: "trip".into(), thread: Some("thread-trip".into()) })
			.await
			.unwrap()
			.unwrap();

		assert!(writer.write(change(true)).await.unwrap().is_err());
		assert!(open("a").1.saved_replies.is_empty());
	}

	#[tokio::test]
	async fn deletion_survives_restart_and_late_writes_only_in_the_owning_profile() {
		let dir = tempfile::tempdir().unwrap();
		let root = DecodexRoot::from_home(dir.path().canonicalize().unwrap()).unwrap();
		let load = |account: &str| {
			store::start(ClientDraftStore::open_at(root.as_path()).unwrap(), account.repeat(64))
				.ok()
				.unwrap()
		};
		let original = |text: &str| {
			Change::Chat(Box::new(Chat {
				work: Some("old".into()),
				thread: Some("native-old".into()),
				text: text.into(),
				..Default::default()
			}))
		};
		let (other, _) = load("b");

		drop(other.write(original("Independent")));

		other.write(Change::Flush).await.unwrap().unwrap();

		let (writer, _) = load("a");
		let mut current = Chat { text: "保留输入内容".into(), ..Default::default() };

		current.options.references.push(AgentTaskReferenceDto {
			work_id: EntityId::new("old").unwrap(),
			thread_id: WireText::new("native-old").unwrap(),
			title: WireText::new("Remove only this reference").unwrap(),
		});

		drop(writer.write(original("Unsent private note")));
		drop(writer.write(Change::Chat(Box::new(current))));

		writer.write(Change::Flush).await.unwrap().unwrap();

		let before = load("a").1;

		assert!(before.parked.contains_key("old"));
		assert_eq!(before.new_chats[""].composer.references.len(), 1);

		drop(writer.write(original("Typing before the receipt")));

		writer
			.write(Change::Forget { work: "old".into(), thread: Some("native-old".into()) })
			.await
			.unwrap()
			.unwrap();

		assert!(writer.write(original("Late save")).await.unwrap().is_err());

		writer.write(Change::Flush).await.unwrap().unwrap();

		let after = load("a").1;

		assert!(!after.parked.contains_key("old"));
		assert_eq!(after.new_chats[""].composer.text, "保留输入内容");
		assert!(after.new_chats[""].composer.references.is_empty());
		assert_eq!(load("b").1.parked["old"].text, "Independent");
	}

	#[tokio::test]
	async fn flushing_then_restarting_restores_each_project_under_only_its_original_profile() {
		let dir = tempfile::tempdir().unwrap();
		let root = DecodexRoot::from_home(dir.path().canonicalize().unwrap()).unwrap();
		let load = |account: &str| {
			store::start(ClientDraftStore::open_at(root.as_path()).unwrap(), account.repeat(64))
				.ok()
				.unwrap()
		};
		let (writer, _) = load("a");

		for change in [
			chat(Some("first"), "Draft"),
			chat(None, "Independent"),
			chat(Some("second"), "Other"),
			chat(Some("first"), "已修改\nSecond line"),
		] {
			drop(writer.write(change));
		}

		writer.write(Change::Flush).await.unwrap().unwrap();

		assert!(load("b").1.new_chats.is_empty());

		let (writer, profile) = load("a");

		assert_eq!(profile.new_chats["first"].composer.text, "已修改\nSecond line");
		assert_eq!(profile.new_chats["second"].composer.text, "Other");
		assert_eq!(profile.new_chats[""].composer.text, "Independent");

		writer.write(chat(Some("first"), "")).await.unwrap().unwrap();

		assert!(!load("a").1.new_chats.contains_key("first"));
	}
}
