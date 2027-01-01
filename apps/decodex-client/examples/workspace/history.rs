//! Disposable native history fixture. Only the example's in-memory records can change.
use std::collections::HashMap;

use crate::Workspace;
use decodex_core::BlobHash;
use decodex_protocol::{
	AgentActionDto, AgentTimelineContent, EntityId, PromptDraft, PromptEditEvidence,
	PromptEditPhase, PromptEditStatus, PromptForkBoundary, PromptForkPhase, PromptForkResult,
	PromptForkStatus, PromptInputSendStatus, PromptInputUploadStatus, QueryPayload,
	QueryResultPayload, Sha256Digest, WireText,
};

#[derive(Default)]
pub(super) struct Fixture {
	edits: HashMap<String, PromptEditStatus>,
	fork: Option<PromptForkStatus>,
	upload: String,
	ready: bool,
	accepted: Option<String>,
}
impl Fixture {
	pub(super) fn query(&self, request: QueryPayload) -> Option<QueryResultPayload> {
		Some(match request {
			QueryPayload::GetAgentPromptEdit { work_id, thread_id, review_token, offset: 0 } => {
				let status = self.edits.get(work_id.as_str())?;
				let evidence = status.evidence.as_ref()?;

				if thread_id != status.thread_id
					|| review_token.is_some_and(|v| v != evidence.review_token)
				{
					return None;
				}

				QueryResultPayload::AgentPromptEdit(status.clone())
			},
			QueryPayload::GetAgentPromptFork { work_id, review_token } => {
				let branch = self
					.fork
					.as_ref()
					.filter(|f| f.work_id == work_id && f.review_token == review_token)
					.cloned();

				QueryResultPayload::AgentPromptFork(PromptForkResult::Available(branch))
			},
			QueryPayload::GetAgentPromptInputUpload { upload } =>
				QueryResultPayload::AgentPromptInputUpload(if self.ready {
					PromptInputUploadStatus::Ready { upload, input_id: 7 }
				} else {
					PromptInputUploadStatus::Receiving {
						upload,
						received_bytes: self.upload.len() as u64,
					}
				}),
			QueryPayload::GetAgentPromptInputSend { identity } => {
				let accepted_event_id = (self.accepted.as_deref()
					== Some(identity.send.command_key.as_str()))
				.then_some(1);

				QueryResultPayload::AgentPromptInputSend(PromptInputSendStatus {
					identity,
					accepted_event_id,
				})
			},
			_ => return None,
		})
	}
}

impl Workspace {
	pub(super) fn history_action(
		&mut self,
		action: AgentActionDto,
		request: &str,
	) -> Option<EntityId> {
		match action {
			AgentActionDto::PreparePromptEdit { work_id, thread_id, turn_id, item_id } => {
				if thread_id.as_str() != format!("{}-thread", work_id.as_str()) {
					return None;
				}

				let history = self.threads.get(work_id.as_str())?;
				let index = position(history, &turn_id, &item_id)?;
				let AgentTimelineContent::Item { text, .. } = &history[index] else { return None };
				let removed_turns = history[index..]
					.iter()
					.filter(|e| {
						matches!(e, AgentTimelineContent::TurnBoundary { completed: true, .. })
					})
					.count() as u32;
				let fragment =
					serde_json::json!([{"type":"text","text":text,"text_elements":[]}]).to_string();
				let review_token =
					WireText::new(BlobHash::digest(request.as_bytes()).to_hex()).ok()?;

				self.editing.edits.insert(
					work_id.as_str().into(),
					PromptEditStatus {
						work_id: work_id.clone(),
						thread_id,
						phase: PromptEditPhase::Review,
						evidence: Some(PromptEditEvidence {
							review_token,
							receipt_id: None,
							before_turn_id: turn_id,
							item_id,
							removed_turns,
							content_bytes: fragment.len() as u64,
							offset: 0,
							fragment,
						}),
					},
				);

				Some(work_id)
			},
			AgentActionDto::ConfirmPromptEdit { work_id, thread_id, review_token } => {
				let status = self.editing.edits.get_mut(work_id.as_str())?;
				let evidence = status.evidence.as_mut()?;

				if evidence.review_token != review_token
					|| status.thread_id != thread_id
					|| status.phase != PromptEditPhase::Review
				{
					return None;
				}

				let history = self.threads.get_mut(work_id.as_str())?;

				history.truncate(position(history, &evidence.before_turn_id, &evidence.item_id)?);

				status.phase = PromptEditPhase::Applied;
				evidence.receipt_id = Some(42);

				self.touched(&work_id);

				Some(work_id)
			},
			AgentActionDto::AcknowledgePromptEditDraft {
				work_id,
				thread_id,
				receipt_id,
				review_token,
			} => {
				let status = self.editing.edits.get_mut(work_id.as_str())?;
				let evidence = status.evidence.as_ref()?;

				if evidence.review_token != review_token
					|| status.thread_id != thread_id
					|| evidence.receipt_id != Some(receipt_id)
				{
					return None;
				}

				status.phase = PromptEditPhase::Restored;

				Some(work_id)
			},
			AgentActionDto::RecoverPromptFork { work_id, .. }
			| AgentActionDto::RecoverPromptEdit { work_id, .. } => Some(work_id),
			other => self.branch_or_send(other, request),
		}
	}

	fn touched(&mut self, target: &EntityId) {
		if let Some(work) = self.snapshot.work_items.iter_mut().find(|w| w.id == target.as_str()) {
			work.updated_at_micros = crate::now();
		}
	}

	fn branch_or_send(&mut self, action: AgentActionDto, request: &str) -> Option<EntityId> {
		match action {
			AgentActionDto::ForkPromptEdit {
				work_id,
				thread_id,
				review_token,
				target_work_id,
				boundary,
				model_provider,
			} => {
				let mut status = self.editing.edits.get(work_id.as_str())?.clone();
				let evidence = status.evidence.as_mut()?;

				if status.thread_id != thread_id
					|| review_token != evidence.review_token
					|| self.threads.contains_key(target_work_id.as_str())
				{
					return None;
				}

				let items = self.threads.get(work_id.as_str())?;
				let index = position(items, &evidence.before_turn_id, &evidence.item_id)?;
				let before = boundary == PromptForkBoundary::BeforeInput;
				let end = if before {
					index
				} else {
					index
						+ 1
						+ items[index..].iter().position(|e| {
							matches!(e, AgentTimelineContent::TurnBoundary { completed: true, .. })
						})?
				};
				let id = target_work_id.as_str();

				self.threads.insert(id.into(), items[..end].to_vec());

				let target = WireText::new(format!("{id}-thread")).ok()?;

				self.snapshot.work_items.push(crate::chat(
					id,
					if boundary.is_side_chat() { "Chart side chat" } else { "Copied field notes" },
					crate::now(),
					false,
				));

				if boundary.is_side_chat() {
					self.snapshot.side_chat_sources.insert(id.into(), work_id.as_str().into());
				}
				if before {
					status.thread_id = target.clone();
					status.work_id = target_work_id.clone();
					evidence.receipt_id = Some(42);
					status.phase = PromptEditPhase::Applied;

					self.editing.edits.insert(id.into(), status);
				}

				self.editing.fork = Some(PromptForkStatus {
					work_id,
					thread_id,
					review_token,
					target_work_id: target_work_id.clone(),
					target_thread_id: Some(target),
					boundary,
					model_provider,
					phase: PromptForkPhase::Forked,
					edit_receipt_id: before.then_some(42),
				});

				Some(target_work_id)
			},
			AgentActionDto::UploadPromptInput { upload, offset, fragment }
				if offset == self.editing.upload.len() as u64 =>
			{
				self.editing.upload.push_str(&fragment);

				Some(upload.work_id)
			},
			AgentActionDto::CompletePromptInputUpload { upload }
				if upload.total_bytes == self.editing.upload.len() as u64 =>
			{
				self.editing.ready = true;

				Some(upload.work_id)
			},
			AgentActionDto::SendPromptInput {
				work_id,
				thread_id,
				input_id: 7,
				edit_receipt_id: 42,
				sha256,
				..
			} if self.editing.ready => self.send_uploaded_prompt(work_id, thread_id, sha256, request),
			_ => None,
		}
	}

	fn send_uploaded_prompt(
		&mut self,
		work_id: EntityId,
		thread_id: WireText,
		sha256: Sha256Digest,
		request: &str,
	) -> Option<EntityId> {
		let draft: PromptDraft = serde_json::from_str(&self.editing.upload).ok()?;
		let status = self.editing.edits.get(work_id.as_str())?;

		if status.phase != PromptEditPhase::Restored
			|| thread_id != status.thread_id
			|| draft.fingerprint().ok()? != sha256
		{
			return None;
		}

		let text = draft.parts().first()?.get("text")?.as_str()?;

		self.threads.get_mut(work_id.as_str())?.extend(crate::exchange(
			request,
			text,
			"The revised input reached the example. The original draft was kept separately.",
		));

		self.editing.accepted = Some(request.into());

		self.editing.upload.clear();

		self.editing.ready = false;

		self.touched(&work_id);

		Some(work_id)
	}
}

fn position(items: &[AgentTimelineContent], turn: &WireText, id: &WireText) -> Option<usize> {
	items.iter().position(|entry|matches!(entry,AgentTimelineContent::Item{turn_id,item_id,kind,..} if turn_id==turn.as_str() && item_id==id.as_str() && kind=="userMessage"))
}
