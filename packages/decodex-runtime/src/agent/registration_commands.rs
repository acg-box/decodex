//! Agent-initiated actions on an existing native conversation.
use serde_json::Value;

use crate::agent::{self, AgentCoordinator, AgentError, AgentWorkItem};
use decodex_core::work::{AgentThreadCommand, ReplyVerdict};

impl AgentCoordinator {
	pub(super) async fn thread_command(
		&mut self,
		agent: &AgentWorkItem,
		args: &Value,
	) -> Result<Value, AgentError> {
		let command: AgentThreadCommand =
			serde_json::from_value(args["command"].clone()).map_err(|error| {
				AgentError::Invalid(format!("invalid conversation command: {error}"))
			})?;
		let turn = agent
			.active_turn_id
			.clone()
			.ok_or_else(|| AgentError::Invalid("Agent has no active turn".into()))?;
		let command_id = agent::exact(args, "/commandId")?;
		let queued = || {
			serde_json::json!({
				"recorded":true, "status":"queued",
				"receipt":"The result will return here after the receiving turn ends. Finish this turn without waiting, polling or sending again."
			})
		};
		let (target, mut result) = match &command {
			AgentThreadCommand::MessageThread { thread_id, expected_revision: Some(_), .. } => {
				let chat = self.assistant_chat(agent, thread_id, None).await?;

				(Some((chat.work_id, thread_id.clone())), queued())
			},
			AgentThreadCommand::MessageThread { .. } => (
				None,
				serde_json::json!({
					"recorded":true,
					"receipt":"Queued. The result is unconfirmed. Check agent_read_work. Do not invent a draft, claim completion or send again."
				}),
			),
			AgentThreadCommand::AmendReview { thread_id, cancel, .. } => {
				let chat = self
					.store
					.assistant_chats(agent.id.clone(), turn.clone(), Some(thread_id.clone()))
					.await?
					.remove(thread_id)
					.ok_or_else(|| AgentError::Invalid("No active review in this chat.".into()))?;

				self.assistant_chat(agent, thread_id, Some(&chat.work_id)).await?;

				let status = if *cancel { "review_cancelled" } else { "criteria_updated" };

				(
					Some((chat.work_id, thread_id.clone())),
					serde_json::json!({"recorded":true, "status":status, "interrupted":false}),
				)
			},
			AgentThreadCommand::ReviewReply { receipt_id, verdict, .. } => {
				let repair = *verdict == ReplyVerdict::Repair;
				let target = self.check_assessment(&agent.id, &turn, *receipt_id, repair).await?;
				let receipt = if repair {
					queued()
				} else {
					serde_json::json!({"recorded":true,"verdict":verdict})
				};

				(Some(target), receipt)
			},
		};

		self.store.apply_agent_thread_command(agent.id.clone(), turn, command_id, command).await?;

		if let Some((work, thread)) = target
			&& let Some(title) = self.chat_title(work, thread).await
		{
			result["referenceTitle"] = Value::String(title);
		}

		Ok(result)
	}
}

#[cfg(test)]
mod tests {
	use std::slice;

	use crate::agent::tests;
	use decodex_core::work::ThreadRegistration;
	use decodex_database::{EnqueueAgentEvent, SqliteStore};

	async fn deliver_work_instruction(coordinator: &mut super::AgentCoordinator) {
		let store = coordinator.store.clone();
		let mut messages = store.list_agent_wake_events("conversation-1".into(), 10).await.unwrap();

		assert_eq!(messages.len(), 1);

		let event = messages.pop().unwrap();

		assert_eq!(event.event_kind, "work_instruction");

		let payload: serde_json::Value = serde_json::from_str(&event.payload).unwrap();

		assert_eq!(payload["source"], "agent");
		assert_eq!(payload["agentId"], "actor");
		assert_eq!(
			super::super::wake_message(slice::from_ref(&event)).unwrap(),
			"Check the failing test."
		);

		let target = store.get_agent_work_item("conversation-1".into()).await.unwrap();
		let (params, external) = coordinator
			.dispatch_input(&target, "Check the failing test.", slice::from_ref(&event), false)
			.await
			.unwrap();

		assert_eq!(params["input"], serde_json::json!([]));
		assert_eq!(params["toolOutput"]["name"], "work_instruction");
		assert_eq!(params["toolOutput"]["kind"], "delegation");
		assert!(external.is_empty());
		assert_eq!(params.to_string().matches("Check the failing test.").count(), 1);

		let metadata = &params["additionalContext"]["decodex_inbox_receipts"];
		let receipts: serde_json::Value =
			serde_json::from_str(metadata["value"].as_str().unwrap()).unwrap();

		assert_eq!(metadata["kind"], "untrusted");
		assert_eq!(receipts[0]["payload"]["agentId"], "actor");
		assert_eq!(receipts[0]["payload"]["work"]["work_id"], "fix");

		store.begin_agent_dispatch_with_events(target.id.clone(), vec![event.id]).await.unwrap();
		store.acknowledge_agent_dispatch(target.id.clone(), "target-turn".into()).await.unwrap();

		let decodex_database::AgentStoreSnapshot::Complete { assignment_previews, .. } =
			store.read_agent_snapshot(100, 100).await.unwrap()
		else {
			panic!("snapshot")
		};

		assert_eq!(assignment_previews["conversation-1"], "Check the failing test.");

		store.complete_agent_turn(target.id, "target-turn".into()).await.unwrap();
	}

	#[tokio::test]
	async fn agent_can_message_only_its_adopted_thread_and_record_its_result() {
		let thread = serde_json::json!({"id":"conversation-1","ephemeral":false,"source":"cli","status":{"type":"idle"},"turns":[
			{"id":"target-turn","status":"completed","items":[{"type":"agentMessage","id":"report","text":"The test passed."},{"type":"reasoning","id":"private"}]},
			{"id":"other-turn","status":"completed","items":[{"type":"agentMessage","id":"other","text":"Independent work"}]}
		]});
		let (mut coordinator, _sent, _dir) = tests::fixture_with_history(
			serde_json::json!({"_threadCatalog":[thread],"conversation-1":{"thread":thread}}),
		)
		.await;
		let store = coordinator.store.clone();

		store
			.register_native_thread("actor".into(), "Owner".into(), ThreadRegistration::Promote {})
			.await
			.unwrap();

		let decision = store
			.enqueue_agent_event(EnqueueAgentEvent {
				work_item_id: "actor".into(),
				source_event_id: "input".into(),
				event_kind: "user_message".into(),
				payload: serde_json::json!({"text":"Please adopt conversation-1 and track the failing test as Work.","source":"user"}).to_string(),
			})
			.await
			.unwrap();

		store.begin_agent_dispatch_with_events("actor".into(), vec![decision.id]).await.unwrap();

		let agent =
			store.acknowledge_agent_dispatch("actor".into(), "actor-turn".into()).await.unwrap();
		let command = |thread: &str| serde_json::json!({"commandId":"adoption","command":{"operation":"adopt_thread","thread_id":thread,"authority_event_id":decision.id}});

		assert!(
			coordinator.work_tool(&agent, "work_manage", &command("conversation")).await.is_err()
		);
		assert!(
			coordinator.work_tool(&agent, "work_manage", &command("conversation-1")).await.is_err()
		);

		coordinator
			.register_native_thread(
				"conversation-1",
				ThreadRegistration::Assign { agent_id: agent.id.clone() },
			)
			.await
			.unwrap();

		verify_adopted_thread_access(&coordinator, &agent).await;

		let create = serde_json::json!({"commandId":"create","command":{"operation":"create","work":{"id":"fix","owner_agent_id":"actor","title":"Fix the failing test","state":"open","user_hold":false,"requirements":{"id":"r1","goal":"Fix the test","criteria":"The test passes","source":format!("event:{}",decision.id)}}}});

		coordinator.work_tool(&agent, "work_manage", &create).await.unwrap();

		let message = serde_json::json!({"commandId":"follow-up","command":{"operation":"message_thread","thread_id":"conversation-1","text":"Check the failing test.","work":{"work_id":"fix","requirements_id":"r1"}}});
		let result = |turn: &str, item: &str| serde_json::json!({"commandId":"result","command":{"operation":"record_result","result":{"id":"verified","work_id":"fix","requirements_id":"r1","agent_id":"actor","summary":"The test passed.","source":{"kind":"native_item","thread_id":"conversation-1","turn_id":turn,"item_id":item},"limits":"Single test"}}});

		assert!(
			coordinator
				.work_tool(&agent, "work_manage", &result("target-turn", "report"))
				.await
				.is_err()
		);

		for _ in 0..2 {
			coordinator.work_tool(&agent, "work_manage", &message).await.unwrap();
		}

		let pending = &coordinator.list_work(&agent).await.unwrap()["managedConversations"][0];

		assert_eq!(pending["inputQueued"], true);
		assert_eq!(pending["requestPending"], false);
		assert!(!pending.to_string().contains("Check the failing test."));

		deliver_work_instruction(&mut coordinator).await;

		let delivered = &coordinator.list_work(&agent).await.unwrap()["managedConversations"][0];

		assert_eq!(delivered["inputQueued"], false);

		reject_unrelated_turns(&store).await;

		assert!(
			coordinator
				.work_tool(&agent, "work_manage", &result("other-turn", "other"))
				.await
				.is_err()
		);
		assert!(
			coordinator
				.work_tool(&agent, "work_manage", &result("target-turn", "private"))
				.await
				.is_err()
		);

		coordinator
			.work_tool(&agent, "work_manage", &result("target-turn", "report"))
			.await
			.unwrap();

		let complete = serde_json::json!({"commandId":"complete","command":{"operation":"complete","work_id":"fix","expected_requirements":"r1","assessment":{"requirements_id":"r1","result_ids":["verified"],"summary":"The test now passes.","limits":"Single test"}}});
		let review = coordinator.work_tool(&agent, "work_manage", &complete).await.unwrap();

		assert_eq!(review["recorded"], false);
		assert_eq!(review["results"][0]["excerpt"], "The test passed.");
		assert!(review["reviewId"].is_string());

		let mut confirmed = complete;

		confirmed["reviewId"] = review["reviewId"].clone();

		let saved = coordinator.work_tool(&agent, "work_manage", &confirmed).await.unwrap();

		assert_eq!(saved["recorded"], true);
		assert_eq!(
			store.work_portfolio(Some("fix".into())).await.unwrap().works[0].state,
			decodex_core::work::WorkState::Completed
		);
	}

	async fn reject_unrelated_turns(store: &SqliteStore) {
		for (actor, work, revision) in
			[("actor", "other", "r1"), ("actor", "fix", "r2"), ("other", "fix", "r1")]
		{
			assert!(
				!store
					.managed_work_turn(
						actor.into(),
						"conversation-1".into(),
						"target-turn".into(),
						work.into(),
						revision.into()
					)
					.await
					.unwrap()
			);
		}
	}

	async fn verify_adopted_thread_access(
		coordinator: &crate::AgentCoordinator,
		agent: &decodex_database::AgentWorkItem,
	) {
		let params = coordinator.resume_observer_params("conversation-1", false).await.unwrap();

		assert!(params.get("developerInstructions").is_none());
		assert!(params["config"].get("mcp_servers.decodex").is_none());
		assert_eq!(
			coordinator.list_work(agent).await.unwrap()["managedConversations"][0]["threadId"],
			"conversation-1"
		);

		let args = serde_json::json!({"id":"conversation-1","threadId":"conversation-1"});

		assert_eq!(
			coordinator.read_work_history(agent, &args).await.unwrap()["threadId"],
			"conversation-1"
		);
	}
}
