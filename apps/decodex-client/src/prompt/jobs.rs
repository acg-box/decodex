//! Execute only the chosen history operation and retain its exact identity until confirmed.
use std::{fs::File, path::Path};

use serde_json::Value;

use crate::{
	drafts::Writer,
	prompt::{DesktopPromptEditDraft, Message, PromptForkBoundary, ProviderChange},
};
use decodex_protocol::{
	AgentActionDto, AgentClient, AgentCommandResponse, AgentExecutionOverrides,
	AgentSnapshotResult, CommandError, EntityId, IdempotencyKey, PromptDraft, PromptEditPhase,
	PromptEditStatus, PromptForkIntent, PromptForkPhase, PromptForkResult, PromptForkStatus,
	PromptInputUpload, WireText,
};

type Result<T> = std::result::Result<T, &'static str>;

pub(super) enum Task {
	Read(Message),
	Continue(Message, Option<Box<ProviderChange>>),
	Check,
	Apply(Option<PromptForkBoundary>),
	Recover,
	Send,
	Discard,
}

pub(super) struct Worker {
	pub api: AgentClient,
	pub writer: Writer,
	pub execution: AgentExecutionOverrides,
	pub draft: Option<DesktopPromptEditDraft>,
	pub target: Option<(String, PromptForkBoundary)>,
	pub removed: Option<u32>,
}
impl Worker {
	pub async fn run(&mut self, task: Task) -> Result<&'static str> {
		match task {
			Task::Read(message) => {
				let draft = self.prepare(message).await?;

				self.save(Some(draft)).await?;

				return Ok("Edited draft saved locally.");
			},
			Task::Continue(message, change) => {
				let provider = if let Some(change) = change {
					let state = self.api.model_settings(message.work.clone()).await.ok();

					if !change.matches(state.as_ref())
						|| change.work_id != message.work
						|| change.thread_id.as_str() != message.thread.as_str()
					{
						return Err("The provider changed. Check the conversation and try again.");
					}

					Some(change.current_model_provider)
				} else {
					None
				};
				let draft = self.prepare(message).await?;

				return self.confirm(draft, Some(PromptForkBoundary::AfterTurn), provider).await;
			},
			_ => {},
		}

		let mut draft = self.draft.clone().ok_or("Reopen the message to edit it.")?;

		if draft.pending_send.is_some() {
			return if matches!(task, Task::Recover) {
				self.delivery(draft).await
			} else {
				Err("Check delivery before editing this message.")
			};
		}
		if matches!(task, Task::Recover) {
			return self.recover(draft, true).await;
		}
		if draft.handback_pending || draft.confirmation_key.is_some() {
			return Err("Check the saved operation before continuing.");
		}

		match task {
			Task::Check => {
				self.check(&mut draft).await?;
				self.save(Some(draft)).await?;

				Ok("Input and settings checked. Nothing was sent.")
			},
			Task::Discard => {
				self.save(None).await?;

				Ok("Draft removed.")
			},
			Task::Apply(choice) if draft.receipt_id.is_none() =>
				self.confirm(draft, choice, None).await,
			Task::Send if draft.receipt_id.is_some() => self.send(draft).await,
			_ => Err("The draft changed. Reopen it and check its status."),
		}
	}

	async fn save(&mut self, draft: Option<DesktopPromptEditDraft>) -> Result<()> {
		let old = self.draft.as_ref().map(|d| d.review_token.as_str().to_owned());

		self.writer.edit(old, draft.clone()).await?;

		self.draft = draft;

		Ok(())
	}

	async fn prepare(&mut self, message: Message) -> Result<DesktopPromptEditDraft> {
		let response = self
			.api
			.execute(
				AgentActionDto::PreparePromptEdit {
					work_id: message.work.clone(),
					thread_id: message.thread.clone(),
					turn_id: message.turn.clone(),
					item_id: message.item.clone(),
				},
				key()?,
			)
			.await;

		if !matches!(response,Ok(AgentCommandResponse::Accepted{work_id}) if work_id==message.work)
		{
			return Err(
				"Could not prepare this message. Wait for the conversation to finish, then try again.",
			);
		}

		let (status, parts) = self
			.api
			.prompt_edit(message.work.clone(), message.thread.clone())
			.await
			.map_err(|_| "Could not read the original input.")?;
		let (mut draft, removed) = canonical(status, parts, &message)?;

		if let Some(prior) = &self.draft {
			draft = prior.refresh_review(&draft)?;
		}

		self.removed = Some(removed);

		Ok(draft)
	}

	async fn check(&self, draft: &mut DesktopPromptEditDraft) -> Result<()> {
		draft.input = self
			.api
			.resolve_prompt_media(draft.work_id.clone(), draft.thread_id.clone(), &draft.input)
			.await
			.map_err(|_| "Could not resolve the original media files.")?;

		check_files(&draft.input)?;

		draft.input.validate_native_input()?;

		self.api
			.preflight_prompt_input(
				draft.work_id.clone(),
				draft.thread_id.clone(),
				&draft.input,
				&self.execution,
			)
			.await
			.map_err(|_| "Could not check input and settings. Nothing was sent.")
	}

	async fn confirm(
		&mut self,
		mut draft: DesktopPromptEditDraft,
		choice: Option<PromptForkBoundary>,
		model_provider: Option<WireText>,
	) -> Result<&'static str> {
		if choice.is_none() || choice == Some(PromptForkBoundary::BeforeInput) {
			self.check(&mut draft).await?;
		}

		let id = key()?;
		let mut pending = draft.begin_confirmation(id.clone())?;
		let action = if let Some(boundary) = choice {
			let target_work_id = EntityId::new(crate::request_id())
				.map_err(|_| "Could not create a branch identity.")?;

			pending.fork = Some(PromptForkIntent {
				target_work_id: target_work_id.clone(),
				boundary,
				model_provider: model_provider.clone(),
			});

			AgentActionDto::ForkPromptEdit {
				work_id: draft.work_id.clone(),
				thread_id: draft.thread_id.clone(),
				review_token: draft.review_token.clone(),
				target_work_id,
				boundary,
				model_provider,
			}
		} else {
			AgentActionDto::ConfirmPromptEdit {
				work_id: draft.work_id.clone(),
				thread_id: draft.thread_id.clone(),
				review_token: draft.review_token.clone(),
			}
		};

		self.save(Some(pending.clone())).await?;

		let reply = self.api.execute(action, id).await;

		if reply.as_ref().is_ok_and(confirmed_rejection) {
			self.restore_after_fork(draft, choice).await?;

			return Err(
				"The service rejected the request. Recheck the original history before trying again.",
			);
		}

		self.recover(pending, false).await
	}

	// Continuing from a reply does not create a second copy of its original input.
	// Preserve any edits made before the fork, including after recovery at startup.
	async fn restore_after_fork(
		&mut self,
		draft: DesktopPromptEditDraft,
		boundary: Option<PromptForkBoundary>,
	) -> Result<()> {
		let unchanged = boundary == Some(PromptForkBoundary::AfterTurn)
			&& draft.input.fingerprint()? == draft.original_hash;

		self.save((!unchanged).then_some(draft)).await
	}

	async fn recover(
		&mut self,
		draft: DesktopPromptEditDraft,
		request: bool,
	) -> Result<&'static str> {
		if draft.fork.is_some() {
			return self.branch(draft, request).await;
		}
		if request && draft.handback_pending {
			let _ = self
				.api
				.execute(
					AgentActionDto::RecoverPromptEdit {
						work_id: draft.work_id.clone(),
						thread_id: draft.thread_id.clone(),
					},
					key()?,
				)
				.await;
		}

		self.readback(draft, None).await
	}

	async fn branch(
		&mut self,
		mut draft: DesktopPromptEditDraft,
		request: bool,
	) -> Result<&'static str> {
		if request {
			let _ = self
				.api
				.execute(
					AgentActionDto::RecoverPromptFork {
						work_id: draft.work_id.clone(),
						review_token: draft.review_token.clone(),
					},
					key()?,
				)
				.await;
		}

		let Ok(PromptForkResult::Available(Some(status))) =
			self.api.prompt_fork(draft.work_id.clone(), draft.review_token.clone()).await
		else {
			return Err("The fork is unconfirmed. Check its status before creating another.");
		};

		if !matches_fork(&draft, &status) {
			return Err("The fork belongs to a different request. Your draft is unchanged.");
		}

		draft.fork = None;
		draft.confirmation_key = None;
		draft.handback_pending = false;

		match status.phase {
			PromptForkPhase::Uncertain | PromptForkPhase::Acknowledged =>
				return Err("The fork is not ready. Check its status again."),
			PromptForkPhase::Rejected => {
				self.restore_after_fork(draft, Some(status.boundary)).await?;

				return Err("Fork rejected. The original draft is still available.");
			},
			PromptForkPhase::Forked => {},
		}

		let thread =
			status.target_thread_id.ok_or("The new conversation does not yet have a thread.")?;
		let target = status.target_work_id;
		let ready=self.api.query().await.is_ok_and(|snapshot|matches!(snapshot,AgentSnapshotResult::Available(s) if
            s.work_items.iter().any(|w|w.id==target.as_str() && w.codex_thread_id.as_deref()==Some(thread.as_str()))));

		if !ready {
			return Err("Waiting for the new conversation. Check fork status again.");
		}
		if status.boundary == PromptForkBoundary::BeforeInput {
			draft.thread_id = thread;
			draft.work_id = target.clone();

			let receipt = status.edit_receipt_id.ok_or("The copied draft is not ready yet.")?;

			self.readback(draft, Some(receipt)).await?;
		} else {
			self.restore_after_fork(draft, Some(status.boundary)).await?;
		}

		self.target = Some((target.as_str().to_owned(), status.boundary));

		Ok("Conversation created. Nothing was sent.")
	}

	async fn readback(
		&mut self,
		draft: DesktopPromptEditDraft,
		expected: Option<i64>,
	) -> Result<&'static str> {
		let (status, parts) = self
			.api
			.prompt_edit(draft.work_id.clone(), draft.thread_id.clone())
			.await
			.map_err(|_| "Could not read edit status. The draft is still saved.")?;
		let original = PromptDraft::new(parts.ok_or("The original input is unavailable.")?)?;
		let recovered = draft.recover_receipt(&status, &original)?;

		if expected.is_some() && recovered.receipt_id != expected {
			return Err("The copied draft belongs to another edit.");
		}

		self.save(Some(recovered.clone())).await?;

		match status.phase {
			PromptEditPhase::Restored => return Ok("Draft ready to send."),
			PromptEditPhase::Unchanged =>
				return Ok("History is unchanged. Recheck the original before editing."),
			PromptEditPhase::Applied => {},
			_ => return Err("The history edit is unconfirmed. Check its status again."),
		}

		let _ = self
			.api
			.execute(
				AgentActionDto::AcknowledgePromptEditDraft {
					work_id: recovered.work_id.clone(),
					thread_id: recovered.thread_id.clone(),
					receipt_id: recovered.receipt_id.ok_or("The edit receipt is missing.")?,
					review_token: recovered.review_token.clone(),
				},
				key()?,
			)
			.await;
		let (status, content) = self
			.api
			.prompt_edit(recovered.work_id.clone(), recovered.thread_id.clone())
			.await
			.map_err(|_| "Check edit status to finish restoring the draft.")?;

		if status.phase != PromptEditPhase::Restored {
			return Err("Draft restoration is unconfirmed. Check edit status again.");
		}

		let restored = recovered.recover_receipt(
			&status,
			&PromptDraft::new(content.ok_or("The original input is unavailable.")?)?,
		)?;

		self.save(Some(restored)).await?;

		Ok("Draft ready to send.")
	}

	async fn send(&mut self, mut draft: DesktopPromptEditDraft) -> Result<&'static str> {
		self.check(&mut draft).await?;

		let receipt = draft.receipt_id.ok_or("The edit receipt is missing.")?;
		let hash = draft.input.fingerprint()?;
		let upload = PromptInputUpload {
			work_id: draft.work_id.clone(),
			thread_id: draft.thread_id.clone(),
			edit_receipt_id: receipt,
			upload_id: IdempotencyKey::new(format!("prompt-{receipt}-{}", hash.as_str()))
				.map_err(|_| "Could not identify the edited input.")?,
			sha256: hash,
			total_bytes: serde_json::to_vec(&draft.input)
				.map_err(|_| "Could not encode the edited input.")?
				.len() as u64,
		};
		let input_id =
			self.api.stage_prompt_input(upload, &draft.input).await.map_err(
				|_| "Upload stopped. The draft is saved and nothing was sent to the model.",
			)?;
		let pending = draft.begin_send(input_id, key()?, self.execution.clone())?;
		let identity = pending.send_identity()?;

		self.save(Some(pending.clone())).await?;

		let sent = self
			.api
			.execute(
				AgentActionDto::SendPromptInput {
					work_id: identity.work_id,
					thread_id: identity.thread_id,
					edit_receipt_id: receipt,
					input_id,
					sha256: identity.send.sha256,
					execution: identity.send.execution,
				},
				identity.send.command_key,
			)
			.await;

		match sent {
			Ok(AgentCommandResponse::Accepted { work_id }) if work_id == draft.work_id => {
				self.save(None).await?;

				Ok("Sent.")
			},
			Ok(reply) if confirmed_rejection(&reply) => {
				self.save(Some(draft)).await?;

				Err("The service rejected this input. The draft is still available.")
			},
			_ => self.delivery(pending).await,
		}
	}

	async fn delivery(&mut self, draft: DesktopPromptEditDraft) -> Result<&'static str> {
		if !self
			.api
			.prompt_input_send_status(draft.send_identity()?)
			.await
			.is_ok_and(|s| s.accepted_event_id.is_some())
		{
			return Err("Delivery is unconfirmed. Check again before sending another copy.");
		}

		self.save(None).await?;

		Ok("Sent.")
	}
}

// Once a fork, rollback or send has started, even the original input can
// be the only recoverable copy. Compare all native parts, including media.
pub(super) fn unchanged_preview(draft: &DesktopPromptEditDraft) -> bool {
	draft.receipt_id.is_none()
		&& draft.confirmation_key.is_none()
		&& draft.fork.is_none()
		&& draft.pending_send.is_none()
		&& !draft.handback_pending
		&& draft.input.fingerprint().is_ok_and(|hash| hash == draft.original_hash)
}

fn key() -> Result<IdempotencyKey> {
	IdempotencyKey::new(crate::request_id()).map_err(|_| "Could not identify this request.")
}

fn confirmed_rejection(reply: &AgentCommandResponse) -> bool {
	matches!(reply,AgentCommandResponse::Rejected{error} if !matches!(error,CommandError::AcceptanceUnknown))
}

fn canonical(
	status: PromptEditStatus,
	content: Option<Vec<Value>>,
	message: &Message,
) -> Result<(DesktopPromptEditDraft, u32)> {
	if !status.is_valid()
		|| status.phase != PromptEditPhase::Review
		|| status.thread_id != message.thread
		|| status.work_id != message.work
	{
		return Err("This message is unavailable for editing. Refresh the conversation.");
	}

	let evidence = status.evidence.ok_or("Original message unavailable.")?;

	if evidence.before_turn_id != message.turn || evidence.item_id != message.item {
		return Err("The original message changed. Refresh the conversation.");
	}

	let input = PromptDraft::new(content.ok_or("Original input is missing.")?)?;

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

fn check_files(input: &PromptDraft) -> Result<()> {
	for part in input.parts() {
		if matches!(part["type"].as_str(), Some("localImage" | "localAudio")) {
			let path = Path::new(part["path"].as_str().ok_or("A media path is missing.")?);

			if !path.is_absolute() || !path.is_file() || File::open(path).is_err() {
				return Err(
					"A media file is missing or unreadable. Check the file or remove it from this draft.",
				);
			}
		}
	}

	Ok(())
}

fn matches_fork(draft: &DesktopPromptEditDraft, status: &PromptForkStatus) -> bool {
	draft.work_id == status.work_id
		&& draft.thread_id == status.thread_id
		&& draft.review_token == status.review_token
		&& draft.fork.as_ref().is_some_and(|intent| {
			intent.boundary == status.boundary
				&& intent.target_work_id == status.target_work_id
				&& intent.model_provider == status.model_provider
		})
}

#[cfg(test)]
mod tests {
	use crate::prompt::jobs::{
		self, EntityId, Message, PromptDraft, PromptEditPhase, PromptEditStatus,
		PromptForkBoundary, PromptForkIntent, PromptForkPhase, PromptForkStatus,
	};
	use decodex_protocol::{PromptEditEvidence, WireText};

	#[test]
	fn require_exact_message_and_native_fork_identity_before_changing_editors() {
		let message = Message {
			work: EntityId::new("notes").unwrap(),
			thread: WireText::new("thread").unwrap(),
			turn: WireText::new("turn").unwrap(),
			item: WireText::new("item").unwrap(),
		};
		let parts = vec![serde_json::json!({"type":"text", "text":"Chart","text_elements":[]})];
		let fragment = serde_json::to_string(&parts).unwrap();
		let status = PromptEditStatus {
			work_id: message.work.clone(),
			thread_id: message.thread.clone(),
			phase: PromptEditPhase::Review,
			evidence: Some(PromptEditEvidence {
				review_token: WireText::new("a".repeat(64)).unwrap(),
				receipt_id: None,
				before_turn_id: message.turn.clone(),
				item_id: message.item.clone(),
				removed_turns: 2,
				offset: 0,
				content_bytes: fragment.len() as u64,
				fragment,
			}),
		};
		let other = WireText::new("other").unwrap();
		let work = EntityId::new("other").unwrap();

		for wrong in [
			Message { work: work.clone(), ..message.clone() },
			Message { turn: other.clone(), ..message.clone() },
			Message { item: other.clone(), ..message.clone() },
			Message { thread: other.clone(), ..message.clone() },
		] {
			assert!(jobs::canonical(status.clone(), Some(parts.clone()), &wrong).is_err());
		}

		let (mut draft, removed) = jobs::canonical(status, Some(parts), &message).unwrap();

		assert_eq!(removed, 2);
		assert!(jobs::unchanged_preview(&draft));

		let mut changed = draft.clone();

		changed.input = PromptDraft::new(vec![serde_json::json!({
			"type":"text","text":"Chart of tides","text_elements":[]
		})])
		.unwrap();

		assert!(!jobs::unchanged_preview(&changed));

		changed.input = draft.input.clone();

		assert!(jobs::unchanged_preview(&changed));

		changed.receipt_id = Some(9);

		assert!(!jobs::unchanged_preview(&changed));

		changed.receipt_id = None;
		changed.handback_pending = true;

		assert!(!jobs::unchanged_preview(&changed));

		let reply = PromptForkStatus {
			work_id: message.work,
			thread_id: message.thread,
			review_token: draft.review_token.clone(),
			target_work_id: EntityId::new("copy").unwrap(),
			boundary: PromptForkBoundary::AfterTurn,
			phase: PromptForkPhase::Forked,
			target_thread_id: Some(WireText::new("copy-thread").unwrap()),
			edit_receipt_id: None,
			model_provider: None,
		};

		assert!(!jobs::matches_fork(&draft, &reply));

		draft.fork = Some(PromptForkIntent {
			target_work_id: reply.target_work_id.clone(),
			boundary: reply.boundary,
			model_provider: None,
		});

		assert!(jobs::matches_fork(&draft, &reply));
		assert!(!jobs::unchanged_preview(&draft));

		for wrong in [
			PromptForkStatus { work_id: work.clone(), ..reply.clone() },
			PromptForkStatus { thread_id: other.clone(), ..reply.clone() },
			PromptForkStatus {
				review_token: WireText::new("b".repeat(64)).unwrap(),
				..reply.clone()
			},
			PromptForkStatus { target_work_id: work, ..reply.clone() },
			PromptForkStatus { boundary: PromptForkBoundary::BeforeInput, ..reply.clone() },
			PromptForkStatus { model_provider: Some(other), ..reply.clone() },
		] {
			assert!(!jobs::matches_fork(&draft, &wrong));
		}
	}
}
