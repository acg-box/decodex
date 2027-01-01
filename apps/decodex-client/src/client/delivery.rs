//! A submitted message belongs to the original editor even while the user navigates.
//! Persist it before dispatch. Only a refusal permits a new command.
use std::{rc::Rc, time::Duration};

use nsh_core::prelude::{self, Selection};

use crate::{
	client::{
		ChatAlert, Client, Completion, Event, Location, Origin,
		composer::{self, Draft, voice},
	},
	service::{self, Message},
	timeline,
};
use decodex_protocol::{
	AgentActionDto,
	AgentDispatchStateDto::{Dispatching, Running},
	AgentHistoryResult, AgentTimelineContent, DesktopMessage, DesktopMessageState, EntityId,
	IdempotencyKey, WireText,
};

#[derive(Clone, PartialEq)]
pub(crate) struct PendingInput {
	pub(crate) text: String,
	// A steer or a queued question follows the turn visible at submission.
	pub(crate) after_turn: Option<String>,
	source: Submission,
	before: InputHead,
}
impl PendingInput {
	pub(super) fn new(text: String, client: Client, retry: Option<IdempotencyKey>) -> Rc<Self> {
		Rc::new(Self {
			text,
			after_turn: client.snapshot.with_untracked(|s| {
				let selected = client.selected.get_untracked()?;

				s.as_ref()?.work_items.iter().find(|w| w.id == selected)?.active_turn_id.clone()
			}),
			source: retry.map_or(Submission::Fresh(client.origin()), Submission::Retry),
			before: prelude::untracked(|| InputHead::read(client)),
		})
	}

	pub(super) fn fresh(&self) -> Option<Origin> {
		match self.source {
			Submission::Fresh(source) => Some(source),
			Submission::Retry(_) => None,
		}
	}
}

#[derive(Clone, PartialEq)]
pub(crate) struct Confirmation {
	key: String,
	pub(crate) work: String,
	fresh: Option<Origin>,
}

// The command receipt can arrive before the first snapshot that shows dispatch.
// Keep the same row until the reading surface has a newer user item of its own.
// This is a display boundary only. A new item never confirms a submission.
#[derive(Clone, Default, PartialEq)]
struct InputHead {
	native: Option<(String, String, String)>,
	local: Option<i64>,
	visible_local: Option<i64>,
}
impl InputHead {
	fn read(client: Client) -> Self {
		let native = client.timeline.with(|pages| {
			let thread = &pages.last()?.thread_id;

			timeline::own_entries(pages, thread).rev().find_map(|entry| match entry {
				AgentTimelineContent::Item { turn_id, item_id, kind, .. }
					if kind == "userMessage" =>
					Some((thread.clone(), turn_id.clone(), item_id.clone())),
				_ => None,
			})
		});
		let fallback = client.timeline.with(|pages| pages.is_empty());
		let (local, visible_local) = client
			.history
			.with(|history| {
				let AgentHistoryResult::Available { entries, .. } = history.as_deref()? else {
					return None;
				};
				let last = |visible: bool| {
					entries
						.iter()
						.rev()
						.find(|e| {
							e.kind == "unsent_input" || e.kind == "user" && (fallback || !visible)
						})
						.map(|e| e.id)
				};

				Some((last(false), last(true)))
			})
			.unwrap_or_default();

		Self { native, local, visible_local }
	}
}

impl Client {
	pub(crate) fn input_preview(self) -> Option<Rc<PendingInput>> {
		let input = self.pending.get().or_else(|| self.posted.get())?;
		let now = InputHead::read(self);

		if now.native.is_some() && now.native != input.before.native
			|| now.visible_local > input.before.local
		{
			return None;
		}

		Some(input)
	}

	fn observe_replacement(self) {
		prelude::effect(move || {
			// Local history hides the preview, but the first native binding clears
			// that history. Retire it only when the native page can take over.
			if self.posted.get().is_some()
				&& self.timeline.with(|pages| !pages.is_empty())
				&& self.input_preview().is_none()
			{
				self.posted.set(None);
			}
		});
	}

	// The reading surface owns the preview. Never hold the composer, change a receipt
	// or retry a send while waiting for the service to publish the new history.
	pub(crate) fn observe_preview(self) {
		self.observe_replacement();

		let active = prelude::computed(move || self.preview_in_flight());

		prelude::effect(move || {
			let Some(input) = self.posted.get() else { return };

			// A cold start can outlive the fallback timer. NSH cancels the timer when
			// dispatch starts. Allow recovery after an idle or disconnected read stalls.
			if active.get() {
				return;
			}

			prelude::set_timeout(Duration::from_secs(8), move || {
				if self.posted.with_untracked(|v| v.as_ref().is_some_and(|p| Rc::ptr_eq(p, &input)))
				{
					self.posted.set(None);
				}
			});
		});
	}

	fn preview_in_flight(self) -> bool {
		let Some(id) = self.selected.get() else { return false };

		self.connected.get()
			&& self.snapshot.with(|s| {
				s.as_ref().is_some_and(|s| {
					s.work_items
						.iter()
						.any(|w| w.id == id && matches!(w.dispatch_state, Dispatching | Running))
				})
			})
	}

	pub(crate) fn local_inputs(self) -> Vec<(IdempotencyKey, Rc<DesktopMessage>)> {
		let work = self.selected.get();
		let project = self.project.get();
		// The optimistic bubble takes the place of the failed row immediately.
		// A refused local write restores that exact row, even for identical text.
		let pending = self.pending.get();
		let replaced = pending.as_deref().and_then(|p| match &p.source {
			Submission::Retry(id) => Some(id),
			Submission::Fresh(_) => None,
		});

		self.book.messages.with(|messages| {
			messages
				.iter()
				.filter(|(key, input)| {
					Some(*key) != replaced
						&& input.state != DesktopMessageState::Sending
						&& belongs(input, work.as_deref(), project.as_deref())
				})
				.map(|(k, input)| (k.clone(), input.clone()))
				.collect()
		})
	}

	pub(crate) fn has_local_input(self) -> bool {
		!self.local_inputs().is_empty()
	}

	pub(crate) fn send(self, message: Message) {
		if self.pending.get_untracked().is_some() {
			return;
		}
		if self.workspace_issue.get_untracked().is_some()
			|| self.connection_error.get_untracked().is_some()
		{
			self.chat_alert.set(Some(ChatAlert::SendPaused));

			return;
		}

		let thread = self.snapshot.with_untracked(|s| {
			let work = message.work.as_deref()?;

			s.as_ref()?.work_items.iter().find(|w| w.id == work)?.codex_thread_id.clone()
		});
		let text = message.text.clone();
		let owner = message.work.as_deref().and_then(|id| EntityId::new(id).ok());
		let mut action = match message.into_action() {
			Ok(action) => action,
			Err(error) => return self.chat_error(error),
		};
		let thread_id = match thread.map(WireText::new).transpose() {
			Ok(id) => id,
			Err(_) => return self.chat_error("Check the conversation before sending.".into()),
		};

		if let AgentActionDto::Steer { work_id, next_turn_thread, .. } = &mut action
			&& self.snapshot.with_untracked(|s| {
				s.as_ref().is_some_and(|s| s.assistant.is_conversation(work_id.as_str()))
			}) {
			*next_turn_thread = thread_id.clone();
		}

		self.stage_input(
			DesktopMessage {
				action,
				owner,
				thread_id,
				text,
				state: DesktopMessageState::Sending,
				error: None,
			},
			None,
		);
	}

	pub(crate) fn can_resend(self, input: &DesktopMessage) -> bool {
		input.state == DesktopMessageState::Failed
			&& self.connected.get()
			&& self.workspace_issue.with(Option::is_none)
			&& self.pending.get().is_none()
			&& !composer::blocked(self)
			&& !voice::active(self)
			&& belongs(input, self.selected.get().as_deref(), self.project.get().as_deref())
			&& self.snapshot.with(|s| {
				s.as_ref().is_some_and(|s| {
					service::target_matches(&input.action, input.thread_id.as_ref(), s)
				})
			})
			&& !self.local_inputs().iter().any(|(_, m)| m.state == DesktopMessageState::Unconfirmed)
	}

	pub(crate) fn resend(self, key: &IdempotencyKey) {
		let Some(message) = self.book.messages.with_untracked(|m| m.get(key).cloned()) else {
			return;
		};

		if !self.can_resend(&message) {
			return;
		}

		let mut input = (*message).clone();

		input.state = DesktopMessageState::Sending;
		input.error = None;

		self.stage_input(input, Some(key.clone()));
	}

	fn stage_input(self, input: DesktopMessage, previous: Option<IdempotencyKey>) {
		let Some(service) = self.service.get().filter(|_| self.connected.get_untracked()) else {
			return self.chat_error("Reconnect to send this message.".into());
		};
		let Some(snapshot) = self.snapshot.get_untracked() else { return };
		let origin = self.location();

		if !belongs(&input, origin.work.as_deref(), origin.project.as_deref())
			|| !service::target_matches(&input.action, input.thread_id.as_ref(), &snapshot)
		{
			return self.chat_error(
				"The conversation changed. Check the conversation before sending.".into(),
			);
		}

		let runtime = snapshot.runtime_source.clone();
		let key = IdempotencyKey::new(crate::request_id()).expect("UUID is a command identity");
		let reply = match self.book.stage(self, key.clone(), input.clone(), previous.clone()) {
			Ok(reply) => reply,
			Err(reason) => return self.chat_error(reason.into()),
		};
		let editor = previous.is_none().then(|| {
			let mut draft = self.composer.current();

			// Steering does not consume the options for the next turn.
			if matches!(input.action, AgentActionDto::Steer { .. }) {
				draft.execution = Default::default();
			}

			(draft, self.composer.selection())
		});
		let pending = PendingInput::new(preview(&input), self, previous.clone());

		self.receipts.with(|entries| {
			entries.insert(
				key.as_str().to_owned(),
				Completion::Sent { from: origin.clone(), input: pending.clone() },
			)
		});
		self.busy.set(true);
		self.chat_alert.set(None);
		self.confirmed_input.set(None);
		self.posted.set(None);
		self.pending.set(Some(pending));

		// Keep ownership at the window. Unmounting a row or changing tabs cannot cancel a send.
		self.owner.run(|| {
			drop(prelude::spawn(async move {
				let saved = reply.await.unwrap_or(Err("Local draft storage stopped."));

				prelude::batch(|| {
					if !self.service.get().is_some_and(|current| Rc::ptr_eq(&current, &service)) {
						return;
					}

					if let Err(error) = saved {
						self.stage_failed(key.as_str(), error);

						return;
					}

					if !self.receipts.with(|entries| {
						matches!(entries.get(key.as_str()), Some(Completion::Sent { .. }))
					}) {
						self.take_receipt(key.as_str());

						return;
					}

					if let Some((editor, selection)) = editor {
						self.consume_editor(&origin, &input.text, &editor, selection);
					}

					let input = Rc::new(input);

					self.book.messages.update(|messages| {
						if let Some(previous) = previous {
							messages.remove(&previous);
						}

						messages.insert(key.clone(), input.clone());
					});

					if let Err(message) = service.deliver(&input, key.clone(), runtime) {
						self.receive(Event::Rejected { key: key.as_str().into(), message });
					}
				});
			}))
		});
	}

	fn consume_editor(self, origin: &Location, sent: &str, options: &Draft, selection: Selection) {
		self.composer.consume(origin.work.clone(), origin.project.clone(), options);

		if &self.location() == origin {
			let next =
				self.draft.with_untracked(|draft| composer::after_submit(sent, draft, selection));

			self.draft.set(next);
		} else {
			let text = self.navigation.with(|nav| {
				let Some(value) = nav.drafts.remove(origin) else { return String::new() };
				let next = composer::after_submit(sent, &value, selection);

				if !next.is_empty() {
					nav.drafts.insert(origin.clone(), next.clone());
				}

				next
			});

			self.book.parked(self, origin.work.clone(), origin.project.clone(), text);
			self.refresh_parked();
		}
	}

	pub(crate) fn check_input(self, key: &IdempotencyKey) {
		let Some(service) = self.service.get().filter(|_| self.connected.get_untracked()) else {
			return;
		};
		let Some(input) = self.book.messages.with_untracked(|m| m.get(key).cloned()) else {
			return;
		};

		if input.state != DesktopMessageState::Unconfirmed
			|| self.checking.with_untracked(|set| set.contains(key))
		{
			return;
		}

		match service.check(&input, key.clone()) {
			Ok(()) => self.checking.update(|set| {
				set.insert(key.clone());
			}),
			Err(message) => self.chat_error(message),
		}
	}

	pub(crate) fn check_restored_inputs(self) {
		let keys = self.book.messages.with_untracked(|all| {
			all.iter()
				.filter_map(|(key, input)| {
					(input.state == DesktopMessageState::Unconfirmed).then_some(key.clone())
				})
				.collect::<Vec<_>>()
		});

		for key in keys {
			self.check_input(&key);
		}
	}

	pub(super) fn checked(self, key: &str, work: Option<String>) {
		let Ok(id) = IdempotencyKey::new(key) else { return };

		if !self.checking.with_untracked(|set| set.contains(&id)) {
			return;
		}

		self.checking.update(|set| {
			set.remove(&id);
		});

		let Some(input) = self.book.messages.with_untracked(|m| m.get(&id).cloned()) else {
			return;
		};

		if input.state != DesktopMessageState::Unconfirmed {
			return;
		}

		let Some(work) = work else {
			let note = "No matching receipt yet. Check again before sending the same message.";

			if input.error.as_deref() != Some(note) {
				self.book.resolve(self, key, Some((DesktopMessageState::Unconfirmed, note.into())));
			}

			return;
		};
		let target = match &input.action {
			AgentActionDto::NewConversation { work_id, .. }
			| AgentActionDto::Steer { work_id, .. }
			| AgentActionDto::SendConfigured { root_id: work_id, .. } => work_id,
			_ => return,
		};

		if target.as_str() != work {
			return;
		}

		self.book.resolve(self, key, None);

		let current = self.location();

		if belongs(&input, current.work.as_deref(), current.project.as_deref()) {
			self.confirmed_input.set(Some(Confirmation { key: key.to_owned(), work, fresh: None }));
		}

		self.refresh();
	}

	pub(super) fn created_chat(self, key: String, work: String, fresh: Option<Origin>) {
		let project = self.project.get_untracked();

		// Retrying an older message must never take an unrelated draft with it.
		if !self.composer.editing(self) && fresh.is_none_or(|source| source == self.origin()) {
			self.book.record_current(self);
			self.navigate(Location { work: Some(work), project }, true);

			return;
		}

		self.confirmed_input.set(Some(Confirmation { key, work, fresh }));
		self.follow_created_chat();
	}

	// The command receipt can precede the snapshot with the new native thread.
	// Until both agree, the next sentence stays in its original draft.
	pub(super) fn follow_created_chat(self) {
		let Some(Confirmation { work, fresh: Some(origin), .. }) =
			self.confirmed_input.get_untracked()
		else {
			return;
		};

		if self.origin() != origin
			|| self.selected.get_untracked().is_some()
			|| self.composer.is_composing()
			|| self.composer.importing()
			|| voice::active(self)
		{
			return;
		}

		let Some(snapshot) = self.snapshot.get_untracked().filter(|s| !s.connection_initializing)
		else {
			return;
		};
		let target = Location::chat(work.clone(), Some(&snapshot));

		if self.project.get_untracked() != target.project
			|| snapshot.archived_work_ids.contains(&work)
			|| self.navigation.with(|nav| nav.drafts.contains_key(&target))
			|| self.composer.parked(target.work.clone(), target.project.clone())
				!= Default::default()
		{
			return;
		}

		let Some(thread) = snapshot
			.work_items
			.iter()
			.find(|w| w.id == work)
			.and_then(|w| w.codex_thread_id.clone())
		else {
			return;
		};

		self.book.bind_new_chat(self, work, thread);
		self.select_location(target, true, true);
	}

	fn stage_failed(self, key: &str, error: &str) {
		let receipt = self.take_receipt(key);

		self.report_failure(receipt.as_ref(), format!("Message not sent. {error}"));
	}

	pub(super) fn lost_deliveries(self) {
		self.book.messages.update(|messages| {
			for input in messages.values_mut().filter(|m| m.state == DesktopMessageState::Sending) {
				Rc::make_mut(input).state = DesktopMessageState::Unconfirmed;
			}
		});
	}
}

#[derive(Clone, PartialEq)]
enum Submission {
	Fresh(Origin),
	Retry(IdempotencyKey),
}

pub(crate) fn preview(input: &DesktopMessage) -> String {
	let (attachments, references) = match &input.action {
		AgentActionDto::NewConversation { attachments, task_references, .. }
		| AgentActionDto::SendConfigured { attachments, task_references, .. }
		| AgentActionDto::Steer { attachments, task_references, .. } => (attachments, task_references),
		_ => return input.text.clone(),
	};
	let mut text = input.text.clone();

	for name in attachments
		.iter()
		.map(|file| file.display_name())
		.chain(references.iter().map(|reference| reference.display_name()))
	{
		if !text.is_empty() {
			text.push('\n');
		}

		text.push_str(&name);
	}

	text
}

fn belongs(input: &DesktopMessage, work: Option<&str>, project: Option<&str>) -> bool {
	match &input.action {
		AgentActionDto::NewConversation { project_id, .. } =>
			work.is_none()
				&& input.owner.is_none()
				&& project == project_id.as_ref().map(EntityId::as_str),
		AgentActionDto::SendConfigured { root_id, .. }
		| AgentActionDto::Steer { work_id: root_id, .. } =>
			input.owner.as_ref() == Some(root_id) && work == Some(root_id.as_str()),
		_ => false,
	}
}

#[cfg(test)]
mod tests {
	use crate::client::{
		delivery::{
			self, AgentActionDto, Client, DesktopMessage, DesktopMessageState, EntityId, Event,
			IdempotencyKey, Message, PendingInput, Rc, WireText, service,
		},
		tests::{self},
	};
	use decodex_protocol::{AgentHistoryEntryDto, AgentHistoryResult};

	fn original(steer: bool) -> DesktopMessage {
		let work = EntityId::new("tides").unwrap();
		let text = "Compare both estimates.".to_owned();

		DesktopMessage {
			action: Message {
				work: Some(work.as_str().into()),
				text: text.clone(),
				steer_turn: steer.then(|| "original".into()),
				..Default::default()
			}
			.into_action()
			.unwrap(),
			state: DesktopMessageState::Failed,
			error: None,
			text,
			owner: Some(work),
			thread_id: Some(WireText::new("thread-tides").unwrap()),
		}
	}

	#[test]
	fn another_editor_can_open_before_the_previous_message_is_saved() {
		tests::run(|client| {
			let origin = client.location();

			client.draft.set("First.Next draft.".into());
			client.open("another".into());
			client.draft.set("First.Keep this whole draft.".into());
			client.consume_editor(&origin, "First.", &Default::default(), Default::default());

			assert_eq!(client.draft.get(), "First.Keep this whole draft.");

			client.new_chat(None);

			assert_eq!(client.draft.get(), "Next draft.");
		});
	}

	#[test]
	fn assistant_handoff_keeps_the_original_thread_after_the_observed_turn_ends() {
		let mut state = tests::snapshot(&["tides", "other"]);
		let mut message = original(true);
		let AgentActionDto::Steer { next_turn_thread, .. } = &mut message.action else {
			unreachable!()
		};

		*next_turn_thread = message.thread_id.clone();

		let matches = |s: &decodex_protocol::AgentSnapshotDto| {
			service::target_matches(&message.action, message.thread_id.as_ref(), s)
		};

		assert!(!matches(&state));

		state.assistant.agent_id = Some("tides".into());

		assert!(matches(&state));

		state.work_items[0].active_turn_id = Some("incoming-result".into());

		assert!(matches(&state));

		state.work_items[0].codex_thread_id = Some("renewed".into());

		assert!(!matches(&state));
	}

	#[test]
	fn a_retry_requires_the_original_owner_thread_and_turn() {
		let mut current = tests::snapshot(&["tides", "other"]);
		let target = |s: &decodex_protocol::AgentSnapshotDto, message: &DesktopMessage| {
			service::target_matches(&message.action, message.thread_id.as_ref(), s)
		};
		let ordinary = original(false);
		let steering = original(true);

		assert!(target(&current, &ordinary));
		assert!(!target(&current, &steering));

		current.work_items[0].active_turn_id = Some("original".into());

		assert!(target(&current, &steering));

		current.work_items[0].active_turn_id = Some("later".into());

		assert!(!target(&current, &steering));

		current.archived_work_ids.insert("tides".into());

		assert!(!target(&current, &ordinary));

		current.archived_work_ids.clear();

		current.work_items[0].codex_thread_id = Some("unrelated".into());

		assert!(!target(&current, &ordinary));
		assert!(!delivery::belongs(&ordinary, Some("other"), None));
	}

	fn page(client: Client, turn: &str, item: &str) {
		let entry = serde_json::json!({"position":1, "content":{"type":"item","kind":"userMessage",
			"turn_id":turn,"item_id":item,"text":"Again","attachments":[],"truncated":false}});
		let page = serde_json::from_value(serde_json::json!({
			"thread_id":"thread-tides","entries":[entry],"weather":{}
		}))
		.unwrap();

		client.timeline.set(Rc::new(vec![page]));
	}

	#[test]
	fn the_bubble_outlives_the_receipt_until_a_new_native_item_replaces_it_in_either_order() {
		for ack_first in [true, false] {
			tests::run(|client| {
				client.receive(Event::Snapshot(tests::snapshot(&["tides"])));
				client.open("tides".into());

				page(client, "one", "original");

				tests::stage_preview(client);

				assert!(client.input_preview().is_some());

				let accept = || tests::accept_input(client, "tides");

				if ack_first {
					accept();

					assert!(client.pending.get().is_none());

					page(client, "one", "original");

					assert_eq!(client.input_preview().unwrap().text, "Again");
				}

				page(client, "two", "next");

				assert!(client.input_preview().is_none());

				if !ack_first {
					accept();

					assert!(client.input_preview().is_none());
				}

				tests::stage_preview(client);

				assert!(client.input_preview().is_some());

				page(client, "two", "steered");

				assert!(client.input_preview().is_none());
			});
		}
	}

	#[test]
	fn the_first_message_stays_visible_as_local_history_hands_off_to_codex() {
		tests::run(|client| {
			client.observe_replacement();
			client.receive(Event::Snapshot(tests::snapshot(&[])));

			tests::stage_preview(client);

			client.receive(Event::Accepted { key: "submitted".into(), work: "tides".into() });

			assert!(client.input_preview().is_some());

			client.history.set(Some(Rc::new(AgentHistoryResult::Available {
				entries: vec![AgentHistoryEntryDto {
					answers: vec![],
					id: 1,
					kind: "user".into(),
					text: "Again".into(),
					created_at_micros: 1,
					native_source: None,
					turn_id: None,
					weather: vec![],
					receipt: None,
					activity: None,
					usage: None,
					duration_ms: None,
				}],
				missing_folder: None,
				questions: vec![],
				expired_question_ids: vec![],
				questions_truncated: false,
				questions_recovering: false,
				misalignment: None,
				usage: None,
				has_more: false,
				next_before: None,
				live: vec![],
			})));

			// The local transcript already shows this input.
			assert!(client.input_preview().is_none());

			let mut running = tests::snapshot(&["tides"]);

			running.work_items[0].active_turn_id = Some("first".into());
			running.work_items[0].dispatch_state = decodex_protocol::AgentDispatchStateDto::Running;

			client.receive(Event::Snapshot(running));

			// The first native binding clears the local transcript before its page arrives.
			assert!(client.history.get().is_none());
			assert_eq!(client.input_preview().unwrap().text, "Again");
			assert!(client.preview_in_flight());

			client.connected.set(false);

			assert!(!client.preview_in_flight());

			client.connected.set(true);

			page(client, "first", "input");

			assert!(client.input_preview().is_none());
			assert!(client.posted.get().is_none());
		});
	}

	#[test]
	fn an_unsaved_message_keeps_the_draft_and_reports_to_its_own_chat() {
		for leave in [false, true] {
			tests::run(|client| {
				client.receive(Event::Snapshot(tests::snapshot(&["tides", "chart"])));
				client.open("tides".into());
				client.draft.set("Compare tide tables".into());

				tests::stage_preview(client);

				if leave {
					client.open("chart".into());
				}

				client.stage_failed("submitted", "Could not save drafts.");

				assert!(!client.busy.get());
				assert!(client.input_preview().is_none());
				assert_eq!(client.has_chat_error(), !leave);

				if leave {
					assert_eq!(
						client.workspace_alert.get().unwrap().1,
						"Message not sent. Could not save drafts."
					);
				} else {
					assert!(client.workspace_alert.get().is_none());
					assert_eq!(client.draft.get(), "Compare tide tables");
				}
			});
		}
	}

	#[test]
	fn a_real_delivery_problem_or_navigation_releases_the_accepted_preview() {
		for leave in [true, false] {
			tests::run(|client| {
				let mut state = tests::snapshot(&["tides", "chart"]);

				client.receive(Event::Snapshot(state.clone()));
				client.open("tides".into());

				tests::stage_preview(client);

				client.receive(Event::Accepted { key: "submitted".into(), work: "tides".into() });

				assert!(client.input_preview().is_some());

				if leave {
					client.open("chart".into());
				} else {
					state.work_items[0].dispatch_state =
						decodex_protocol::AgentDispatchStateDto::Unknown;

					client.receive(Event::Snapshot(state));
				}

				assert!(client.input_preview().is_none());
			});
		}
	}

	#[test]
	fn retry_replaces_only_the_exact_failed_row_until_the_local_write_finishes() {
		tests::run(|client| {
			client.receive(Event::Snapshot(tests::snapshot(&["tides"])));
			client.open("tides".into());

			let first = IdempotencyKey::new("first").unwrap();
			let second = IdempotencyKey::new("second").unwrap();
			let input = Rc::new(original(false));

			client.book.messages.update(|all| {
				all.insert(first.clone(), input.clone());
				all.insert(second.clone(), input.clone());
			});

			let pending = PendingInput::new(input.text.clone(), client, Some(first));

			client.pending.set(Some(pending));

			let remaining = client.local_inputs();

			assert_eq!(remaining.len(), 1);
			assert_eq!(remaining[0].0, second);

			client.pending.set(None);

			assert_eq!(client.local_inputs().len(), 2);
		});
	}

	#[test]
	fn unconfirmed_input_cannot_be_retried_and_late_confirmation_leaves_the_editor_alone() {
		tests::run(|client| {
			client.receive(Event::Snapshot(tests::snapshot(&["tides", "other"])));
			client.open("tides".into());

			let key = IdempotencyKey::new("original").unwrap();
			let input = original(false);

			assert!(client.can_resend(&input));

			let input = Rc::new(DesktopMessage { state: DesktopMessageState::Sending, ..input });

			client.book.messages.update(|all| {
				all.insert(key.clone(), input);
			});

			assert!(!client.has_local_input());

			client.lost_deliveries();

			assert!(client.has_local_input());

			let unknown = client.local_inputs()[0].1.clone();

			assert_eq!(unknown.state, DesktopMessageState::Unconfirmed);
			assert!(!client.can_resend(&unknown));

			client.open("other".into());

			assert!(!client.has_local_input());

			client.draft.set("Compare both estimates.".into());

			for work in ["wrong", "tides"] {
				client.checking.update(|set| {
					set.insert(key.clone());
				});
				client.checked(key.as_str(), Some(work.into()));

				assert_eq!(client.book.messages.get().is_empty(), work == "tides");
			}

			assert_eq!(client.selected.get().as_deref(), Some("other"));
			assert_eq!(client.draft.get(), "Compare both estimates.");
		});
	}

	#[test]
	fn previews_name_selected_files_and_tasks_without_storage_or_thread_details() {
		let mut input = original(true);
		let AgentActionDto::Steer { attachments, task_references, .. } = &mut input.action else {
			panic!("expected steering input");
		};

		attachments.push(decodex_protocol::AgentAttachmentDto {
			path: decodex_protocol::ConversationWorkingDirectory::new(
				"/private/.decodex/attachments/12345678-1234-4321-8123-123456789abc-estimates.png",
			)
			.unwrap(),
			image: true,
			skill_name: None,
		});
		task_references.push(decodex_protocol::AgentTaskReferenceDto {
			work_id: EntityId::new("selected").unwrap(),
			thread_id: decodex_protocol::WireText::new("private-thread").unwrap(),
			title: decodex_protocol::WireText::new("Travel\nbudget").unwrap(),
		});

		assert_eq!(
			delivery::preview(&input),
			"Compare both estimates.\nestimates.png\n@Travel budget"
		);
	}

	#[test]
	fn a_new_chat_input_stays_with_its_project_and_names_attachment_only_requests() {
		let message = DesktopMessage {
			action: Message {
				project: Some("coast".into()),
				attachments: vec![decodex_protocol::AgentAttachmentDto {
					path: decodex_protocol::ConversationWorkingDirectory::new("/tmp/report.md")
						.unwrap(),
					image: false,
					skill_name: None,
				}],
				..Default::default()
			}
			.into_action()
			.unwrap(),
			text: String::new(),
			owner: None,
			thread_id: None,
			..original(false)
		};

		assert_eq!(delivery::preview(&message), "report.md");
		assert!(delivery::belongs(&message, None, Some("coast")));
		assert!(!delivery::belongs(&message, None, None));
		assert!(!delivery::belongs(&message, Some("tides"), Some("coast")));
	}
}
