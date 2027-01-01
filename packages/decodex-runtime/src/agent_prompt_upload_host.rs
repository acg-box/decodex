//! Durable input staging does not authorize native execution.
use serde_json::Value;
use tokio::sync::mpsc::Receiver;

use crate::{
	AgentCoordinator, agent,
	agent_host::{AgentHost, AgentHostError},
};
use decodex_codex::app_server_client::{AppServerClient, ServerEvent};
use decodex_database::AgentPromptUpload;
use decodex_protocol::{
	AgentActionDto, HistoryText, PromptDraft, PromptInputSendIdentity, PromptInputSendStatus,
	PromptInputUpload, PromptInputUploadStatus,
};

impl AgentHost {
	pub(crate) async fn prompt_send_status(
		&self,
		identity: PromptInputSendIdentity,
	) -> PromptInputSendStatus {
		let reference = serde_json::json!({"id":identity.send.input_id,"threadId":identity.thread_id,"editReceiptId":identity.edit_receipt_id,"sha256":identity.send.sha256});
		let accepted_event_id = self
			.store
			.agent_prompt_send_event(
				identity.work_id.as_str().into(),
				identity.send.command_key.as_str().into(),
				reference,
				serde_json::json!(identity.send.execution),
			)
			.await
			.ok()
			.flatten();

		PromptInputSendStatus { identity, accepted_event_id }
	}

	pub(super) async fn send_prompt_input(
		&self,
		key: &str,
		action: AgentActionDto,
		active: &mut Option<(String, AgentCoordinator, Receiver<ServerEvent>)>,
	) -> Result<String, AgentHostError> {
		let AgentActionDto::SendPromptInput {
			work_id,
			thread_id,
			input_id,
			edit_receipt_id,
			sha256,
			execution,
		} = action
		else {
			return Err("Unsupported prompt input command".into());
		};
		let input = self
			.store
			.agent_prompt_input(input_id, work_id.as_str().into(), thread_id.as_str().into())
			.await
			.map_err(|_| "Prompt input is unavailable")?
			.ok_or("Prompt input is unavailable")?;

		if input.edit_receipt_id != edit_receipt_id || input.sha256 != sha256.as_str() {
			return Err("Prompt input source changed".into());
		}

		PromptDraft::new(input.content.clone())
			.and_then(|draft| draft.validate_native_input())
			.map_err(|_| "Prompt input is invalid")?;

		let preview = HistoryText::new(edited_preview(&input.content))
			.map_err(|_| "Prompt preview is unavailable")?;
		let options = serde_json::json!({"execution":execution,"attachments":[],"taskReferences":[],
			"canonicalInput":{"id":input_id,"threadId":thread_id,"editReceiptId":edit_receipt_id,"sha256":sha256}});
		let mut params = serde_json::json!({
			"threadId":thread_id,"clientUserMessageId":key,"input":input.content,"turnTrigger":"user"
		});

		agent::apply_message_options(
			&mut params,
			&serde_json::json!({"options":options}).to_string(),
		)
		.map_err(|_| "Prompt execution settings are invalid")?;
		AppServerClient::preflight_request("turn/start", &params)
			.map_err(|_| "Prompt input is too large for the native request")?;

		self.accept_message(&work_id, &preview, key, Some(&options), active).await
	}

	pub(super) async fn handle_prompt_upload(
		&self,
		action: AgentActionDto,
	) -> Result<String, AgentHostError> {
		match action {
			AgentActionDto::UploadPromptInput { upload, offset, fragment } => {
				let source = source(&upload)?;
				let offset = i64::try_from(offset).map_err(|_| "Invalid prompt upload offset")?;

				self.store
					.append_agent_prompt_chunk(source, offset, fragment)
					.await
					.map_err(|_| "Prompt input chunk could not be saved")?;

				Ok(upload.work_id.as_str().into())
			},
			AgentActionDto::CompletePromptInputUpload { upload } => {
				self.store
					.complete_agent_prompt_upload(source(&upload)?)
					.await
					.map_err(|_| "Prompt input could not be completed")?;

				Ok(upload.work_id.as_str().into())
			},
			_ => Err("Unsupported prompt upload command".into()),
		}
	}

	pub(crate) async fn prompt_upload_status(
		&self,
		upload: PromptInputUpload,
	) -> PromptInputUploadStatus {
		let Ok(source) = source(&upload) else {
			return PromptInputUploadStatus::Unavailable { upload };
		};
		let bound = self
			.store
			.get_agent_work_item(source.work.clone())
			.await
			.is_ok_and(|work| work.codex_thread_id.as_deref() == Some(source.thread.as_str()));

		if !bound {
			return PromptInputUploadStatus::Unavailable { upload };
		}

		// Check the current receipt before reporting reusable data for this source.
		let valid = self
			.store
			.agent_prompt_edit_receipt(source.work.clone(), source.thread.clone())
			.await
			.ok()
			.flatten()
			.is_some_and(|receipt| {
				receipt.id == source.edit_receipt_id
					&& matches!(receipt.state.as_str(), "applied" | "draft_restored")
			});

		if !valid {
			return PromptInputUploadStatus::Unavailable { upload };
		}

		let received = match self.store.agent_prompt_upload_received(source.clone()).await {
			Ok(bytes) => bytes as u64,
			Err(_) => return PromptInputUploadStatus::Unavailable { upload },
		};

		match self
			.store
			.agent_prompt_input_id(
				source.work,
				source.thread,
				source.edit_receipt_id,
				source.sha256,
				source.total_bytes,
			)
			.await
		{
			Ok(Some(input_id)) => PromptInputUploadStatus::Ready { upload, input_id },
			Ok(None) => PromptInputUploadStatus::Receiving { upload, received_bytes: received },
			Err(_) => PromptInputUploadStatus::Unavailable { upload },
		}
	}
}

// The local queue can be visible until the native timeline takes over.
// Dispatch reads the canonical input, never this bounded display text.
fn edited_preview(parts: &[Value]) -> String {
	let mut chars = parts
		.iter()
		.filter_map(|part| part.get("text").and_then(Value::as_str))
		.enumerate()
		.flat_map(|(i, text)| (i > 0).then_some('\n').into_iter().chain(text.chars()));
	let mut preview: String = chars.by_ref().take(2_000).collect();

	if preview.trim().is_empty() {
		return "Edited message".into();
	}
	if chars.next().is_some() {
		preview.push('…');
	}

	preview
}

fn source(upload: &PromptInputUpload) -> Result<AgentPromptUpload, AgentHostError> {
	if !upload.is_valid() {
		return Err("Invalid prompt upload".into());
	}

	Ok(AgentPromptUpload {
		upload_id: upload.upload_id.as_str().into(),
		work: upload.work_id.as_str().into(),
		thread: upload.thread_id.as_str().into(),
		edit_receipt_id: upload.edit_receipt_id,
		sha256: upload.sha256.as_str().into(),
		total_bytes: upload.total_bytes as i64,
	})
}

#[cfg(test)]
mod tests {
	use crate::agent_host::prompt_upload;

	#[test]
	fn queued_edits_show_only_the_message_and_mark_actual_truncation() {
		let text = |value: &str| serde_json::json!({"type": "text", "text": value});
		let image = serde_json::json!({"type": "localImage", "path": "/private/image.png"});

		assert_eq!(prompt_upload::edited_preview(&[text("Sunday at 19:00")]), "Sunday at 19:00");
		assert_eq!(
			prompt_upload::edited_preview(&[text("First"), image.clone(), text("Next")]),
			"First\nNext"
		);
		assert_eq!(prompt_upload::edited_preview(&[image]), "Edited message");

		let limit = "湾".repeat(2_000);

		assert_eq!(prompt_upload::edited_preview(&[text(&limit)]), limit);
		assert_eq!(
			prompt_upload::edited_preview(&[text(&limit), text("more")]),
			format!("{limit}…")
		);
	}
}
