//! Serialize draft snapshots off the AppKit thread. A confirmed write is also the
//! durability barrier before an irreversible history change or a model send.
use std::{path::PathBuf, sync::mpsc, thread, time::Duration};

use decodex_protocol::{
	ClientDraftStore, ClientProfile, DesktopDraftDocument as Document,
	DesktopProfileDraft as Profile,
};
use tokio::sync::oneshot;

use super::{Chat, Edit};

pub(super) enum Change {
	Chat(Box<Chat>),
	Edit { old: Option<String>, new: Option<Box<Edit>>, barrier: bool },
	Forget { work: String, thread: Option<String> },
	Flush,
}

type Saved = Result<(), &'static str>;
type Job = (Change, oneshot::Sender<Saved>);

#[derive(Clone)]
pub(crate) struct Writer(mpsc::Sender<Job>);
pub(crate) type Loaded = Result<(Writer, Profile), &'static str>;

pub(crate) fn open(profile: &ClientProfile) -> Loaded {
	let store = match std::env::var_os("DECODEX_CLIENT_PROFILE").map(PathBuf::from) {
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
		Document::default()
	} else {
		Document::decode(&snapshot.payload)?
	};
	let initial = document.profiles.get(&scope).cloned().unwrap_or_default();
	let (sender, receiver) = mpsc::channel::<Job>();
	thread::Builder::new()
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
					// An edit worker can finish after its conversation was deleted.
					// The queue orders it after the deletion. Never recreate that draft.
					let thread = match &change {
						Change::Chat(chat) => chat.thread.as_deref(),
						Change::Edit { new: Some(d), .. } => Some(d.thread_id.as_str()),
						_ => None,
					};
					if thread.is_some_and(|id| deleted_threads.contains(id)) {
						let _ = reply.send(Err("This conversation has been deleted."));
						break;
					}
					waiting.push(reply);
					let defer =
						matches!(change, Change::Chat(_) | Change::Edit { barrier: false, .. });
					match change {
						Change::Chat(chat) => {
							chat.apply(document.profiles.entry(scope.clone()).or_default());
							dirty = true;
						},
						Change::Edit { old, new, barrier } => {
							let edits = &mut document
								.profiles
								.entry(scope.clone())
								.or_default()
								.prompt_edits;
							// A failed confirmation must not be committed by a later autosave.
							// The barrier always ends the batch. Keep the preceding typing.
							if barrier {
								rollback = Some((edits.clone(), dirty));
							}
							if let Some(old) = old {
								edits.remove(&old);
							}
							if let Some(new) = new {
								edits.insert(new.review_token.as_str().to_owned(), *new);
							}
							dirty = true;
						},
						Change::Forget { work, thread } => {
							deleted_threads.extend(thread);
							if let Some(profile) = document.profiles.get_mut(&scope) {
								profile.forget_conversation(&work);
								dirty = true;
							}
						},
						Change::Flush => {},
					}
					if !defer || waiting.len() >= 32 {
						break;
					}
					let Ok(job) = receiver.recv_timeout(Duration::from_millis(120)) else { break };
					next = job;
				}
				let result = if dirty {
					document.encode().and_then(|bytes| {
						revision = store.save(revision, &bytes).map_err(
							|_| "Could not save drafts. Check disk space or close any other Decodex instance.",
						)?;
						dirty = false;
						Ok(())
					})
				} else {
					Ok(())
				};
				if result.is_err()
					&& let Some((edits, was_dirty)) = rollback
				{
					document.profiles.entry(scope.clone()).or_default().prompt_edits = edits;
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

impl Writer {
	pub(super) fn write(&self, change: Change) -> oneshot::Receiver<Saved> {
		let (sender, receiver) = oneshot::channel();
		let _ = self.0.send((change, sender));
		receiver
	}

	pub(crate) fn typing(&self, draft: Edit) -> oneshot::Receiver<Saved> {
		self.write(Change::Edit { old: None, new: Some(Box::new(draft)), barrier: false })
	}

	pub(crate) async fn edit(&self, old: Option<String>, new: Option<Edit>) -> Saved {
		self.write(Change::Edit { old, new: new.map(Box::new), barrier: true })
			.await
			.map_err(|_| "Local draft storage stopped.")?
	}
}

#[cfg(test)]
mod tests {
	use super::*;
	use decodex_core::DecodexRoot;
	fn chat(project: Option<&str>, text: &str) -> Change {
		Change::Chat(Box::new(Chat {
			project: project.map(str::to_owned),
			text: text.into(),
			..Default::default()
		}))
	}

	#[tokio::test]
	async fn deletion_survives_restart_and_late_writes_only_in_the_owning_profile() {
		use decodex_protocol::{AgentTaskReferenceDto, EntityId, WireText};
		let dir = tempfile::tempdir().unwrap();
		let root = DecodexRoot::from_home(dir.path().canonicalize().unwrap()).unwrap();
		let load = |account: &str| {
			start(ClientDraftStore::open_at(root.as_path()).unwrap(), account.repeat(64))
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
			start(ClientDraftStore::open_at(root.as_path()).unwrap(), account.repeat(64))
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
