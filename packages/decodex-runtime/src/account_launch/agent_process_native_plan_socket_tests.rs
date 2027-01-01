//! The real Assistant must receive a delivered user event and a proposal receipt
//! through the installed Codex. Only the responses provider uses a fixture.
use std::{ffi::OsStr, path::PathBuf, sync::atomic::AtomicUsize};

use serde_json::Value;

use crate::account_launch::agent_process::native_tests::cold_settings::recap_socket::{
	self, AgentActionDto, AgentClient, ConversationModel, ConversationReasoningEffort, Duration,
	EntityId, HistoryText, Ordering, PermissionMode, Scenario, SqliteStore, cold_settings, desktop,
	env, time,
};
use decodex_core::work::{PlanChoice, WorkCommand, WorkMapQuery, WorkNext, WorkScope};
use decodex_protocol::AgentExecutionOverrides;

const PROMPT: &str =
	"Propose a plan in Work for checking whether nine papers use independent sources.";

pub(in super::super) fn answer(input: &Value, serial: usize) -> Option<&'static str> {
	if !input["input"]
		.as_array()?
		.iter()
		.any(|item| item["role"] == "user" && item.to_string().contains(PROMPT))
	{
		return None;
	}

	Some(if serial <= 2 {
		"I proposed three outcomes in Work. Trace the original datasets and review sampling limits first. The report needs both checks. Review the plan before starting."
	} else {
		"The source and sampling checks are open. The final report is waiting for both inputs."
	})
}

pub(in super::super) fn reply(input: &Value, serial: usize) -> Option<Value> {
	if serial > 1 {
		return None;
	}

	answer(input, serial)?;

	if serial == 0 {
		return Some(cold_settings::tool_call(
			input,
			"work_read",
			"read-work",
			serde_json::json!({}),
		));
	}

	let event = delivered_event(&input["input"])
		.expect("work_read must provide the exact delivered request");
	let operation = serde_json::json!({"operation":"propose_plan", "plan":{"title":"Independent sources","source":format!("event:{event}"),"project_id":null,"steps":[
		{"key":"sources","title":"Trace sources","goal":"Group studies by dataset.","criteria":"Cite one dataset per group.","depends_on":[]},
		{"key":"limits","title":"Review limits","goal":"List possible sampling problems.","criteria":"Include any missing periods.","depends_on":[]},
		{"key":"report","title":"Report findings","goal":"Write an internal research note.","criteria":"Give the independent count and its limits.","depends_on":["sources","limits"]}
	]}});

	Some(cold_settings::tool_call(
		input,
		"work_manage",
		"offer-work",
		serde_json::json!({"commandId":"workflow-proposal","command":operation}),
	))
}

pub(super) async fn check(client: &AgentClient, store: &SqliteStore, requests: &AtomicUsize) {
	let id = EntityId::new("recap-root").expect("fixture identity");

	recap_socket::accepted(
		client,
		AgentActionDto::CreateAssistant { agent_id: id.clone() },
		"assistant",
	)
	.await;

	assert_eq!(requests.load(Ordering::Acquire), 0);

	if let Some(app) = env::var_os("DECODEX_TEST_DESKTOP_APP") {
		check_desktop_plan(client, &app).await;

		return delivery(client, store, &id, requests).await;
	}

	request_plan(client, &id).await;

	let map = client
		.work_map(WorkMapQuery::default())
		.await
		.expect("read local plan")
		.expect("available plan view");

	assert_eq!(requests.load(Ordering::Acquire), 3, "read, propose, reply");
	assert!(map.page.works.is_empty() && map.links.is_empty());
	assert_eq!(map.proposals.len(), 1);

	let header = &map.proposals[0];

	assert!(map.draft.is_none());

	let opened = client
		.work_map(WorkMapQuery { scope: WorkScope::Plan(header.id.clone()), after: None })
		.await
		.expect("read draft")
		.expect("available draft");
	let draft = opened.draft.as_ref().expect("exact proposal");

	assert!(header.matches(draft));
	assert_eq!(draft.owner_agent_id, id.as_str());
	assert_eq!(draft.id, "workflow-proposal");
	assert_eq!(draft.plan.steps.len(), 3);
	assert!(
		store
			.list_agent_wake_events(id.as_str().into(), 10)
			.await
			.expect("read pending wakes")
			.is_empty()
	);

	let action = AgentActionDto::ManageWork {
		agent_id: id.clone(),
		command: WorkCommand::ResolvePlan {
			proposal_id: draft.id.clone(),
			expected_project_id: draft.plan.project_id.clone(),
			choice: PlanChoice::Save,
		},
	};

	recap_socket::accepted(client, action, "save-reviewed").await;

	let pick = WorkMapQuery { scope: WorkScope::Plan(draft.id.clone()), after: None };
	let saved =
		client.work_map(pick.clone()).await.expect("read local plan").expect("available plan view");

	assert!(saved.matches_query(&pick) && saved.proposals.is_empty());
	assert_eq!(requests.load(Ordering::Acquire), 3, "save and inspect do not infer");
	assert!(
		store
			.list_agent_wake_events(id.as_str().into(), 10)
			.await
			.expect("read pending wakes")
			.is_empty()
	);

	let action = AgentActionDto::ManageWork {
		agent_id: id.clone(),
		command: WorkCommand::StartPlan {
			proposal_id: draft.id.clone(),
			expected_project_id: draft.plan.project_id.clone(),
			expected_revision: saved.start.expect("saved instructions").revision,
		},
	};

	for _ in 0..2 {
		recap_socket::accepted(client, action.clone(), "start-reviewed").await;
	}

	let map = client
		.work_map(WorkMapQuery::default())
		.await
		.expect("read local plan")
		.expect("available plan view");

	assert!(map.proposals.is_empty());
	assert_eq!(map.page.works.len(), 3);
	assert_eq!(map.links.len(), 2);
	assert!(
		map.page.works.iter().any(|c| c.title == "Report findings" && c.next == WorkNext::Waiting)
	);

	delivery(client, store, &id, requests).await;
}

fn delivered_event(item: &Value) -> Option<i64> {
	if let Some(event) = item.pointer("/decisionEvents/0/eventId").and_then(Value::as_i64) {
		return Some(event);
	}

	match item {
		Value::Object(map) => map.values().find_map(delivered_event),
		Value::Array(items) => items.iter().find_map(delivered_event),
		Value::String(s) if s.trim_start().starts_with(['{', '[']) =>
			serde_json::from_str(s).ok().as_ref().and_then(delivered_event),
		_ => None,
	}
}

async fn check_desktop_plan(client: &AgentClient, app: &OsStr) {
	// The operator drives only the normal UI. Verify the durable result
	// after the window exits, independently of what the UI displayed.
	let home =
		PathBuf::from(env::var_os("DECODEX_TEST_ACCOUNT_HOME").expect("isolated desktop home"));
	let mut ui = desktop::launch_desktop(app, &home);

	assert!(ui.wait().await.expect("close the isolated desktop").success());

	let map = client
		.work_map(WorkMapQuery::default())
		.await
		.expect("read local plan")
		.expect("available plan view");

	assert!(map.proposals.is_empty());
	assert_eq!(map.page.works.len(), 3);
	assert_eq!(map.links.len(), 2);
	assert!(map.page.works.iter().all(|row| row.plan.as_ref().is_some_and(|plan| plan.started)));
}

async fn request_plan(client: &AgentClient, id: &EntityId) {
	recap_socket::accepted(
		client,
		AgentActionDto::SendConfigured {
			root_id: id.clone(),
			text: HistoryText::new(PROMPT).expect("valid user input"),
			execution: AgentExecutionOverrides {
				model: Some(ConversationModel::new("cold-native-model").expect("fixture model")),
				reasoning_effort: Some(
					ConversationReasoningEffort::new("provider-effort").expect("fixture effort"),
				),
				permission_mode: Some(PermissionMode::ReadOnly),
				..Default::default()
			},
			attachments: Vec::new(),
			task_references: Vec::new(),
		},
		"request-proposal",
	)
	.await;
	recap_socket::settled(client).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "requires isolated HOME and the pinned Codex runtime"]
async fn installed_assistant_proposes_a_workflow_before_the_user_starts_it() {
	let interactive = env::var_os("DECODEX_TEST_DESKTOP_APP").is_some();

	time::timeout(
		Duration::from_secs(recap_socket::interaction_seconds(interactive) + 30),
		recap_socket::qualify(&recap_socket::isolated_home(), Scenario::Plans),
	)
	.await
	.expect("bounded plan check");
}

async fn delivery(
	client: &AgentClient,
	store: &SqliteStore,
	id: &EntityId,
	requests: &AtomicUsize,
) {
	time::timeout(Duration::from_secs(18), async {
		loop {
			let events = store
				.read_agent_work_events(id.as_str().into(), 200)
				.await
				.expect("read assignment events");
			let assigned =
				events.iter().filter(|e| e.event_kind == "followup_due").collect::<Vec<_>>();

			assert_eq!(assigned.len(), 3, "one assignment per outcome");

			let mut received = 0;

			for event in assigned {
				let delivered = event.delivered_turn_id.as_ref().is_some_and(|id| !id.is_empty());

				if event.payload.contains("Write an internal research note.") {
					assert!(!delivered, "report has no reviewed inputs");
				} else if delivered {
					received += 1;
				}
			}

			if received == 2 {
				break;
			}

			time::sleep(Duration::from_millis(40)).await;
		}
	})
	.await
	.expect("both independent outcomes must reach a native turn");

	recap_socket::settled(client).await;

	assert!(requests.load(Ordering::Acquire) > 3);
}
