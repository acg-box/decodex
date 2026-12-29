//! Edit a native user message in a separate, recoverable composer.
mod jobs;
mod recovery;
pub(crate) use recovery::{ProviderChange, fork_notice};
mod view;

use crate::{Client, Section};
use decodex_protocol::{
	AgentClient, DesktopPromptEditDraft as Edit, EntityId, PromptForkBoundary as Boundary, WireText,
};
use nsh_core::prelude::{Memo, Owner, Signal, batch, computed, signal, spawn};
use std::rc::Rc;

use jobs::{Task, Worker};
pub(crate) use view::panel;

#[derive(Clone, PartialEq, Eq)]
struct Message {
	work: EntityId,
	thread: WireText,
	turn: WireText,
	item: WireText,
}

impl From<&Edit> for Message {
	fn from(edit: &Edit) -> Self {
		Self {
			work: edit.work_id.clone(),
			thread: edit.thread_id.clone(),
			turn: edit.before_turn_id.clone(),
			item: edit.item_id.clone(),
		}
	}
}

fn selected(client: Client, work: &str, thread: &str) -> bool {
	client.section.get() == Section::Chat
		&& client.selected.get().as_deref() == Some(work)
		&& client.snapshot.with(|s| {
			s.as_ref().is_some_and(|s| {
				!s.archived_work_ids.contains(work)
					&& s.work_items
						.iter()
						.any(|w| w.id == work && w.codex_thread_id.as_deref() == Some(thread))
			})
		})
}

pub(crate) fn editing(client: Client) -> bool {
	current(client).is_some()
}
fn current(client: Client) -> Option<Rc<Edit>> {
	let token = client.prompt.active.get()?;
	client
		.book
		.edits
		.with(|edits| edits.get(&token).cloned())
		.filter(|d| selected(client, d.work_id.as_str(), d.thread_id.as_str()))
}

#[derive(Clone, Copy)]
pub(crate) struct State {
	owner: Owner,
	active: Signal<Option<String>>,
	removed: Signal<Option<u32>>,
	status: Signal<Option<String>>,
	pending: Signal<Option<Message>>,
	pub(crate) busy: Memo<bool>,
	revision: Signal<u64>,
}
impl State {
	pub fn new() -> Self {
		let pending = signal(None::<Message>);
		Self {
			owner: Owner::current(),
			active: signal(None),
			removed: signal(None),
			status: signal(None),
			pending,
			busy: computed(move || pending.with(Option::is_some)),
			revision: signal(0),
		}
	}

	fn show(self, token: Option<String>, count: Option<u32>) {
		batch(|| {
			self.active.set(token);
			self.removed.set(count);
			self.status.set(None);
			self.revision.update(|v| *v += 1);
		});
	}

	fn close(self, client: Client) {
		self.show(None, None);
		client.composer.focus();
	}

	fn dismiss(self, client: Client) {
		let draft = current(client);
		self.close(client);
		let Some(draft) =
			draft.filter(|d| !self.busy.get_untracked() && jobs::unchanged_preview(d))
		else {
			return;
		};
		let Some(writer) = client.book.writer() else { return };
		let token = draft.review_token.as_str().to_owned();
		// Enqueue before reopening the editor can submit a new change.
		let pending = writer.dismiss_preview(token.clone());
		client.book.edits.update(|drafts| {
			drafts.remove(&token);
		});
		let report = client.chat_reporter();
		self.owner.run(move || {
			spawn(async move {
				if !matches!(pending.await, Ok(Ok(()))) {
					report(
						"The original message is unchanged. Its draft may reappear on restart."
							.into(),
					);
				}
			})
		});
	}

	fn error(self, message: impl Into<String>) {
		self.status.set(Some(message.into()));
	}
}

pub(crate) fn open(client: Client, thread: &str, turn: &str, item: &str) {
	let Some(work) = client.selected.get_untracked() else { return };
	if !selected(client, &work, thread) || client.prompt.busy.get_untracked() {
		return;
	}
	let (Ok(work), Ok(thread), Ok(turn), Ok(item)) =
		(EntityId::new(work), WireText::new(thread), WireText::new(turn), WireText::new(item))
	else {
		return;
	};
	let message = Message { work, thread, turn, item };
	let saved = client.book.edits.with_untracked(|entries| {
		entries.iter().find(|(_, d)| Message::from(d.as_ref()) == message).map(|(k, _)| k.clone())
	});
	if let Some(key) = saved {
		client.prompt.show(Some(key), None)
	} else {
		run(client, Task::Read(message), None)
	}
}

fn run(client: Client, task: Task, existing: Option<Rc<Edit>>) {
	let state = client.prompt;
	if state.busy.get_untracked() || client.busy.get_untracked() {
		return;
	}
	let Some(profile) = client.profile.get().filter(|_| client.connected.get_untracked()) else {
		return client.chat_error("Reconnect before editing this message.".into());
	};
	let Some(writer) = client.book.writer() else {
		return client.chat_error("Local draft storage is unavailable.".into());
	};
	let message = match &task {
		Task::Read(m) | Task::Continue(m, _) => m.clone(),
		_ => {
			let Some(draft) = &existing else { return };
			Message::from(draft.as_ref())
		},
	};
	if !selected(client, message.work.as_str(), message.thread.as_str()) {
		return;
	}
	let previous = existing.as_ref().map(|d| d.review_token.as_str().to_owned());
	let mut worker = Worker {
		api: AgentClient::new(profile.clone()),
		writer,
		execution: crate::composer::execution(client),
		draft: existing.as_deref().cloned(),
		target: None,
		removed: state.removed.get_untracked(),
	};
	let refresh = matches!(task, Task::Apply(_) | Task::Continue(..) | Task::Recover | Task::Send);
	let reading = matches!(task, Task::Read(_));
	let revision = state.revision.get_untracked();
	state.pending.set(Some(message.clone()));
	state.status.set(Some(
		match task {
			Task::Send => "Sending…",
			Task::Apply(None) => "Replacing message…",
			Task::Apply(Some(_)) | Task::Continue(..) => "Opening chat…",
			Task::Recover => "Checking status…",
			Task::Check => "Checking message…",
			Task::Discard => "Discarding draft…",
			Task::Read(_) => "Checking history…",
		}
		.into(),
	));
	state.owner.run(move || {
		spawn(async move {
			let outcome = crate::background(async move {
				let result = worker.run(task).await;
				(worker.draft, worker.target, worker.removed, result)
			})
			.await;
			state.pending.set(None);
			if client.profile.get().as_ref() != Some(&profile)
				|| !client.bound_draft(message.work.as_str(), message.thread.as_str())
			{
				return;
			}
			let Ok((draft, target, count, result)) = outcome else {
				return client.chat_error(
					"Could not confirm the request. Reopen the saved draft and check its status."
						.into(),
				);
			};
			let token = draft.as_ref().map(|d| d.review_token.as_str().to_owned());
			client.book.edits.update(|drafts| {
				if let Some(previous) = previous {
					drafts.remove(&previous);
				}
				if let Some(d) = draft {
					drafts.insert(d.review_token.as_str().to_owned(), Rc::new(d));
				}
			});
			let still_here = revision == state.revision.get_untracked()
				&& selected(client, message.work.as_str(), message.thread.as_str());
			if refresh {
				client.refresh();
			}
			if !still_here {
				return;
			}
			if let Some((id, boundary)) = target {
				let copy = (boundary == Boundary::AfterTurn).then(|| {
					let current = client.composer.current();
					(
						client.draft.get_untracked(),
						crate::composer::Draft {
							attachments: current.attachments,
							references: current.references,
							..Default::default()
						},
					)
				});
				client.open(id);
				if let Some((text, draft)) = copy
					&& client.draft.get_untracked().is_empty()
					&& client.composer.current() == Default::default()
				{
					client.draft.set(text);
					client.composer.restore(draft);
				}
				if boundary != Boundary::BeforeInput {
					state.close(client);
					return;
				}
			}
			state.show(token.clone(), count);
			match result {
				Err(message) if token.is_none() => client.chat_error(message.into()),
				Ok(_) if token.is_none() => client.composer.focus(),
				Ok(_) if reading => (),
				Ok(message) | Err(message) => state.error(message),
			}
		})
	});
}

fn update(client: Client, edit: Edit) {
	let key = edit.review_token.as_str().to_owned();
	let state = client.prompt;
	let revision = state.revision.get_untracked();
	if state.active.get_untracked().as_ref() != Some(&key) || state.busy.get_untracked() {
		return;
	}
	let Some(writer) = client.book.writer() else {
		return state.error("The edited draft could not be saved.");
	};
	let save = writer.typing(edit.clone());
	client.book.edits.update(|entries| {
		entries.insert(key.clone(), Rc::new(edit));
	});
	state.status.set(None);
	state.owner.run(move || {
		spawn(async move {
			let saved = save.await.unwrap_or(Err("Draft storage stopped."));
			if state.revision.get_untracked() == revision && !state.busy.get_untracked() {
				state.status.set(saved.err().map(Into::into));
			}
		})
	});
}
