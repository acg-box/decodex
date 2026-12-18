//! Explicit desired-state archive restoration; native Codex owns persistence.
use std::time::Duration;

use tokio::time;

use crate::agent::{AgentCoordinator, AgentDispatchState, AgentError, ClientError};
use decodex_codex::app_server_client::ThreadArchiveState;

impl AgentCoordinator {
	/// Delete through native archive and the existing durable deletion plan.
	pub async fn delete_conversation(
		&mut self,
		work: &str,
		thread: &str,
	) -> Result<(), AgentError> {
		if !self.store.agent_thread_is_deleted(work.into(), thread.into()).await?
			&& self.store.agent_thread_deletion_plan(work.into(), thread.into()).await?.is_none()
		{
			if !self.store.managed_conversation_ids(work.into()).await?.is_empty() {
				return Err(AgentError::HasManagedConversations);
			}

			self.archive_conversation(work, thread).await?;
		}

		self.delete_archived_thread(work, thread).await
	}

	/// Archive only the exact idle conversation selected by the user. Native
	/// readback confirms storage. A separate desktop process owns its sidebar cache.
	pub async fn archive_conversation(
		&mut self,
		work: &str,
		thread: &str,
	) -> Result<(), AgentError> {
		let item = self.store.get_agent_work_item(work.into()).await?;

		if item.codex_thread_id.as_deref() != Some(thread)
			|| item.active_turn_id.is_some()
			|| item.dispatch_state != AgentDispatchState::Idle
			|| !self
				.store
				.can_access_account_thread(
					work.into(),
					thread.into(),
					self.native_generation.as_ref().map(|g| g.as_str().into()),
				)
				.await?
		{
			return Err(AgentError::Rejected(
				"The conversation changed or is still running.".into(),
			));
		}

		match self.client.thread_archive_state(thread).await? {
			ThreadArchiveState::Archived => {},
			ThreadArchiveState::Active => {
				let submitted = time::timeout(
					Duration::from_secs(8),
					self.client.request("thread/archive", serde_json::json!({"threadId":thread})),
				)
				.await;

				match self.client.thread_archive_state(thread).await? {
					ThreadArchiveState::Archived => {},
					ThreadArchiveState::Active
						if let Ok(Err(error @ ClientError::Remote(_))) = submitted =>
						return Err(super::thread_mutation_error(error, thread)),
					_ => return Err(AgentError::UnknownDispatch),
				}
			},
			_ => return Err(AgentError::Rejected("The conversation is unavailable.".into())),
		}

		self.store.retire_archived_agent_threads(vec![thread.into()]).await?;
		self.loaded_threads.remove(thread);

		Ok(())
	}

	/// Delete an exact archived binding and retain receipts for uncertain native replies.
	pub async fn delete_archived_thread(
		&mut self,
		work: &str,
		thread: &str,
	) -> Result<(), AgentError> {
		if self.store.agent_thread_is_deleted(work.into(), thread.into()).await? {
			return Ok(());
		}

		let generation = self.native_generation.as_ref().map(|g| g.as_str().to_owned());

		if !self
			.store
			.can_access_account_thread(work.into(), thread.into(), generation.clone())
			.await?
		{
			return Err(AgentError::Rejected("The conversation binding changed.".into()));
		}

		let existing = self.store.agent_thread_deletion_plan(work.into(), thread.into()).await?;

		if existing.is_none()
			&& self.client.thread_archive_state(thread).await? != ThreadArchiveState::Archived
		{
			return Err(AgentError::Rejected("Only archived conversations can be deleted.".into()));
		}
		if !self.store.can_access_account_thread(work.into(), thread.into(), generation).await? {
			return Err(AgentError::Rejected("The conversation binding changed.".into()));
		}

		let targets = self.store.request_agent_thread_deletion(work.into(), thread.into()).await?;

		for target in targets {
			if self.client.archived_thread_absent(&target).await? {
				continue;
			}

			self.loaded_threads.remove(&target);

			if let Err(error) = self.client.thread_delete(&target).await
				&& !self.client.archived_thread_absent(&target).await.unwrap_or(false)
			{
				if matches!(error, ClientError::Remote(_)) {
					return Err(super::thread_mutation_error(error, &target));
				}

				return Err(AgentError::UnknownDispatch);
			}
		}

		self.store.confirm_agent_thread_deletion(thread.into()).await?;

		Ok(())
	}

	/// Restore only the selected native identity. A restored task may subsequently
	/// consume its already accepted queue through the ordinary host wake path.
	pub async fn restore_archived_thread(
		&mut self,
		work: &str,
		thread: &str,
	) -> Result<(), AgentError> {
		let reject = || {
			AgentError::Rejected(
				"The task binding or archive state changed. Refresh it before restoring.".into(),
			)
		};
		let generation = self.native_generation.as_ref().map(|g| g.as_str().to_owned());

		if !self
			.store
			.can_access_account_thread(work.into(), thread.into(), generation.clone())
			.await?
		{
			return Err(reject());
		}

		let state = self.client.thread_archive_state(thread).await.map_err(|_| reject())?;

		if !matches!(state, ThreadArchiveState::Active | ThreadArchiveState::Archived) {
			return Err(reject());
		}
		if !self
			.store
			.can_access_account_thread(work.into(), thread.into(), generation.clone())
			.await?
		{
			return Err(reject());
		}
		if state == ThreadArchiveState::Active {
			self.reconcile_restored_turn(work, thread).await;

			return Ok(());
		}

		self.store.retire_archived_agent_threads(vec![thread.into()]).await?;
		self.loaded_threads.remove(thread);

		let submitted = self.client.thread_unarchive(thread).await;
		// Even an explicit native error may mean another client restored it first.
		// Only desired-state readback can resolve an uncertain mutation.
		let observed = self.client.thread_archive_state(thread).await;

		if !self.store.can_access_account_thread(work.into(), thread.into(), generation).await? {
			return Err(AgentError::UnknownDispatch);
		}

		match observed {
			Ok(ThreadArchiveState::Active) => {
				self.reconcile_restored_turn(work, thread).await;

				Ok(())
			},
			Ok(ThreadArchiveState::Archived)
				if let Err(error @ ClientError::Remote(_)) = submitted =>
				match super::thread_mutation_error(error, thread) {
					owned @ AgentError::ThreadOwnedElsewhere { .. } => Err(owned),
					_ => Err(reject()),
				},
			_ => Err(AgentError::UnknownDispatch),
		}
	}
}

impl AgentCoordinator {
	// An archive can interrupt a turn while this client is disconnected. Recover
	// only positive terminal history; restoration itself never proves completion.
	async fn reconcile_restored_turn(&mut self, work: &str, thread: &str) {
		let _ = time::timeout(Duration::from_secs(8), async {
			let item = self.store.get_agent_work_item(work.into()).await?;
			let Some(turn) = item.active_turn_id.as_ref() else {
				return Ok::<(), AgentError>(());
			};

			if item.codex_thread_id.as_deref() != Some(thread) {
				return Ok(());
			}

			let history = self.client.thread_read_turn(thread, turn).await?;

			if history["thread"]["id"].as_str() != Some(thread) {
				return Ok(());
			}

			let Some(exact_turn) = history["thread"]["turns"]
				.as_array()
				.and_then(|turns| turns.iter().find(|entry| entry["id"].as_str() == Some(turn)))
				.cloned()
			else {
				return Ok(());
			};

			if !matches!(
				exact_turn["status"].as_str(),
				Some("completed" | "failed" | "interrupted")
			) {
				return Ok(());
			}
			if !self
				.store
				.agent_thread_is_restorable(
					work.into(),
					thread.into(),
					self.native_generation.as_ref().map(|g| g.as_str().into()),
				)
				.await?
			{
				return Ok(());
			}

			self.record_terminal(
				serde_json::json!({"threadId":thread,"turn":exact_turn}),
				Ok(history),
				false,
			)
			.await
		})
		.await;
	}
}
