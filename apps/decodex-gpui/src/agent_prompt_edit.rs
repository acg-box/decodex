//! Source-bound native prompt review. Opening or editing this panel never reverts history.
#[path = "agent_prompt_confirm.rs"] mod confirmation;
#[path = "agent_prompt_fork.rs"] mod fork;
#[path = "agent_prompt_handback.rs"] mod handback;
#[path = "agent_list_branch.rs"] mod list_branch;
#[path = "agent_live_side_chat.rs"] mod live_side_chat;
#[path = "agent_prompt_remove.rs"] mod removal;
#[path = "agent_prompt_send.rs"] mod sending;
use gpui::{
	AnyElement, AppContext as _, Div, InteractiveElement as _, Subscription,
	prelude::FluentBuilder as _,
};
use serde_json::Value;
use tokio::sync::oneshot;

use crate::{
	shell::{
		agent_surface::{
			self, AgentActionDto, AgentClient, AgentCommandResponse, AgentHistoryResult,
			AgentSnapshotDto, AgentSnapshotResult, AgentSurface, ClientProfile, ComposerInput,
			Context, Entity, EntityId, IdempotencyKey, IntoElement, ParentElement, Styled, Task,
			WireText, workspace::THREAD_LOCKED_MESSAGE,
		},
		workspace_symbols,
		workspace_symbols::Symbol,
	},
	ui_feedback::{self, Tone},
	ui_theme::CONVERSATION_INSET,
};
use decodex_protocol::{
	AgentTimelineContent, DesktopPromptEditDraft, PromptDraft, PromptEditPhase, PromptEditStatus,
	PromptForkBoundary,
};
use removal::Removal;

#[derive(Default)]
pub(super) struct Panel {
	pub(super) branch_choice: Option<PromptForkBoundary>,
	pub(super) branch_provider: Option<(WireText, WireText)>,
	pub(super) fork_requested: bool,
	pub(in crate::shell::agent_surface) live_side_target: Option<String>,
	pub(in crate::shell::agent_surface) side_chat_reference: Option<String>,
	pub(in crate::shell::agent_surface) list_branch_pending: bool,
	key: String,
	profile: Option<ClientProfile>,
	pub(in crate::shell::agent_surface) work: String,
	thread: String,
	draft: Option<DesktopPromptEditDraft>,
	editors: Vec<(usize, Entity<ComposerInput>)>,
	subscriptions: Vec<Subscription>,
	pub(in crate::shell::agent_surface) task: Option<Task<()>>,
	feedback: String,
	removal: Option<Removal>,
	confirmation: Option<DesktopPromptEditDraft>,
	prepared_send: Option<(ClientProfile, DesktopPromptEditDraft)>,
}

impl AgentSurface {
	pub(super) fn cancel_prepared_prompt_send(&mut self) {
		let Some((profile, pending)) = self.prompt_edit.prepared_send.take() else {
			return;
		};

		self.prompt_edit.task = None; // Drop the unsent worker permit before clearing its record.

		if self.clear_prepared_prompt_record(&profile, &pending)
			&& self.prompt_edit.draft.as_ref() == Some(&pending)
		{
			let mut draft = pending;

			draft.pending_send = None;
			self.prompt_edit.draft = Some(draft);
		}
	}

	#[cfg(feature = "visual-capture")]
	pub(super) fn visual_prompt_editor(&mut self, remove: bool, cx: &mut Context<Self>) {
		let root =
			std::env::var_os("DECODEX_VISUAL_PROMPT_ROOT").expect("isolated prompt fixture root");
		let profile =
			ClientProfile::load(std::path::Path::new(&root), None).expect("fixture profile");

		self.bind_profile(Some(profile.clone()), cx);
		self.visual_workspace_fixture(cx);

		self.workspace.graph_visible = false;
		self.poll_task = None;

		let work = self.selected.clone().expect("fixture selection");

		self.snapshot
			.as_mut()
			.expect("fixture snapshot")
			.work_items
			.iter_mut()
			.find(|item| item.id == work)
			.expect("selected fixture task")
			.codex_thread_id = Some("fixture-thread".into());

		self.composer
			.update(cx, |input, cx| input.set_content("Keep this separate draft for later.", cx));

		let input = PromptDraft::new(vec![
			serde_json::json!({"type":"text","text":"Compare Image #1 with Image #2 and explain the layout changes."}),
			serde_json::json!({"type":"image","fileId":"original-layout"}),
			serde_json::json!({"type":"localImage","path":"/fixture/revised-layout.png"}),
		]).expect("valid fixture prompt");
		let draft = DesktopPromptEditDraft {
			work_id: EntityId::new(&work).expect("fixture work identity"),
			thread_id: WireText::new("fixture-thread").expect("fixture thread identity"),
			before_turn_id: WireText::new("fixture-turn").expect("fixture turn identity"),
			item_id: WireText::new("fixture-item").expect("fixture item identity"),
			original_hash: input.fingerprint().expect("fixture prompt fingerprint"),
			review_token: WireText::new("a".repeat(64)).expect("fixture review token"),
			receipt_id: None,
			confirmation_key: None,
			fork: None,
			pending_send: None,
			handback_pending: false,
			input,
		};

		self.prompt_edit = Panel {
			work,
			thread: "fixture-thread".into(),
			profile: Some(profile),
			..Default::default()
		};

		self.install_prompt_editors(draft.clone(), cx).expect("install fixture prompt editors");

		self.prompt_edit.feedback =
			"Review the message. Removing later turns requires confirmation.".into();

		if remove {
			self.begin_prompt_removal(1, &draft, cx);
		}
	}

	fn preflight_prompt_editor(
		&mut self,
		expected: DesktopPromptEditDraft,
		cx: &mut Context<Self>,
	) {
		if self.prompt_edit.task.is_some()
			|| !self.prompt_editor_source_current()
			|| self.prompt_edit.draft.as_ref() != Some(&expected)
			|| !self.command_connection_ready()
		{
			return;
		}

		if let Err(error) = expected.input.validate_native_input() {
			self.prompt_edit.feedback = error.into();

			cx.notify();

			return;
		}

		let Some(profile) = self.profile.clone() else {
			return;
		};
		let execution = self.draft_profiles.execution.choice(expected.work_id.as_str());
		let expected_execution = execution.clone();
		let key = self.prompt_edit.key.clone();
		let draft = expected.clone();
		let (send, receive) = oneshot::channel();
		let started =
			std::thread::Builder::new().name("prompt-preflight-io".into()).spawn(move || {
				let result = (|| {
					let runtime = tokio::runtime::Builder::new_current_thread()
						.enable_all()
						.build()
						.map_err(|_| "Could not start input check")?;

					runtime.block_on(async {
						let client = AgentClient::new(profile);
						let input = client
							.resolve_prompt_media(
								draft.work_id.clone(),
								draft.thread_id.clone(),
								&draft.input,
							)
							.await
							.map_err(|_| "Could not resolve media paths. History unchanged.")?;

						confirmation::readable_local_media(&input)?;

						client
							.preflight_prompt_input(
								draft.work_id,
								draft.thread_id,
								&input,
								&execution,
							)
							.await
							.map_err(
								|_| "Could not check the message or settings. History unchanged.",
							)?;

						Ok(input)
					})
				})();
				let _ = send.send(result);
			});

		if started.is_err() {
			self.prompt_edit.feedback = "Could not start input check".into();

			cx.notify();

			return;
		}

		self.prompt_edit.feedback = "Checking the edit and settings…".into();
		self.prompt_edit.task = Some(cx.spawn(async move |surface, cx| {
			let result = receive.await.unwrap_or(Err("Input check stopped"));
			let _ = surface.update(cx, |s, cx| {
				if s.prompt_edit.key != key || !s.prompt_editor_source_current() {
					return;
				}

				s.prompt_edit.task = None;
				s.prompt_edit.feedback = if s.prompt_edit.draft.as_ref() != Some(&expected)
					|| s.draft_profiles.execution.choice(expected.work_id.as_str())
						!= expected_execution
				{
					"Draft or settings changed. Check the edit again."
				} else {
					match result {
						Ok(input) => {
							let mut resolved = expected.clone();

							resolved.input = input;

							match s.install_prompt_editors(resolved, cx) {
								Ok(()) => "Input checked. Media paths saved. History unchanged.",
								Err(message) => message,
							}
						},
						Err(message) => message,
					}
				}
				.into();

				cx.notify();
			});
		}));

		cx.notify();
	}

	fn recover_prompt_editor(&mut self, expected: DesktopPromptEditDraft, cx: &mut Context<Self>) {
		if expected.fork.is_some() {
			self.recover_prompt_branch(expected, cx);

			return;
		}
		if self.prompt_edit.task.is_some()
			|| !self.prompt_editor_source_current()
			|| self.prompt_edit.draft.as_ref() != Some(&expected)
			|| !self.command_connection_ready()
		{
			return;
		}

		let Some(profile) = self.profile.clone() else {
			return;
		};
		let key = self.prompt_edit.key.clone();
		let original = expected.clone();
		let (send, receive) = oneshot::channel();
		let started =
			std::thread::Builder::new().name("prompt-recovery-io".into()).spawn(move || {
				let result = (|| {
					let runtime = tokio::runtime::Builder::new_current_thread()
						.enable_all()
						.build()
						.map_err(|_| "Could not start history recovery")?;

					runtime.block_on(async {
						let client = AgentClient::new(profile);
						// Recovery only re-reads native history; never replay confirmation or send.
						let _ = client
							.execute(
								AgentActionDto::RecoverPromptEdit {
									work_id: original.work_id.clone(),
									thread_id: original.thread_id.clone(),
								},
								IdempotencyKey::new(agent_surface::unique_command())
									.map_err(|_| "Invalid recovery identity")?,
							)
							.await;
						let (status, content) = client
							.prompt_edit(original.work_id.clone(), original.thread_id.clone())
							.await
							.map_err(|_| "History edit status is unavailable")?;
						let input =
							PromptDraft::new(content.ok_or("Original input is unavailable")?)?;
						let recovered = original.recover_receipt(&status, &input)?;

						Ok((recovered, status.phase))
					})
				})();
				let _ = send.send(result);
			});

		if started.is_err() {
			self.prompt_edit.feedback = "Could not start history recovery".into();

			cx.notify();

			return;
		}

		self.prompt_edit.feedback = "Checking edit status…".into();
		self.prompt_edit.task = Some(cx.spawn(async move |surface, cx| {
			let result = receive.await.unwrap_or(Err("History recovery stopped"));
			let _ = surface.update(cx, |s, cx| {
				if s.prompt_edit.key != key || !s.prompt_editor_source_current() {
					return;
				}

				s.prompt_edit.task = None;

				if s.prompt_edit.draft.as_ref() != Some(&expected) {
					s.prompt_edit.feedback = "Draft changed. Check edit status again.".into();
				} else {
					match result {
						Ok((recovered, phase)) =>
							match s.stage_prompt_editor(recovered.clone(), cx) {
								Ok(()) => {
									s.prompt_edit.draft = Some(recovered);
									s.prompt_edit.feedback = match phase {
										PromptEditPhase::Unchanged =>
											"History unchanged. Review it again before confirming.",
										PromptEditPhase::Restored =>
											"Edit status recovered. Draft kept; nothing sent.",
										PromptEditPhase::Applied =>
											"History updated. Restoring your draft…",
										_ =>
											"Keep this draft and check edit status. Do not submit the edit again.",
									}
									.into();
									s.history_requested_for = None;

									s.load_history(cx);
								},
								Err(message) => s.prompt_edit.feedback = message.into(),
							},
						Err(message) => s.prompt_edit.feedback = message.into(),
					}
				}

				cx.notify();
			});
		}));

		cx.notify();
	}

	pub(super) fn reset_prompt_edit(&mut self) {
		self.cancel_prepared_prompt_send();

		self.prompt_edit = Panel::default();
	}

	fn close_prompt_editor(&mut self, cx: &mut Context<Self>) {
		if let Some(draft) = self.prompt_edit.draft.clone()
			&& draft.receipt_id.is_none()
			&& !draft.handback_pending
			&& draft.confirmation_key.is_none()
			&& draft.fork.is_none()
			&& draft.pending_send.is_none()
			&& let Err(message) = self.discard_prompt_editor(&draft, cx)
		{
			self.prompt_edit.feedback = message.into();

			cx.notify();

			return;
		}

		self.reset_prompt_edit();
		self.save_draft_document(cx);
		cx.notify();
	}

	fn reopen_prompt_editor(&mut self, work: &str, review: &str, cx: &mut Context<Self>) {
		if self.selected.as_deref() != Some(work) {
			return;
		}

		self.reset_prompt_edit();

		let Some(draft) = self
			.saved_prompt_editors(work)
			.into_iter()
			.find(|draft| draft.review_token.as_str() == review)
		else {
			return;
		};
		let sending = draft.pending_send.is_some();
		let pending = draft.handback_pending || draft.receipt_id.is_some();

		self.prompt_edit = Panel {
			key: agent_surface::unique_command(),
			profile: self.profile.clone(),
			work: work.into(),
			thread: draft.thread_id.as_str().into(),
			..Default::default()
		};
		self.prompt_edit.feedback = match self.install_prompt_editors(draft, cx) {
			Ok(()) if sending => "Draft reopened. Check delivery before resending.".into(),
			Ok(()) if pending => "Draft reopened. Check edit status before continuing.".into(),
			Ok(()) => "Draft reopened. Review history before confirming.".into(),
			Err(error) => error.into(),
		};

		cx.notify();
	}

	pub(super) fn invalidate_prompt_edit(&mut self, next: &AgentSnapshotDto) {
		if self.prompt_edit.work.is_empty() {
			return;
		}

		let before = self.snapshot.as_ref().and_then(|snapshot| {
			snapshot.work_items.iter().find(|work| work.id == self.prompt_edit.work)
		});
		let after = next.work_items.iter().find(|work| work.id == self.prompt_edit.work);

		if self
			.snapshot
			.as_ref()
			.is_none_or(|snapshot| snapshot.runtime_source != next.runtime_source)
			|| !matches!((before, after), (Some(before), Some(after)) if before.codex_thread_id == after.codex_thread_id && (self.prompt_edit.live_side_target.is_some() || before.active_turn_id == after.active_turn_id))
		{
			self.reset_prompt_edit();
		}
	}

	pub(super) fn locked_branch_source(&self) -> Option<(String, String, String, String)> {
		if self.composer_unavailable_reason() != Some(THREAD_LOCKED_MESSAGE) {
			return None;
		}

		let work = self.conversation_work()?;

		if !self.native_history_active(&work) {
			return None;
		}

		let (turn, item) =
			self.timeline.native.entries.iter().rev().find_map(|entry| match &entry.content {
				AgentTimelineContent::Item { kind, turn_id, item_id, .. }
					if kind == "userMessage" =>
					Some((turn_id, item_id)),
				_ => None,
			})?;

		Some((work.id, work.codex_thread_id?, turn.clone(), item.clone()))
	}

	pub(super) fn review_locked_branch(&mut self, cx: &mut Context<Self>) {
		if self.prompt_edit.task.is_some() {
			return;
		}

		let Some((work, thread, turn, item)) = self.locked_branch_source() else {
			return;
		};

		self.review_prompt(&work, &thread, &turn, &item, cx);

		self.prompt_edit.fork_requested = true;
	}

	pub(super) fn review_prompt(
		&mut self,
		work: &str,
		thread: &str,
		turn: &str,
		item: &str,
		cx: &mut Context<Self>,
	) {
		self.prompt_edit.branch_provider = None;
		self.prompt_edit.fork_requested = false;

		self.request_prompt_review((work, thread, turn, item), None, None, cx);
	}

	fn begin_prompt_review(&mut self, profile: &ClientProfile, work: &str, thread: &str) -> String {
		let key = agent_surface::unique_command();

		self.reset_prompt_edit();

		self.prompt_edit = Panel {
			branch_choice: self.locked_branch_source().map(|_| PromptForkBoundary::AfterTurn),
			key: key.clone(),
			profile: Some(profile.clone()),
			work: work.into(),
			thread: thread.into(),
			feedback: "Reading original message…".into(),
			..Default::default()
		};

		key
	}

	fn request_prompt_review(
		&mut self,
		source: (&str, &str, &str, &str),
		previous: Option<DesktopPromptEditDraft>,
		branch_choice: Option<PromptForkBoundary>,
		cx: &mut Context<Self>,
	) {
		let (work, thread, turn, item) = source;

		if self.selected.as_deref() != Some(work) || !self.command_connection_ready() {
			return;
		}

		let Some(profile) = self.profile.clone() else { return };
		let (Ok(work_id), Ok(thread_id), Ok(turn_id), Ok(item_id)) =
			(EntityId::new(work), WireText::new(thread), WireText::new(turn), WireText::new(item))
		else {
			return;
		};
		let provider = (self.prompt_edit.work == work && self.prompt_edit.thread == thread)
			.then(|| self.prompt_edit.branch_provider.clone())
			.flatten();
		let fork_requested = self.prompt_edit.work == work
			&& self.prompt_edit.thread == thread
			&& self.prompt_edit.fork_requested;
		let side_chat_reference = (self.prompt_edit.work == work
			&& self.prompt_edit.thread == thread)
			.then(|| self.prompt_edit.side_chat_reference.clone())
			.flatten();
		let key = self.begin_prompt_review(&profile, work, thread);

		self.prompt_edit.branch_provider = provider;
		self.prompt_edit.fork_requested = fork_requested;
		self.prompt_edit.side_chat_reference = side_chat_reference;
		self.prompt_edit.branch_choice = branch_choice.or(self.prompt_edit.branch_choice);

		let (send, receive) = oneshot::channel();
		let request_key = key.clone();
		let started =
			std::thread::Builder::new().name("prompt-review-io".into()).spawn(move || {
				let result = (|| {
					let runtime = tokio::runtime::Builder::new_current_thread()
						.enable_all()
						.build()
						.map_err(|_| "Could not read this conversation. Try again.")?;

					runtime.block_on(async {
						let client = AgentClient::new(profile);
						let response = client
							.execute(
								AgentActionDto::PreparePromptEdit {
									work_id: work_id.clone(),
									thread_id: thread_id.clone(),
									turn_id: turn_id.clone(),
									item_id: item_id.clone(),
								},
								IdempotencyKey::new(&request_key)
									.map_err(|_| "Invalid review identity")?,
							)
							.await
							.map_err(|_| "Could not read this conversation. Try again.")?;

						match response {
							AgentCommandResponse::Accepted { work_id: accepted }
								if accepted == work_id => {},
							AgentCommandResponse::Rejected { error } =>
								return Err(super::command_rejection_message(&error)),
							_ => return Err("Could not read this conversation. Try again.".into()),
						}

						let (status, content) = client
							.prompt_edit(work_id, thread_id)
							.await
							.map_err(|_| "Original input could not be read")?;

						prepare_prompt_review(status, content, turn_id, item_id)
					})
				})();
				let _ = send.send(result);
			});

		if started.is_err() {
			self.prompt_edit.feedback = "Could not read this conversation. Try again.".into();

			cx.notify();

			return;
		}

		self.prompt_edit.task = Some(cx.spawn(async move |surface, cx| {
			let result =
				receive.await.unwrap_or(Err("Could not read this conversation. Try again.".into()));
			let _ = surface.update(cx, |s, cx| {
				if s.prompt_edit.key != key || !s.prompt_editor_source_current() {
					return;
				}

				s.prompt_edit.task = None;

				match result {
					Ok((draft, turns)) =>
						s.finish_prompt_review(previous.as_ref(), draft, turns, cx),
					Err(message) => s.prompt_edit.feedback = message,
				}

				cx.notify();
			});
		}));

		cx.notify();
	}

	#[cfg(any(test, feature = "visual-capture"))]
	pub(super) fn visual_side_chat_failure(
		&mut self,
		profile: ClientProfile,
		cx: &mut Context<Self>,
	) {
		self.profile = Some(profile.clone());

		self.visual_side_chat_tabs("agent", cx);
		self.begin_prompt_review(&profile, "agent", "source-agent");

		self.prompt_edit.branch_choice = Some(PromptForkBoundary::TemporarySideChat);
		self.prompt_edit.fork_requested = true;
		self.prompt_edit.feedback = "Codex unavailable. Check Diagnostics.".into();

		self.composer.update(cx, |input, cx| input.set_content("Keep this unsent input.", cx));
	}

	fn finish_prompt_review(
		&mut self,
		previous: Option<&DesktopPromptEditDraft>,
		draft: DesktopPromptEditDraft,
		turns: u32,
		cx: &mut Context<Self>,
	) {
		if let Err(message) = self.apply_prompt_review(previous, draft, cx) {
			self.prompt_edit.feedback = message.into();

			return;
		}

		if self.prompt_edit.fork_requested {
			if let (Some(draft), Some(boundary)) =
				(self.prompt_edit.draft.clone(), self.prompt_edit.branch_choice)
			{
				self.prompt_edit.confirmation = Some(draft.clone());

				self.confirm_prompt_branch(draft, boundary, cx);
			}

			return;
		}

		self.prompt_edit.feedback = match self.prompt_edit.branch_choice {
			Some(choice) if choice.is_side_chat() =>
				"Open a temporary side chat from this turn.".into(),
			Some(_) =>
				"Continue from this turn in a new chat. The original and draft stay saved.".into(),
			None => format!(
				"Removes {turns} turns, including this one. File changes remain. Confirmation required."
			),
		};
	}

	fn apply_prompt_review(
		&mut self,
		previous: Option<&DesktopPromptEditDraft>,
		draft: DesktopPromptEditDraft,
		cx: &mut Context<Self>,
	) -> Result<(), &'static str> {
		let reviewed = match previous {
			Some(previous) => self.renew_prompt_editor(previous, &draft, cx)?,
			None => draft,
		};

		self.install_prompt_editors(reviewed, cx)
	}

	fn prompt_editor_source_current(&self) -> bool {
		self.profile.is_some()
			&& self.profile == self.prompt_edit.profile
			&& self.selected.as_deref() == Some(&self.prompt_edit.work)
			&& self.snapshot.as_ref().is_some_and(|snapshot| {
				snapshot.work_items.iter().any(|work| {
					work.id == self.prompt_edit.work
						&& work.codex_thread_id.as_deref() == Some(&self.prompt_edit.thread)
				})
			})
	}

	fn install_prompt_editors(
		&mut self,
		draft: DesktopPromptEditDraft,
		cx: &mut Context<Self>,
	) -> Result<(), &'static str> {
		let mut editors = Vec::new();

		for (index, part) in draft.input.parts().iter().enumerate() {
			if part["type"].as_str() == Some("text") {
				let editor = cx.new(|cx| ComposerInput::new(0, cx));

				editor.update(cx, |editor, cx| editor.set_native_part(part.clone(), cx))?;
				editors.push((index, editor));
			}
		}

		self.bind_prompt_editors(draft, editors, cx)
	}

	fn bind_prompt_editors(
		&mut self,
		draft: DesktopPromptEditDraft,
		editors: Vec<(usize, Entity<ComposerInput>)>,
		cx: &mut Context<Self>,
	) -> Result<(), &'static str> {
		self.stage_prompt_editor(draft.clone(), cx)?;

		self.prompt_edit.task = None;
		self.prompt_edit.confirmation = None;
		self.prompt_edit.key = agent_surface::unique_command();
		self.prompt_edit.draft = Some(draft);

		self.prompt_edit.subscriptions.clear();

		for (index, editor) in &editors {
			let index = *index;
			let key = self.prompt_edit.key.clone();

			self.prompt_edit.subscriptions.push(cx.subscribe(editor, move |s, editor, _, cx| {
				if s.prompt_edit.key != key || !s.prompt_editor_source_current() {
					return;
				}

				let Some(part) = editor.read(cx).native_part().cloned() else { return };
				let Some(mut draft) = s.prompt_edit.draft.clone() else { return };
				let previous = draft.input.parts()[index].clone();

				if part == previous {
					return;
				}

				if let Err(error) = draft
					.input
					.replace_part(index, part)
					.and_then(|()| s.stage_prompt_editor(draft.clone(), cx))
				{
					s.prompt_edit.feedback = error.into();

					let _ = editor.update(cx, |editor, cx| editor.set_native_part(previous, cx));

					cx.notify();

					return;
				}

				s.prompt_edit.draft = Some(draft);
				s.prompt_edit.confirmation = None;

				cx.notify();
			}));
		}

		self.prompt_edit.editors = editors;

		Ok(())
	}

	pub(super) fn saved_prompt_edits_panel(
		&self,
		work: &str,
		cx: &mut Context<Self>,
	) -> AnyElement {
		let mut saved = gpui::div().w_full().min_w_0().flex_none().flex().flex_col().gap_2();

		for draft in self.saved_prompt_editors(work) {
			let review = draft.review_token.as_str().to_owned();
			let owner = work.to_owned();
			let title = draft
				.input
				.parts()
				.iter()
				.find_map(|part| part["text"].as_str())
				.map(|text| text.chars().take(60).collect::<String>())
				.filter(|text| !text.trim().is_empty())
				.unwrap_or_else(|| "Attachments".into());
			let id = format!("saved-prompt-{review}");

			saved = saved.child(self.workspace_action(
				id,
				if draft.pending_send.is_some() {
					format!("Pending send: {title}")
				} else {
					format!("Edit draft: {title}")
				},
				move |s, cx| {
					s.workspace.details_visible = false;

					s.reopen_prompt_editor(&owner, &review, cx);
				},
				cx,
			));

			if draft.receipt_id.is_none() && !draft.handback_pending {
				let id = format!("discard-prompt-{}", draft.review_token.as_str());

				saved = saved.child(self.workspace_action(
					id,
					"Discard edit draft".into(),
					move |s, cx| {
						match s.discard_prompt_editor(&draft, cx) {
							Ok(())
								if s.prompt_edit.draft.as_ref().is_some_and(|current| {
									current.review_token == draft.review_token
								}) =>
								s.reset_prompt_edit(),
							Ok(()) => {},
							Err(error) => s.prompt_edit.feedback = error.into(),
						}

						cx.notify();
					},
					cx,
				));
			}
		}

		saved.into_any_element()
	}

	pub(super) fn blocked_fork_review_visible(&self) -> bool {
		self.prompt_edit.branch_choice.is_some()
			&& !self.side_chat_status_visible()
			&& self.prompt_editor_source_current()
			&& self.composer_unavailable_reason().is_some()
	}

	pub(super) fn side_chat_status_visible(&self) -> bool {
		self.prompt_edit.branch_choice.is_some_and(PromptForkBoundary::is_side_chat)
			&& self.prompt_edit.fork_requested
			&& self.prompt_editor_source_current()
	}

	pub(super) fn side_chat_status(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
		self.side_chat_status_visible().then(|| {
			gpui::div()
				.debug_selector(|| "side-chat-status".into())
				.flex_none()
				.min_w_0()
				.px(gpui::px(CONVERSATION_INSET))
				.py(gpui::px(6.))
				.child(self.requested_fork_status(cx))
				.into_any_element()
		})
	}

	pub(super) fn prompt_editor_visible(&self, work: &str) -> bool {
		(self.prompt_edit.work == work && self.prompt_editor_source_current())
			|| self.saved_prompt_editors(work).iter().any(|draft| {
				draft.handback_pending
					|| draft.pending_send.is_some()
					|| draft.confirmation_key.is_some()
					|| draft.fork.is_some()
			})
	}

	pub(super) fn prompt_edit_panel(&self, work: &str, cx: &mut Context<Self>) -> AnyElement {
		if self.prompt_edit.work != work || !self.prompt_editor_source_current() {
			return self
				.workspace_action(
					"prompt-recovery-notice".into(),
					"Review unfinished edit".into(),
					|s, cx| {
						s.workspace.details_visible = true;

						cx.notify();
					},
					cx,
				)
				.into_any_element();
		}
		if self.prompt_edit.branch_choice.is_some() {
			if self.prompt_edit.fork_requested {
				return self.requested_fork_status(cx);
			}

			let mut actions = gpui::div().min_w_0().flex().flex_wrap().gap_2();

			if let Some(draft) = &self.prompt_edit.draft {
				actions = self.branch_confirmation_action(actions, draft, cx);
			}

			return gpui::div()
				.w_full()
				.min_w_0()
				.flex()
				.flex_col()
				.gap_2()
				.child(ui_feedback::status_row(
					"prompt-fork-review",
					Tone::Neutral,
					"",
					&self.prompt_edit.feedback,
					workspace_symbols::icon_sized(Symbol::Fork, 14.),
				))
				.child(actions.child(self.prompt_close_action(cx)))
				.into_any_element();
		}

		let mut panel = gpui::div()
			.w_full()
			.min_w_0()
			.flex()
			.flex_col()
			.gap_2()
			.child(self.prompt_edit.feedback.clone());

		for (_, editor) in &self.prompt_edit.editors {
			panel = panel.child(editor.clone());
		}

		if let Some(draft) = &self.prompt_edit.draft {
			panel = self.prompt_edit_actions(panel, draft, cx);
		}

		panel
			.child(self.prompt_removal_panel(cx))
			.child(gpui::div().flex().child(self.prompt_close_action(cx)))
			.into_any_element()
	}

	fn requested_fork_status(&self, cx: &mut Context<Self>) -> AnyElement {
		let busy = self.prompt_edit.task.is_some() || self.prompt_edit.list_branch_pending;
		let side_chat =
			self.prompt_edit.branch_choice.is_some_and(PromptForkBoundary::is_side_chat);
		let row = ui_feedback::status_row(
			"prompt-fork-progress",
			if busy { Tone::Neutral } else { Tone::Warning },
			"",
			if busy && side_chat {
				"Opening side chat…"
			} else if busy {
				"Forking…"
			} else {
				&self.prompt_edit.feedback
			},
			workspace_symbols::icon_sized(Symbol::Fork, 14.),
		)
		.debug_selector(|| "prompt-fork-progress".into());

		if busy {
			return row.into_any_element();
		}

		if let Some(draft) = &self.prompt_edit.draft {
			return row
				.child(self.branch_confirmation_action(gpui::div().flex().flex_none(), draft, cx))
				.when(side_chat, |row| row.child(self.prompt_close_action(cx)))
				.into_any_element();
		}

		row.child(self.workspace_button(
			"fork-retry".into(),
			"Retry".into(),
			|s, cx| {
				if s.prompt_edit.branch_choice.is_some_and(PromptForkBoundary::is_side_chat) {
					let reference = s.prompt_edit.side_chat_reference.clone();

					s.start_side_chat(reference, cx);
				} else if s.selected_provider_mismatch().is_some() {
					s.review_provider_branch(cx);
				} else {
					s.review_locked_branch(cx);
				}
			},
			cx,
		))
		.when(side_chat, |row| row.child(self.prompt_close_action(cx)))
		.into_any_element()
	}

	fn prompt_close_action(&self, cx: &mut Context<Self>) -> AnyElement {
		let label = if self.prompt_edit.draft.as_ref().is_some_and(|draft| {
			draft.receipt_id.is_some()
				|| draft.handback_pending
				|| draft.confirmation_key.is_some()
				|| draft.fork.is_some()
				|| draft.pending_send.is_some()
		}) {
			"Close"
		} else if self.side_chat_status_visible() {
			"Dismiss"
		} else if self.prompt_edit.branch_choice.is_some() {
			"Cancel"
		} else {
			"Cancel edit"
		};

		self.workspace_button(
			"prompt-review-close".into(),
			label.into(),
			|s, cx| s.close_prompt_editor(cx),
			cx,
		)
	}

	fn branch_confirmation_action(
		&self,
		panel: Div,
		draft: &DesktopPromptEditDraft,
		cx: &mut Context<Self>,
	) -> Div {
		let Some(boundary) = self.prompt_edit.branch_choice else { return panel };
		let expected = draft.clone();
		let pending = draft.fork.is_some();
		let side_chat = boundary.is_side_chat();

		panel.child(
			self.workspace_button(
				"locked-branch-confirm".into(),
				if pending {
					"Check status"
				} else if self.prompt_edit.fork_requested {
					"Retry"
				} else if side_chat {
					"Side chat"
				} else {
					"Fork"
				}
				.into(),
				move |s, cx| {
					if pending {
						s.recover_prompt_branch(expected.clone(), cx);
					} else if s.prompt_editor_source_current()
						&& s.prompt_edit.task.is_none()
						&& s.prompt_edit.branch_choice == Some(boundary)
					{
						s.prompt_edit.confirmation = Some(expected.clone());

						s.confirm_prompt_branch(expected.clone(), boundary, cx);
					}
				},
				cx,
			),
		)
	}

	fn prompt_edit_actions(
		&self,
		mut panel: Div,
		draft: &DesktopPromptEditDraft,
		cx: &mut Context<Self>,
	) -> Div {
		if draft.receipt_id.is_some() && !draft.handback_pending {
			let expected = draft.clone();
			let checking = draft.pending_send.is_some();

			panel = panel.child(self.workspace_action(
				"prompt-send".into(),
				if checking { "Check delivery" } else { "Send edited input" }.into(),
				move |s, cx| s.send_prompt_editor(expected.clone(), checking, cx),
				cx,
			));
		}
		if draft.receipt_id.is_some() && draft.handback_pending {
			let expected = draft.clone();

			panel = panel.child(self.workspace_action(
				"prompt-handback".into(),
				"Finish restoring draft".into(),
				move |s, cx| s.handback_prompt_editor(expected.clone(), cx),
				cx,
			));
		}
		if draft.receipt_id.is_none() {
			let expected = draft.clone();

			panel = panel.child(
				self.workspace_action(
					"prompt-confirm-review".into(),
					if draft.confirmation_key.is_some() {
						"Continue saved confirmation…"
					} else {
						"Choose Edit or Fork…"
					}
					.into(),
					move |s, cx| {
						if s.prompt_edit.task.is_none()
							&& s.prompt_edit.draft.as_ref() == Some(&expected)
							&& s.prompt_editor_source_current()
						{
							s.prompt_edit.confirmation = Some(expected.clone());

							cx.notify();
						}
					},
					cx,
				),
			);
		}

		panel = self.prompt_confirmation_actions(panel, cx);

		let expected = draft.clone();

		panel = panel.child(self.workspace_action(
			"prompt-preflight".into(),
			"Check edited input".into(),
			move |s, cx| s.preflight_prompt_editor(expected.clone(), cx),
			cx,
		));
		panel = panel.child(if self.prompt_editor_saved(draft) {
			"Edited draft saved locally."
		} else {
			"Could not confirm that the edited draft was saved."
		});

		let expected = draft.clone();

		panel = panel.child(self.workspace_action(
			"prompt-recover".into(),
			"Check edit status".into(),
			move |s, cx| s.recover_prompt_editor(expected.clone(), cx),
			cx,
		));

		if draft.receipt_id.is_none() && !draft.handback_pending {
			let original = draft.clone();

			panel = panel.child(self.workspace_action(
				"prompt-review-refresh".into(),
				"Recheck original history".into(),
				move |s, cx| {
					let source = (
						original.work_id.as_str(),
						original.thread_id.as_str(),
						original.before_turn_id.as_str(),
						original.item_id.as_str(),
					);

					s.request_prompt_review(
						source,
						Some(original.clone()),
						s.prompt_edit.branch_choice,
						cx,
					);
				},
				cx,
			));
		}

		for (index, _) in draft
			.input
			.parts()
			.iter()
			.enumerate()
			.filter(|(_, part)| part["type"].as_str() != Some("text"))
		{
			let expected = draft.clone();

			panel = panel.child(self.workspace_action(
				format!("prompt-remove-{index}"),
				format!("Remove {}…", removal::label(&draft.input, index)),
				move |s, cx| s.begin_prompt_removal(index, &expected, cx),
				cx,
			));
		}

		panel
	}

	fn prompt_confirmation_actions(&self, mut panel: Div, cx: &mut Context<Self>) -> Div {
		if let Some(expected) = &self.prompt_edit.confirmation {
			let original = expected.clone();
			let branch = expected.clone();
			let after = expected.clone();
			let attached = expected.clone();

			panel = panel.child("Fork keeps the original conversation and draft. Editing the original removes this turn and all later turns; file changes remain. Neither action sends a message.");

			if expected.confirmation_key.is_none() {
				panel = panel
					.child(agent_surface::muted(
						"Fork before this prompt to edit it in a new conversation.",
					))
					.child(self.workspace_button(
						"prompt-confirm-branch".into(),
						"Fork".into(),
						move |s, cx| {
							s.confirm_prompt_branch(
								branch.clone(),
								PromptForkBoundary::BeforeInput,
								cx,
							)
						},
						cx,
					))
					.child(agent_surface::muted("Fork after this turn to continue from its reply."))
					.child(self.workspace_button(
						"prompt-confirm-after".into(),
						"Fork".into(),
						move |s, cx| {
							s.confirm_prompt_branch(
								after.clone(),
								PromptForkBoundary::AfterTurn,
								cx,
							)
						},
						cx,
					))
					.child(agent_surface::muted("Open a side chat after this turn."))
					.child(self.workspace_button(
						"prompt-confirm-attached".into(),
						"Side chat".into(),
						move |s, cx| {
							s.confirm_prompt_branch(
								attached.clone(),
								PromptForkBoundary::TemporarySideChat,
								cx,
							)
						},
						cx,
					))
					.child("Closing this side chat discards it.");
			}

			panel = panel
				.child(
					self.workspace_button(
						"prompt-confirm-apply".into(),
						if expected.confirmation_key.is_some() {
							"Continue saved choice"
						} else {
							"Remove turns from original and keep draft"
						}
						.into(),
						move |s, cx| s.confirm_prompt_editor(original.clone(), cx),
						cx,
					),
				)
				.child(self.workspace_button(
					"prompt-confirm-cancel".into(),
					"Cancel".into(),
					|s, cx| {
						s.prompt_edit.confirmation = None;

						cx.notify();
					},
					cx,
				));
		}

		panel
	}
}

fn prepare_prompt_review(
	status: PromptEditStatus,
	content: Option<Vec<Value>>,
	turn_id: WireText,
	item_id: WireText,
) -> Result<(DesktopPromptEditDraft, u32), String> {
	let evidence = status.evidence.ok_or("This message cannot be edited")?;

	if status.phase != PromptEditPhase::Review
		|| evidence.before_turn_id != turn_id
		|| evidence.item_id != item_id
	{
		return Err("This message cannot be edited".into());
	}

	let input = PromptDraft::new(content.ok_or("Original input is missing")?)?;

	Ok((
		DesktopPromptEditDraft {
			work_id: status.work_id,
			thread_id: status.thread_id,
			before_turn_id: evidence.before_turn_id,
			item_id: evidence.item_id,
			original_hash: input.fingerprint()?,
			review_token: evidence.review_token,
			receipt_id: None,
			handback_pending: false,
			confirmation_key: None,
			fork: None,
			pending_send: None,
			input,
		},
		evidence.removed_turns,
	))
}

#[cfg(test)]
#[path = "agent_prompt_review_wire_tests.rs"]
mod review_tests;
#[cfg(test)]
mod tests {
	use std::{
		fs, future,
		os::unix::fs::{MetadataExt as _, PermissionsExt as _},
	};

	use gpui::AppContext as _;
	use tokio::sync::oneshot;

	use crate::shell::agent_surface::{
		drafts::tests,
		prompt_edit::{
			AgentSurface, ClientProfile, ComposerInput, DesktopPromptEditDraft, Entity, EntityId,
			IdempotencyKey, Panel, PromptDraft, WireText,
		},
	};

	pub(super) fn install_fixture_editor(
		surface: &Entity<AgentSurface>,
		profile: ClientProfile,
		cx: &mut gpui::TestAppContext,
	) -> Entity<ComposerInput> {
		surface.update(cx, |s, cx| {
			s.bind_drafts(Some(&profile), cx);

			s.profile = Some(profile.clone());

			s.visual_workspace_fixture(cx);

			let work = s.selected.clone().unwrap();

			s.snapshot
				.as_mut()
				.unwrap()
				.work_items
				.iter_mut()
				.find(|w| w.id == work)
				.unwrap()
				.codex_thread_id = Some("thread".into());

			s.composer.update(cx, |input, cx| input.set_content("Unrelated unsent input", cx));

			s.prompt_edit = Panel {
				key: "review".into(),
				profile: Some(profile),
				work: work.clone(),
				thread: "thread".into(),
				..Default::default()
			};

			s.install_prompt_editors(
				DesktopPromptEditDraft {
					work_id: EntityId::new(work).unwrap(),
					thread_id: WireText::new("thread").unwrap(),
					before_turn_id: WireText::new("turn").unwrap(),
					item_id: WireText::new("item").unwrap(),
					original_hash: original_input().fingerprint().unwrap(),
					review_token: WireText::new("b".repeat(64)).unwrap(),
					receipt_id: None,
					handback_pending: false,
					confirmation_key: None,
					fork: None,
					pending_send: None,
					input: PromptDraft::new(vec![
						serde_json::json!({"type":"text","text":"Original"}),
						serde_json::json!({"type":"image","fileId":"native-image"}),
					])
					.unwrap(),
				},
				cx,
			)
			.unwrap();

			assert_eq!(s.composer.read(cx).content(), "Unrelated unsent input");

			s.prompt_edit.editors[0].1.clone()
		})
	}

	#[gpui::test]
	fn locked_conversation_offers_only_a_source_bound_branch(cx: &mut gpui::TestAppContext) {
		let (_directory, profile, _) = tests::profiles();
		let surface = cx.new(AgentSurface::new);

		install_fixture_editor(&surface, profile.clone(), cx);

		surface.update(cx, |s, cx| {
			let work = s.selected.clone().unwrap();

			s.history = None;
			s.timeline.native.binding =
				Some(crate::shell::agent_surface::native_timeline::Binding {
					work: work.clone(),
					thread: "thread".into(),
					account: "account".into(),
				});
			s.timeline.native.entries = vec![decodex_protocol::AgentTimelineEntry {
				position: 1,
				content: decodex_protocol::AgentTimelineContent::Item {
					turn_id: "turn".into(),
					item_id: "item".into(),
					kind: "userMessage".into(),
					phase: None,
					text: "Original".into(),
					truncated: false,
					activity: None,

					attachments: vec![],
					collaboration: None,
				},
			}];

			assert!(s.locked_branch_source().is_none());

			s.snapshot.as_mut().unwrap().pending_events =
				vec![decodex_protocol::AgentPendingEventDto {
					id: 99,
					source_event_id: "external-lock".into(),
					work_item_id: work.clone(),
					event_kind: "thread_in_use_needs_attention".into(),
					created_at_micros: 1,
					delivery_claimed: false,
				}];

			assert_eq!(
				s.locked_branch_source(),
				Some((work.clone(), "thread".into(), "turn".into(), "item".into()))
			);

			s.timeline.native.binding.as_mut().unwrap().thread = "stale-thread".into();

			assert!(s.locked_branch_source().is_none());

			s.timeline.native.binding.as_mut().unwrap().thread = "thread".into();

			s.begin_prompt_review(&profile, &work, "thread");

			assert!(s.prompt_edit.branch_choice.is_some());
			assert_eq!(s.composer.read(cx).content(), "Unrelated unsent input");
		});
	}

	#[gpui::test]
	fn cancel_edit_removes_only_unsubmitted_draft(cx: &mut gpui::TestAppContext) {
		let (_directory, profile, _) = tests::profiles();
		let surface = cx.new(AgentSurface::new);

		install_fixture_editor(&surface, profile.clone(), cx);

		surface.update(cx, |s, cx| {
			let work = s.selected.clone().unwrap();

			assert_eq!(s.saved_prompt_editors(&work).len(), 1);

			s.close_prompt_editor(cx);

			assert!(s.saved_prompt_editors(&work).is_empty());
			assert!(s.prompt_edit.draft.is_none());
			assert_eq!(s.composer.read(cx).content(), "Unrelated unsent input");
		});

		install_fixture_editor(&surface, profile, cx);

		surface.update(cx, |s, cx| {
			let work = s.selected.clone().unwrap();
			let pending = s
				.prompt_edit
				.draft
				.clone()
				.unwrap()
				.begin_confirmation(IdempotencyKey::new("pending-edit").unwrap())
				.unwrap();

			s.stage_prompt_editor(pending.clone(), cx).unwrap();

			s.prompt_edit.draft = Some(pending.clone());

			s.close_prompt_editor(cx);

			assert_eq!(s.saved_prompt_editors(&work), vec![pending]);
			assert!(s.prompt_edit.draft.is_none());
		});
	}

	fn original_input() -> PromptDraft {
		PromptDraft::new(vec![
			serde_json::json!({"type":"text","text":"Original"}),
			serde_json::json!({"type":"image","fileId":"native-image"}),
		])
		.unwrap()
	}

	fn qualify_saved_prompt_revisions(
		s: &mut AgentSurface,
		saved: &DesktopPromptEditDraft,
		work: &str,
		cx: &mut gpui::Context<AgentSurface>,
	) -> DesktopPromptEditDraft {
		let mut stale = saved.clone();

		stale.input.replace_text(0, 0..0, "stale").unwrap();

		assert!(s.discard_prompt_editor(&stale, cx).is_err());
		assert_eq!(s.saved_prompt_editors(work), vec![saved.clone()]);

		s.discard_prompt_editor(saved, cx).unwrap();

		assert!(s.saved_prompt_editors(work).is_empty());

		s.stage_prompt_editor(saved.clone(), cx).unwrap();

		let mut fresh = saved.clone();

		fresh.input = original_input();
		fresh.review_token = WireText::new("c".repeat(64)).unwrap();

		let renewed = s.renew_prompt_editor(saved, &fresh, cx).unwrap();

		assert_eq!(renewed.input, saved.input);
		assert_eq!(s.saved_prompt_editors(work), vec![renewed.clone()]);

		let mut later = renewed.clone();

		later.input.replace_text(0, 0..0, "Later edit ").unwrap();
		s.stage_prompt_editor(later.clone(), cx).unwrap();

		fresh.review_token = WireText::new("d".repeat(64)).unwrap();

		assert!(s.renew_prompt_editor(&renewed, &fresh, cx).is_err());
		assert_eq!(s.saved_prompt_editors(work), vec![later.clone()]);

		let pending =
			later.begin_confirmation(IdempotencyKey::new("confirm-once").unwrap()).unwrap();

		s.stage_prompt_editor(pending.clone(), cx).unwrap();

		assert!(s.discard_prompt_editor(&pending, cx).is_err());
		assert!(s.renew_prompt_editor(&pending, &fresh, cx).is_err());
		assert_eq!(s.saved_prompt_editors(work), vec![pending]);

		later
	}

	#[gpui::test]
	fn prompt_review_keeps_the_main_composer_and_stops_after_source_invalidation(
		cx: &mut gpui::TestAppContext,
	) {
		let root = tempfile::tempdir().unwrap();
		let path = root.path().canonicalize().unwrap();

		fs::create_dir(path.join("server")).unwrap();
		fs::set_permissions(path.join("server"), std::fs::Permissions::from_mode(0o700)).unwrap();

		let uid = fs::metadata(&path).unwrap().uid();
		let config = path.join("config.toml");

		fs::write(&config, format!("version = 1\nactive_profile = \"local\"\ncache = {{}}\n[profiles.local]\nkind = \"local\"\npolicy = \"same_uid\"\nservice_owner_uid = {uid}\nexpected_server_identity = \"018f0f9e-7b6e-4a31-8f4c-1d2e3f405162\"\n")).unwrap();
		fs::set_permissions(&config, std::fs::Permissions::from_mode(0o600)).unwrap();

		let profile = ClientProfile::load(&path, None).unwrap();
		let surface = cx.new(AgentSurface::new);
		let editor = install_fixture_editor(&surface, profile, cx);

		editor.update(cx, |input, cx| {
			input.set_native_part(serde_json::json!({"type":"text","text":"Edited"}), cx).unwrap()
		});
		cx.run_until_parked();

		let mut canceled_permit = None;

		surface.update(cx, |s, cx| {
			let draft = s.prompt_edit.draft.as_ref().unwrap();

			assert_eq!(draft.input.parts()[0]["text"], "Edited");
			assert_eq!(draft.input.parts()[1]["fileId"], "native-image");
			assert!(s.submission.waiting.is_none());
			assert_eq!(s.composer.read(cx).content(), "Unrelated unsent input");

			let saved = s.prompt_edit.draft.clone().unwrap();
			let work = saved.work_id.as_str().to_owned();
			let review = saved.review_token.as_str().to_owned();

			s.reset_prompt_edit();
			s.reopen_prompt_editor(&work, &review, cx);

			assert_eq!(s.prompt_edit.draft.as_ref(), Some(&saved));
			assert_eq!(s.prompt_edit.editors[0].1.read(cx).content(), "Edited");
			assert!(s.submission.waiting.is_none());

			let retained_editor = s.prompt_edit.editors[0].1.clone();

			s.begin_prompt_removal(1, &saved, cx);

			let old_removal = s.prompt_edit.removal.as_ref().unwrap().key.clone();

			s.begin_prompt_removal(1, &saved, cx);

			let current_removal = s.prompt_edit.removal.as_ref().unwrap().key.clone();

			s.apply_prompt_removal(&old_removal, cx);

			assert_eq!(s.prompt_edit.draft.as_ref(), Some(&saved));

			s.apply_prompt_removal(&current_removal, cx);

			assert_eq!(s.prompt_edit.draft.as_ref().unwrap().input.parts().len(), 1);
			assert_eq!(s.prompt_edit.editors[0].1, retained_editor);
			assert_eq!(s.prompt_edit.editors[0].1.read(cx).content(), "Edited");
			assert!(s.submission.waiting.is_none());

			s.install_prompt_editors(saved.clone(), cx).unwrap();

			let later = qualify_saved_prompt_revisions(s, &saved, &work, cx);
			let mut restored = later;

			restored.receipt_id = Some(42);

			let sending = restored
				.begin_send(7, IdempotencyKey::new("send-once").unwrap(), Default::default())
				.unwrap();

			s.install_prompt_editors(sending.clone(), cx).unwrap();

			s.prompt_edit.prepared_send = Some((s.profile.clone().unwrap(), sending.clone()));

			let (permit, receive) = oneshot::channel::<()>();

			canceled_permit = Some(receive);
			s.prompt_edit.task = Some(cx.spawn(async move |_, _| {
				future::pending::<()>().await;

				drop(permit);
			}));

			s.reset_prompt_edit();

			assert!(
				s.saved_prompt_editors(&work)[0].pending_send.is_none(),
				"known-unsent marker is cleared on close"
			);

			s.install_prompt_editors(sending.clone(), cx).unwrap();
			s.reset_prompt_edit();

			assert_eq!(
				s.saved_prompt_editors(&work)[0].pending_send,
				sending.pending_send,
				"unknown send must not be cleared without live pre-dispatch proof"
			);

			s.mark_stale(cx);

			assert!(s.prompt_edit.draft.is_none());
			assert!(!s.prompt_editor_source_current());
		});

		editor.update(cx, |input, cx| input.set_content("Old callback", cx));
		cx.run_until_parked();

		assert!(matches!(
			canceled_permit.unwrap().try_recv(),
			Err(tokio::sync::oneshot::error::TryRecvError::Closed)
		));

		surface.update(cx, |s, _| assert!(s.prompt_edit.draft.is_none()));
	}
}
