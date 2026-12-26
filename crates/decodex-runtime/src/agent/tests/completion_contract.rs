use crate::agent::tests::{self, AgentDisposition, AgentWorkStatus};

#[tokio::test]
async fn work_tools_distinguish_agent_conversations_from_child_goals() {
	let (mut coordinator, _sent, _directory) = tests::fixture().await;

	coordinator.start_agent("agent", "Coordinate").await.unwrap();
	coordinator.create_goal("agent", "goal", "Outcome").await.unwrap();
	coordinator.create_worker("goal", "worker", "Inspect").await.unwrap();
	coordinator.create_manager("agent", "manager", "Separate outcome").await.unwrap();

	let agent = coordinator.store.get_agent_work_item("agent".into()).await.unwrap();
	let view = coordinator.tool(&agent, "agent_list_work", &serde_json::json!({})).await.unwrap();
	let work = view["work"].as_array().unwrap();
	let kind = |id| work.iter().find(|item| item["id"] == id).unwrap()["kind"].clone();

	assert_eq!(kind("agent"), "agent");
	assert!(
		!work.iter().any(|item| item["id"] == "manager"),
		"Independent Agent history requires an explicit scoped reference"
	);
	assert_eq!(kind("goal"), "goal");
	assert_eq!(kind("worker"), "task");
}

#[tokio::test]
async fn completion_errors_preserve_evidence_and_allow_the_correct_closure() {
	let (mut coordinator, _sent, _directory) = tests::fixture().await;

	coordinator.start_agent("agent", "Coordinate").await.unwrap();
	coordinator.create_goal("agent", "goal", "Outcome").await.unwrap();
	coordinator.create_worker("goal", "worker", "Inspect").await.unwrap();

	tests::complete(&mut coordinator, "agent").await;
	tests::complete(&mut coordinator, "worker").await;

	let agent = coordinator.store.get_agent_work_item("agent".into()).await.unwrap();
	let event = coordinator
		.store
		.list_agent_events_for_turn(agent.id.clone(), agent.active_turn_id.clone().unwrap(), 100)
		.await
		.unwrap()
		.into_iter()
		.find(|event| event.work_item_id == "worker")
		.unwrap();
	let disposition = |id, ids| serde_json::json!({"id":id,"status":"resolved","eventIds":ids,"summary":"Result accepted"});
	let wrong = coordinator
		.tool(&agent, "agent_disposition", &disposition("agent", vec![event.id]))
		.await
		.unwrap_err()
		.to_string();

	assert!(wrong.contains("worker") && wrong.contains("belongs"), "{wrong}");

	let empty = coordinator
		.tool(&agent, "agent_disposition", &disposition("worker", Vec::<i64>::new()))
		.await
		.unwrap_err()
		.to_string();

	assert!(empty.contains("agent_list_work") && empty.contains(&event.id.to_string()), "{empty}");
	assert!(coordinator.store.get_agent_inbox_event(event.id).await.unwrap().disposition.is_none());

	coordinator
		.tool(&agent, "agent_disposition", &disposition("worker", vec![event.id]))
		.await
		.unwrap();

	let replay = coordinator
		.tool(&agent, "agent_disposition", &disposition("worker", vec![event.id]))
		.await
		.unwrap_err()
		.to_string();

	assert!(replay.contains("not pending") && replay.contains("agent_list_work"), "{replay}");
	assert_eq!(
		coordinator.store.get_agent_inbox_event(event.id).await.unwrap().disposition,
		Some(AgentDisposition::Resolved)
	);
	assert_eq!(
		coordinator.store.get_agent_work_item("worker".into()).await.unwrap().status,
		AgentWorkStatus::Resolved
	);
	assert_eq!(
		coordinator.store.get_agent_work_item("agent".into()).await.unwrap().status,
		AgentWorkStatus::Open
	);
}

#[tokio::test]
async fn user_input_finishes_without_resolving_the_agent_conversation() {
	let (mut coordinator, _sent, _directory) = tests::fixture().await;

	coordinator.start_agent("agent", "Discuss").await.unwrap();

	tests::complete(&mut coordinator, "agent").await;

	coordinator.enqueue_user_message("agent", "answer", "Keep the existing limit").await.unwrap();
	coordinator.wake_pending().await.unwrap();

	let agent = coordinator.store.get_agent_work_item("agent".into()).await.unwrap();
	let input = coordinator
		.store
		.list_agent_events_for_turn(agent.id.clone(), agent.active_turn_id.clone().unwrap(), 100)
		.await
		.unwrap()
		.into_iter()
		.find(|event| event.event_kind == "user_message")
		.unwrap();
	let result = coordinator.tool(&agent, "agent_disposition", &serde_json::json!({"id":"agent","eventIds":[input.id],"status":"resolved","summary":"User reply handled"})).await.unwrap_err().to_string();

	assert!(result.contains("automatically") && result.contains("finish"), "{result}");
	assert!(coordinator.store.get_agent_inbox_event(input.id).await.unwrap().disposition.is_none());

	tests::complete(&mut coordinator, "agent").await;

	assert_eq!(
		coordinator.store.get_agent_inbox_event(input.id).await.unwrap().disposition,
		Some(AgentDisposition::Resolved)
	);
	assert_eq!(
		coordinator.store.get_agent_work_item("agent".into()).await.unwrap().status,
		AgentWorkStatus::Open
	);
}
