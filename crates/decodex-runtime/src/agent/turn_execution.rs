//! Retain the requested selection, rather than substituting startup defaults on retry.
use crate::{
	agent::{AgentCoordinator, AgentError, ClientError, HistoryGuard, Value},
	agent_capabilities,
};
use decodex_core::assistant::AssistantSpeedTier;
use decodex_database::{AgentTurnExecution, AgentWorkItem};
use decodex_protocol::ServiceTier;

impl AgentCoordinator {
	pub(super) async fn select_turn_execution(
		&self,
		agent_id: &str,
		params: &mut Value,
		guard: HistoryGuard,
	) -> Result<Option<AgentTurnExecution>, AgentError> {
		let mut inherited_tier = None;

		if params.get("model").is_none()
			|| params.get("effort").is_none()
			|| params.get("serviceTierForTurn").is_none()
		{
			let thread = params["threadId"]
				.as_str()
				.ok_or_else(|| AgentError::Invalid("missing thread".into()))?;
			let Some(settings) = self.client.thread_model_settings(thread, guard.clone()).await?
			else {
				return Ok(None);
			};

			inherited_tier = settings.service_tier.clone();

			// Bind inherited fields from the native task, never startup defaults.
			// Preserve every deliberate field in a partial user selection.
			if params.get("model").is_none() {
				let Some(model) = settings.model else { return Ok(None) };

				params["model"] = serde_json::json!(model);
			}
			if params.get("effort").is_none()
				&& let Some(effort) = settings.reasoning_effort
			{
				params["effort"] = serde_json::json!(effort);
			}
		}

		let managed_tier =
			if params.get("serviceTierForTurn").is_none() && params.get("serviceTier").is_none() {
				self.store.assistant_speed_for_agent(agent_id.into()).await?
			} else {
				None
			};
		let native_tier = params["serviceTierForTurn"]
			.as_str()
			.or_else(|| params["serviceTier"].as_str())
			.or(inherited_tier.as_deref())
			.filter(|tier| !matches!(*tier, "default" | "flex"))
			.and_then(|tier| ServiceTier::new(tier).ok());

		if let Some(tier @ AssistantSpeedTier::Standard) = managed_tier {
			params["serviceTierForTurn"] = serde_json::json!(tier.service_tier());
		} else if (managed_tier.is_some() || native_tier.is_some())
			&& let Some(thread) = params["threadId"].as_str()
			&& let Some((catalog, _)) =
				agent_capabilities::read_available_catalog(&self.client, Some(thread)).await
			&& let Some(model) = catalog
				.models
				.iter()
				.find(|model| Some(model.model.as_str()) == params["model"].as_str())
		{
			if let Some(tier) = managed_tier.filter(|tier| {
				model
					.service_tiers
					.iter()
					.any(|available| available.id.as_str() == tier.service_tier())
			}) {
				params["serviceTierForTurn"] = serde_json::json!(tier.service_tier());
			} else if let Some(requested) = native_tier {
				let effective = model.effective_service_tier(&requested);

				if effective != requested {
					// Replace the removed native speed for this thread and its next turn together.
					params["serviceTier"] = serde_json::json!(effective.thread_value());
				}

				params["serviceTierForTurn"] = serde_json::json!(effective);
			}
		}

		if !guard.is_live() {
			return Err(ClientError::StaleHistory.into());
		}

		Ok(Some(AgentTurnExecution {
			model: params["model"]
				.as_str()
				.ok_or_else(|| AgentError::Invalid("invalid selected model".into()))?
				.into(),
			effort: params["effort"].as_str().map(str::to_owned),
		}))
	}

	pub(super) async fn validate_capacity_execution(
		&self,
		item: &AgentWorkItem,
		event: i64,
		execution: Option<&AgentTurnExecution>,
	) -> Result<(), AgentError> {
		let pending = self.store.pending_agent_capacity_retry(item.id.clone()).await?;
		let pending =
			pending.filter(|p| p.event_id == event).ok_or(AgentError::CapacityRetrySuperseded)?;
		let thread = item.codex_thread_id.clone().ok_or(AgentError::CapacityRetrySuperseded)?;
		let expected = self
			.store
			.agent_turn_execution(item.id.clone(), thread, pending.failed_turn_id)
			.await?;

		if expected.is_none() || execution != expected.as_ref() {
			self.store.cancel_agent_capacity_retry(item.id.clone(), event).await?;

			return Err(AgentError::CapacityRetrySuperseded);
		}

		Ok(())
	}

	pub(super) async fn cancel_changed_capacity_selection(
		&self,
		thread: &str,
		settings: &Value,
	) -> Result<(), AgentError> {
		let work = self
			.store
			.list_agent_work_items()
			.await?
			.into_iter()
			.find(|w| w.codex_thread_id.as_deref() == Some(thread));
		let Some(work) = work else { return Ok(()) };

		if !self
			.store
			.agent_thread_is_owned(
				work.id.clone(),
				thread.into(),
				self.native_generation.as_ref().map(|g| g.as_str().to_owned()),
			)
			.await?
		{
			return Ok(());
		}

		let Some(retry) = self.store.pending_agent_capacity_retry(work.id.clone()).await? else {
			return Ok(());
		};
		let saved = self
			.store
			.agent_turn_execution(work.id.clone(), thread.into(), retry.failed_turn_id)
			.await?;
		let matches = saved.is_some_and(|s| {
			settings["model"].as_str() == Some(s.model.as_str())
				&& settings.get("effort").is_some()
				&& settings["effort"].as_str() == s.effort.as_deref()
		});

		if !matches {
			self.store.cancel_agent_capacity_retry(work.id, retry.event_id).await?;
		}

		Ok(())
	}
}

#[cfg(test)]
mod tests {
	use crate::agent::{AgentCoordinator, tests};
	use decodex_core::assistant::{
		AssistantCommand, AssistantSpeedGrant, AssistantSpeedScope, AssistantSpeedTier,
	};

	#[tokio::test]
	async fn unavailable_delegated_speed_does_not_select_a_faster_catalog_default() {
		let (mut coordinator, _sent, _directory) =
			tests::fixture_with_history(serde_json::json!({"thread":{"thread":{
				"id":"thread","serviceTier":"flex"
			}},"_models":[{
				"model":"selected-model","displayName":"Selected",
				"supportedReasoningEfforts":[{"reasoningEffort":"high"}],
				"defaultReasoningEffort":"high",
				"serviceTiers":[{"id":"ultrafast"}],"defaultServiceTier":"ultrafast"
			}]}))
			.await;

		coordinator
			.store
			.create_assistant(AgentCoordinator::new_conversation_work("assistant").unwrap())
			.await
			.unwrap();
		coordinator
			.manage_assistant(
				"assistant",
				"grant",
				AssistantCommand::ConfigureSpeedDelegation {
					grant: Some(AssistantSpeedGrant {
						scope: AssistantSpeedScope::All,
						maximum: AssistantSpeedTier::Fast,
					}),
				},
				true,
			)
			.await
			.unwrap();

		let grant_revision =
			coordinator.store.assistant_state().await.unwrap().speed_policy.unwrap().grant_revision;
		let guard = coordinator.client.history_guard(0).unwrap();
		let mut params = serde_json::json!({"threadId":"thread"});

		coordinator
			.manage_assistant(
				"assistant",
				"fast",
				AssistantCommand::SetManagedSpeed {
					grant_revision: grant_revision.clone(),
					tier: AssistantSpeedTier::Fast,
				},
				false,
			)
			.await
			.unwrap();
		coordinator.select_turn_execution("assistant", &mut params, guard.clone()).await.unwrap();

		assert!(params.get("serviceTier").is_none());
		assert!(params.get("serviceTierForTurn").is_none());

		coordinator
			.manage_assistant(
				"assistant",
				"standard",
				AssistantCommand::SetManagedSpeed {
					grant_revision,
					tier: AssistantSpeedTier::Standard,
				},
				false,
			)
			.await
			.unwrap();
		coordinator.select_turn_execution("assistant", &mut params, guard).await.unwrap();

		assert!(params.get("serviceTier").is_none());
		assert_eq!(params["serviceTierForTurn"], "default");
	}

	#[tokio::test]
	async fn removed_speed_uses_the_native_default_and_supported_choices_stay_unchanged() {
		for (tiers, default, expected) in [
			(vec!["priority"], None, "default"),
			(vec!["priority"], Some("priority"), "priority"),
			(vec!["priority", "ultrafast"], Some("priority"), "ultrafast"),
		] {
			let (coordinator, _sent, _directory) =
				tests::fixture_with_history(serde_json::json!({"_models":[{
					"model":"selected-model","displayName":"Selected",
					"supportedReasoningEfforts":[{"reasoningEffort":"high"}],"defaultReasoningEffort":"high",
					"serviceTiers":tiers.iter().map(|tier| serde_json::json!({"id":tier})).collect::<Vec<_>>(),
					"defaultServiceTier":default
				}]}))
				.await;
			let mut params = serde_json::json!({"threadId":"thread","model":"selected-model","effort":"high","serviceTier":"ultrafast","serviceTierForTurn":"ultrafast"});
			let guard = coordinator.client.history_guard(0).unwrap();

			coordinator.select_turn_execution("work", &mut params, guard).await.unwrap().unwrap();

			assert_eq!(params["model"], "selected-model");
			assert_eq!(params["effort"], "high");
			assert_eq!(params["serviceTierForTurn"], expected);
			assert_eq!(
				params["serviceTier"],
				if expected == "default" {
					serde_json::Value::Null
				} else {
					serde_json::json!(expected)
				}
			);
		}
	}
}
