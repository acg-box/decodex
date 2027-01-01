use std::{
	iter, slice,
	sync::{Arc, Mutex},
};

use tokio::{
	sync::mpsc::{self, UnboundedReceiver},
	task::JoinHandle,
};

use crate::{
	agent::{
		AgentConfig,
		tests::{self, AgentCoordinator, AppServerClient, Value},
	},
	agent_model_settings::tests::OwnedReviewer,
};
use decodex_database::{AgentDispatchState, AgentForkBoundary, EnqueueAgentEvent};

type NativeHistory = Arc<Mutex<Vec<Value>>>;
fn history() -> NativeHistory {
	Arc::new(Mutex::new(["prefix","selected","suffix"].iter().map(|id| serde_json::json!({"id":id,"status":"completed","items":[{"type":"userMessage","id":format!("{id}-input"),"content":[{"type":"text","text":format!("Input {id}"),"text_elements":[]},{"type":"mention","name":"Sample","path":"plugin://sample@test"}]}]})).collect()))
}
fn transport(
	mode: &'static str,
	history: NativeHistory,
) -> (AppServerClient, UnboundedReceiver<Value>, JoinHandle<()>) {
	let (incoming, frames) = mpsc::channel(16);
	let (outgoing, mut writes) = mpsc::channel::<Value>(16);
	let (client, _events) = AppServerClient::from_framed(1, frames, outgoing).unwrap();
	let (log, reads) = mpsc::unbounded_channel();
	let server = tokio::spawn(async move {
		let mut selected_reads = 0;
		let mut fork: Option<Vec<Value>> = None;

		while let Some(request) = writes.recv().await {
			log.send(request.clone()).unwrap();

			let is_fork = request["params"]["threadId"] == "branch-thread";

			assert!(
				is_fork
					|| request["params"]["threadId"] == "opaque thread/1"
					|| request["method"] == "thread/list"
					|| request["method"] == "config/read"
			);

			if is_fork && mode == "fork-read-failure" {
				return;
			}

			let visible = if is_fork {
				fork.clone().unwrap_or_else(|| {
					history.lock().unwrap()[..if mode == "fork-recovery-after" { 0 } else { 1 }]
						.to_vec()
				})
			} else {
				history.lock().unwrap().clone()
			};
			let method = request["method"].as_str().unwrap();

			if method == "thread/revert" {
				assert_eq!(
					request["params"],
					serde_json::json!({"threadId":"opaque thread/1","beforeTurnId":"selected"})
				);

				if mode != "validation" {
					history.lock().unwrap().truncate(1);
				}
				if mode == "lost-reply" {
					return;
				}
				if mode == "validation" || mode == "internal-after-commit" {
					incoming.send(Ok(serde_json::json!({"id":request["id"],"error":{"code":if mode=="validation" {-32_602} else {-32_603},"message":"fixture"}}))).await.unwrap();

					continue;
				}
			}
			if method == "thread/resume" && mode.starts_with("provider-") {
				incoming.send(Ok(serde_json::json!({"id":request["id"],"error":{"code":-32_600,"message":"provider mismatch","data":{"type":"modelProviderMismatch","modelProvider":"fixture-provider","currentModelProvider":"current-provider"}}}))).await.unwrap();

				continue;
			}

			let result = match method {
				"thread/resume" if mode == "cold-source" => {
					tests::assert_agent_resume(&request["params"], "opaque thread/1", true);

					serde_json::json!({"thread":{"id":"opaque thread/1"},"cwd":"/fixture","model":"fixture-model","modelProvider":"fixture-provider","reasoningEffort":"low","approvalPolicy":"on-request","approvalsReviewer":"user","sandbox":{"type":"readOnly"},"activePermissionProfile":{"id":":read-only"}})
				},
				"config/read" =>
					serde_json::json!({"config":{"model_provider":if mode == "provider-changed" {"other-provider"} else {"current-provider"}}}),
				"thread/fork" => {
					fork = Some(fork_prefix(&request, &visible));

					if mode == "fork-lost-reply" {
						return;
					}

					serde_json::json!({"thread":{"id":"branch-thread","forkedFromId":"opaque thread/1","historyMode":"paginated","turns":[]}})
				},
				"thread/read" if is_fork =>
					serde_json::json!({"thread":{"id":"branch-thread","forkedFromId":"opaque thread/1","cwd":"/fixture","modelProvider":if mode.starts_with("provider-") {"current-provider"} else {"fixture-provider"},"historyMode":"paginated","turns":[]}}),
				"thread/list" => {
					assert_eq!(request["params"]["attachedToThreadId"], "opaque thread/1");

					serde_json::json!({"data":if request["params"]["archived"]==true {serde_json::json!([])} else {serde_json::json!([{"id":"branch-thread"}])},"nextCursor":null})
				},
				"thread/read" | "thread/revert" =>
					serde_json::json!({"thread":{"id":"opaque thread/1","cwd":"/fixture","historyMode":"paginated","turns":[],"model":"fixture-model","reasoningEffort":null,"modelProvider":"fixture-provider"}}),
				"thread/turns/list" => {
					let mut turns = visible.clone();

					turns.reverse();
					turns.truncate(request["params"]["limit"].as_u64().unwrap() as usize);

					if request["params"]["itemsView"] != "full" {
						for t in &mut turns {
							t["items"] = serde_json::json!([]);
						}
					}

					serde_json::json!({"data":turns,"nextCursor":null})
				},
				"thread/items/list" =>
					fixture_turn_items(&request, &visible, mode, &mut selected_reads),
				other => panic!("unexpected native effect: {other}"),
			};

			if incoming
				.send(Ok(serde_json::json!({"id":request["id"],"result":result})))
				.await
				.is_err()
			{
				break;
			}
		}
	});

	(client, reads, server)
}

fn fixture_turn_items(
	request: &Value,
	visible: &[Value],
	mode: &str,
	selected_reads: &mut usize,
) -> Value {
	let turn = request["params"]["turnId"].as_str().expect("turn ID");
	let mut items = visible.iter().find(|t| t["id"] == turn).expect("requested turn")["items"]
		.as_array()
		.expect("turn items")
		.clone();

	if turn == "selected" {
		*selected_reads += 1;

		if mode == "changed-content" && *selected_reads > 1 {
			items[0]["content"][0]["text"] = serde_json::json!("Different persisted input");
		}
	}

	serde_json::json!({"data":items.into_iter().map(|item|serde_json::json!({"turnId":turn,"item":item})).collect::<Vec<_>>(),"nextCursor":null})
}

fn fork_prefix(request: &Value, visible: &[Value]) -> Vec<Value> {
	if request["params"]["attachToSource"] == true {
		assert!(request["params"].get("deferGoalContinuation").is_none());
	} else {
		assert_eq!(request["params"]["deferGoalContinuation"], true);
	}

	assert_eq!(request["params"]["excludeTurns"], true);

	let after = request["params"].get("lastTurnId").is_some();
	let selected =
		request["params"][if after { "lastTurnId" } else { "beforeTurnId" }].as_str().unwrap();
	let end = visible.iter().position(|t| t["id"] == selected).unwrap() + usize::from(after);

	if request["params"]["attachToSource"] == true { Vec::new() } else { visible[..end].to_vec() }
}

#[tokio::test]
async fn prompt_review_reconnects_a_saved_independent_source_without_sending_input() {
	for parent in [None, Some("root")] {
		review_saved_source(parent, false).await;
	}
}

#[tokio::test]
async fn side_chat_of_a_hosted_manager_preserves_the_source_and_recovers_without_another_fork() {
	review_saved_source(Some("root"), true).await;
}

async fn review_saved_source(parent: Option<&str>, create_side_chat: bool) {
	let directory = tempfile::tempdir().unwrap();
	let (client, mut reads, server) = transport("cold-source", history());
	let owner = OwnedReviewer::new(directory.path(), &client, "host-thread", "host-turn").await;
	let host = owner.store.get_agent_work_item("root".into()).await.unwrap();
	let mut saved = host.clone();

	saved.id = "saved".into();
	saved.parent_goal_id = parent.map(str::to_owned);
	saved.codex_thread_id = None;
	saved.active_turn_id = None;
	saved.dispatch_state = AgentDispatchState::Idle;

	owner.store.create_agent_manager(saved).await.unwrap();
	owner.store.bind_agent_thread("saved".into(), "opaque thread/1".into()).await.unwrap();

	let generation = Some(owner.key.generation.as_str().to_owned());

	assert!(
		!owner
			.store
			.agent_thread_is_owned("saved".into(), "opaque thread/1".into(), generation.clone())
			.await
			.unwrap()
	);

	let mut agent = AgentCoordinator::new(
		owner.store.clone(),
		client,
		AgentConfig::new("creation-default".into(), "high".into(), "/different-default".into()),
	)
	.unwrap();

	agent.bind_native_generation(owner.key.generation.clone());

	let source = owner.store.get_agent_work_item("saved".into()).await.unwrap();

	for review in ["cold-review", "connected-review"] {
		assert!(
			agent
				.prepare_prompt_edit(
					"saved",
					"opaque thread/1",
					"selected",
					"selected-input",
					review
				)
				.await
				.unwrap()
				.is_some(),
			"a saved independent source must reconnect for review"
		);
	}

	assert!(
		agent
			.prepare_prompt_edit(
				"saved",
				"different-thread",
				"selected",
				"selected-input",
				"foreign-review"
			)
			.await
			.unwrap()
			.is_none()
	);
	assert_eq!(
		owner
			.store
			.agent_thread_is_owned("saved".into(), "opaque thread/1".into(), generation.clone())
			.await
			.unwrap(),
		parent.is_none(),
		"an explicit review must not grant tools authority over another manager"
	);
	assert!(
		owner
			.store
			.agent_thread_is_restorable("saved".into(), "opaque thread/1".into(), generation)
			.await
			.unwrap()
	);

	if create_side_chat {
		assert_saved_side_chat_recovery(&mut agent).await;
	}

	assert_eq!(owner.store.get_agent_work_item("saved".into()).await.unwrap(), source);
	assert_eq!(owner.store.get_agent_work_item("root".into()).await.unwrap(), host);
	assert!(owner.store.list_pending_agent_events(100).await.unwrap().is_empty());

	let requests = iter::from_fn(|| reads.try_recv().ok()).collect::<Vec<_>>();

	assert_eq!(
		requests.iter().filter(|r| r["method"] == "thread/resume").count(),
		usize::from(parent.is_none())
	);
	assert_eq!(
		requests.iter().filter(|r| r["method"] == "thread/fork").count(),
		usize::from(create_side_chat)
	);
	assert!(requests.iter().all(|r| r["params"].get("developerInstructions").is_none()));
	assert!(requests.iter().all(|r| {
		[
			"thread/read",
			"thread/resume",
			"thread/turns/list",
			"thread/items/list",
			"thread/fork",
			"thread/list",
			"config/read",
		]
		.contains(&r["method"].as_str().unwrap())
	}));

	server.abort();

	let _ = server.await;
}

async fn assert_saved_side_chat_recovery(agent: &mut AgentCoordinator) {
	let review = agent
		.prepare_prompt_edit(
			"saved",
			"opaque thread/1",
			"selected",
			"selected-input",
			"side-chat-review",
		)
		.await
		.unwrap()
		.unwrap();
	let token = review.evidence().review_token.clone();
	let receipt = agent
		.fork_prompt_edit(review, "side-chat".into(), AgentForkBoundary::AttachedAfterTurn)
		.await
		.unwrap();

	assert_eq!(receipt.state, "forked");
	assert_eq!(agent.recover_prompt_fork("saved", &token).await.unwrap(), Some(receipt));
}

#[tokio::test]
async fn prompt_edit_submits_once_and_recovers_lost_or_postcommit_replies_without_replay() {
	for mode in ["success", "lost-reply", "internal-after-commit", "validation"] {
		let (mut agent, _old_reads, _directory) = tests::fixture().await;

		agent.start_agent("agent", "Start").await.unwrap();

		tests::complete(&mut agent, "agent").await;

		let native = history();
		let (client, mut reads, server) = transport(mode, native.clone());

		agent.client = client;

		let review = agent
			.prepare_prompt_edit("agent", "opaque thread/1", "selected", "selected-input", "review")
			.await
			.unwrap()
			.unwrap();
		let content = review.evidence().content.clone();

		assert_eq!(review.evidence().turn_ids, vec!["prefix", "selected", "suffix"]);

		let receipt = agent.confirm_prompt_edit(review).await.unwrap();
		let requests = iter::from_fn(|| reads.try_recv().ok()).collect::<Vec<_>>();

		assert_eq!(requests.iter().filter(|r| r["method"] == "thread/revert").count(), 1);
		assert_eq!(receipt.attempt.content, content);

		if mode == "validation" {
			assert_eq!(receipt.state, "not_submitted");
			assert_eq!(native.lock().unwrap().len(), 3);
		} else {
			assert!(agent.store.begin_agent_dispatch("agent".into()).await.is_err());
			assert_eq!(receipt.state, if mode == "lost-reply" { "reserved" } else { "applied" });

			let store = agent.store.clone();
			let config = agent.config.clone();

			drop(agent);

			let (fresh, mut recovery_reads, recovery_server) = transport("success", native.clone());
			let mut recovered = AgentCoordinator::new(store, fresh, config).unwrap();
			let receipt =
				recovered.recover_prompt_edit("agent", "opaque thread/1").await.unwrap().unwrap();

			assert_eq!(receipt.state, "applied");
			assert_eq!(receipt.attempt.content, content);
			assert!(
				recovered.store.begin_agent_dispatch("agent".into()).await.is_err(),
				"draft acknowledgement remains required"
			);
			assert!(
				iter::from_fn(|| recovery_reads.try_recv().ok())
					.all(|r| r["method"] != "thread/revert")
			);

			recovery_server.abort();

			let _ = recovery_server.await;
		}

		server.abort();

		let _ = server.await;
	}
}

#[tokio::test]
async fn prompt_edit_revalidates_content_before_reservation_or_native_mutation() {
	let (mut agent, _old_reads, _directory) = tests::fixture().await;

	agent.start_agent("agent", "Start").await.unwrap();

	tests::complete(&mut agent, "agent").await;

	let native = history();
	let (client, mut reads, server) = transport("changed-content", native);

	agent.client = client;

	let review = agent
		.prepare_prompt_edit("agent", "opaque thread/1", "selected", "selected-input", "review")
		.await
		.unwrap()
		.unwrap();

	assert!(agent.confirm_prompt_edit(review).await.is_err());
	assert!(
		agent
			.store
			.agent_prompt_edit_receipt("agent".into(), "opaque thread/1".into())
			.await
			.unwrap()
			.is_none()
	);
	assert!(iter::from_fn(|| reads.try_recv().ok()).all(|r| r["method"] != "thread/revert"));

	server.abort();

	let _ = server.await;
}

async fn assert_prompt_send_identity(
	agent: &AgentCoordinator,
	queued_id: i64,
	reference: Value,
	execution: Value,
) {
	assert_eq!(
		agent
			.store
			.agent_prompt_send_event(
				"agent".into(),
				"canonical-send".into(),
				reference.clone(),
				execution.clone()
			)
			.await
			.unwrap(),
		Some(queued_id)
	);
	assert_eq!(
		agent
			.store
			.agent_prompt_send_event(
				"agent".into(),
				"unknown-send".into(),
				reference.clone(),
				execution.clone()
			)
			.await
			.unwrap(),
		None
	);
	assert_eq!(
		agent
			.store
			.agent_prompt_send_event(
				"agent".into(),
				"canonical-send".into(),
				reference.clone(),
				serde_json::json!({"reasoning_effort":"low"})
			)
			.await
			.unwrap(),
		None
	);

	let mut crossed = reference;

	crossed["threadId"] = serde_json::json!("different-thread");

	assert_eq!(
		agent
			.store
			.agent_prompt_send_event("agent".into(), "canonical-send".into(), crossed, execution)
			.await
			.unwrap(),
		None
	);
}

#[tokio::test]
async fn canonical_input_queue_preserves_parts_and_settings_without_sending_the_preview() {
	let (mut agent, _old_reads, _directory) = tests::fixture().await;

	agent.start_agent("agent", "Start").await.unwrap();

	tests::complete(&mut agent, "agent").await;

	let (client, _reads, server) = transport("success", history());

	agent.client = client;

	let review = agent
		.prepare_prompt_edit(
			"agent",
			"opaque thread/1",
			"selected",
			"selected-input",
			"canonical-review",
		)
		.await
		.unwrap()
		.unwrap();
	let receipt = agent.confirm_prompt_edit(review).await.unwrap();
	let content = vec![
		serde_json::json!({"type":"text","text":"Use $skill","text_elements":[{"byteRange":{"start":4,"end":10},"placeholder":"skill"}]}),
		serde_json::json!({"type":"image","url":format!("data:image/png;base64,{}", "A".repeat(100_000)),"detail":"original"}),
		serde_json::json!({"type":"skill","name":"skill","path":"/fixture/SKILL.md"}),
	];
	let saved = agent
		.store
		.retain_agent_prompt_input(
			"agent".into(),
			"opaque thread/1".into(),
			receipt.id,
			content.clone(),
		)
		.await
		.unwrap();
	let event = EnqueueAgentEvent {
		source_event_id: serde_json::json!(["user_message", "agent", "canonical-send"]).to_string(), work_item_id: "agent".into(), event_kind: "user_message".into(),
		payload: serde_json::json!({"text":"BOUNDED PREVIEW ONLY","source":"user","options":{
			"canonicalInput":{"id":saved.id,"threadId":saved.thread,"editReceiptId":receipt.id,"sha256":saved.sha256},
			"execution":{"reasoning_effort":"high"},"attachments":[],"taskReferences":[]
		}}).to_string(),
	};

	assert!(
		agent.store.enqueue_agent_event(event.clone()).await.is_err(),
		"handback must be acknowledged"
	);
	assert!(agent.store.release_agent_prompt_edit_draft(receipt.id, None).await.unwrap());

	let queued = agent.store.enqueue_agent_event(event.clone()).await.unwrap();

	assert!(queued.payload.len() < 2_048);

	let payload: Value = serde_json::from_str(&queued.payload).unwrap();
	let reference = payload["options"]["canonicalInput"].clone();
	let execution = payload["options"]["execution"].clone();

	assert_prompt_send_identity(&agent, queued.id, reference, execution).await;

	assert_eq!(agent.store.enqueue_agent_event(event.clone()).await.unwrap().id, queued.id);

	let item = agent.store.get_agent_work_item("agent".into()).await.unwrap();
	let (params, _) = agent
		.dispatch_input(&item, "BOUNDED PREVIEW ONLY", slice::from_ref(&queued), false)
		.await
		.unwrap();

	assert_eq!(params["input"], serde_json::json!(content));
	assert_eq!(params["effort"], "high");
	assert_eq!(params["turnTrigger"], "user");

	let mut crossed = item.clone();

	crossed.codex_thread_id = Some("replacement-thread".into());

	assert!(
		agent.dispatch_input(&crossed, "preview", slice::from_ref(&queued), false).await.is_err()
	);

	let mut foreign = event;

	foreign.source_event_id = "foreign".into();

	let mut payload: Value = serde_json::from_str(&foreign.payload).unwrap();

	payload["options"]["canonicalInput"]["sha256"] = serde_json::json!("0".repeat(64));
	foreign.payload = payload.to_string();

	assert!(agent.store.enqueue_agent_event(foreign).await.is_err());

	server.abort();

	let _ = server.await;
}

#[tokio::test]
async fn prompt_fork_preserves_source_and_recovers_acknowledged_identity_without_replay() {
	for (mode, boundary) in [
		("fork-success", AgentForkBoundary::BeforeInput),
		("fork-success", AgentForkBoundary::AfterTurn),
		("fork-success", AgentForkBoundary::AttachedAfterTurn),
		("fork-read-failure", AgentForkBoundary::AttachedAfterTurn),
		("fork-lost-reply", AgentForkBoundary::AttachedAfterTurn),
		("fork-read-failure", AgentForkBoundary::BeforeInput),
		("fork-lost-reply", AgentForkBoundary::BeforeInput),
	] {
		let (mut agent, _old_reads, _directory) = tests::fixture().await;

		agent.start_agent("agent", "Start").await.unwrap();

		tests::complete(&mut agent, "agent").await;

		let native = history();
		let original = native.lock().unwrap().clone();
		let (client, mut reads, server) = transport(mode, native.clone());

		agent.client = client;

		let review = agent
			.prepare_prompt_edit(
				"agent",
				"opaque thread/1",
				"selected",
				"selected-input",
				"fork-review",
			)
			.await
			.unwrap()
			.unwrap();
		let token = review.evidence().review_token.clone();
		let content = review.evidence().content.clone();
		let receipt = agent.fork_prompt_edit(review, "branch-work".into(), boundary).await.unwrap();

		assert_eq!(*native.lock().unwrap(), original);
		assert!(
			agent
				.store
				.agent_prompt_edit_receipt("agent".into(), "opaque thread/1".into())
				.await
				.unwrap()
				.is_none()
		);

		let requests = iter::from_fn(|| reads.try_recv().ok()).collect::<Vec<_>>();

		assert_eq!(requests.iter().filter(|r| r["method"] == "thread/fork").count(), 1);
		assert!(requests.iter().all(|r| !matches!(
			r["method"].as_str(),
			Some("thread/revert" | "turn/start" | "thread/resume")
		)));
		assert_eq!(
			receipt.state,
			match mode {
				"fork-lost-reply" => "reserved",
				"fork-read-failure" => "acknowledged",
				_ => "forked",
			}
		);

		if mode == "fork-success" {
			let draft = agent
				.store
				.agent_prompt_edit_receipt("branch-work".into(), "branch-thread".into())
				.await
				.unwrap();

			assert_eq!(draft.is_some(), boundary == AgentForkBoundary::BeforeInput);

			if let Some(draft) = draft {
				assert_eq!(draft.attempt.content, content);
			}

			if boundary != AgentForkBoundary::BeforeInput {
				let branch = agent.store.get_agent_work_item("branch-work".into()).await.unwrap();

				assert_eq!(branch.parent_goal_id.as_deref(), Some("agent"));

				let message = agent
					.store
					.enqueue_agent_event(EnqueueAgentEvent {
						source_event_id: "branch-message".into(),
						work_item_id: branch.id.clone(),
						event_kind: "user_message".into(),
						payload: serde_json::json!({"source":"user","text":"Follow up"})
							.to_string(),
					})
					.await
					.unwrap();
				let (turn, updates) =
					agent.dispatch_input(&branch, "Follow up", &[message], false).await.unwrap();

				assert_eq!(turn["additionalContext"], serde_json::json!({}));
				assert!(updates.is_empty());
			}
		} else {
			check_fork_recovery(agent, mode, boundary, &native, &token).await;
		}

		server.abort();

		let _ = server.await;
	}
}

async fn check_fork_recovery(
	agent: AgentCoordinator,
	mode: &str,
	boundary: AgentForkBoundary,
	native: &NativeHistory,
	token: &str,
) {
	let store = agent.store.clone();
	let config = agent.config.clone();

	drop(agent);

	let (fresh, mut recovery_reads, recovery_server) = transport(
		if boundary == AgentForkBoundary::AttachedAfterTurn {
			"fork-recovery-after"
		} else {
			"fork-recovery"
		},
		native.clone(),
	);
	let mut recovered = AgentCoordinator::new(store, fresh, config).unwrap();
	let recovered = recovered.recover_prompt_fork("agent", token).await.unwrap().unwrap();

	assert_eq!(recovered.state, if mode == "fork-lost-reply" { "reserved" } else { "forked" });
	assert!(iter::from_fn(|| recovery_reads.try_recv().ok()).all(|r| {
		if r["method"] == "thread/list" {
			boundary == AgentForkBoundary::AttachedAfterTurn
				&& r["params"]["attachedToThreadId"] == "opaque thread/1"
		} else {
			matches!(
				r["method"].as_str(),
				Some("thread/read" | "thread/turns/list" | "thread/items/list")
			)
		}
	}));

	recovery_server.abort();

	let _ = recovery_server.await;
}

#[tokio::test]
async fn provider_fork_uses_the_existing_receipt_and_rejects_changed_configuration() {
	for mode in ["provider-success", "provider-changed"] {
		let (mut agent, _old_reads, _directory) = tests::fixture().await;

		agent.start_agent("agent", "Start").await.unwrap();

		tests::complete(&mut agent, "agent").await;

		let native = history();
		let original = native.lock().unwrap().clone();
		let (client, mut reads, server) = transport(mode, native.clone());

		agent.client = client;

		assert!(
			agent
				.client
				.thread_resume(serde_json::json!({"threadId":"opaque thread/1"}))
				.await
				.is_err()
		);

		let review = agent
			.prepare_prompt_edit(
				"agent",
				"opaque thread/1",
				"selected",
				"selected-input",
				"provider-review",
			)
			.await
			.unwrap()
			.unwrap();
		let receipt = agent
			.fork_prompt_edit_with_provider(
				review,
				"provider-branch".into(),
				AgentForkBoundary::AfterTurn,
				Some("current-provider".into()),
			)
			.await
			.unwrap();

		assert_eq!(receipt.attempt.model_provider.as_deref(), Some("current-provider"));
		assert_eq!(receipt.state, if mode == "provider-success" { "forked" } else { "rejected" });
		assert_eq!(*native.lock().unwrap(), original);

		let requests = iter::from_fn(|| reads.try_recv().ok()).collect::<Vec<_>>();

		assert_eq!(
			requests.iter().filter(|r| r["method"] == "thread/fork").count(),
			usize::from(mode == "provider-success")
		);
		assert!(requests.iter().all(|r| !matches!(
			r["method"].as_str(),
			Some("turn/start" | "thread/revert" | "config/value/write")
		)));

		if mode == "provider-success" {
			assert_eq!(receipt.target_thread.as_deref(), Some("branch-thread"));

			let again = agent
				.recover_prompt_fork("agent", &receipt.attempt.source.review_token)
				.await
				.unwrap()
				.unwrap();

			assert_eq!(again, receipt);
			assert!(reads.try_recv().is_err(), "confirmed recovery must not create or send again");
		}

		agent.client.close();
		server.await.unwrap();
	}
}
