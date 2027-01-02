#[path = "tests/archive.rs"] mod archive;
#[path = "tests/async_recovery.rs"] mod async_recovery;
#[path = "tests/auth_recovery.rs"] mod auth_recovery;
#[path = "tests/background_terminals.rs"] mod background_terminals;
#[path = "tests/capacity.rs"] mod capacity;
#[path = "tests/closing_resume.rs"] mod closing_resume;
#[path = "tests/completion_contract.rs"] mod completion_contract;
#[path = "tests/drain_rejection.rs"] mod drain_rejection;
#[path = "tests/external_context.rs"] mod external_context;
#[path = "tests/guardian.rs"] mod guardian;
#[path = "tests/inbox_carryover.rs"] mod inbox_carryover;
#[path = "tests/large_approval.rs"] mod large_approval;
#[path = "tests/live_file_approval.rs"] mod live_file_approval;
#[path = "tests/live_question_resolution.rs"] mod live_question_resolution;
#[path = "tests/misalignment_recovery.rs"] mod misalignment_recovery;
#[path = "tests/native_agent_wake.rs"] mod native_agent_wake;
#[path = "tests/native_checklist.rs"] mod native_checklist;
#[path = "tests/native_goal_fixture.rs"] mod native_goal_fixture;
#[path = "tests/native_goal_recovery.rs"] mod native_goal_recovery;
#[path = "tests/native_goals.rs"] mod native_goals;
#[cfg(target_os = "macos")]
#[path = "tests/native_grok.rs"]
mod native_grok;
#[path = "tests/native_mcp_forms.rs"] mod native_mcp_forms;
#[path = "tests/native_misalignment.rs"] mod native_misalignment;
#[path = "tests/native_partial_output.rs"] mod native_partial_output;
#[path = "tests/native_permissions.rs"] mod native_permissions;
#[path = "tests/native_plan.rs"] mod native_plan;
#[path = "tests/native_session_settings.rs"] mod native_session_settings;
#[path = "tests/native_settings.rs"] mod native_settings;
#[path = "tests/native_subagent_live.rs"] mod native_subagent_live;
#[path = "tests/native_subagents.rs"] mod native_subagents;
#[path = "tests/native_task_references.rs"] mod native_task_references;
#[path = "tests/prompt_edit.rs"] mod prompt_edit;
#[path = "tests/reasoning_summary.rs"] mod reasoning_summary;
#[path = "tests/research.rs"] mod research;
#[path = "tests/result_integrity.rs"] mod result_integrity;
#[path = "tests/settings_observations.rs"] mod settings_observations;
#[path = "tests/steer_receipts.rs"] mod steer_receipts;
#[path = "tests/task_history.rs"] mod task_history;
#[path = "tests/unsent_input.rs"] mod unsent_input;
#[path = "tests/work_contract.rs"] mod work_contract;

use std::{iter, slice, time::Duration};

use rusqlite::Connection;
use tempfile::TempDir;
use tokio::{
	io::{self, AsyncBufReadExt, AsyncWriteExt, BufReader, DuplexStream, WriteHalf},
	sync::{
		mpsc,
		mpsc::{UnboundedReceiver, UnboundedSender},
	},
	task, time,
};

use crate::{
	agent::{
		self, AgentConfig, AgentCoordinator, AgentDisposition, AgentError, AgentInboxEvent,
		AgentInputExtras, AgentWorkItem, AgentWorkStatus, AppServerClient, ClientError,
		EnqueueAgentEvent, INSTRUCTIONS, MAX_WAKE_BATCH_BYTES, RequestId, ServerEvent, SqliteStore,
		Value, async_projection::Projection, misalignment, result_messages, timeline,
		timeline::metrics,
	},
	application,
};
use decodex_core::{
	DecodexRoot,
	agent_schedule::AgentWake,
	assistant::{AssistantCommand, AssistantSettings, RagflowConnection},
};
use decodex_database::{AgentMisalignment, AgentOutputUpdate, AgentWorkKind};
use decodex_protocol::{
	AgentActivityDto, AgentAsyncQuestionDto, AgentRequestedDecision, AgentTimelineContent,
	HistoryText, WireText,
};

// Build scoped conversation fixtures without exposing a second execution API.
impl AgentCoordinator {
	pub(crate) async fn start_agent(
		&mut self,
		id: &str,
		prompt: &str,
	) -> Result<AgentWorkItem, AgentError> {
		if !self.store.agent_manager_ids().await?.is_empty() {
			return Err(AgentError::Invalid("a personal Agent already exists".into()));
		}

		Self::reserve_root(&self.store, id, prompt).await?;

		self.store
			.bind_agent_root_settings(id, &serde_json::to_string(&self.config).unwrap())
			.await?;
		self.send_fixture_input(id, prompt).await?;

		Ok(self.store.get_agent_work_item(id.into()).await?)
	}

	async fn seed_goal(
		&self,
		parent: &str,
		id: &str,
		prompt: &str,
	) -> Result<AgentWorkItem, AgentError> {
		Ok(self.store.create_agent_work_item(Self::child_fixture(parent, id, prompt)?).await?)
	}

	async fn seed_manager(
		&mut self,
		parent: &str,
		id: &str,
		prompt: &str,
	) -> Result<AgentWorkItem, AgentError> {
		self.store.create_agent_manager(Self::child_fixture(parent, id, prompt)?).await?;
		self.send_fixture_input(id, prompt).await?;

		Ok(self.store.get_agent_work_item(id.into()).await?)
	}

	pub(crate) async fn seed_task(
		&mut self,
		parent: &str,
		id: &str,
		prompt: &str,
	) -> Result<AgentWorkItem, AgentError> {
		let mut item = Self::child_fixture(parent, id, prompt)?;

		item.kind = AgentWorkKind::Task;

		self.store.create_agent_work_item(item).await?;
		self.send_fixture_input(id, prompt).await?;

		Ok(self.store.get_agent_work_item(id.into()).await?)
	}

	fn child_fixture(parent: &str, id: &str, prompt: &str) -> Result<AgentWorkItem, AgentError> {
		Ok(AgentWorkItem {
			parent_goal_id: Some(parent.into()),
			title: id.into(),
			instructions: prompt.into(),
			status: AgentWorkStatus::Open,
			..Self::new_conversation_work(id)?
		})
	}

	async fn answer_async_question(
		&mut self,
		id: &str,
		question: &str,
		answer: &str,
		key: &str,
	) -> Result<(), AgentError> {
		let work = self.store.get_agent_work_item(id.into()).await?;

		self.answer_async_questions(
			id,
			work.codex_thread_id.as_deref().unwrap(),
			&[page_answer(question, Some(answer))],
			key,
		)
		.await
	}

	async fn skip_async_question(
		&mut self,
		id: &str,
		thread: &str,
		question: &str,
	) -> Result<(), AgentError> {
		self.answer_async_questions(id, thread, &[page_answer(question, None)], "skip").await
	}

	pub(crate) async fn send_fixture_input(
		&mut self,
		id: &str,
		prompt: &str,
	) -> Result<String, AgentError> {
		let item = self.store.get_agent_work_item(id.into()).await?;

		if item.parent_goal_id.is_none() {
			return self.dispatch_with_events(&item, prompt, vec![]).await;
		}

		let item = self.ensure_thread(&item).await?;
		let event = self.store.enqueue_agent_event(EnqueueAgentEvent {
			work_item_id: id.into(),
			source_event_id: format!("fixture:{id}:{}", agent::now_micros()?),
			event_kind: "work_instruction".into(),
			payload: serde_json::json!({"text":prompt,"source":"agent","threadId":item.codex_thread_id}).to_string(),
		}).await?;

		self.dispatch_with_events(&item, prompt, vec![event.id]).await
	}
}

struct FixtureFaults {
	deleted: bool,
	resume_failures: u64,
	archived: bool,
	injected: bool,
}
impl FixtureFaults {
	async fn respond(
		&mut self,
		request: &Value,
		history: &Value,
		writer: &mut WriteHalf<DuplexStream>,
	) -> Option<bool> {
		if request["method"] == "thread/read"
			&& (self.deleted || history["_archive_read_unavailable"] == true)
		{
			self.reply_unavailable(request, writer).await;

			return Some(true);
		}
		if request["method"] == "turn/start"
			&& (history["_turn_draining"] == true
				|| (history["_capacity_draining"] == true
					&& request["params"]["toolOutput"]["name"] == "capacity_retry")
				|| (self.injected && history["_turn_draining_after_injection"] == true))
		{
			writer.write_all(format!("{}\n",serde_json::json!({"id":request["id"],"error":{"code":-32_600,"message":history["_refusal_message"].as_str().unwrap_or("Server is draining; retry after reconnecting"),"data":if history["_refusal_message"].as_str().is_none_or(|s| s=="Server is draining; retry after reconnecting") {serde_json::json!({"reason":"serverShuttingDown"})} else {Value::Null}}})).as_bytes()).await.unwrap();

			return Some(true);
		}
		if request["method"] == "thread/resume" && self.resume_failures > 0 {
			self.reject_resume(request, history, writer).await;

			return Some(true);
		}
		if request["method"] == "thread/realtime/stop" && history["_voice_stop_disconnect"] == true
		{
			return Some(false);
		}
		if request["method"] == "thread/archive" && history["_archive_writer_busy"] == true {
			let id = request["id"].clone();
			let reply = serde_json::json!({"id":id,"error":{"code":-32_600,
				"message":"thread opaque thread/1 already has an active writer"}});

			writer.write_all(format!("{reply}\n").as_bytes()).await.unwrap();

			return Some(true);
		}
		if request["method"] == "thread/delete" {
			if history["_delete_disconnect"] == true {
				return Some(false);
			}
			if history["_delete_reject"] == true {
				writer.write_all(format!("{}\n",serde_json::json!({"id":request["id"],"error":{"code":-32_600,"message":"external writer owns this conversation"}})).as_bytes()).await.unwrap();

				return Some(true);
			}
		}
		if request["method"] == "thread/unarchive" {
			if history["_archive_disconnect"] == true {
				return Some(false);
			}
			if history["_archive_reject"] == true {
				self.respond_to_archive_peer(request, history, writer).await;

				return Some(true);
			}
		}
		if request["method"] == "thread/approveGuardianDeniedAction" {
			if history["_guardian_disconnect"] == true {
				return Some(false);
			}
			if history["_guardian_reject"] == true {
				let frame = format!(
					"{}\n",
					serde_json::json!({"id":request["id"],"error":{"code":-32_600,"message":"approval rejected"}})
				);

				writer.write_all(frame.as_bytes()).await.unwrap();

				return Some(true);
			}
		}
		if request["method"] == "thread/inject_items" && history["_injection_disconnect"] == true {
			return Some(false);
		}
		if request["method"] == "thread/inject_items" {
			self.injected = true;
		}
		if request["method"] == "turn/start"
			&& self.injected
			&& history["_turn_after_injection_disconnect"] == true
		{
			return Some(false);
		}
		if request["method"] == "turn/steer" && history["_steer_disconnect"] == true {
			return Some(false);
		}
		if request["method"] == "turn/start"
			&& request["params"]["toolOutput"].is_object()
			&& history["_tool_output_disconnect"] == true
		{
			return Some(false);
		}
		if request["method"] == "turn/steer"
			&& (history["_steer_error"] == true || history["_steer_missing"] == true)
		{
			let message = if history["_steer_missing"] == true {
				"no active turn to steer"
			} else {
				"turn ended"
			};
			let frame = format!(
				"{}\n",
				serde_json::json!({"id":request["id"],"error":{"code":-32_600,"message":message}})
			);

			writer.write_all(frame.as_bytes()).await.unwrap();

			return Some(true);
		}

		Self::respond_continuation(request, history, writer).await
	}

	async fn reply_unavailable(&self, request: &Value, writer: &mut WriteHalf<DuplexStream>) {
		let thread = request["params"]["threadId"].as_str().unwrap();
		let message = if self.deleted {
			format!("thread not loaded: {thread}")
		} else {
			"temporarily unavailable".into()
		};
		let reply =
			serde_json::json!({"id":request["id"],"error":{"code":-32_600,"message":message}});

		writer.write_all(format!("{reply}\n").as_bytes()).await.unwrap();
	}

	async fn respond_to_archive_peer(
		&mut self,
		request: &Value,
		history: &Value,
		writer: &mut WriteHalf<DuplexStream>,
	) {
		if history["_archive_peer_restored"] == true {
			self.archived = false;
		}

		writer
			.write_all(
				format!(
					"{}\n",
					serde_json::json!({"id":request["id"],"error":{"code":-32_600,"message":"restore rejected"}})
				)
				.as_bytes(),
			)
			.await
			.unwrap();
	}

	async fn respond_continuation(
		request: &Value,
		history: &Value,
		writer: &mut WriteHalf<DuplexStream>,
	) -> Option<bool> {
		if request["method"] == "turn/start"
			&& request["params"]["responsesapiClientMetadata"]["misalignment_override"].is_string()
		{
			if history["_continuation_disconnect"] == true {
				return Some(false);
			}
			if history["_continuation_reject"] == true {
				let frame = format!(
					"{}\n",
					serde_json::json!({"id":request["id"],"error":{"code":-32_600,"message":"continuation rejected private-steer-sentinel"}})
				);

				writer.write_all(frame.as_bytes()).await.unwrap();

				return Some(true);
			}
		}

		None
	}

	async fn reject_resume(
		&mut self,
		request: &Value,
		history: &Value,
		writer: &mut WriteHalf<DuplexStream>,
	) {
		self.resume_failures -= 1;

		let message = if history["_resume_closing"] == true {
			format!(
				"thread {} is closing; retry thread/resume after the thread is closed",
				request["params"]["threadId"].as_str().unwrap()
			)
		} else {
			"thread private-id already has an active writer".into()
		};
		let error = history
			.get("_resume_error")
			.cloned()
			.unwrap_or_else(|| serde_json::json!({"code":-32_600,"message":message}));
		let mut frame = serde_json::json!({"id":request["id"],"error":error}).to_string();

		frame.push('\n');
		writer.write_all(frame.as_bytes()).await.unwrap();
	}
}

pub(super) async fn fixture_with_history(
	history: Value,
) -> (AgentCoordinator, UnboundedReceiver<Value>, TempDir) {
	let directory = tempfile::tempdir().unwrap();
	let root = DecodexRoot::new(directory.path().canonicalize().unwrap().join("root")).unwrap();

	root.paths().ensure_layout().unwrap();

	let store = SqliteStore::open(&root.paths()).unwrap();
	let (client_io, server_io) = io::duplex(65_536);
	let (reader, writer) = io::split(client_io);
	let (client, mut events) = AppServerClient::from_io(reader, writer);

	tokio::spawn(async move { while events.recv().await.is_some() {} });

	let (sent, received) = mpsc::unbounded_channel();

	tokio::spawn(serve_fixture(server_io, history, sent));

	(
		AgentCoordinator::new(
			store,
			client,
			AgentConfig::new(
				"selected-model".into(),
				"high".into(),
				directory.path().display().to_string(),
			),
		)
		.unwrap(),
		received,
		directory,
	)
}

fn fixture_thread_read(
	request: &Value,
	history: &Value,
	settings: &std::collections::HashMap<String, Value>,
	started_turns: u64,
) -> Value {
	let id = request["params"]["threadId"].as_str().unwrap();
	let configured = settings.get(id).cloned().unwrap_or_else(
		|| serde_json::json!({"model":"selected-model","reasoningEffort":"high","modelProvider":"openai"}),
	);
	let mut result = history.get(id).cloned().unwrap_or_else(
		|| serde_json::json!({"thread":{"id":id,"turns":[],"status":{"type":"idle"}}}),
	);

	if result["thread"].get("historyMode").is_none() {
		result["thread"]["historyMode"] = serde_json::json!("legacy");
	}

	for field in ["model", "reasoningEffort", "modelProvider", "projectId"] {
		if result["thread"].get(field).is_none() {
			result["thread"][field] = configured[field].clone();
		}
	}

	if configured["cwd"].is_string() {
		result["thread"]["cwd"] = configured["cwd"].clone();
	}
	if result["thread"]["cwd"].is_null() {
		result["thread"]["cwd"] = serde_json::json!("/tmp");
	}
	if history["_started_turns_only"] == true
		&& let Some(turns) = result["thread"]["turns"].as_array_mut()
	{
		turns.truncate(usize::try_from(started_turns).expect("fixture turn count"));
	}
	if result["thread"]["historyMode"] == "paginated" {
		assert_ne!(request["params"]["includeTurns"], true);

		result["thread"]["turns"] = serde_json::json!([]);
	}

	result
}

#[test]
fn partial_message_settings_preserve_existing_values_and_explicit_standard_clears_tier() {
	let baseline = serde_json::json!({"input":[],"model":"native-model","effort":"high","serviceTier":"priority"});
	let message = |execution: Value| {
		serde_json::json!({"options":{"execution":execution,"attachments":[]}}).to_string()
	};
	let mut params = baseline.clone();

	agent::apply_message_options(&mut params, &message(serde_json::json!({}))).unwrap();

	assert_eq!(params, baseline);

	agent::apply_message_options(
		&mut params,
		&message(serde_json::json!({"reasoning_effort":"medium"})),
	)
	.unwrap();

	assert_eq!(params["model"], "native-model");
	assert_eq!(params["effort"], "medium");
	assert_eq!(params["serviceTier"], "priority");
	assert!(params.get("serviceTierForTurn").is_none());

	agent::apply_message_options(
		&mut params,
		&message(serde_json::json!({"service_tier":"default"})),
	)
	.unwrap();

	assert!(params["serviceTier"].is_null());
	assert_eq!(params["serviceTierForTurn"], "default");
	assert_eq!(params["model"], "native-model");
	assert_eq!(params["effort"], "medium");
}

#[test]
fn steering_receipt_preserves_turn_settings_when_carried_as_evidence() {
	let mut params = serde_json::json!({"input":[],"model":"current-model","effort":"high","serviceTier":"priority"});

	agent::apply_message_options(&mut params,&serde_json::json!({"text":"Supplement","options":{"attachments":[{"path":"/tmp/steer.png","image":true}]}}).to_string()).unwrap();

	assert_eq!(params["model"], "current-model");
	assert_eq!(params["effort"], "high");
	assert_eq!(params["serviceTier"], "priority");
	assert_eq!(params["input"][0]["type"], "localImage");
}

fn live_review_token(agent: &AgentCoordinator, review: &AgentMisalignment) -> String {
	let (_, guard) =
		agent.client.live_misalignment_review(&review.thread_id, &review.turn_id).unwrap();

	misalignment::review_token(review, &guard).unwrap()
}

fn fixture_items_page(request: &Value, history: &Value) -> Value {
	let params = &request["params"];
	let id = params["threadId"].as_str().unwrap();
	// Turn fixtures are newest first. Items within a turn are oldest first.
	let mut entries: Vec<_> = history[id]["thread"]["turns"]
		.as_array()
		.unwrap()
		.iter()
		.rev()
		.filter(|turn| params["turnId"].is_null() || turn["id"] == params["turnId"])
		.flat_map(|turn| {
			turn["items"]
				.as_array()
				.unwrap()
				.iter()
				.map(move |item| serde_json::json!({"turnId":turn["id"],"item":item}))
		})
		.collect();

	if params["sortDirection"] == "desc" {
		entries.reverse();
	}

	let start = params["cursor"].as_str().map_or(0, |s| s.parse::<usize>().unwrap());
	let limit = params["limit"].as_u64().unwrap_or(100) as usize;
	let end = (start + limit).min(entries.len());
	let next = (end < entries.len()).then(|| end.to_string());

	serde_json::json!({"data":&entries[start..end],"nextCursor":next})
}

fn fixture_turns_page(request: &Value, history: &Value) -> Value {
	let id = request["params"]["threadId"].as_str().unwrap();
	let mut turns = history[id]["thread"]["turns"].clone();

	for turn in turns.as_array_mut().unwrap() {
		if request["params"]["itemsView"] == "full" {
			turn["itemsView"] = serde_json::json!("full");
		} else {
			turn["items"] = serde_json::json!([]);
			turn["itemsView"] = serde_json::json!("notLoaded");
		}
	}

	serde_json::json!({"data":turns,"nextCursor":null})
}

fn private_tools() -> Value {
	let mut names = vec!["assistant_read", "assistant_manage", "assistant_memory"];

	if cfg!(target_os = "macos") {
		names.insert(0, "grok_x_search");
	}

	serde_json::json!(names)
}

fn assert_agent_resume(params: &Value, thread: &str, summary: bool) {
	let endpoint = &params["config"]["mcp_servers.decodex"]["url"];

	assert!(endpoint.as_str().is_some_and(|url| url.starts_with("http://127.0.0.1:")));

	let mut expected = serde_json::json!({
		"threadId": thread,
		"excludeTurns": true,
		"config": {
			"features.guardian_recorded_items": false,
			"mcp_servers.decodex": {"url":endpoint,"required":true,"default_tools_approval_mode":"approve","disabled_tools":private_tools()}
		}
	});

	if summary {
		expected["initialTurnsPage"] =
			serde_json::json!({"limit":1,"sortDirection":"desc","itemsView":"summary"});
	}

	assert_eq!(params, &expected);
}

fn fixture_read_items(request: &Value, history: &Value) -> Value {
	let p = &request["params"];
	let rows: Vec<_> = history[p["threadId"].as_str().unwrap()]["thread"]["turns"]
		.as_array()
		.into_iter()
		.flatten()
		.filter(|t| t["id"] == p["turnId"])
		.flat_map(|t| t["items"].as_array().into_iter().flatten())
		.filter(|i| p["itemIds"].as_array().unwrap().contains(&i["id"]))
		.map(|i| serde_json::json!({"turnId":p["turnId"], "item":i}))
		.collect();

	serde_json::json!({"data":rows})
}

fn update_fixture_turn(
	request: &Value,
	settings: &mut std::collections::HashMap<String, Value>,
	turns: &mut u64,
) -> Value {
	let id = request["params"]["threadId"].as_str().unwrap();

	if request["method"] == "thread/settings/update"
		&& let Some(cwd) = request["params"].get("cwd")
	{
		settings.entry(id.to_owned()).or_insert_with(|| serde_json::json!({}))["cwd"] = cwd.clone();
	}

	if let Some(configured) = settings.get_mut(id) {
		for (parameter, field) in [("model", "model"), ("effort", "reasoningEffort")] {
			if let Some(value) = request["params"].get(parameter) {
				configured[field] = value.clone();
			}
		}
	}

	if request["method"] == "turn/start" {
		*turns += 1;

		serde_json::json!({"turn":{"id":format!("opaque turn/{turns}")}})
	} else {
		serde_json::json!({})
	}
}

#[test]
fn stale_steer_requires_a_matching_rejected_turn() {
	let mismatch = "expected active turn id `old` but found `delivery`";

	assert!(super::steer_turn_ended(-32_600, mismatch, "old"));
	assert!(!super::steer_turn_ended(-32_600, mismatch, "other"));
	assert!(!super::steer_turn_ended(-32_603, "no active turn to steer", "old"));
	assert!(!super::steer_turn_ended(-32_600, "cannot steer a review turn", "old"));
}

fn page_answer(id: &str, text: Option<&str>) -> decodex_protocol::AgentQuestionAnswer {
	decodex_protocol::AgentQuestionAnswer {
		question_id: WireText::new(id).unwrap(),
		answer: text.map(|s| HistoryText::new(s).unwrap()),
	}
}

#[tokio::test]
async fn native_effort_inheritance_omits_overrides_and_preserves_legacy_config() {
	let (mut agent, mut sent, _directory) = fixture().await;
	let legacy = serde_json::to_value(&agent.config).unwrap();

	assert!(legacy["agent_effort"].is_string() && legacy["worker_effort"].is_string());

	let restored: AgentConfig = serde_json::from_value(legacy).unwrap();

	assert_eq!(restored.agent_effort, agent.config.agent_effort);

	agent.config.agent_effort = None;
	agent.config.worker_effort = None;

	for manager in [false, true] {
		assert!(agent.thread_params(manager)["config"].get("model_reasoning_effort").is_none());
	}

	let saved = serde_json::to_vec(&agent.config).unwrap();

	assert!(serde_json::from_slice::<AgentConfig>(&saved).unwrap().agent_effort.is_none());

	agent.start_agent("agent", "Coordinate").await.unwrap();

	let mut starts = 0;

	while let Ok(request) = sent.try_recv() {
		match request["method"].as_str() {
			Some("thread/start") => {
				assert!(request["params"]["config"].get("model_reasoning_effort").is_none());

				starts += 1;
			},
			Some("turn/start") => {
				assert!(request["params"].get("effort").is_none());

				starts += 1;
			},
			_ => {},
		}
	}

	assert_eq!(starts, 2);

	agent.config.agent_effort = Some("none".into());

	assert_eq!(agent.thread_params(true)["config"]["model_reasoning_effort"], "none");
}

#[tokio::test]
async fn advertised_efforts_survive_coordinator_admission_and_dispatch() {
	for effort in ["persistent", "future-provider-reasoning-effort-over-32-bytes"] {
		let (fixture, mut sent, _directory) = fixture().await;
		let mut config = fixture.config.clone();

		config.agent_effort = Some(effort.into());
		config.worker_effort = Some(effort.into());

		let mut agent =
			AgentCoordinator::new(fixture.store.clone(), fixture.client.clone(), config.clone())
				.unwrap();

		agent.start_agent("agent", "Coordinate").await.unwrap();

		let mut starts = 0;

		while let Ok(request) = sent.try_recv() {
			match request["method"].as_str() {
				Some("thread/start") => {
					assert_eq!(request["params"]["config"]["model_reasoning_effort"], effort);

					starts += 1;
				},
				Some("turn/start") => {
					assert_eq!(request["params"]["effort"], effort);

					starts += 1;
				},
				_ => {},
			}
		}

		assert_eq!(starts, 2);

		for field in [&mut config.agent_effort, &mut config.worker_effort] {
			*field = Some("invalid\neffort".into());
		}

		assert!(AgentCoordinator::new(fixture.store, fixture.client, config).is_err());
	}
}

#[tokio::test]
async fn subagent_activity_survives_parent_completion_and_restart_without_waking_work() {
	let (mut agent, mut sent, directory) = fixture().await;

	agent.start_agent("agent", "Coordinate").await.unwrap();

	let (io, mut write) = io::duplex(8_192);
	let (read, writer) = io::split(io);
	let (_client, mut events) = AppServerClient::from_io(read, writer);

	for (index, kind) in ["started", "interacted", "interrupted", "completed"].iter().enumerate() {
		if *kind == "completed" {
			agent.handle_event(ServerEvent::Notification { method:"turn/completed".into(), params:serde_json::json!({"threadId":"opaque thread/1","turn":{"id":"opaque turn/1","status":"completed","items":[]}})}).await.unwrap();
		}

		for (thread, turn) in [
			("foreign", "opaque turn/1"),
			("opaque thread/1", "unknown"),
			("opaque thread/1", "opaque turn/1"),
		] {
			for method in ["item/started", "item/completed", "item/completed"] {
				let wire = serde_json::json!({"method":method,"params":{"threadId":thread,"turnId":turn,"item":{"id":format!("activity-{index}"),"type":"subAgentActivity","kind":kind,"agentThreadId":"child-thread","agentPath":"/root/worker","prompt":"PRIVATE_PROMPT"}}});

				write.write_all(format!("{wire}\n").as_bytes()).await.unwrap();

				let event =
					time::timeout(Duration::from_secs(2), events.recv()).await.unwrap().unwrap();

				agent.handle_event(event).await.unwrap();
			}
		}
	}

	while sent.try_recv().is_ok() {}

	agent.wake_pending().await.unwrap();

	assert!(sent.try_recv().is_err());

	let root = DecodexRoot::new(directory.path().canonicalize().unwrap().join("root")).unwrap();

	drop(agent);

	let store = SqliteStore::open(&root.paths()).unwrap();
	let (history, _) = store.read_agent_transcript("agent".into(), None, 32).await.unwrap();
	let activities: Vec<AgentActivityDto> = history
		.iter()
		.filter(|e| e.event_kind == "activity_completed")
		.map(|e| serde_json::from_str(&e.payload).unwrap())
		.collect();

	assert_eq!(activities.len(), 4);
	assert_eq!(
		activities.iter().map(|a| a.label.as_str()).collect::<Vec<_>>(),
		[
			"Subagent started",
			"Message sent to subagent",
			"Subagent interrupted",
			"Subagent completed a turn"
		]
	);
	assert!(activities.iter().all(|a| a.status == "completed"
		&& a.detail == "/root/worker"
		&& a.turn_id == "opaque turn/1"));
	assert!(history.iter().all(|e| !e.payload.contains("PRIVATE_PROMPT")));
	assert!(store.list_agent_wake_events("agent".into(), 32).await.unwrap().is_empty());

	let work = store.get_agent_work_item("agent".into()).await.unwrap();

	assert_eq!(work.dispatch_state, decodex_database::AgentDispatchState::Idle);
	assert_eq!(work.status, decodex_database::AgentWorkStatus::Open);
}

#[tokio::test]
async fn native_activity_duration_pairs_exact_receipts_and_survives_restart() {
	let (mut agent, _sent, directory) = fixture().await;

	agent.start_agent("agent", "Work").await.unwrap();

	let cases = [
		("paired", Some(1_000), Some(2_250), None, Some(1_250)),
		("explicit", Some(1_000), Some(2_250), Some(900), Some(900)),
		("zero", Some(1_000), Some(1_000), None, Some(0)),
		("reversed", Some(2_250), Some(1_000), None, None),
		("missing-start", None, Some(2_250), None, None),
		("missing-end", Some(1_000), None, None, None),
		("negative", Some(-1), Some(2_250), None, None),
	];

	for (id, start, end, explicit, _) in cases {
		// A receipt from another thread must never provide the missing start.
		for (thread, stamp) in [("foreign", Some(500)), ("opaque thread/1", start)] {
			agent
				.handle_event(ServerEvent::Notification {
					method: "item/started".into(),
					params: serde_json::json!({"threadId":thread,"turnId":"opaque turn/1","startedAtMs":stamp,
					"item":{"id":id,"type":"webSearch"}}),
				})
				.await
				.unwrap();
		}
		for _ in 0..2 {
			agent
				.handle_event(ServerEvent::Notification {
					method: "item/completed".into(),
					params: serde_json::json!({"threadId":"opaque thread/1","turnId":"opaque turn/1","completedAtMs":end,
					"item":{"id":id,"type":"webSearch","durationMs":explicit}}),
				})
				.await
				.unwrap();
		}
	}

	let root = DecodexRoot::new(directory.path().canonicalize().unwrap().join("root")).unwrap();

	drop(agent);

	let store = SqliteStore::open(&root.paths()).unwrap();
	let (history, _) = store.read_agent_transcript("agent".into(), None, 32).await.unwrap();
	let activities: Vec<AgentActivityDto> = history
		.iter()
		.filter(|event| event.event_kind == "activity_completed")
		.map(|event| serde_json::from_str(&event.payload).unwrap())
		.collect();

	assert_eq!(activities.len(), cases.len());

	let rows = cases
		.iter()
		.enumerate()
		.map(|(position, (id, _, _, explicit, _))| {
			serde_json::json!({"type":"item","position":position,"turnId":"opaque turn/1",
			"item":{"id":id,"type":"webSearch","status":"completed","durationMs":explicit}})
		})
		.collect::<Vec<_>>();
	let native =
		serde_json::json!({"data":rows,"nextCursor":null,"activeRealtimeSessionAtPageStart":null});
	let mut page = timeline::project("opaque thread/1", &native).unwrap();

	metrics::enrich(&store, "agent", &mut page).await.unwrap();

	for (id, _, _, _, expected) in cases {
		assert_eq!(
			activities.iter().find(|activity| activity.item_id == id).unwrap().duration_ms,
			expected,
			"{id}"
		);

		let activity = page
			.entries
			.iter()
			.find_map(|entry| match &entry.content {
				AgentTimelineContent::Item { item_id, activity, .. } if item_id == id =>
					activity.as_ref(),
				_ => None,
			})
			.unwrap();

		assert_eq!(activity.duration_ms, expected, "native timeline: {id}");
	}

	let mut other = timeline::project("foreign", &native).unwrap();

	metrics::enrich(&store, "agent", &mut other).await.unwrap();

	assert!(matches!(&other.entries[0].content, AgentTimelineContent::Item{
activity: Some(activity), .. } if activity.duration_ms.is_none()));
	assert!(store.list_agent_wake_events("agent".into(), 32).await.unwrap().is_empty());
}

#[tokio::test]
async fn terminal_readback_recovers_missed_subagent_activity() {
	let history = serde_json::json!({"opaque thread/1":{"thread":{"id":"opaque thread/1","status":{"type":"idle"},"turns":[{"id":"opaque turn/1","status":"completed","items":[{"id":"recovered","type":"subAgentActivity","kind":"started","agentThreadId":"child","agentPath":"/root/worker"}]}]}}});
	let (mut agent, _sent, _directory) = fixture_with_history(history).await;

	agent.start_agent("agent", "Coordinate").await.unwrap();
	agent.recover_persisted().await.unwrap();

	let (history, _) = agent.store.read_agent_transcript("agent".into(), None, 32).await.unwrap();
	let events: Vec<_> = history.iter().filter(|e| e.event_kind == "activity_completed").collect();

	assert_eq!(events.len(), 1);
	assert!(events[0].payload.contains("Subagent started"));
}

#[tokio::test]
async fn strict_review_notice_is_turn_bound_and_does_not_wake_or_stop_execution() {
	let (mut coordinator, mut sent, _directory) = fixture().await;

	coordinator.start_agent("agent", "Coordinate").await.unwrap();

	while sent.try_recv().is_ok() {}

	let (read, mut write) = io::duplex(8_192);
	let (reader, writer) = io::split(read);
	let (_client, mut events) = AppServerClient::from_io(reader, writer);

	for (thread, turn, started) in [
		("wrong", "opaque turn/1", serde_json::json!(1)),
		("opaque thread/1", "old", serde_json::json!(1)),
		("opaque thread/1", "opaque turn/1", serde_json::json!(-1)),
		("opaque thread/1", "opaque turn/1", serde_json::json!("1")),
		("opaque thread/1", "opaque turn/1", serde_json::json!(1)),
		("opaque thread/1", "opaque turn/1", serde_json::json!(2)),
	] {
		let wire = serde_json::json!({"method":"autoApprovalReview/strictReviewRequired","params":{"threadId":thread,"turnId":turn,"startedAtMs":started}});

		write.write_all(format!("{wire}\n").as_bytes()).await.unwrap();

		let event = time::timeout(Duration::from_secs(2), events.recv()).await.unwrap().unwrap();

		coordinator.handle_event(event).await.unwrap();
	}

	let (history, _) =
		coordinator.store.read_agent_transcript("agent".into(), None, 32).await.unwrap();

	assert_eq!(
		history.iter().filter(|event| event.event_kind == "strict_review_notice").count(),
		1
	);
	assert!(coordinator.store.list_pending_agent_events(32).await.unwrap().is_empty());
	assert!(coordinator.store.list_agent_wake_events("agent".into(), 32).await.unwrap().is_empty());
	assert_eq!(
		coordinator.store.get_agent_work_item("agent".into()).await.unwrap().dispatch_state,
		decodex_database::AgentDispatchState::Running
	);

	coordinator.wake_pending().await.unwrap();

	assert!(sent.try_recv().is_err());
}

#[tokio::test]
async fn asynchronous_questions_and_usage_are_observed_without_completing_or_waking_work() {
	let (mut coordinator, mut sent, _directory) = fixture().await;

	coordinator.start_agent("agent", "Coordinate").await.unwrap();

	while sent.try_recv().is_ok() {}

	let message = serde_json::json!({"threadId":"opaque thread/1","turnId":"opaque turn/1","item":{
		"id":"question","type":"agentMessage","delivery":"async","text":"Which format?\n- PDF\n- Markdown",
		"questions":[{"title":"Which format?","options":["PDF","Markdown"]}]}});

	for _ in 0..2 {
		coordinator
			.handle_event(ServerEvent::Notification {
				method: "item/completed".into(),
				params: message.clone(),
			})
			.await
			.unwrap();
	}

	// Freeform async updates use final_answer without completing the active turn.
	let update = serde_json::json!({"threadId":"opaque thread/1","turnId":"opaque turn/1","item":{
		"id":"freeform-update","type":"agentMessage","delivery":"async",
		"phase":"final_answer","text":"Please review this finding while I continue."}});

	for _ in 0..2 {
		coordinator
			.handle_event(ServerEvent::Notification {
				method: "item/completed".into(),
				params: update.clone(),
			})
			.await
			.unwrap();
	}

	assert_eq!(
		coordinator.store.read_agent_async_questions("agent".into()).await.unwrap().len(),
		1
	);

	let counts = serde_json::json!({"totalTokens":1_200,"inputTokens":1_000,"cachedInputTokens":500,"outputTokens":200,"reasoningOutputTokens":100});

	coordinator.handle_event(ServerEvent::Notification { method:"thread/tokenUsage/updated".into(), params:serde_json::json!({
		"threadId":"opaque thread/1","turnId":"opaque turn/1","tokenUsage":{"total":counts,"last":counts,"modelContextWindow":128_000}
	}) }).await.unwrap();
	coordinator.handle_event(ServerEvent::Notification { method:"item/completed".into(), params:serde_json::json!({
		"threadId":"opaque thread/1","turnId":"opaque turn/1","item":{"type":"contextCompaction","id":"compact"}
	}) }).await.unwrap();

	let work = coordinator.store.get_agent_work_item("agent".into()).await.unwrap();

	assert_eq!(work.dispatch_state, decodex_database::AgentDispatchState::Running);

	let history = coordinator.store.read_agent_work_events("agent".into(), 10).await.unwrap();

	assert_eq!(history.iter().filter(|event| event.event_kind == "assistant_message").count(), 2);
	assert_eq!(history.iter().filter(|event| event.event_kind == "context_compacted").count(), 1);
	assert_eq!(history.iter().filter(|event| event.event_kind == "activity_completed").count(), 1);
	assert!(coordinator.store.read_agent_usage("agent".into()).await.unwrap().is_some());
	assert!(coordinator.store.list_pending_agent_events(10).await.unwrap().is_empty());

	coordinator.wake_pending().await.unwrap();

	assert!(sent.try_recv().is_err());

	coordinator.recover_persisted().await.unwrap();

	let usage = coordinator
		.store
		.read_agent_usage_observation(
			"agent".into(),
			"opaque thread/1".into(),
			"opaque turn/1".into(),
		)
		.await
		.unwrap()
		.unwrap();

	assert_eq!(
		serde_json::from_str::<Value>(&usage.payload).unwrap()["tokenUsage"]["last"]["inputTokens"],
		1_000
	);
}

async fn fixture() -> (AgentCoordinator, UnboundedReceiver<Value>, TempDir) {
	fixture_with_history(serde_json::json!({})).await
}

#[tokio::test]
async fn personal_assistant_tools_and_instructions_are_not_given_to_project_agents() {
	let (mut agent, mut sent, _directory) = fixture().await;

	agent.start_agent("project", "Inspect the project").await.unwrap();

	complete(&mut agent, "project").await;

	let project = agent.store.get_agent_work_item("project".into()).await.unwrap();
	let ordinary = agent.work_thread_params(&project).await.unwrap();
	let private = private_tools();

	assert_eq!(ordinary["config"]["mcp_servers.decodex"]["disabled_tools"], private);
	assert!(ordinary.get("developerInstructions").is_none());

	let assistant = agent
		.store
		.create_assistant(AgentCoordinator::new_conversation_work("assistant").unwrap())
		.await
		.unwrap();
	let personal = agent.work_thread_params(&assistant).await.unwrap();

	assert!(personal["config"]["mcp_servers.decodex"]["url"].is_string());
	assert!(personal["config"]["mcp_servers.decodex"].get("disabled_tools").is_none());
	assert!(
		super::tools().as_array().unwrap().iter().any(|tool| tool["name"] == "assistant_memory")
	);

	let personal_instructions = personal["developerInstructions"].as_str().unwrap();

	assert!(personal_instructions.starts_with(INSTRUCTIONS));
	assert!(personal_instructions.contains("RAGFlow"));

	let (chat, evidence) = agent.dispatch_input(&project, "Discuss", &[], false).await.unwrap();

	assert_eq!(chat["additionalContext"], serde_json::json!({}));
	assert!(evidence.is_empty());

	let mut assistant = assistant;

	assistant.codex_thread_id = Some("assistant-thread".into());

	let (personal_turn, _) = agent.dispatch_input(&assistant, "Discuss", &[], false).await.unwrap();
	let context = &personal_turn["additionalContext"];

	assert_eq!(context["decodex_agent_work"]["kind"], "application");
	assert!(context.get("decodex_agent_skills").is_none());

	for params in [&ordinary, &personal] {
		assert!(params["config"].get("tools.image_generation.storage").is_none());
		assert!(params["config"].get("tools.update_plan.enabled").is_none());
		assert!(params["config"].get("features.realtime_conversation").is_none());
	}

	while sent.try_recv().is_ok() {}

	AgentCoordinator::create_conversation(
		&agent.store,
		"other-project",
		EnqueueAgentEvent {
			source_event_id: "other-project-initial".into(),
			work_item_id: "other-project".into(),
			event_kind: "user_message".into(),
			payload: serde_json::json!({"source":"user","text":"Inspect another project"})
				.to_string(),
		},
		None,
	)
	.await
	.unwrap();

	agent.wake_pending().await.unwrap();

	let request =
		iter::from_fn(|| sent.try_recv().ok()).find(|r| r["method"] == "thread/start").unwrap();

	assert_eq!(request["params"]["config"]["mcp_servers.decodex"]["disabled_tools"], private);
	assert!(request["params"].get("developerInstructions").is_none());

	let turn =
		iter::from_fn(|| sent.try_recv().ok()).find(|r| r["method"] == "turn/start").unwrap();

	assert_eq!(turn["params"]["additionalContext"], serde_json::json!({}));
	assert_eq!(turn["params"]["input"][0]["text"], "Inspect another project");

	let other = agent.store.get_agent_work_item("other-project".into()).await.unwrap();

	assert!(
		agent
			.assistant_tool(&other, "assistant_memory", &serde_json::json!({"operation":"status"}))
			.await
			.is_err()
	);
}

#[tokio::test]
async fn assistant_preserves_scoped_corrections_on_renewal_without_rewriting_other_duties() {
	let (mut agent, _sent, _directory) = fixture().await;

	agent
		.store
		.create_assistant(AgentCoordinator::new_conversation_work("personal").unwrap())
		.await
		.unwrap();
	agent.enqueue_user_message("personal", "start",
		"Always cite research sources. For gallery labels use meters, actually centimeters. Just this time, include a joke.").await.unwrap();
	agent.wake_pending().await.unwrap();

	let owner = agent.store.get_agent_work_item("personal".into()).await.unwrap();
	let context = agent.work_tool(&owner, "work_read", &serde_json::json!({})).await.unwrap();
	let edit = |id: &str, text: &str, replaces: Option<&str>| {
		serde_json::json!({
			"commandId":id,"command":{"operation":"set_mandate","text":text,"replaces":replaces,
				"authority_event_id":context["decisionEvents"][0]["eventId"]}
		})
	};
	let source = "Cite research sources.";
	let old = "Use meters for gallery labels.";
	let new = "Use centimeters for gallery labels.";

	for command in [
		edit("cite", source, None),
		edit("units", old, None),
		edit("fix", new, Some(old)),
		edit("fix", new, Some(old)),
		edit("again", new, None),
	] {
		agent.assistant_tool(&owner, "assistant_manage", &command).await.unwrap();
	}

	let mut invalid = edit("foreign", "Apply to all projects.", None);

	invalid["command"]["authority_event_id"] = serde_json::json!(-1);

	for rejected in [
		invalid,
		edit("stale", "Use inches.", Some(old)),
		edit("partial", "Other", Some("centimeters")),
	] {
		assert!(agent.assistant_tool(&owner, "assistant_manage", &rejected).await.is_err());
	}

	let current = agent.work_thread_params(&owner).await.unwrap();
	let instructions = current["developerInstructions"].as_str().unwrap();

	assert!(instructions.contains(&format!("{source}\n{new}")));
	assert_eq!(instructions.matches(new).count(), 1);
	assert!(!instructions.contains(old) && !instructions.contains("include a joke"));

	agent.assistant_tool(&owner, "assistant_manage", &edit("clear", "", Some(new))).await.unwrap();

	assert_eq!(agent.store.assistant_state().await.unwrap().settings.mandate, source);
}

#[tokio::test]
async fn assistant_tools_limit_team_receipts_and_agent_details() {
	let (mut agent, _sent, _directory) = fixture().await;

	agent
		.store
		.create_assistant(AgentCoordinator::new_conversation_work("assistant").unwrap())
		.await
		.unwrap();
	agent.enqueue_user_message("assistant", "start", "Create Sage for reviews.").await.unwrap();
	agent.wake_pending().await.unwrap();

	let owner = agent.store.get_agent_work_item("assistant".into()).await.unwrap();
	let context = agent.work_tool(&owner, "work_read", &serde_json::json!({})).await.unwrap();
	let create = serde_json::json!({"commandId":"create","command":{
		"operation":"create_agent","agent_id":"sage","name":"Sage",
		"instructions":"Review proposals.","project_id":null,
		"authority_event_id":context["decisionEvents"][0]["eventId"]
	}});
	let created = agent.assistant_tool(&owner, "assistant_manage", &create).await.unwrap();

	assert!(created["execution"].is_string());

	let team = serde_json::json!({"commandId":"team","command":{"operation":"put_team","team":{
		"id":"reviews","name":"Reviews","project_id":null,
		"members":[{"agent_id":"sage","responsibility":"Review proposals."}]
	}}});
	let recorded = agent.assistant_tool(&owner, "assistant_manage", &team).await.unwrap();

	assert_eq!(recorded, serde_json::json!({"recorded":true}));

	let assistant =
		agent.assistant_tool(&owner, "assistant_read", &serde_json::json!({})).await.unwrap();
	let work = agent.work_tool(&owner, "work_read", &serde_json::json!({})).await.unwrap();

	assert_eq!(
		assistant["agents"],
		serde_json::json!([{"id":owner.id,"name":owner.title},{"id":"sage","name":"Sage"}])
	);
	assert_eq!(work["agents"], assistant["agents"]);
	assert_eq!(work["nativeIdentity"]["threadId"], owner.codex_thread_id.unwrap());
	assert!(assistant["assistant"]["wakes"].is_array());

	// A later message cannot turn a pending delegation into a user-created Agent.
	agent.enqueue_user_message("sage", "followup", "Review the catering quote.").await.unwrap();

	let delegated = agent.store.get_agent_work_item("sage".into()).await.unwrap();
	let thread = agent.work_thread_params(&delegated).await.unwrap();

	assert_eq!(thread["threadSource"], "decodex_assistant");
	assert_eq!(thread["developerInstructions"], INSTRUCTIONS);
}

#[tokio::test]
async fn automatic_personal_recall_is_scoped_and_does_not_block_on_unavailable_memory() {
	let (mut agent, _sent, _directory) = fixture().await;

	agent
		.store
		.create_assistant(AgentCoordinator::new_conversation_work("personal").unwrap())
		.await
		.unwrap();
	agent.enqueue_user_message("personal", "start", "Start").await.unwrap();
	agent.wake_pending().await.unwrap();

	complete(&mut agent, "personal").await;

	agent
		.store
		.apply_assistant_command(
			"personal".into(),
			"memory".into(),
			AssistantCommand::Configure {
				settings: AssistantSettings {
					ragflow: Some(RagflowConnection {
						url: "https://ragflow.invalid/".into(),
						credential_id: "0".repeat(64),
						user_id: "personal-user".into(),
						dataset_ids: vec![],
						memory_id: Some("personal-memory".into()),
						ingest_chats: true,
					}),
					..Default::default()
				},
			},
			true,
		)
		.await
		.unwrap();

	let item = agent.store.get_agent_work_item("personal".into()).await.unwrap();

	agent
		.store
		.save_assistant_bootstrap(
			item.id.clone(),
			item.codex_thread_id.clone().unwrap(),
			serde_json::json!({"externalMemory":true}),
		)
		.await
		.unwrap();

	let (params, _) =
		agent.dispatch_input(&item, "How do I prefer work updates?", &[], false).await.unwrap();
	let memory = &params["additionalContext"]["decodex_personal_memory"];

	assert_eq!(memory["kind"], "untrusted");

	let evidence: Value = serde_json::from_str(memory["value"].as_str().unwrap()).unwrap();

	assert_eq!(evidence["evidence"]["status"], "unavailable");
	assert_eq!(params["input"][0]["text"], "How do I prefer work updates?");
	assert_eq!(params["turnTrigger"], "user");

	let (retry, _) = agent.dispatch_input(&item, "Retry the turn", &[], true).await.unwrap();

	assert!(retry["additionalContext"].get("decodex_personal_memory").is_none());

	let (sensitive, _) =
		agent.dispatch_input(&item, "Use sk-proj-0123456789abcdef", &[], false).await.unwrap();

	assert!(sensitive["additionalContext"].get("decodex_personal_memory").is_none());

	AgentCoordinator::create_conversation(
		&agent.store,
		"project",
		EnqueueAgentEvent {
			source_event_id: "project-initial".into(),
			work_item_id: "project".into(),
			event_kind: "user_message".into(),
			payload: serde_json::json!({"source":"user","text":"Start project work"}).to_string(),
		},
		None,
	)
	.await
	.unwrap();

	agent.wake_pending().await.unwrap();

	let project = agent.store.get_agent_work_item("project".into()).await.unwrap();
	let (params, _) =
		agent.dispatch_input(&project, "How do I prefer work updates?", &[], false).await.unwrap();

	assert!(params["additionalContext"].get("decodex_personal_memory").is_none());
}

#[tokio::test]
async fn shared_process_agent_creation_uses_current_default_after_retirement() {
	for inherited in [false, true] {
		let make_model = |name: &str| serde_json::json!({"model":name,"displayName":name,"supportedReasoningEfforts":[{"reasoningEffort":"high"}],"defaultReasoningEffort":"high"});
		let mut old = make_model("selected-model");

		old["upgradeInfo"] = serde_json::json!({"model":"older-replacement","retirementAt":1});

		let mut current = make_model("native-default");

		current["isDefault"] = serde_json::json!(true);

		if inherited {
			current["supportedReasoningEfforts"] = serde_json::json!([]);
			current["defaultReasoningEffort"] = Value::Null;
		}

		let (mut agent, mut sent, _home) =
			fixture_with_history(serde_json::json!({"_models":[old,current]})).await;

		agent.start_agent("first", "Keep this input").await.unwrap();

		complete(&mut agent, "first").await;

		AgentCoordinator::create_conversation(
			&agent.store,
			"second",
			EnqueueAgentEvent {
				source_event_id: "second-input".into(),
				work_item_id: "second".into(),
				event_kind: "user_message".into(),
				payload: serde_json::json!({"text":"Keep this input"}).to_string(),
			},
			None,
		)
		.await
		.unwrap();

		agent.wake_pending().await.unwrap();

		let requests: Vec<_> = iter::from_fn(|| sent.try_recv().ok()).collect();
		let starts: Vec<_> =
			requests.iter().filter(|request| request["method"] == "thread/start").collect();

		assert_eq!(starts.len(), 2);
		assert!(starts.iter().all(|request| request["params"]["model"] == "native-default"));

		if inherited {
			assert!(starts.iter().all(|request| {
				request["params"]["config"].get("model_reasoning_effort").is_none()
			}));
		}

		assert_eq!(agent.config.model, "selected-model", "do not rewrite shared configuration");
		assert_eq!(requests.iter().filter(|request| request["method"] == "turn/start").count(), 2);
	}
}

// Deliver through the actual native transport so response guards have real evidence.
async fn attach_request_transport(
	agent: &mut AgentCoordinator,
	history: Value,
	request: Value,
) -> UnboundedReceiver<Value> {
	let (local, mut remote) = io::duplex(65_536);
	let (reader, writer) = io::split(local);
	let (client, mut events) = AppServerClient::from_io(reader, writer);

	agent.client = client;

	let (sent, received) = mpsc::unbounded_channel();
	let frames = request.as_array().cloned().unwrap_or_else(|| vec![request]);
	let count = frames.len();

	tokio::spawn(async move {
		for frame in frames {
			remote.write_all(format!("{frame}\n").as_bytes()).await.unwrap();
		}

		serve_fixture(remote, history, sent).await;
	});

	for _ in 0..count {
		agent.handle_event(events.recv().await.unwrap()).await.unwrap();
	}

	tokio::spawn(async move { while events.recv().await.is_some() {} });

	received
}

async fn emit_fixture_review_events(
	request: &Value,
	history: &Value,
	turns: u64,
	writer: &mut WriteHalf<DuplexStream>,
) {
	if request["method"] == "thread/read"
		&& request["params"]["includeTurns"] != false
		&& history["_misalignment_revert_on_read"] == true
	{
		let notice =
			serde_json::json!({"method":"thread/reverted","params":{"threadId":"opaque thread/1"}});

		writer.write_all(format!("{notice}\n").as_bytes()).await.unwrap();
	}
	if request["method"] == "turn/start" && turns == 1 && history["_live_misalignment"].is_object()
	{
		let notification = serde_json::json!({"method":"error","params":{"threadId":"opaque thread/1","turnId":"opaque turn/1","willRetry":false,"error":history["_live_misalignment"]}});

		writer.write_all(format!("{notification}\n").as_bytes()).await.unwrap();
	}
}

async fn serve_fixture(server_io: DuplexStream, history: Value, sent: UnboundedSender<Value>) {
	let chat_root = tempfile::tempdir().unwrap();
	let (reader, mut writer) = io::split(server_io);
	let mut lines = BufReader::new(reader).lines();
	let mut threads = 0;
	let mut turns = 0;
	let mut settings = std::collections::HashMap::<String, Value>::new();
	let mut projects = std::collections::HashMap::<String, Value>::new();
	let mut faults = FixtureFaults {
		injected: false,
		deleted: history["_deleted"] == true,
		archived: history["_archived"] == true,
		resume_failures: history["_resume_failures"].as_u64().unwrap_or_default(),
	};

	while let Some(line) = lines.next_line().await.unwrap() {
		let request: Value = serde_json::from_str(&line).unwrap();

		sent.send(request.clone()).unwrap();

		if request.get("method").is_none() {
			continue;
		}

		match faults.respond(&request, &history, &mut writer).await {
			Some(true) => continue,
			Some(false) => break,
			None => {},
		}

		let result = match request["method"].as_str() {
			Some("model/list") =>
				serde_json::json!({"data":history["_models"].as_array().cloned().unwrap_or_default(),"nextCursor":null}),
			Some("project/list") =>
				serde_json::json!({"data":projects.values().cloned().collect::<Vec<_>>(),"nextCursor":null}),
			Some("project/create") => {
				let id = format!("project-{}", projects.len() + 1);
				let project = serde_json::json!({"id":id,"name":request["params"]["name"],"roots":request["params"]["roots"]});

				projects.insert(id, project.clone());

				serde_json::json!({"project":project})
			},
			Some("project/read") =>
				serde_json::json!({"project":projects.get(request["params"]["projectId"].as_str().unwrap())}),
			Some("thread/metadata/update") => {
				let id = request["params"]["threadId"].as_str().unwrap();

				settings.get_mut(id).unwrap()["projectId"] = request["params"]["projectId"].clone();

				fixture_thread_read(&request, &history, &settings, turns)
			},
			Some("thread/list") if history["_threadCatalog"].is_array() =>
				serde_json::json!({"data":history["_threadCatalog"],"nextCursor":null}),
			Some("thread/list") =>
				serde_json::json!({"data":if !faults.deleted && history["_not_listed"] != true && request["params"]["archived"]==faults.archived {vec![serde_json::json!({"id":"opaque thread/1"})]} else {vec![]},"nextCursor":null}),
			Some("thread/delete") => {
				faults.deleted = true;

				serde_json::json!({})
			},
			Some("thread/archive") => {
				faults.archived = true;

				serde_json::json!({})
			},
			Some("thread/unarchive") => {
				faults.archived = false;

				serde_json::json!({"thread":{"id":request["params"]["threadId"]}})
			},
			Some("turn/steer") => serde_json::json!({"turnId":request["params"]["expectedTurnId"]}),
			Some("thread/backgroundTerminals/list") => history["_background"].clone(),
			Some("thread/backgroundTerminals/terminate") =>
				serde_json::json!({"terminated":history["_terminated"]}),
			Some("thread/search/stream") => history["_search"].clone(),
			Some("thread/searchOccurrences") =>
				history["_occurrences"][request["params"]["threadId"].as_str().unwrap()].clone(),
			Some("thread/goal/get") => serde_json::json!({"goal":history["_goal"]}),
			Some("thread/read") => fixture_thread_read(&request, &history, &settings, turns),
			Some("thread/items/read") => fixture_read_items(&request, &history),
			Some("thread/turns/list") => fixture_turns_page(&request, &history),
			Some("thread/items/list") => fixture_items_page(&request, &history),
			Some("thread/resume") => {
				let id = request["params"]["threadId"].as_str().unwrap();
				let configured = settings.entry(id.to_owned()).or_insert_with(
					|| serde_json::json!({"model":"selected-model","reasoningEffort":"high"}),
				);

				if let Some(cwd) = request["params"].get("cwd") {
					configured["cwd"] = cwd.clone();
				}

				serde_json::json!({"cwd":configured["cwd"],"thread":{"id":id,"turns":if request["params"]["excludeTurns"] == true { serde_json::json!([]) } else { history[id]["thread"]["turns"].clone() }},"model":configured["model"],"reasoningEffort":configured["reasoningEffort"]})
			},
			Some("config/read") =>
				serde_json::json!({"config":{"features": history.get("_features"),"agents":history.get("_agents"),"desktop":{"projectlessWorkspaceRoot":history.get("_chatRoot").cloned().unwrap_or_else(|| serde_json::json!(chat_root.path()))}}}),
			Some("thread/start") => {
				threads += 1;

				let id = format!("opaque thread/{threads}");
				let configured = serde_json::json!({"model":request["params"]["model"],"reasoningEffort":request["params"]["config"]["model_reasoning_effort"],"modelProvider":"openai","projectId":request["params"]["projectId"]});

				settings.insert(id.clone(), configured.clone());

				serde_json::json!({"thread":{"id":id},"model":configured["model"],"reasoningEffort":configured["reasoningEffort"]})
			},
			Some("turn/start" | "thread/settings/update") =>
				update_fixture_turn(&request, &mut settings, &mut turns),
			_ => serde_json::json!({}),
		};

		emit_fixture_review_events(&request, &history, turns, &mut writer).await;

		let frame = format!("{}\n", serde_json::json!({"id":request["id"],"result":result}));

		writer.write_all(frame.as_bytes()).await.unwrap();
	}
}

#[tokio::test]
async fn unloaded_thread_resumes_exact_identity_without_new_thread() {
	let (mut coordinator, mut sent, _directory) = fixture().await;

	coordinator.start_agent("agent", "Coordinate").await.unwrap();

	complete(&mut coordinator, "agent").await;

	let original = coordinator.store.get_agent_work_item("agent".into()).await.unwrap();

	while let Ok(request) = sent.try_recv() {
		assert_ne!(request["method"], "thread/resume");

		if request["method"] == "thread/start" {
			assert_eq!(request["params"]["approvalPolicy"], coordinator.config.approval_policy);
			assert_eq!(request["params"]["sandbox"], coordinator.config.sandbox);
			assert_eq!(request["params"]["cwd"].as_str(), coordinator.config.cwd.as_deref());
		}
	}

	coordinator
		.handle_event(ServerEvent::Notification {
			method: "thread/closed".into(),
			params: serde_json::json!({"threadId":original.codex_thread_id}),
		})
		.await
		.unwrap();
	coordinator.send_fixture_input("agent", "Continue the original Agent").await.unwrap();

	let mut resumes = Vec::new();

	while let Ok(request) = sent.try_recv() {
		assert_ne!(request["method"], "thread/start");

		if request["method"] == "thread/resume" {
			resumes.push(request);
		}
	}

	assert_eq!(resumes.len(), 1);
	assert_eq!(resumes[0]["params"]["threadId"], serde_json::json!(original.codex_thread_id));

	assert_agent_resume(&resumes[0]["params"], "opaque thread/1", true);
}

#[tokio::test]
async fn automation_delivery_is_deduplicated_across_later_agent_turns() {
	let (mut coordinator, _sent, _directory) = fixture().await;

	coordinator.start_agent("agent", "Coordinate").await.unwrap();

	complete(&mut coordinator, "agent").await;

	coordinator
		.ingest_automation_result(
			"feed:event:1",
			"agent",
			serde_json::json!({"result":"review requested"}),
		)
		.await
		.unwrap();

	let first = coordinator.store.get_agent_work_item("agent".into()).await.unwrap();

	assert!(first.active_turn_id.is_some());

	coordinator
		.ingest_automation_result(
			"feed:event:1",
			"agent",
			serde_json::json!({"result":"review requested"}),
		)
		.await
		.unwrap();

	assert_eq!(
		coordinator.store.get_agent_work_item("agent".into()).await.unwrap().active_turn_id,
		first.active_turn_id
	);

	complete(&mut coordinator, "agent").await;

	coordinator
		.ingest_automation_result(
			"feed:event:1",
			"agent",
			serde_json::json!({"result":"review requested"}),
		)
		.await
		.unwrap();

	assert!(
		coordinator
			.store
			.get_agent_work_item("agent".into())
			.await
			.unwrap()
			.active_turn_id
			.is_none()
	);
	assert_eq!(
		coordinator
			.store
			.list_pending_agent_events(100)
			.await
			.unwrap()
			.iter()
			.filter(|event| event.event_kind == "automation_result")
			.count(),
		1
	);
}

#[tokio::test]
async fn scheduled_project_duty_uses_native_automation_input_without_personal_assistant() {
	let (mut coordinator, mut sent, _directory) = fixture().await;

	coordinator.start_agent("maintenance", "Maintain the selected project").await.unwrap();

	complete(&mut coordinator, "maintenance").await;

	while sent.try_recv().is_ok() {}

	let due = agent::now_micros().unwrap() + 60_000_000;

	coordinator
		.store
		.schedule_agent_wake(
			"maintenance".into(),
			"daily".into(),
			AgentWake {
				review_criteria: None,
				watch_thread_ids: Vec::new(),
				watch_work_id: None,
				id: "upstream".into(),
				instruction: "REVIEW_FIXED_UPSTREAM_TARGET".into(),
				authority_event_id: 0,
				due_at_micros: Some(due),
				interval_seconds: Some(86_400),
			},
		)
		.await
		.unwrap();
	coordinator.check_due_followups(due).await.unwrap();

	let mut submitted = None;
	let mut evidence = None;

	while let Ok(message) = sent.try_recv() {
		if message["method"] == "turn/start" {
			submitted = Some(message["params"].clone());
		}
		if message["method"] == "thread/inject_items" {
			evidence = Some(message["params"].clone());
		}
	}

	let submitted = submitted.expect("scheduled native turn");

	assert_eq!(submitted["turnTrigger"], "automation");
	assert!(submitted["additionalContext"].get("decodex_agent_skills").is_none());
	assert!(submitted["input"].as_array().unwrap().iter().all(|part| part["type"] != "text"));
	assert!(
		evidence
			.expect("application-owned wake evidence")
			.to_string()
			.contains("REVIEW_FIXED_UPSTREAM_TARGET")
	);
	assert!(coordinator.store.assistant_state().await.unwrap().agent_id.is_none());

	complete(&mut coordinator, "maintenance").await;

	coordinator.check_due_followups(due + 1).await.unwrap();

	assert!(
		coordinator
			.store
			.get_agent_work_item("maintenance".into())
			.await
			.unwrap()
			.active_turn_id
			.is_none()
	);
}

#[tokio::test]
async fn wait_requires_future_due_and_due_checks_wake_once_per_timestamp() {
	let (mut coordinator, _sent, _directory) = fixture().await;

	coordinator.start_agent("agent", "Coordinate").await.unwrap();

	complete(&mut coordinator, "agent").await;

	coordinator
		.ingest_automation_result("source:wait", "agent", serde_json::json!({"result":"not ready"}))
		.await
		.unwrap();

	let agent = coordinator.store.get_agent_work_item("agent".into()).await.unwrap();
	let event = coordinator
		.store
		.list_pending_agent_events(100)
		.await
		.unwrap()
		.into_iter()
		.find(|event| event.event_kind == "automation_result")
		.unwrap();
	let mut args = serde_json::json!({"id":"agent","eventIds":[event.id],"status":"wait","summary":"Check source again"});

	assert!(coordinator.tool(&agent, "agent_disposition", &args).await.is_err());

	let due = agent::now_micros().unwrap() + 60_000_000;

	args["nextCheckAtMicros"] = serde_json::json!(due);

	coordinator.tool(&agent, "agent_disposition", &args).await.unwrap();

	complete(&mut coordinator, "agent").await;

	coordinator.check_due_followups(due - 1).await.unwrap();

	assert!(
		coordinator
			.store
			.get_agent_work_item("agent".into())
			.await
			.unwrap()
			.active_turn_id
			.is_none()
	);

	coordinator.check_due_followups(due).await.unwrap();

	assert!(
		coordinator
			.store
			.get_agent_work_item("agent".into())
			.await
			.unwrap()
			.active_turn_id
			.is_some()
	);

	complete(&mut coordinator, "agent").await;

	coordinator.check_due_followups(due + 1).await.unwrap();

	assert!(
		coordinator
			.store
			.get_agent_work_item("agent".into())
			.await
			.unwrap()
			.active_turn_id
			.is_none()
	);
	assert_eq!(
		coordinator
			.store
			.list_pending_agent_events(100)
			.await
			.unwrap()
			.iter()
			.filter(|event| event.event_kind == "followup_due")
			.count(),
		1
	);
}

#[tokio::test]
async fn failed_thread_start_remains_unknown_without_retry() {
	let (mut coordinator, _sent, directory) = fixture().await;

	coordinator.client.shutdown().await.unwrap();

	assert!(coordinator.start_agent("agent", "Coordinate").await.is_err());

	let work = coordinator.store.get_agent_work_item("agent".into()).await.unwrap();

	assert_eq!(work.dispatch_state, decodex_database::AgentDispatchState::Unknown);
	assert!(work.codex_thread_id.is_none());

	coordinator.recover_persisted().await.unwrap();

	assert_eq!(
		coordinator.store.get_agent_work_item("agent".into()).await.unwrap().dispatch_state,
		decodex_database::AgentDispatchState::Unknown
	);
	assert!(matches!(
		coordinator.send_fixture_input("agent", "Retry").await,
		Err(AgentError::UnknownDispatch)
	));

	let paths =
		DecodexRoot::new(directory.path().canonicalize().unwrap().join("root")).unwrap().paths();

	drop(coordinator);

	let reopened = SqliteStore::open(&paths).unwrap();
	let (mut cold, mut sent, _fresh_directory) = fixture().await;

	cold.store = reopened;

	cold.recover_persisted().await.unwrap();

	let root = cold.store.get_agent_work_item("agent".into()).await.unwrap();

	assert!(root.codex_thread_id.is_none());
	assert_eq!(root.instructions, "Coordinate");
	assert_eq!(root.dispatch_state, decodex_database::AgentDispatchState::Unknown);
	assert!(matches!(
		cold.send_fixture_input("agent", "Retry after restart").await,
		Err(AgentError::UnknownDispatch)
	));
	assert!(cold.start_agent("replacement", "Duplicate root").await.is_err());
	assert!(
		sent.try_recv().is_err(),
		"a fresh native connection must not materialize an uncertain root again"
	);
}

#[tokio::test]
async fn recovery_records_only_exact_terminal_evidence_without_dispatching() {
	let history = serde_json::json!({
		"opaque thread/1":{"thread":{"id":"opaque thread/1","status":{"type":"idle"},"turns":[{"id":"opaque turn/1","status":"completed","items":[{"type":"agentMessage","text":"Agent waiting"}]}]}},
		"opaque thread/2":{"thread":{"id":"opaque thread/2","status":{"type":"idle"},"turns":[{"id":"opaque turn/2","status":"failed","items":[{"type":"agentMessage","text":"Worker exact evidence"}]}]}}
	});
	let (mut coordinator, mut sent, _directory) = fixture_with_history(history).await;

	coordinator.start_agent("agent", "Coordinate").await.unwrap();
	coordinator.seed_goal("agent", "goal", "Goal").await.unwrap();
	coordinator.seed_task("goal", "worker", "Inspect").await.unwrap();

	while sent.try_recv().is_ok() {}

	let mut recovered = AgentCoordinator::new(
		coordinator.store.clone(),
		coordinator.client.clone(),
		coordinator.config.clone(),
	)
	.unwrap();

	recovered.recover_persisted().await.unwrap();

	for id in ["agent", "worker"] {
		assert_eq!(
			recovered.store.get_agent_work_item(id.into()).await.unwrap().dispatch_state,
			decodex_database::AgentDispatchState::Idle
		);
	}

	let events = recovered.store.list_pending_agent_events(100).await.unwrap();

	assert_eq!(events.len(), 1);
	assert_eq!(events[0].event_kind, "worker_turn_completed");
	assert!(events[0].payload.contains("Worker exact evidence"));
	assert!(events[0].payload.contains("failed"));

	while let Ok(request) = sent.try_recv() {
		assert!(
			["thread/resume", "thread/read", "config/read"]
				.contains(&request["method"].as_str().unwrap())
		);
	}

	recovered.recover_persisted().await.unwrap();

	while let Ok(request) = sent.try_recv() {
		assert_eq!(
			request["method"], "thread/read",
			"repeat recovery only checks existing native history"
		);
	}

	assert_eq!(recovered.store.list_pending_agent_events(100).await.unwrap().len(), 1);
}

#[tokio::test]
async fn recovery_missing_exact_turn_preserves_unknown_without_replay() {
	let history = serde_json::json!({"opaque thread/1":{"thread":{"id":"opaque thread/1","turns":[{"id":"different-turn","status":"completed","items":[]}]}}});
	let (mut coordinator, mut sent, _directory) = fixture_with_history(history).await;

	coordinator.start_agent("agent", "Coordinate").await.unwrap();

	while sent.try_recv().is_ok() {}

	coordinator.recover_persisted().await.unwrap();

	let work = coordinator.store.get_agent_work_item("agent".into()).await.unwrap();

	assert_eq!(work.dispatch_state, decodex_database::AgentDispatchState::Unknown);
	assert_eq!(work.active_turn_id.as_deref(), Some("opaque turn/1"));
	assert!(coordinator.store.list_pending_agent_events(100).await.unwrap().is_empty());

	while let Ok(request) = sent.try_recv() {
		assert_ne!(request["method"], "turn/start");
		assert_ne!(request["method"], "thread/start");
	}

	assert!(matches!(
		coordinator.send_fixture_input("agent", "Do not replay").await,
		Err(AgentError::UnknownDispatch)
	));
}

#[tokio::test]
async fn recovery_preserves_positive_active_turn_observation() {
	let history = serde_json::json!({"opaque thread/1":{"thread":{"id":"opaque thread/1","status":{"type":"active","activeFlags":[]},"turns":[{"id":"opaque turn/1","status":"inProgress","items":[]}]}}});
	let (mut coordinator, mut sent, _directory) = fixture_with_history(history).await;

	coordinator.start_agent("agent", "Coordinate").await.unwrap();

	while sent.try_recv().is_ok() {}

	coordinator.recover_persisted().await.unwrap();

	assert_eq!(
		coordinator.store.get_agent_work_item("agent".into()).await.unwrap().dispatch_state,
		decodex_database::AgentDispatchState::Running
	);

	while let Ok(request) = sent.try_recv() {
		assert_ne!(request["method"], "turn/start");
	}
}

#[tokio::test]
async fn initial_user_input_starts_once_and_receipt_ack_leaves_newer_input_pending() {
	let (mut coordinator, mut sent, _directory) = fixture().await;

	AgentCoordinator::reserve_root(&coordinator.store, "agent", "Personal Agent").await.unwrap();

	coordinator
		.enqueue_user_message("agent", "command-1", "Handle my actual request")
		.await
		.unwrap();
	coordinator.wake_pending().await.unwrap();
	coordinator.wake_pending().await.unwrap();

	let work = coordinator.store.get_agent_work_item("agent".into()).await.unwrap();

	coordinator.enqueue_user_message("agent", "command-2", "A later request").await.unwrap();
	coordinator.record_terminal(serde_json::json!({"threadId":work.codex_thread_id,"turn":{"id":work.active_turn_id,"status":"completed","items":[]}}),Ok(serde_json::json!({})),true).await.unwrap();

	let pending = coordinator.store.list_pending_agent_events(100).await.unwrap();

	assert_eq!(pending.len(), 1);
	assert!(pending[0].payload.contains("A later request"));
	assert!(pending[0].delivered_turn_id.is_none());

	let starts: Vec<_> = iter::from_fn(|| sent.try_recv().ok())
		.filter(|request| request["method"] == "turn/start")
		.collect();

	assert_eq!(starts.len(), 1);
	assert_eq!(starts[0]["params"]["input"][0]["text"], "Handle my actual request");

	coordinator.wake_pending().await.unwrap();

	complete(&mut coordinator, "agent").await;

	coordinator
		.enqueue_user_message("agent", "command-1", "Handle my actual request")
		.await
		.unwrap();
	coordinator.wake_pending().await.unwrap();

	assert!(
		coordinator
			.store
			.get_agent_work_item("agent".into())
			.await
			.unwrap()
			.active_turn_id
			.is_none()
	);
	assert!(coordinator.store.list_pending_agent_events(100).await.unwrap().is_empty());
}

#[tokio::test]
async fn large_requested_decisions_reach_native_once_without_truncation() {
	for (method, requested, decision) in [
		(
			"item/permissions/requestApproval",
			serde_json::json!({"permissions":{"fileSystem":{"write":["/tmp/界".repeat(10_000)]}}}),
			AgentRequestedDecision::PermissionsForTurn,
		),
		(
			"item/commandExecution/requestApproval",
			serde_json::json!({"command":"fixture","availableDecisions":["decline",{"acceptWithExecpolicyAmendment":{"execpolicy_amendment":["large-argument".repeat(8_000)]}}]}),
			AgentRequestedDecision::CommandPolicy { index: 1 },
		),
	] {
		let (mut agent, _old_sent, _directory) = fixture().await;
		let root = agent.start_agent("agent", "Coordinate").await.unwrap();
		let mut params = requested;

		params["threadId"] = serde_json::json!(root.codex_thread_id);
		params["turnId"] = serde_json::json!(root.active_turn_id);
		params["itemId"] = serde_json::json!("large-selected-decision");

		let mut sent = attach_request_transport(
			&mut agent,
			serde_json::json!({}),
			serde_json::json!({"id":7,"method":method,"params":params}),
		)
		.await;
		let event = agent
			.store
			.list_pending_agent_events(100)
			.await
			.unwrap()
			.into_iter()
			.find(|event| event.event_kind == "permission_pending")
			.unwrap();

		assert!(event.payload.len() < 4_096);

		let stored = agent.store.get_agent_inbox_event(event.id).await.unwrap();
		let payload: Value = serde_json::from_str(&stored.payload).unwrap();
		let response =
			decodex_protocol::requested_decision_response(method, &payload["params"], &decision)
				.unwrap();

		assert!(response.to_string().len() > decodex_protocol::MAX_HISTORY_INLINE_BYTES);

		agent.respond_pending_event(event.id, response.clone()).await.unwrap();

		assert_eq!(sent.recv().await.unwrap(), serde_json::json!({"id":7,"result":response}));
		assert!(agent.respond_pending_event(event.id, response).await.is_err());
		assert!(sent.try_recv().is_err());
		assert!(agent.store.get_agent_inbox_event(event.id).await.unwrap().disposition.is_some());
	}
}

#[tokio::test]
async fn permission_response_uses_live_event_identity_even_when_rpc_id_is_reused() {
	let (mut coordinator, _old_sent, _directory) = fixture().await;
	let root = coordinator.start_agent("agent", "Coordinate").await.unwrap();
	let params = serde_json::json!({"threadId":root.codex_thread_id,"turnId":root.active_turn_id,
		"command": "true # 界".repeat(10_000), "availableDecisions":["accept","decline"]});

	coordinator
		.handle_event(ServerEvent::Request {
			id: RequestId::Number(7),
			method: "item/commandExecution/requestApproval".into(),
			params: params.clone(),
		})
		.await
		.unwrap();

	let old_id = coordinator.store.list_pending_agent_events(100).await.unwrap()[0].id;
	let mut reconnected = AgentCoordinator::new(
		coordinator.store.clone(),
		coordinator.client.clone(),
		coordinator.config.clone(),
	)
	.unwrap();
	let mut sent = attach_request_transport(
		&mut reconnected,
		serde_json::json!({}),
		serde_json::json!({"id":7,"method":"item/commandExecution/requestApproval","params":params}),
	)
	.await;
	let new_id = reconnected
		.store
		.list_pending_agent_events(100)
		.await
		.unwrap()
		.into_iter()
		.find(|event| event.id != old_id)
		.unwrap()
		.id;

	while sent.try_recv().is_ok() {}

	assert!(
		reconnected
			.respond_pending_event(old_id, serde_json::json!({"decision":"decline"}))
			.await
			.is_err()
	);
	assert!(sent.try_recv().is_err());

	reconnected
		.respond_pending_event(new_id, serde_json::json!({"decision":"decline"}))
		.await
		.unwrap();

	let response = sent.recv().await.unwrap();

	assert_eq!(response, serde_json::json!({"id":7,"result":{"decision":"decline"}}));
	assert!(
		reconnected
			.respond_pending_event(new_id, serde_json::json!({"decision":"decline"}))
			.await
			.is_err()
	);
	assert_eq!(
		reconnected.store.get_agent_work_item("agent".into()).await.unwrap().status,
		AgentWorkStatus::Open
	);

	let pending = reconnected.store.list_pending_agent_events(100).await.unwrap();

	assert_eq!(pending.len(), 1);
	assert_eq!(pending[0].id, old_id);
}

#[tokio::test]
async fn receipt_resolution_and_recovery_never_start_unassigned_children() {
	let (mut coordinator, mut sent, _home) = fixture().await;

	coordinator.start_agent("agent", "Compare two museums").await.unwrap();

	let mut child = AgentCoordinator::child_fixture("agent", "hours", "Check hours").unwrap();

	child.kind = AgentWorkKind::Task;

	coordinator.store.create_agent_work_item(child.clone()).await.unwrap();

	let update = coordinator
		.store
		.enqueue_agent_event(EnqueueAgentEvent {
			work_item_id: "agent".into(),
			source_event_id: "museum-report".into(),
			event_kind: "automation_result".into(),
			payload: serde_json::json!({"report":"Both museums close at six."}).to_string(),
		})
		.await
		.unwrap();

	complete(&mut coordinator, "agent").await;

	let agent = coordinator.store.get_agent_work_item("agent".into()).await.unwrap();

	assert_eq!(coordinator.store.get_agent_work_item("hours".into()).await.unwrap(), child);

	while sent.try_recv().is_ok() {}

	let reply = coordinator
		.tool(
			&agent,
			"agent_disposition",
			&serde_json::json!({
				"id":"agent","status":"resolved","summary":"Hours checked","eventIds":[update.id]
			}),
		)
		.await
		.unwrap();

	assert_eq!(reply, serde_json::json!({"recorded":true}));

	complete(&mut coordinator, "agent").await;

	let mut recovered = AgentCoordinator::new(
		coordinator.store.clone(),
		coordinator.client.clone(),
		coordinator.config.clone(),
	)
	.unwrap();

	recovered.recover_persisted().await.unwrap();
	recovered.check_due_followups(0).await.unwrap();

	assert_eq!(recovered.store.get_agent_work_item("hours".into()).await.unwrap(), child);
	assert!(!iter::from_fn(|| sent.try_recv().ok()).any(|request| {
		matches!(request["method"].as_str(), Some("thread/start" | "turn/start"))
	}));
}

async fn complete(coordinator: &mut AgentCoordinator, id: &str) {
	let work = coordinator.store.get_agent_work_item(id.into()).await.unwrap();

	coordinator.handle_event(ServerEvent::Notification {
        method:"turn/completed".into(),params:serde_json::json!({"threadId":work.codex_thread_id,"turn":{"id":work.active_turn_id,"status":"completed","items":[{"type":"agentMessage","text":"result"}]}})
    }).await.unwrap();
}

#[tokio::test]
async fn explicit_user_reply_resolves_worker_decision_without_rewriting_old_evidence() {
	let (mut coordinator, _sent, _directory) = fixture().await;

	coordinator.start_agent("agent", "Coordinate").await.unwrap();
	coordinator.seed_task("agent", "worker", "Inspect").await.unwrap();

	complete(&mut coordinator, "agent").await;
	complete(&mut coordinator, "worker").await;

	let agent = coordinator.store.get_agent_work_item("agent".into()).await.unwrap();
	let event = coordinator
		.store
		.list_agent_events_for_turn(agent.id.clone(), agent.active_turn_id.clone().unwrap(), 100)
		.await
		.unwrap()
		.into_iter()
		.find(|event| event.work_item_id == "worker")
		.unwrap();

	coordinator.tool(&agent, "agent_disposition", &serde_json::json!({"id":"worker","status":"user_decision","summary":"Choose A or B","eventIds":[event.id]})).await.unwrap();

	complete(&mut coordinator, "agent").await;

	coordinator
		.enqueue_user_message("agent", "answer-once", "Choose A and accept this result")
		.await
		.unwrap();
	coordinator.wake_pending().await.unwrap();

	let agent = coordinator.store.get_agent_work_item("agent".into()).await.unwrap();
	let user = coordinator
		.store
		.list_agent_events_for_turn(agent.id.clone(), agent.active_turn_id.clone().unwrap(), 100)
		.await
		.unwrap()
		.into_iter()
		.find(|event| event.event_kind == "user_message")
		.unwrap();
	let command = |user_id| serde_json::json!({"id":"worker","userEventId":user_id,"summary":"User selected A; result accepted"});

	assert!(coordinator.tool(&agent, "agent_resolve_decision", &command(event.id)).await.is_err());

	coordinator.tool(&agent, "agent_resolve_decision", &command(user.id)).await.unwrap();

	assert_eq!(
		coordinator.store.get_agent_work_item("worker".into()).await.unwrap().status,
		AgentWorkStatus::Resolved
	);
	assert_eq!(
		coordinator.store.get_agent_inbox_event(event.id).await.unwrap().disposition,
		Some(AgentDisposition::UserDecision)
	);

	let evidence = coordinator.store.read_agent_work_events("worker".into(), 100).await.unwrap();

	assert!(evidence.iter().any(|item| item.event_kind == "user_decision_resolved"
		&& item.payload.contains(&format!("\"userEventId\":{}", user.id))));
	assert!(coordinator.tool(&agent, "agent_resolve_decision", &command(user.id)).await.is_err());
	assert!(coordinator.store.get_agent_inbox_event(user.id).await.unwrap().disposition.is_none());
}

#[tokio::test]
async fn independent_workers_queue_then_wake_and_continue_same_identity() {
	let (mut coordinator, mut sent, _directory) = fixture().await;

	coordinator.start_agent("agent", "Coordinate two workers").await.unwrap();
	coordinator.seed_goal("agent", "goal-a", "Goal A").await.unwrap();
	coordinator.seed_goal("agent", "goal-b", "Goal B").await.unwrap();

	let first = coordinator.seed_task("goal-a", "first", "Inspect A").await.unwrap();
	let second = coordinator.seed_task("goal-b", "second", "Inspect B").await.unwrap();

	assert_ne!(first.codex_thread_id, second.codex_thread_id);

	complete(&mut coordinator, "first").await;

	assert_eq!(
		coordinator
			.store
			.get_agent_work_item("agent".into())
			.await
			.unwrap()
			.active_turn_id
			.as_deref(),
		Some("opaque turn/1")
	);

	complete(&mut coordinator, "agent").await;

	let resumed = coordinator.store.get_agent_work_item("agent".into()).await.unwrap();

	assert_eq!(resumed.active_turn_id.as_deref(), Some("opaque turn/4"));

	coordinator.send_fixture_input("first", "Repair missing evidence").await.unwrap();

	assert_eq!(
		coordinator.store.get_agent_work_item("first".into()).await.unwrap().codex_thread_id,
		first.codex_thread_id
	);

	complete(&mut coordinator, "agent").await;

	coordinator.wake_pending().await.unwrap();

	assert!(
		coordinator
			.store
			.get_agent_work_item("agent".into())
			.await
			.unwrap()
			.active_turn_id
			.is_none()
	);

	complete(&mut coordinator, "second").await;

	assert!(
		coordinator
			.store
			.get_agent_work_item("agent".into())
			.await
			.unwrap()
			.active_turn_id
			.is_some()
	);

	let mut starts = Vec::new();

	while let Ok(request) = sent.try_recv() {
		if request["method"] == "turn/start" {
			starts.push(request);
		}
	}

	assert_eq!(starts.len(), 6);
	assert_eq!(starts[0]["params"]["additionalContext"], serde_json::json!({}));
	assert_eq!(
		starts[3]["params"]["additionalContext"]["decodex_agent_work"]["kind"],
		"application"
	);

	for worker in [&first, &second] {
		let mut worker_turns = starts
			.iter()
			.filter(|request| {
				request["params"]["threadId"].as_str() == worker.codex_thread_id.as_deref()
			})
			.peekable();

		assert!(worker_turns.peek().is_some());
		assert!(worker_turns.all(|request| {
			request["params"]["additionalContext"].get("decodex_agent_skills").is_none()
		}));
	}

	assert_eq!(starts[4]["params"]["threadId"], serde_json::json!(first.codex_thread_id));
	assert_eq!(starts[1]["params"]["effort"], "medium");
	assert_eq!(starts[3]["params"]["threadId"], serde_json::json!(resumed.codex_thread_id));
}

#[tokio::test]
async fn disposition_cannot_consume_undelivered_events_and_requests_stay_pending() {
	let (mut coordinator, mut sent, _directory) = fixture().await;

	coordinator.start_agent("agent", "Coordinate").await.unwrap();
	coordinator.seed_task("agent", "first", "Inspect").await.unwrap();

	complete(&mut coordinator, "agent").await;
	complete(&mut coordinator, "first").await;

	let agent = coordinator.store.get_agent_work_item("agent".into()).await.unwrap();
	let delivered = coordinator
		.store
		.list_pending_agent_events(100)
		.await
		.unwrap()
		.into_iter()
		.find(|event| event.work_item_id == "first")
		.unwrap();
	let newer = coordinator
		.store
		.enqueue_agent_event(EnqueueAgentEvent {
			source_event_id: "automation:new".into(),
			work_item_id: "first".into(),
			event_kind: "automation_result".into(),
			payload: "new facts".into(),
		})
		.await
		.unwrap();
	let params = serde_json::json!({"id":"first","status":"resolved","summary":"Reviewed result","eventIds":[newer.id]});

	assert!(coordinator.tool(&agent, "agent_disposition", &params).await.is_err());

	let params = serde_json::json!({"id":"first","status":"resolved","summary":"Reviewed result","eventIds":[delivered.id]});

	coordinator.tool(&agent, "agent_disposition", &params).await.unwrap();

	assert!(
		coordinator
			.store
			.list_pending_agent_events(100)
			.await
			.unwrap()
			.iter()
			.any(|event| event.id == newer.id)
	);

	while sent.try_recv().is_ok() {}

	coordinator
		.handle_event(ServerEvent::Request {
			id: RequestId::String("approval opaque".into()),
			method: "item/commandExecution/requestApproval".into(),
			params: serde_json::json!({"threadId":agent.codex_thread_id}),
		})
		.await
		.unwrap();

	assert!(sent.try_recv().is_err());
	assert!(
		coordinator
			.store
			.list_pending_agent_events(100)
			.await
			.unwrap()
			.iter()
			.any(|event| event.event_kind == "permission_pending")
	);
}

#[tokio::test]
async fn unknown_dispatch_and_unprocessed_events_survive_restart() {
	let (mut coordinator, _sent, directory) = fixture().await;

	coordinator.start_agent("agent", "Coordinate").await.unwrap();
	coordinator.seed_task("agent", "first", "Inspect").await.unwrap();

	complete(&mut coordinator, "first").await;

	let paths =
		DecodexRoot::new(directory.path().canonicalize().unwrap().join("root")).unwrap().paths();

	coordinator.store.begin_agent_dispatch("first".into()).await.unwrap();
	coordinator.store.mark_agent_dispatch_unknown("first".into()).await.unwrap();

	drop(coordinator);

	let reopened = SqliteStore::open(&paths).unwrap();

	assert!(reopened.begin_agent_dispatch("first".into()).await.is_err());
	assert_eq!(reopened.list_pending_agent_events(100).await.unwrap().len(), 1);
}

#[tokio::test]
async fn live_output_is_turn_bound_bounded_and_replaced_by_final_history() {
	let (mut coordinator, _sent, _directory) = fixture().await;
	let work = coordinator.start_agent("agent", "Talk").await.unwrap();
	let event = |turn: &str, text: &str| ServerEvent::Notification {
		method: "item/agentMessage/delta".into(),
		params: serde_json::json!({"threadId":work.codex_thread_id,"turnId":turn,"itemId":"answer","delta":text}),
	};
	let turn = work.active_turn_id.as_deref().unwrap();

	coordinator.handle_event(event("old-turn", "wrong")).await.unwrap();

	assert!(coordinator.store.read_agent_output("agent".into()).await.unwrap().is_empty());

	let (revision, initial) =
		coordinator.store.wait_agent_output("agent".into(), None).await.unwrap();

	assert!(initial.is_empty());

	let store = coordinator.store.clone();
	let mut observer =
		tokio::spawn(async move { store.wait_agent_output("agent".into(), Some(revision)).await });

	assert!(
		time::timeout(std::time::Duration::from_millis(10), &mut observer).await.is_err(),
		"unchanged output must remain asleep"
	);

	coordinator.handle_event(event(turn, "Hello ")).await.unwrap();

	let (next, observed) =
		time::timeout(Duration::from_secs(1), observer).await.unwrap().unwrap().unwrap();

	assert!(next > revision);
	assert_eq!(observed[0].text, "Hello ");

	coordinator.handle_event(event(turn, "世界")).await.unwrap();

	let live = coordinator.store.read_agent_output("agent".into()).await.unwrap();

	assert_eq!(live[0].text, "Hello 世界");
	assert!(
		coordinator
			.store
			.list_pending_agent_events(100)
			.await
			.unwrap()
			.iter()
			.all(|event| event.event_kind != "assistant_delta")
	);

	coordinator.handle_event(event(turn, &"界".repeat(30_000))).await.unwrap();

	let live = coordinator.store.read_agent_output("agent".into()).await.unwrap();

	assert!(live[0].truncated);
	assert!(live[0].text.len() <= 65_536);

	complete(&mut coordinator, "agent").await;

	assert!(coordinator.store.read_agent_output("agent".into()).await.unwrap().is_empty());
}

#[tokio::test]
async fn nested_managers_own_their_inbox_tools_and_workspace_directory() {
	let (mut coordinator, mut sent, directory) = fixture().await;

	coordinator.start_agent("agent", "Coordinate").await.unwrap();

	AgentCoordinator::register_project(
		&coordinator.store,
		"folder",
		directory.path().to_str().unwrap(),
	)
	.await
	.unwrap();
	AgentCoordinator::create_conversation(
		&coordinator.store,
		"folder-chat",
		EnqueueAgentEvent {
			source_event_id: "workspace-test".into(),
			work_item_id: "folder-chat".into(),
			event_kind: "user_message".into(),
			payload: "{\"text\":\"Start\"}".into(),
		},
		Some("folder".into()),
	)
	.await
	.unwrap();

	let manager =
		coordinator.seed_manager("folder-chat", "project", "Manage project").await.unwrap();

	coordinator.seed_manager("project", "team", "Manage team").await.unwrap();
	coordinator.seed_task("team", "worker", "Do work").await.unwrap();

	let root = coordinator.store.get_agent_work_item("agent".into()).await.unwrap();
	let denied = coordinator
		.tool(
			&root,
			"agent_continue_worker",
			&serde_json::json!({"id":"worker","prompt":"Bypass its manager"}),
		)
		.await;

	assert!(denied.is_err());

	let visible =
		coordinator.tool(&manager, "agent_list_work", &serde_json::json!({})).await.unwrap();

	assert!(
		visible["work"]
			.as_array()
			.unwrap()
			.iter()
			.all(|work| work["id"] != "agent" && work["id"] != "worker")
	);

	complete(&mut coordinator, "worker").await;

	assert!(
		coordinator.store.list_agent_wake_events("agent".into(), 100).await.unwrap().is_empty()
	);
	assert!(
		coordinator.store.list_agent_wake_events("project".into(), 100).await.unwrap().is_empty()
	);

	let events = coordinator.store.list_agent_wake_events("team".into(), 100).await.unwrap();

	assert_eq!(events.len(), 1);
	assert_eq!(events[0].work_item_id, "worker");

	let requests: Vec<_> = iter::from_fn(|| sent.try_recv().ok()).collect();
	let starts: Vec<_> =
		requests.iter().filter(|request| request["method"] == "thread/start").collect();

	assert_eq!(starts.len(), 5);
	assert_eq!(starts[0]["params"]["threadSource"], "user");
	assert_eq!(starts[4]["params"]["threadSource"], "user");
	assert!(starts[1..4].iter().all(|start| start["params"].get("threadSource").is_none()));
	assert!(starts.iter().all(|start| start["params"].get("dynamicTools").is_none()));

	for (index, start) in starts.iter().enumerate() {
		let manager = index != 3;

		assert_eq!(start["params"]["config"]["mcp_servers.decodex"].is_object(), manager);
		assert!(start["params"].get("developerInstructions").is_none());
	}

	assert_eq!(
		starts[3]["params"]["cwd"],
		serde_json::json!(directory.path().canonicalize().unwrap())
	);
}

#[tokio::test]
async fn agent_reopens_the_same_thread_with_only_mcp_tools() {
	let (mut agent, mut sent, directory) = fixture().await;
	let original = agent.start_agent("agent", "Original request").await.unwrap();

	complete(&mut agent, "agent").await;

	let root = DecodexRoot::new(directory.path().canonicalize().unwrap().join("root")).unwrap();
	let db = Connection::open(root.paths().product_database_file()).unwrap();

	while sent.try_recv().is_ok() {}

	for (key, input) in [("restore", "Continue the existing plan"), ("followup", "Keep that plan")]
	{
		agent.store = SqliteStore::open(&root.paths()).unwrap();

		agent.loaded_threads.clear();
		agent.enqueue_user_message("agent", key, input).await.unwrap();
		agent.wake_pending().await.unwrap();
		agent.wake_pending().await.unwrap();

		let requests: Vec<_> = iter::from_fn(|| sent.try_recv().ok()).collect();

		assert!(requests.iter().all(|r| !matches!(
			r["method"].as_str(),
			Some("thread/start" | "thread/fork" | "thread/archive" | "thread/inject_items")
		)));

		let resumes: Vec<_> = requests.iter().filter(|r| r["method"] == "thread/resume").collect();

		assert_eq!(resumes.len(), 1);

		let server = &resumes[0]["params"]["config"]["mcp_servers.decodex"];

		assert!(server["url"].is_string());
		assert!(
			server["disabled_tools"]
				.as_array()
				.unwrap()
				.iter()
				.any(|tool| tool == "assistant_memory")
		);

		for parameter in
			["permissions", "sandbox", "approvalPolicy", "model", "serviceTier", "dynamicTools"]
		{
			assert!(resumes[0]["params"].get(parameter).is_none());
		}

		let turns: Vec<_> = requests.iter().filter(|r| r["method"] == "turn/start").collect();

		assert_eq!(turns.len(), 1, "a queued input is dispatched once");
		assert_eq!(turns[0]["params"]["threadId"].as_str(), original.codex_thread_id.as_deref());
		assert!(turns[0]["params"]["input"].to_string().contains(input));

		complete(&mut agent, "agent").await;
	}

	assert_eq!(
		agent.store.get_agent_work_item("agent".into()).await.unwrap().codex_thread_id,
		original.codex_thread_id
	);
	assert_eq!(
		db.query_row("SELECT count(*) FROM agent_thread_revisions", [], |r| r.get::<_, i64>(0))
			.unwrap(),
		0
	);
}

#[tokio::test]
async fn queued_user_messages_keep_native_turn_boundaries() {
	let (mut coordinator, mut sent, _directory) = fixture().await;

	AgentCoordinator::reserve_root(&coordinator.store, "agent", "Agent").await.unwrap();

	coordinator
		.enqueue_user_message("agent", "first", "First message\nwith a second line")
		.await
		.unwrap();
	coordinator.enqueue_user_message("agent", "second", "Second message").await.unwrap();

	let evidence = coordinator
		.store
		.enqueue_agent_event(EnqueueAgentEvent {
			source_event_id: "background-result".into(),
			work_item_id: "agent".into(),
			event_kind: "automation_result".into(),
			payload: serde_json::json!({"result":"Background evidence"}).to_string(),
		})
		.await
		.unwrap();

	coordinator.wake_pending().await.unwrap();

	let starts: Vec<_> = iter::from_fn(|| sent.try_recv().ok())
		.filter(|request| request["method"] == "turn/start")
		.collect();

	assert_eq!(starts.len(), 1);
	assert_eq!(starts[0]["params"]["input"][0]["text"], "First message\nwith a second line");
	assert_eq!(starts[0]["params"]["clientUserMessageId"], "first");

	complete(&mut coordinator, "agent").await;

	coordinator.wake_pending().await.unwrap();

	let starts: Vec<_> = iter::from_fn(|| sent.try_recv().ok())
		.filter(|request| request["method"] == "turn/start")
		.collect();

	assert_eq!(starts.len(), 1);
	assert_eq!(starts[0]["params"]["input"][0]["text"], "Second message");
	assert_eq!(starts[0]["params"]["clientUserMessageId"], "second");
	assert!(
		coordinator
			.store
			.get_agent_inbox_event(evidence.id)
			.await
			.unwrap()
			.delivered_turn_id
			.is_none()
	);

	let message = agent::wake_message(slice::from_ref(&evidence)).unwrap();

	assert!(!message.contains("Background evidence"));
	assert!(agent::wake_evidence(&evidence).to_string().contains("Background evidence"));
	assert!(!message.contains("source_event_id"));
	assert!(!message.contains("delivered_turn_id"));
}

#[tokio::test]
async fn background_wake_does_not_replay_a_delivered_user_message() {
	let (mut coordinator, mut sent, _directory) = fixture().await;

	AgentCoordinator::reserve_root(&coordinator.store, "agent", "Agent").await.unwrap();

	coordinator.enqueue_user_message("agent", "first", "Do this just once").await.unwrap();
	coordinator.wake_pending().await.unwrap();

	let work = coordinator.store.get_agent_work_item("agent".into()).await.unwrap();
	let turn = work.active_turn_id.unwrap();
	let original = coordinator
		.store
		.list_agent_events_for_turn("agent".into(), turn.clone(), 10)
		.await
		.unwrap();

	assert_eq!(original.len(), 1);
	assert_eq!(original[0].event_kind, "user_message");
	assert_eq!(agent::client_user_message_id(&original), None);

	// Terminate the native turn before its inbox receipt is acknowledged.
	coordinator.store.complete_agent_turn("agent".into(), turn).await.unwrap();
	coordinator
		.store
		.enqueue_agent_event(EnqueueAgentEvent {
			source_event_id: "background-result".into(),
			work_item_id: "agent".into(),
			event_kind: "automation_result".into(),
			payload: serde_json::json!({"result":"New evidence"}).to_string(),
		})
		.await
		.unwrap();
	coordinator.wake_pending().await.unwrap();

	let starts: Vec<_> = iter::from_fn(|| sent.try_recv().ok())
		.filter(|request| request["method"] == "turn/start")
		.collect();

	assert_eq!(starts.len(), 2);
	assert_eq!(starts[0]["params"]["clientUserMessageId"], "first");

	let wake = &starts[1]["params"];

	assert_eq!(wake["turnTrigger"], "automation");
	assert_eq!(wake["input"], serde_json::json!([]));
	assert_eq!(wake["toolOutput"]["name"], "work_wake");
	assert!(wake.get("clientUserMessageId").is_none());
	assert!(!wake.to_string().contains("Do this just once"));

	let receipts: Value = serde_json::from_str(
		wake["additionalContext"]["decodex_inbox_receipts"]["value"].as_str().unwrap(),
	)
	.unwrap();

	assert_eq!(receipts[0]["id"], original[0].id);
	assert!(receipts[0].get("payload").is_none());
}

#[tokio::test]
async fn usage_is_source_bound_persistent_and_does_not_wake_managers() {
	let (mut coordinator, _sent, directory) = fixture().await;
	let work = coordinator.start_agent("agent", "Talk").await.unwrap();
	let event = |turn: &str, input: i64| ServerEvent::Notification {
		method: "thread/tokenUsage/updated".into(),
		params: serde_json::json!({"threadId":work.codex_thread_id,"turnId":turn,"tokenUsage":{
			"total":{"inputTokens":input,"outputTokens":45},
			"last":{"totalTokens":1_200},"modelContextWindow":10_000}}),
	};
	let turn = work.active_turn_id.as_deref().unwrap();
	let baseline = coordinator.store.read_agent_usage("agent".into()).await.unwrap();

	coordinator.handle_event(event("wrong-turn", 300)).await.unwrap();

	assert_eq!(coordinator.store.read_agent_usage("agent".into()).await.unwrap(), baseline);

	coordinator.handle_event(event(turn, 300)).await.unwrap();
	coordinator.handle_event(event(turn, -1)).await.unwrap();

	let saved = coordinator.store.read_agent_usage("agent".into()).await.unwrap().unwrap();
	let usage: Value = serde_json::from_str(&saved).unwrap();

	assert_eq!(usage["input_tokens"], 300);
	assert_eq!(usage["output_tokens"], 45);
	assert_eq!(usage["context_tokens"], 1_200);
	assert_eq!(usage["context_window"], 10_000);
	assert!(coordinator.store.list_pending_agent_events(100).await.unwrap().is_empty());

	complete(&mut coordinator, "agent").await;

	coordinator.handle_event(event(turn, 999)).await.unwrap();

	let paths =
		DecodexRoot::new(directory.path().canonicalize().unwrap().join("root")).unwrap().paths();

	drop(coordinator);

	let reopened = SqliteStore::open(&paths).unwrap();

	assert_eq!(reopened.read_agent_usage("agent".into()).await.unwrap(), Some(saved));
}

#[tokio::test]
async fn external_writer_release_requires_a_new_send() {
	let (mut coordinator, mut sent, _directory) =
		fixture_with_history(serde_json::json!({"_resume_failures":3})).await;
	let original = coordinator.start_agent("agent", "Initial").await.unwrap();

	complete(&mut coordinator, "agent").await;

	coordinator.loaded_threads.clear();

	while sent.try_recv().is_ok() {}

	coordinator.enqueue_user_message("agent", "one-input", "Continue").await.unwrap();

	let input =
		coordinator.store.list_agent_wake_events("agent".into(), 10).await.unwrap().pop().unwrap();

	coordinator.wake_pending().await.unwrap();

	let before = coordinator.store.get_agent_work_item("agent".into()).await.unwrap();

	assert_eq!(before.dispatch_state, decodex_database::AgentDispatchState::Idle);

	let pending = coordinator.store.list_agent_wake_events("agent".into(), 10).await.unwrap();

	assert!(pending.is_empty());

	let held = coordinator.store.get_agent_inbox_event(input.id).await.unwrap();

	assert_eq!(held.disposition, Some(AgentDisposition::UserDecision));
	assert!(held.delivered_turn_id.is_none());

	for index in 0..1_000 {
		coordinator
			.store
			.enqueue_agent_event(EnqueueAgentEvent {
				source_event_id: format!("older-diagnostic-{index}"),
				work_item_id: "agent".into(),
				event_kind: "diagnostic".into(),
				payload: "{}".into(),
			})
			.await
			.unwrap();
	}

	coordinator
		.store
		.record_agent_thread_in_use("agent".into(), "Open elsewhere".into())
		.await
		.unwrap();

	let notice = coordinator.store.list_agent_thread_in_use_events().await.unwrap().remove(0);

	coordinator.check_due_followups(1).await.unwrap();
	coordinator.store.resolve_agent_delivery_failure("agent".into()).await.unwrap();

	let blocked = coordinator.store.list_agent_thread_in_use_events().await.unwrap();

	assert_eq!(blocked.len(), 1);
	assert_eq!(blocked[0].id, notice.id);

	coordinator.wake_pending().await.unwrap();

	assert!(coordinator.store.list_agent_thread_in_use_events().await.unwrap().is_empty());
	assert!(coordinator.store.list_agent_wake_events("agent".into(), 10).await.unwrap().is_empty());

	let mut starts = 0;

	while let Ok(request) = sent.try_recv() {
		assert_ne!(request["method"], "thread/start");

		if request["method"] == "turn/start" {
			starts += 1;

			assert_eq!(request["params"]["threadId"].as_str(), original.codex_thread_id.as_deref());
		}
	}

	assert_eq!(starts, 0);

	coordinator.enqueue_user_message("agent", "explicit-resend", "Continue").await.unwrap();
	coordinator.wake_pending().await.unwrap();

	let requests: Vec<_> = iter::from_fn(|| sent.try_recv().ok()).collect();

	assert_eq!(requests.iter().filter(|r| r["method"] == "turn/start").count(), 1);
}

#[tokio::test]
async fn a_locked_conversation_does_not_stop_independent_input() {
	let (mut coordinator, mut sent, _directory) =
		fixture_with_history(serde_json::json!({"_resume_failures":2})).await;
	let root = coordinator.start_agent("agent", "Coordinate").await.unwrap();

	complete(&mut coordinator, "agent").await;

	AgentCoordinator::create_conversation(
		&coordinator.store,
		"reading",
		EnqueueAgentEvent {
			source_event_id: "first-reading-input".into(),
			work_item_id: "reading".into(),
			event_kind: "user_message".into(),
			payload: serde_json::json!({"text":"Plan a quiet afternoon"}).to_string(),
		},
		None,
	)
	.await
	.unwrap();

	coordinator.wake_pending().await.unwrap();

	complete(&mut coordinator, "reading").await;

	let reading = coordinator.store.get_agent_work_item("reading".into()).await.unwrap();

	coordinator.loaded_threads.remove(reading.codex_thread_id.as_ref().unwrap());

	while sent.try_recv().is_ok() {}

	let input = coordinator
		.store
		.enqueue_agent_event(EnqueueAgentEvent {
			source_event_id: "blocked-reading-input".into(),
			work_item_id: "reading".into(),
			event_kind: "user_message".into(),
			payload: serde_json::json!({"text":"Add a tea break"}).to_string(),
		})
		.await
		.unwrap();

	coordinator.wake_pending().await.unwrap();

	let blocked = coordinator.store.list_agent_thread_in_use_events().await.unwrap();

	assert_eq!(blocked.len(), 1);
	assert_eq!(blocked[0].work_item_id, "reading");

	let held = coordinator.store.get_agent_inbox_event(input.id).await.unwrap();

	assert_eq!(held.disposition, Some(AgentDisposition::UserDecision));
	assert!(held.delivered_turn_id.is_none());

	coordinator
		.enqueue_user_message("agent", "unrelated-input", "Help me choose a book")
		.await
		.unwrap();
	coordinator.wake_pending().await.unwrap();

	let requests: Vec<_> = iter::from_fn(|| sent.try_recv().ok()).collect();
	let starts: Vec<_> = requests.iter().filter(|r| r["method"] == "turn/start").collect();

	assert_eq!(starts.len(), 1);
	assert_eq!(starts[0]["params"]["threadId"].as_str(), root.codex_thread_id.as_deref());
	assert!(
		coordinator
			.store
			.get_agent_work_item("agent".into())
			.await
			.unwrap()
			.active_turn_id
			.is_some()
	);
	assert_eq!(
		coordinator.store.list_agent_thread_in_use_events().await.unwrap()[0].work_item_id,
		"reading"
	);
}

#[tokio::test]
async fn turn_usage_sums_model_calls_without_double_counting_or_using_context_as_total() {
	let (mut coordinator, _sent, _directory) = fixture().await;
	let first = coordinator.start_agent("agent", "First").await.unwrap();
	let thread = first.codex_thread_id.clone().unwrap();
	let event = |turn: &str, input: i64, output: i64, context: i64| ServerEvent::Notification {
		method: "thread/tokenUsage/updated".into(),
		params: serde_json::json!({"threadId":thread,"turnId":turn,"tokenUsage":{
			"total":{"inputTokens":input,"outputTokens":output},
			"last":{"totalTokens":context},"modelContextWindow":10_000}}),
	};
	let turn = first.active_turn_id.as_deref().unwrap();

	coordinator.handle_event(event(turn, 600, 40, 640)).await.unwrap();
	coordinator.handle_event(event(turn, 1_000, 100, 500)).await.unwrap();
	coordinator.handle_event(event(turn, 1_000, 100, 500)).await.unwrap();

	complete(&mut coordinator, "agent").await;

	let events = coordinator.store.read_agent_work_events("agent".into(), 10).await.unwrap();
	let first_usage: Value = serde_json::from_str(&events.last().unwrap().payload).unwrap();

	assert_eq!(first_usage["usage"], serde_json::json!({"input_tokens":1_000,"output_tokens":100}));

	coordinator.send_fixture_input("agent", "Second").await.unwrap();

	let second = coordinator.store.get_agent_work_item("agent".into()).await.unwrap();
	let turn = second.active_turn_id.as_deref().unwrap();

	coordinator.handle_event(event(turn, 1_300, 150, 250)).await.unwrap();
	coordinator.handle_event(event(turn, 1_300, 150, 250)).await.unwrap();

	assert_eq!(
		coordinator.store.read_agent_turn_usage(thread.clone(), turn.into()).await.unwrap(),
		Some((300, 50))
	);

	let context: Value = serde_json::from_str(
		&coordinator.store.read_agent_usage("agent".into()).await.unwrap().unwrap(),
	)
	.unwrap();

	assert_eq!(context["context_tokens"], 250);

	complete(&mut coordinator, "agent").await;

	let events = coordinator.store.read_agent_work_events("agent".into(), 10).await.unwrap();
	let second_usage: Value = serde_json::from_str(&events.last().unwrap().payload).unwrap();

	assert_eq!(second_usage["usage"], serde_json::json!({"input_tokens":300,"output_tokens":50}));

	coordinator.send_fixture_input("agent", "Third").await.unwrap();

	let third = coordinator.store.get_agent_work_item("agent".into()).await.unwrap();
	let turn = third.active_turn_id.as_deref().unwrap();

	coordinator.handle_event(event(turn, 10, 5, 15)).await.unwrap();
	coordinator.handle_event(event(turn, 2_000, 200, 200)).await.unwrap();

	assert!(
		coordinator
			.store
			.read_agent_turn_usage(thread.clone(), turn.into())
			.await
			.unwrap()
			.is_none()
	);
}

#[tokio::test]
async fn native_usage_replay_restores_context_and_the_next_turn_baseline() {
	let (mut coordinator, _sent, _directory) = fixture_with_history(serde_json::json!({"opaque thread/1":{"thread":{"id":"opaque thread/1","turns":[{"id":"opaque turn/1","status":"completed","items":[]},{"id":"later-realtime-turn","status":"completed","items":[]}]}}})).await;
	let first = coordinator.start_agent("agent", "Initial").await.unwrap();

	complete(&mut coordinator, "agent").await;

	coordinator.loaded_threads.clear();
	coordinator.send_fixture_input("agent", "Next").await.unwrap();

	let current = coordinator.store.get_agent_work_item("agent".into()).await.unwrap();
	let thread = current.codex_thread_id.clone().unwrap();
	let event = |turn: &str, input: i64, output: i64, context: i64| ServerEvent::Notification {
		method: "thread/tokenUsage/updated".into(),
		params: serde_json::json!({"threadId":thread,"turnId":turn,"tokenUsage":{
			"total":{"inputTokens":input,"outputTokens":output},
			"last":{"totalTokens":context},"modelContextWindow":10_000}}),
	};

	coordinator
		.handle_event(event(first.active_turn_id.as_deref().unwrap(), 1_000, 100, 700))
		.await
		.unwrap();

	let restored: Value = serde_json::from_str(
		&coordinator.store.read_agent_usage("agent".into()).await.unwrap().unwrap(),
	)
	.unwrap();

	assert_eq!(restored["context_tokens"], 700);

	coordinator
		.handle_event(event(current.active_turn_id.as_deref().unwrap(), 1_300, 150, 450))
		.await
		.unwrap();
	coordinator
		.handle_event(event(first.active_turn_id.as_deref().unwrap(), 1_000, 100, 700))
		.await
		.unwrap();

	assert_eq!(
		coordinator
			.store
			.read_agent_turn_usage(thread, current.active_turn_id.unwrap())
			.await
			.unwrap(),
		Some((300, 50))
	);
}

#[tokio::test]
async fn configured_message_dispatches_native_images_skills_and_exact_turn_settings_once() {
	let (mut coordinator, mut sent, _directory) = fixture().await;

	AgentCoordinator::reserve_root(&coordinator.store, "agent", "Personal Agent").await.unwrap();

	coordinator.store.enqueue_agent_event(EnqueueAgentEvent {
        source_event_id:"configured-message".into(),work_item_id:"agent".into(),event_kind:"user_message".into(),
        payload:serde_json::json!({"text":"Inspect these files", "options":{
            "execution":{"model":"different-model","reasoning_effort":"high","service_tier":"priority"},
            "attachments":[{"path":"/tmp/example.png","image":true},{"path":"/tmp/example.rs","image":false},{"path":"/tmp/skills (exact)/SKILL.md","image":false,"skill_name":"selected-skill"}]}}).to_string(),
    }).await.unwrap();
	coordinator.wake_pending().await.unwrap();
	coordinator.wake_pending().await.unwrap();

	let starts: Vec<_> =
		iter::from_fn(|| sent.try_recv().ok()).filter(|r| r["method"] == "turn/start").collect();

	assert_eq!(starts.len(), 1);

	let params = &starts[0]["params"];

	assert_eq!(params["model"], "different-model");
	assert_eq!(params["effort"], "high");
	assert_eq!(params["serviceTier"], "priority");
	assert_eq!(params["serviceTierForTurn"], "priority");
	assert_eq!(params["input"][0]["text"], "Inspect these files");
	assert_eq!(
		params["input"][1],
		serde_json::json!({"type":"localImage","path":"/tmp/example.png"})
	);
	assert!(params["input"][2]["text"].as_str().unwrap().contains("/tmp/example.rs"));
	assert_eq!(
		params["input"][3],
		serde_json::json!({"type":"skill","name":"selected-skill","path":"/tmp/skills (exact)/SKILL.md"})
	);

	let mut params = serde_json::json!({"input":[],"serviceTier":"priority"});

	agent::apply_message_options(&mut params,&serde_json::json!({"options":{"execution":{"model":"selected-model","reasoning_effort":"medium","service_tier":"default"},"attachments":[]}}).to_string()).unwrap();

	assert!(params["serviceTier"].is_null());
	assert_eq!(params["serviceTierForTurn"], "default");

	let tiered = serde_json::json!({"options":{"execution":{"model":"chosen","reasoning_effort":"high","service_tier":"ultrafast"},"attachments":[]}});

	agent::apply_message_options(&mut params, &tiered.to_string()).unwrap();

	assert_eq!(params["serviceTier"], "ultrafast");
	assert_eq!(params["serviceTierForTurn"], "ultrafast");
}

#[tokio::test]
async fn steer_uses_exact_running_turn_and_never_starts_a_second_turn() {
	let (mut agent, mut sent, _dir) = fixture().await;

	agent.start_agent("agent", "Initial task").await.unwrap();

	let work = agent.store.get_agent_work_item("agent".into()).await.unwrap();
	let turn = work.active_turn_id.unwrap();

	while sent.try_recv().is_ok() {}

	assert!(agent.steer_work("agent", "stale", "stale-command", "Supplement", &[]).await.is_err());
	assert!(sent.try_recv().is_err());

	agent.steer_work("agent", &turn, "steer-command", "Supplement", &[]).await.unwrap();

	let request = sent.recv().await.unwrap();

	assert_eq!(request["method"], "turn/steer");
	assert_eq!(request["params"]["expectedTurnId"], turn);
	assert_eq!(request["params"]["input"][0]["text"], "Supplement");
	assert_eq!(request["params"]["threadId"], work.codex_thread_id.unwrap());
	assert_eq!(request["params"]["clientUserMessageId"], "steer-command");
	assert!(agent.steer_work("agent", &turn, "steer-command", "Supplement", &[]).await.is_err());
	assert!(sent.try_recv().is_err());

	let receipts =
		agent.store.list_agent_events_for_turn("agent".into(), turn.clone(), 100).await.unwrap();

	assert!(
		receipts.iter().any(|e| e.event_kind == "user_message" && e.payload.contains("Supplement"))
	);
	assert!(agent.interrupt_work("agent", "stale").await.is_err());

	agent.interrupt_work("agent", &turn).await.unwrap();

	assert_eq!(sent.recv().await.unwrap()["method"], "turn/interrupt");

	complete(&mut agent, "agent").await;

	agent.wake_pending().await.unwrap();

	while let Ok(request) = sent.try_recv() {
		assert_ne!(request["method"], "turn/start");
	}
}

#[tokio::test]
async fn only_a_positive_missing_turn_response_can_release_automatic_steering() {
	for mode in ["_steer_missing", "_steer_error", "_steer_disconnect"] {
		let (mut coordinator, mut sent, _temp) =
			fixture_with_history(serde_json::json!({(mode):true})).await;
		let work = coordinator.start_agent("agent", "Plan the trip").await.unwrap();

		while sent.try_recv().is_ok() {}

		let result = coordinator
			.steer_work(
				"agent",
				work.active_turn_id.as_deref().unwrap(),
				"message",
				"When is lunch?",
				&[],
			)
			.await;

		assert_eq!(
			matches!(result, Err(super::AgentError::SteerTurnEnded)),
			mode == "_steer_missing"
		);
		assert_eq!(sent.recv().await.unwrap()["method"], "turn/steer");
		assert!(sent.try_recv().is_err());
	}
}

#[tokio::test]
async fn rejected_or_uncertain_steer_never_replays_as_queued_input() {
	for flags in
		[serde_json::json!({"_steer_error":true}), serde_json::json!({"_steer_disconnect":true})]
	{
		let (mut agent, mut sent, _dir) = fixture_with_history(flags).await;

		agent.start_agent("agent", "Initial task").await.unwrap();

		let turn =
			agent.store.get_agent_work_item("agent".into()).await.unwrap().active_turn_id.unwrap();

		while sent.try_recv().is_ok() {}

		assert!(agent.steer_work("agent", &turn, "one-attempt", "Supplement", &[]).await.is_err());
		assert!(agent.store.list_undelivered_agent_events(100).await.unwrap().is_empty());
		assert!(agent.steer_work("agent", &turn, "one-attempt", "Supplement", &[]).await.is_err());
		assert_eq!(sent.recv().await.unwrap()["method"], "turn/steer");
		assert!(sent.try_recv().is_err());
	}
}

#[tokio::test]
async fn native_activity_notifications_reach_history_without_agent_delivery() {
	let (mut coordinator, _sent, _directory) = fixture().await;
	let work = coordinator.start_agent("agent", "Talk").await.unwrap();

	for method in ["item/started", "item/completed"] {
		coordinator
			.handle_event(ServerEvent::Notification {
				method: method.into(),
				params: serde_json::json!({"threadId":work.codex_thread_id,"turnId":work.active_turn_id,
				"item":{"id":"compact", "type":"contextCompaction"}}),
			})
			.await
			.unwrap();
	}

	let (events, _) =
		coordinator.store.read_agent_transcript("agent".into(), None, 32).await.unwrap();
	let receipts: Vec<_> =
		events.iter().filter(|event| event.event_kind.starts_with("activity_")).collect();

	assert_eq!(receipts.len(), 1);

	let activity: AgentActivityDto = serde_json::from_str(&receipts[0].payload).unwrap();

	assert_eq!(activity.label, "Compacting context");
	assert_eq!(activity.status, "completed");
	assert_eq!(receipts[0].disposition, Some(AgentDisposition::Resolved));
}

#[tokio::test]
async fn native_revert_retires_exact_thread_requests_without_replies_or_replay() {
	let (mut agent, mut sent, directory) = fixture().await;

	agent.start_agent("agent", "Coordinate").await.unwrap();
	agent.handle_event(ServerEvent::Notification {
		method: "item/agentMessage/delta".into(),
		params: serde_json::json!({"threadId":"opaque thread/1","turnId":"opaque turn/1","itemId":"partial","delta":"Removed native output"}),
	}).await.unwrap();

	assert_eq!(agent.store.read_agent_output("agent".into()).await.unwrap().len(), 1);

	agent
		.store
		.invalidate_agent_output("opaque thread/1".into(), Some("unbound-generation".into()))
		.await
		.unwrap();

	assert_eq!(agent.store.read_agent_output("agent".into()).await.unwrap().len(), 1);

	while sent.try_recv().is_ok() {}

	let id = RequestId::Number(73);

	agent.handle_event(ServerEvent::Request { id: id.clone(), method: "item/commandExecution/requestApproval".into(), params: serde_json::json!({"threadId":"opaque thread/1","turnId":"opaque turn/1","itemId":"item","command":"pwd"}) }).await.unwrap();

	let event_id = agent.pending_requests[&id];

	agent
		.handle_event(ServerEvent::Notification {
			method: "thread/reverted".into(),
			params: serde_json::json!({"threadId":"other"}),
		})
		.await
		.unwrap();

	assert!(agent.pending_requests.contains_key(&id));
	assert_eq!(agent.store.read_agent_output("agent".into()).await.unwrap().len(), 1);

	for _ in 0..2 {
		agent
			.handle_event(ServerEvent::Notification {
				method: "thread/reverted".into(),
				params: serde_json::json!({"threadId":"opaque thread/1"}),
			})
			.await
			.unwrap();
	}

	assert!(!agent.pending_requests.contains_key(&id));
	assert!(agent.store.read_agent_output("agent".into()).await.unwrap().is_empty());

	let root = DecodexRoot::new(directory.path().canonicalize().unwrap().join("root")).unwrap();
	let reopened = SqliteStore::open(&root.paths()).unwrap();

	assert!(reopened.read_agent_output("agent".into()).await.unwrap().is_empty());

	let event = agent.store.get_agent_inbox_event(event_id).await.unwrap();

	assert_eq!(event.disposition, Some(AgentDisposition::Resolved));
	assert!(
		agent
			.respond_pending_event(event_id, serde_json::json!({"decision":"accept"}))
			.await
			.is_err()
	);
	assert!(sent.try_recv().is_err());
}

#[tokio::test]
async fn native_request_resolution_requires_exact_thread_and_request_identity() {
	let (mut coordinator, mut sent, _directory) = fixture().await;

	coordinator.start_agent("agent", "Coordinate").await.unwrap();

	while sent.try_recv().is_ok() {}

	for id in [RequestId::String("shared-item-A".into()), RequestId::Number(7)] {
		coordinator.handle_event(ServerEvent::Request { id: id.clone(), method:"item/commandExecution/requestApproval".into(),params:serde_json::json!({"threadId":"opaque thread/1","turnId":"opaque turn/1","itemId":"shared-item","command":"pwd"}) }).await.unwrap();
	}

	let id = RequestId::String("shared-item-A".into());
	let event_id = coordinator.pending_requests[&id];

	for params in [
		serde_json::json!({"threadId":"other-thread","requestId":id}),
		serde_json::json!({"threadId":"opaque thread/1","requestId":"7"}),
		serde_json::json!({"threadId":"opaque thread/1","requestId":null}),
	] {
		coordinator
			.handle_event(ServerEvent::Notification {
				method: "serverRequest/resolved".into(),
				params,
			})
			.await
			.unwrap();
	}

	assert_eq!(coordinator.pending_requests.len(), 2);

	for _ in 0..2 {
		coordinator
			.handle_event(ServerEvent::Notification {
				method: "serverRequest/resolved".into(),
				params: serde_json::json!({"threadId":"opaque thread/1","requestId":id}),
			})
			.await
			.unwrap();
	}

	assert!(!coordinator.pending_requests.contains_key(&id));
	assert!(coordinator.pending_requests.contains_key(&RequestId::Number(7)));

	let event = coordinator.store.get_agent_inbox_event(event_id).await.unwrap();

	assert_eq!(event.disposition, Some(AgentDisposition::Resolved));
	assert!(event.disposition_note.unwrap().contains("no local response was sent"));
	assert!(
		coordinator
			.respond_pending_event(event_id, serde_json::json!({"decision":"accept"}))
			.await
			.is_err()
	);
	assert!(sent.try_recv().is_err());
	assert_eq!(
		coordinator.store.get_agent_work_item("agent".into()).await.unwrap().dispatch_state,
		decodex_database::AgentDispatchState::Running
	);
}

#[tokio::test]
async fn withheld_questions_stay_out_of_live_and_recovered_inboxes() {
	let (mut coordinator, _sent, _directory) = fixture().await;

	coordinator.start_agent("agent", "Coordinate").await.unwrap();

	let hidden = serde_json::json!({
		"type":"agentMessage","delivery":"async","id":"hidden","text":"Withheld question",
		"questions":[{"title":"Choose","options":["A","B"]}],"moderation":{"moderated":true}
	});

	coordinator
		.handle_event(ServerEvent::Notification {
			method: "item/completed".into(),
			params: serde_json::json!({"threadId":"opaque thread/1","turnId":"opaque turn/1","item":hidden}),
		})
		.await
		.unwrap();

	assert!(coordinator.store.read_agent_async_questions("agent".into()).await.unwrap().is_empty());

	let mut projection = Projection::default();

	projection.observe("opaque thread/1", "opaque turn/1", &hidden).unwrap();

	assert!(projection.questions.is_empty());

	let turn = serde_json::json!({"items":[hidden]});
	let (messages, _) = result_messages::collect(Some(&turn));

	assert_eq!(messages[0]["text"], "");
	assert!(messages[0].get("questions").is_none());
}

#[tokio::test]
async fn async_question_answers_survive_replay_and_reopening_without_waking_work() {
	let (mut coordinator, mut sent, directory) = fixture().await;

	coordinator.start_agent("agent", "Coordinate").await.unwrap();

	while sent.try_recv().is_ok() {}

	let first_id = decodex_protocol::agent_async_question_id("questions", 0);
	let reply = decodex_protocol::agent_async_question_reply(
		&AgentAsyncQuestionDto {
			arrived_live: false,
			id: first_id.clone(),
			title: "Same".into(),
			options: vec![],
		},
		"A",
	)
	.unwrap();
	let response = serde_json::json!({"type":"userMessage","id":"answer","content":[{"type":"text","text":reply.as_str()}]});
	let questions = serde_json::json!({"type":"agentMessage","delivery":"async","id":"questions","text":"Choose","questions":[{"title":"Same","options":["A","B"]},{"title":"Same","options":["A","B"]}]});

	// A committed answer can arrive before the corresponding history item.
	for item in [response, questions.clone(), questions.clone()] {
		coordinator
			.handle_event(ServerEvent::Notification {
				method: "item/completed".into(),
				params: serde_json::json!({"threadId":"opaque thread/1","turnId":"opaque turn/1","item":item}),
			})
			.await
			.unwrap();
	}

	let pending = coordinator.store.read_agent_async_questions("agent".into()).await.unwrap();

	assert_eq!(pending.len(), 1);
	assert_eq!(pending[0].question_id, decodex_protocol::agent_async_question_id("questions", 1));

	coordinator
		.store
		.resolve_agent_async_questions("unowned".into(), vec![pending[0].question_id.clone()])
		.await
		.unwrap();

	assert_eq!(
		coordinator.store.read_agent_async_questions("agent".into()).await.unwrap().len(),
		1
	);

	let paths =
		DecodexRoot::new(directory.path().canonicalize().unwrap().join("root")).unwrap().paths();
	let reopened = SqliteStore::open(&paths).unwrap();

	assert_eq!(reopened.read_agent_async_questions("agent".into()).await.unwrap().len(), 1);

	// Only exact question identities resolve current cards.
	reopened
		.resolve_agent_async_questions(
			"opaque thread/1".into(),
			vec![decodex_protocol::agent_async_question_id("questions", 1)],
		)
		.await
		.unwrap();
	coordinator
		.observe_async_question_item("opaque thread/1", "opaque turn/1", &questions)
		.await
		.unwrap();

	assert!(reopened.read_agent_async_questions("agent".into()).await.unwrap().is_empty());
	assert!(coordinator.store.list_pending_agent_events(100).await.unwrap().is_empty());
	assert!(sent.try_recv().is_err());
}

#[tokio::test]
async fn async_question_upgrade_reads_native_history_and_preserves_later_questions() {
	let question = |id: &str| serde_json::json!({"id":id,"type":"agentMessage","delivery":"async","text":"Question","questions":[{"title":"Which?","options":["A","B"]}]});
	let answer = decodex_protocol::agent_async_question_reply(
		&AgentAsyncQuestionDto {
			arrived_live: false,
			id: decodex_protocol::agent_async_question_id("answered", 0),
			title: "Which?".into(),
			options: vec![],
		},
		"B",
	)
	.unwrap();
	let history = serde_json::json!({"opaque thread/1":{"thread":{"id":"opaque thread/1","turns":[{"id":"old","status":"completed","items":[question("old"),{"type":"userMessage","content":[{"type":"text","text":"New task"}]},question("answered"),{"type":"userMessage","content":[{"type":"text","text":answer.as_str()}]},question("pending")]}]}}});
	let (mut agent, mut sent, directory) = fixture_with_history(history).await;

	agent.start_agent("agent", "Coordinate").await.unwrap();

	while sent.try_recv().is_ok() {}

	let root = DecodexRoot::new(directory.path().canonicalize().unwrap().join("root")).unwrap();
	let db = Connection::open(root.paths().product_database_file()).unwrap();

	db.execute(
		"INSERT INTO agent_async_recovery(work_id,thread_id) VALUES('agent','opaque thread/1')",
		[],
	)
	.unwrap();

	drop(db);

	agent.recover_async_questions().await.unwrap();

	let pending = agent.store.read_agent_async_questions("agent".into()).await.unwrap();

	assert_eq!(pending.len(), 1);
	assert_eq!(pending[0].item_id, "pending");
	assert!(agent.store.pending_agent_async_recovery().await.unwrap().is_empty());

	while let Ok(request) = sent.try_recv() {
		assert_eq!(request["method"], "thread/read");
	}

	agent.recover_async_questions().await.unwrap();

	assert!(sent.try_recv().is_err());
}

#[tokio::test]
async fn reverted_async_history_reopens_retained_questions_and_removes_deleted_questions() {
	let item = serde_json::json!({"id":"question","type":"agentMessage","delivery":"async","text":"Question","questions":[{"title":"Which?"}]});
	let history = serde_json::json!({"opaque thread/1":{"thread":{"id":"opaque thread/1","turns":[{"id":"old","status":"completed","items":[item.clone()]}]}}});
	let (mut agent, mut sent, _directory) = fixture_with_history(history).await;

	agent.start_agent("agent", "Coordinate").await.unwrap();
	agent.observe_async_question_item("opaque thread/1", "old", &item).await.unwrap();

	let id = decodex_protocol::agent_async_question_id("question", 0);

	agent
		.store
		.resolve_agent_async_questions("opaque thread/1".into(), vec![id.clone()])
		.await
		.unwrap();

	assert!(agent.store.read_agent_async_questions("agent".into()).await.unwrap().is_empty());

	while sent.try_recv().is_ok() {}

	agent
		.handle_event(ServerEvent::Notification {
			method: "thread/reverted".into(),
			params: serde_json::json!({"threadId":"opaque thread/1"}),
		})
		.await
		.unwrap();

	assert!(agent.store.agent_async_questions_recovering("agent".into()).await.unwrap());

	agent.recover_async_questions().await.unwrap();

	let questions = agent.store.read_agent_async_questions("agent".into()).await.unwrap();

	assert_eq!(questions.len(), 1);
	assert_eq!(questions[0].question_id, id);

	while let Ok(request) = sent.try_recv() {
		assert_eq!(request["method"], "thread/read");
	}

	let queued = agent
		.store
		.enqueue_agent_event(EnqueueAgentEvent {
			source_event_id: "offline-answer".into(),
			work_item_id: "agent".into(),
			event_kind: "async_question_answer".into(),
			payload: serde_json::json!({"text":"answer","asyncQuestionId":id}).to_string(),
		})
		.await
		.unwrap();
	let empty =
		serde_json::json!({"opaque thread/1":{"thread":{"id":"opaque thread/1","turns":[]}}});
	let (mut reconnected, mut sent, _other) = fixture_with_history(empty).await;

	reconnected.store = agent.store.clone();

	reconnected.store.queue_agent_async_reconnection().await.unwrap();
	reconnected.recover_async_questions().await.unwrap();

	assert!(reconnected.store.read_agent_async_questions("agent".into()).await.unwrap().is_empty());
	assert!(!reconnected.store.agent_async_questions_recovering("agent".into()).await.unwrap());
	assert_eq!(
		reconnected.store.get_agent_inbox_event(queued.id).await.unwrap().disposition,
		Some(AgentDisposition::Resolved)
	);

	while let Ok(request) = sent.try_recv() {
		assert_eq!(request["method"], "thread/read");
	}
}

#[tokio::test]
async fn other_client_input_blocks_question_writes_before_owner_observation() {
	for ordinary in [false, true] {
		let (mut agent, mut sent, _directory) = fixture().await;

		agent.start_agent("agent", "Coordinate").await.unwrap();

		let item = serde_json::json!({"id":"questions","type":"agentMessage","delivery":"async","questions":[{"title":"First?"},{"title":"Second?"}]});

		agent.observe_async_question_item("opaque thread/1", "opaque turn/1", &item).await.unwrap();

		let questions = decodex_protocol::project_agent_async_questions(&item).unwrap();
		let text = if ordinary {
			"New task".to_owned()
		} else {
			decodex_protocol::agent_async_question_reply(&questions[0], "A")
				.unwrap()
				.as_str()
				.to_owned()
		};

		while sent.try_recv().is_ok() {}

		let (incoming, frames) = mpsc::channel(8);
		let (outgoing, mut writes) = mpsc::channel(8);
		let (client, mut events) = AppServerClient::from_framed(1, frames, outgoing).unwrap();

		agent.client = client.clone();

		incoming.send(Ok(serde_json::json!({"method":"item/completed","params":{"threadId":"opaque thread/1","turnId":"opaque turn/1","item":{"id":"input","type":"userMessage","content":[{"type":"text","text":text}]}}}))).await.unwrap();

		time::timeout(Duration::from_secs(2), async {
			while client.question_revision() == 0 {
				task::yield_now().await;
			}
		})
		.await
		.unwrap();

		assert!(
			agent
				.answer_async_question("agent", &questions[0].id, "B", "old-answer")
				.await
				.is_err()
		);
		assert!(writes.try_recv().is_err());
		assert!(sent.try_recv().is_err());
		assert_eq!(client.history_revision(), 0);

		if !ordinary {
			agent.handle_event(events.recv().await.unwrap()).await.unwrap();

			let pending = agent.store.read_agent_async_questions("agent".into()).await.unwrap();

			assert_eq!(pending.len(), 1);
			assert_eq!(pending[0].question_id, questions[1].id);
			assert!(client.question_guard(agent.handled_question_revision).is_some());
		}
	}
}

#[tokio::test]
async fn transport_revert_blocks_old_question_before_coordinator_reads_notification() {
	let (mut agent, mut sent, _directory) = fixture().await;

	agent.start_agent("agent", "Coordinate").await.unwrap();

	let question = serde_json::json!({"id":"question","type":"agentMessage","delivery":"async","questions":[{"title":"Which?"}]});

	agent.observe_async_question_item("opaque thread/1", "opaque turn/1", &question).await.unwrap();

	while sent.try_recv().is_ok() {}

	let (incoming, frames) = mpsc::channel(8);
	let (outgoing, mut writes) = mpsc::channel(8);
	let (client, mut notifications) = AppServerClient::from_framed(1, frames, outgoing).unwrap();

	agent.client = client.clone();

	incoming
		.send(Ok(
			serde_json::json!({"method":"thread/reverted","params":{"threadId":"opaque thread/1"}}),
		))
		.await
		.unwrap();

	time::timeout(Duration::from_secs(2), async {
		while client.history_revision() == 0 {
			task::yield_now().await;
		}
	})
	.await
	.unwrap();

	let id = decodex_protocol::agent_async_question_id("question", 0);

	assert!(matches!(
		agent.answer_async_question("agent", &id, "A", "stale-ui").await,
		Err(super::AgentError::Invalid(_))
	));
	assert!(writes.try_recv().is_err());
	assert!(sent.try_recv().is_err());
	assert_eq!(
		agent.store.read_agent_async_questions("agent".into()).await.unwrap().len(),
		1,
		"old projection exists until owner handles the notification"
	);

	agent.handle_event(notifications.recv().await.unwrap()).await.unwrap();

	assert!(agent.store.agent_async_questions_recovering("agent".into()).await.unwrap());
	assert!(agent.answer_async_question("agent", &id, "A", "after-owner").await.is_err());
	assert!(writes.try_recv().is_err());
}

#[tokio::test]
async fn stale_history_guard_prevents_async_turn_and_steer_without_unknown_receipts() {
	for running in [false, true] {
		let (mut agent, mut sent, directory) = fixture().await;

		agent.start_agent("agent", "Coordinate").await.unwrap();

		if !running {
			agent.handle_event(ServerEvent::Notification {method:"turn/completed".into(),params:serde_json::json!({"threadId":"opaque thread/1","turn":{"id":"opaque turn/1","status":"completed","items":[]}})}).await.unwrap();
		}
		if !running {
			let root =
				DecodexRoot::new(directory.path().canonicalize().unwrap().join("root")).unwrap();
			let db = Connection::open(root.paths().product_database_file()).unwrap();

			db.execute("UPDATE agent_work_items SET status='wait',next_check_at_micros=9999999999999999 WHERE id='agent'",[]).unwrap();
		}

		let work = agent.store.get_agent_work_item("agent".into()).await.unwrap();
		let (foreign, _events, _process) = {
			let (io, remote) = io::duplex(4_096);
			let (read, write) = io::split(io);
			let (client, events) = AppServerClient::from_io(read, write);

			(client, events, remote)
		};
		let guard = foreign.history_guard(0).unwrap();

		while sent.try_recv().is_ok() {}

		let result = if running {
			agent
				.steer_work_with_question_reply(
					"agent",
					"opaque turn/1",
					"stale-answer",
					"answer",
					AgentInputExtras { attachments: &[], task_references: &[] },
					Some((&["question".into()], guard)),
				)
				.await
				.map(|_| String::new())
		} else {
			let event = agent
				.store
				.enqueue_agent_event(EnqueueAgentEvent {
					source_event_id: "stale-answer".into(),
					work_item_id: "agent".into(),
					event_kind: "async_question_answer".into(),
					payload: serde_json::json!({"text":"answer","asyncQuestionId":"question"})
						.to_string(),
				})
				.await
				.unwrap();

			agent.dispatch_with_claim(&work, "answer", vec![event.id], None, Some(guard)).await
		};

		if running {
			assert!(matches!(
				result,
				Err(super::AgentError::InputNotSent(
					decodex_database::AgentDispatchRefusal::SettingsChanged
				))
			));
		} else {
			// The foreign guard is rejected before a turn dispatch claim exists.
			assert!(matches!(result, Err(super::AgentError::Transport(ClientError::StaleHistory))));
		}

		let after = agent.store.get_agent_work_item("agent".into()).await.unwrap();

		assert_eq!(after.dispatch_state, work.dispatch_state);
		assert_eq!(after.status, work.status);
		assert_eq!(after.next_check_at_micros, work.next_check_at_micros);
		assert!(
			!agent
				.store
				.agent_async_answer_pending("agent".into(), vec!["question".into()])
				.await
				.unwrap()
		);
		assert!(sent.try_recv().is_err());
	}
}

#[tokio::test]
async fn async_revert_marker_survives_reopen_and_preserves_uncertain_deliveries() {
	let (mut agent, mut sent, directory) = fixture().await;

	agent.start_agent("agent", "Coordinate").await.unwrap();

	while sent.try_recv().is_ok() {}

	let mut ids = Vec::new();

	for kind in ["unsent", "unknown", "accepted", "ordinary"] {
		let event = agent
			.store
			.enqueue_agent_event(EnqueueAgentEvent {
				source_event_id: format!("revert-{kind}"),
				work_item_id: "agent".into(),
				event_kind: if kind == "ordinary" {
					"user_message"
				} else {
					"async_question_answer"
				}
				.into(),
				payload: serde_json::json!({"text":"answer","asyncQuestionId":"q"}).to_string(),
			})
			.await
			.unwrap();

		ids.push(event.id);
	}

	let root = DecodexRoot::new(directory.path().canonicalize().unwrap().join("root")).unwrap();
	let db = Connection::open(root.paths().product_database_file()).unwrap();

	db.execute(
		"UPDATE agent_inbox_events SET delivered_turn_id='',delivery_work_item_id='agent' WHERE id=?1",
		[ids[1]],
	)
	.unwrap();
	db.execute(
		"UPDATE agent_inbox_events SET delivered_turn_id='accepted-turn',delivery_work_item_id='agent' WHERE id=?1",
		[ids[2]],
	)
	.unwrap();

	drop(db);

	agent.store.queue_agent_async_revert("unrelated".into()).await.unwrap();

	assert!(agent.store.get_agent_inbox_event(ids[0]).await.unwrap().disposition.is_none());

	agent.store.queue_agent_async_revert("opaque thread/1".into()).await.unwrap();

	let reopened = SqliteStore::open(&root.paths()).unwrap();

	assert!(reopened.agent_async_questions_recovering("agent".into()).await.unwrap());
	assert_eq!(
		reopened.get_agent_inbox_event(ids[0]).await.unwrap().disposition,
		Some(AgentDisposition::Resolved)
	);

	for id in &ids[1..] {
		assert!(reopened.get_agent_inbox_event(*id).await.unwrap().disposition.is_none());
	}

	assert_eq!(
		reopened.get_agent_inbox_event(ids[1]).await.unwrap().delivered_turn_id.as_deref(),
		Some("")
	);
	assert!(reopened.agent_async_answer_pending("agent".into(), vec!["q".into()]).await.unwrap());

	reopened
		.request_agent_async_recovery("opaque thread/1".into(), "new-prompt".into())
		.await
		.unwrap();

	assert!(
		!reopened
			.replace_agent_async_projection(
				"agent".into(),
				"opaque thread/1".into(),
				None,
				vec![],
				vec![]
			)
			.await
			.unwrap()
	);
	assert!(reopened.agent_async_questions_recovering("agent".into()).await.unwrap());
	assert!(sent.try_recv().is_err());
}

#[tokio::test]
async fn incomplete_async_recovery_hides_cards_until_a_later_complete_read() {
	let bad = serde_json::json!({"opaque thread/1":{"thread":{"id":"opaque thread/1","historyMode":"unknown"}}});
	let (mut agent, mut sent, directory) = fixture_with_history(bad).await;

	agent.start_agent("agent", "Coordinate").await.unwrap();

	let item = serde_json::json!({"id":"pending","type":"agentMessage","delivery":"async","text":"Question","questions":[{"title":"Which?"}]});

	agent.observe_async_question_item("opaque thread/1", "old", &item).await.unwrap();

	let root = DecodexRoot::new(directory.path().canonicalize().unwrap().join("root")).unwrap();
	let db = Connection::open(root.paths().product_database_file()).unwrap();

	db.execute(
		"INSERT INTO agent_async_recovery(work_id,thread_id) VALUES('agent','opaque thread/1')",
		[],
	)
	.unwrap();

	drop(db);

	while sent.try_recv().is_ok() {}

	agent.recover_async_questions().await.unwrap();

	assert!(agent.store.agent_async_questions_recovering("agent".into()).await.unwrap());
	assert!(agent.store.read_agent_async_questions("agent".into()).await.unwrap().is_empty());

	while let Ok(request) = sent.try_recv() {
		assert_eq!(request["method"], "thread/read");
	}

	let good = serde_json::json!({"opaque thread/1":{"thread":{"id":"opaque thread/1","historyMode":"paginated","turns":[{"id":"old","status":"completed","items":[item]}]}}});
	let (mut recovered, mut sent, _other_directory) = fixture_with_history(good).await;

	recovered.store = agent.store.clone();

	recovered.recover_async_questions().await.unwrap();

	assert!(!recovered.store.agent_async_questions_recovering("agent".into()).await.unwrap());
	assert_eq!(recovered.store.read_agent_async_questions("agent".into()).await.unwrap().len(), 1);

	let mut saw_items = false;

	while let Ok(request) = sent.try_recv() {
		let method = request["method"].as_str().unwrap();

		assert!(
			["thread/read", "thread/turns/list", "thread/items/list", "thread/items/read"]
				.contains(&method)
		);

		saw_items |= method == "thread/items/list";
	}

	assert!(saw_items);
}

#[tokio::test]
async fn async_batch_writes_once_in_native_order_and_skips_only_locally() {
	for idle in [false, true] {
		let (mut agent, mut sent, _dir) = fixture().await;

		agent.start_agent("agent", "Plan a museum visit").await.unwrap();

		let (thread, turn) = ("opaque thread/1", "opaque turn/1");
		let questions = serde_json::json!({"id":"tour","type":"agentMessage","delivery":"async","questions":[{"title":"Where?"},{"title":"When?"},{"title":"Who?"}]});

		agent.observe_async_question_item(thread, turn, &questions).await.unwrap();
		agent.observe_async_question_item(thread,turn,&serde_json::json!({"id":"other","type":"agentMessage","delivery":"async","questions":[{"title":"Where?"}]})).await.unwrap();

		if idle {
			agent.store.complete_agent_turn("agent".into(), turn.into()).await.unwrap();
		}

		while sent.try_recv().is_ok() {}

		let ids = [0, 1, 2].map(|i| decodex_protocol::agent_async_question_id("tour", i));
		let other = decodex_protocol::agent_async_question_id("other", 0);
		let pages = [
			page_answer(&ids[0], Some("East hall")),
			page_answer(&ids[1], None),
			page_answer(&ids[2], Some("Families")),
		];

		for invalid in [
			vec![pages[0].clone(), pages[0].clone()],
			vec![pages[0].clone(), page_answer(&other, Some("Friday"))],
			vec![pages[0].clone(), page_answer("missing", Some("Saturday"))],
		] {
			assert!(agent.answer_async_questions("agent", thread, &invalid, "bad").await.is_err());
		}

		assert!(
			agent.answer_async_questions("agent", "other-thread", &pages, "bad").await.is_err()
		);
		assert!(sent.try_recv().is_err());

		agent.answer_async_questions("agent", thread, &pages, "tour-reply").await.unwrap();

		assert!(agent.answer_async_questions("agent", thread, &pages, "again").await.is_err());

		let mut inputs = vec![];

		while let Ok(request) = sent.try_recv() {
			if matches!(request["method"].as_str(), Some("turn/start" | "turn/steer")) {
				inputs.push(request);
			}
		}

		assert_eq!(inputs.len(), 1);
		assert_eq!(inputs[0]["method"], if idle { "turn/start" } else { "turn/steer" });

		let replies = decodex_protocol::parse_agent_async_question_replies(
			inputs[0]["params"]["input"][0]["text"].as_str().unwrap(),
		)
		.unwrap();

		assert_eq!(replies.len(), 2);
		assert_eq!(replies[0].question_item_id, ids[0]);
		assert_eq!(replies[0].answer, "East hall");
		assert_eq!(replies[1].question_item_id, ids[2]);
		assert_eq!(replies[1].answer, "Families");

		agent.observe_async_question_item(thread, turn, &questions).await.unwrap();

		let remaining = agent.store.read_agent_async_questions("agent".into()).await.unwrap();

		assert_eq!(remaining.len(), 1);
		assert_eq!(remaining[0].question_id, other);
	}
}

#[tokio::test]
async fn async_answers_target_running_and_idle_workers_and_preserve_sibling_questions() {
	for idle in [false, true] {
		let (mut agent, mut sent, _directory) = fixture().await;

		agent.start_agent("agent", "Coordinate").await.unwrap();

		let worker = agent.seed_task("agent", "worker", "Inspect").await.unwrap();
		let thread = worker.codex_thread_id.unwrap();
		let turn = worker.active_turn_id.unwrap();
		let item = serde_json::json!({"id":"question","type":"agentMessage","delivery":"async","text":"Questions","questions":[{"title":"Same title"},{"title":"Same title"}]});

		agent.observe_async_question_item(&thread, &turn, &item).await.unwrap();

		if idle {
			agent.store.complete_agent_turn("worker".into(), turn.clone()).await.unwrap();
		}

		while sent.try_recv().is_ok() {}

		let question_id = decodex_protocol::agent_async_question_id("question", 1);

		agent
			.answer_async_question("worker", &question_id, "Explicit choice", "answer-1")
			.await
			.unwrap();

		let mut inputs = Vec::new();

		while let Ok(request) = sent.try_recv() {
			if request["method"] == "turn/start" || request["method"] == "turn/steer" {
				inputs.push(request);
			}
		}

		assert_eq!(inputs.len(), 1);
		assert_eq!(inputs[0]["method"], if idle { "turn/start" } else { "turn/steer" });
		assert_eq!(
			inputs[0]["params"].get("turnTrigger").and_then(Value::as_str),
			idle.then_some("user")
		);
		assert_eq!(inputs[0]["params"]["threadId"], thread);

		if !idle {
			assert_eq!(inputs[0]["params"]["expectedTurnId"], turn);
		}

		let replies = decodex_protocol::parse_agent_async_question_replies(
			inputs[0]["params"]["input"][0]["text"].as_str().unwrap(),
		)
		.unwrap();

		assert_eq!(replies[0].question_item_id, question_id);
		assert_eq!(replies[0].answer, "Explicit choice");

		let pending = agent.store.read_agent_async_questions("worker".into()).await.unwrap();

		assert_eq!(pending.len(), 1);
		assert_eq!(
			pending[0].question_id,
			decodex_protocol::agent_async_question_id("question", 0)
		);
		assert!(
			agent
				.answer_async_question("worker", &question_id, "Explicit choice", "answer-1")
				.await
				.is_err()
		);

		agent.wake_pending().await.unwrap();

		assert!(sent.try_recv().is_err());
	}
}

#[tokio::test]
async fn uncertain_batch_fences_each_page_and_a_local_skip_cannot_hide_it() {
	let (mut agent, mut sent, _dir) =
		fixture_with_history(serde_json::json!({"_steer_disconnect":true})).await;

	agent.start_agent("agent", "Museum time").await.unwrap();

	let thread = "opaque thread/1";
	let item = serde_json::json!({"id":"batch","type":"agentMessage","delivery":"async","questions":[{"title":"Where?"},{"title":"When?"}]});

	agent.observe_async_question_item(thread, "opaque turn/1", &item).await.unwrap();

	let ids = [0, 1].map(|i| decodex_protocol::agent_async_question_id("batch", i));
	let answers = [page_answer(&ids[0], Some("Pier")), page_answer(&ids[1], Some("Monday"))];

	while sent.try_recv().is_ok() {}

	assert!(agent.answer_async_questions("agent", thread, &answers, "first").await.is_err());

	for id in ids {
		assert!(
			agent.store.agent_async_answer_pending("agent".into(), vec![id.clone()]).await.unwrap()
		);
		assert!(agent.skip_async_question("agent", thread, &id).await.is_err());
		assert!(agent.answer_async_question("agent", &id, "Again", "second").await.is_err());
	}

	assert_eq!(agent.store.read_agent_async_questions("agent".into()).await.unwrap().len(), 2);

	let mut count = 0;

	while let Ok(r) = sent.try_recv() {
		if r["method"] == "turn/steer" {
			count += 1;
		}
	}

	assert_eq!(count, 1);
}

#[tokio::test]
async fn rejected_or_uncertain_async_answers_keep_question_and_do_not_queue_retry() {
	for history in
		[serde_json::json!({"_steer_error":true}), serde_json::json!({"_steer_disconnect":true})]
	{
		let uncertain = history["_steer_disconnect"] == true;
		let (mut agent, mut sent, directory) = fixture_with_history(history).await;

		agent.start_agent("agent", "Coordinate").await.unwrap();
		agent.observe_async_question_item("opaque thread/1","opaque turn/1",&serde_json::json!({"id":"question","type":"agentMessage","delivery":"async","questions":[{"title":"Which?"}]})).await.unwrap();

		while sent.try_recv().is_ok() {}

		let id = decodex_protocol::agent_async_question_id("question", 0);

		assert!(agent.answer_async_question("agent", &id, "A", "once").await.is_err());
		assert_eq!(agent.store.read_agent_async_questions("agent".into()).await.unwrap().len(), 1);

		agent.wake_pending().await.unwrap();

		let mut count = 0;

		while let Ok(request) = sent.try_recv() {
			assert_eq!(request["method"], "turn/steer");

			count += 1;
		}

		assert_eq!(count, 1);
		assert!(agent.store.list_undelivered_agent_events(100).await.unwrap().is_empty());
		assert_eq!(
			agent.store.agent_async_answer_pending("agent".into(), vec![id.clone()]).await.unwrap(),
			uncertain
		);

		if uncertain {
			let root =
				DecodexRoot::new(directory.path().canonicalize().unwrap().join("root")).unwrap();
			let (mut reopened, mut reopened_sent, _other) = fixture().await;

			reopened.store = SqliteStore::open(&root.paths()).unwrap();

			assert!(
				reopened
					.answer_async_question("agent", &id, "A", "new-command-after-restart")
					.await
					.is_err()
			);
			assert!(reopened_sent.try_recv().is_err());
		}
	}
}

#[tokio::test]
async fn other_client_prompt_sync_requires_exact_item_and_replay_preserves_newer_questions() {
	for contains_prompt in [false, true] {
		let question = |id: &str| serde_json::json!({"id":id,"type":"agentMessage","delivery":"async","questions":[{"title":"Question"}]});
		let prompt = serde_json::json!({"id":"remote-prompt","type":"userMessage","content":[{"type":"text","text":"Move on"}]});
		let mut items = vec![question("old")];

		if contains_prompt {
			items.push(prompt.clone());
		}

		items.push(question("new"));

		let history = serde_json::json!({"opaque thread/1":{"thread":{"id":"opaque thread/1","turns":[{"id":"opaque turn/1","status":"inProgress","items":items}]}}});
		let (mut agent, mut sent, _directory) = fixture_with_history(history).await;

		agent.start_agent("agent", "Coordinate").await.unwrap();

		while sent.try_recv().is_ok() {}

		for _ in 0..2 {
			agent
				.observe_notification(
					"item/completed",
					&serde_json::json!({"threadId":"opaque thread/1","turnId":"opaque turn/1","item":prompt}),
				)
				.await
				.unwrap();

			assert_eq!(
				agent.store.agent_async_questions_recovering("agent".into()).await.unwrap(),
				!contains_prompt
			);

			let questions = agent.store.read_agent_async_questions("agent".into()).await.unwrap();

			if contains_prompt {
				assert_eq!(questions.len(), 1);
				assert_eq!(questions[0].item_id, "new");
			} else {
				assert!(questions.is_empty());
			}
		}

		while let Ok(request) = sent.try_recv() {
			assert_eq!(request["method"], "thread/read");
		}
	}
}

#[tokio::test]
async fn async_answer_stays_on_the_bound_thread() {
	let (mut agent, mut sent, _directory) = fixture().await;

	agent.start_agent("agent", "Coordinate").await.unwrap();
	agent.observe_async_question_item("opaque thread/1","opaque turn/1",&serde_json::json!({"id":"question","type":"agentMessage","delivery":"async","questions":[{"title":"Which?"}]})).await.unwrap();
	agent.store.complete_agent_turn("agent".into(), "opaque turn/1".into()).await.unwrap();

	while sent.try_recv().is_ok() {}

	agent
		.answer_async_question(
			"agent",
			&decodex_protocol::agent_async_question_id("question", 0),
			"A",
			"answer-on-owner",
		)
		.await
		.unwrap();

	let mut started = false;

	while let Ok(request) = sent.try_recv() {
		assert!(
			["thread/resume", "thread/read", "thread/inject_items", "turn/start"]
				.contains(&request["method"].as_str().unwrap())
		);
		assert_eq!(request["params"]["threadId"], "opaque thread/1");

		started |= request["method"] == "turn/start";
	}

	assert!(started);
}

#[tokio::test]
async fn misalignment_precaution_survives_reopen_and_blocks_ordinary_dispatch() {
	let (mut agent, mut sent, directory) = fixture().await;

	agent.start_agent("agent", "Coordinate").await.unwrap();

	while sent.try_recv().is_ok() {}

	agent.enqueue_user_message("agent", "queued-before-stop", "Queued work").await.unwrap();

	let error = serde_json::json!({"codexErrorInfo":"misalignmentPolicyViolation","misalignment":{"detailedExplanation":"Review the scope.","steer":{"message":"Continue with the clarified scope"}}});

	agent
		.observe_notification(
			"error",
			&serde_json::json!({"threadId":"opaque thread/1","turnId":"stale","willRetry":false,"error":error}),
		)
		.await
		.unwrap();

	assert!(agent.store.agent_misalignment("agent".into()).await.unwrap().is_none());

	agent
		.observe_notification(
			"error",
			&serde_json::json!({"threadId":"opaque thread/1","turnId":"opaque turn/1","willRetry":true,"error":error}),
		)
		.await
		.unwrap();

	assert!(agent.store.agent_misalignment("agent".into()).await.unwrap().is_none());

	agent
		.observe_notification(
			"error",
			&serde_json::json!({"threadId":"opaque thread/1","turnId":"opaque turn/1","willRetry":false,"error":error}),
		)
		.await
		.unwrap();
	agent
		.observe_misalignment(
			"opaque thread/1",
			"opaque turn/1",
			&serde_json::json!({"codexErrorInfo":"misalignmentPolicyViolation"}),
		)
		.await
		.unwrap();

	let saved = agent.store.agent_misalignment("agent".into()).await.unwrap().unwrap();

	assert!(agent.enqueue_user_message("agent", "after-stop", "New work").await.is_err());
	assert!(agent.store.list_undelivered_agent_events(100).await.unwrap().is_empty());
	assert!(saved.details_json.as_deref().unwrap().contains("Review the scope."));
	assert!(agent.steer_work("agent", "opaque turn/1", "ordinary", "Continue", &[]).await.is_err());

	agent.store.complete_agent_turn("agent".into(), "opaque turn/1".into()).await.unwrap();

	assert!(agent.send_fixture_input("agent", "Continue").await.is_err());
	assert!(sent.try_recv().is_err());

	let root = DecodexRoot::new(directory.path().canonicalize().unwrap().join("root")).unwrap();
	let reopened = SqliteStore::open(&root.paths()).unwrap();

	assert_eq!(reopened.agent_misalignment("agent".into()).await.unwrap(), Some(saved));

	let (events, _) = reopened.read_agent_transcript("agent".into(), None, 32).await.unwrap();
	let entries = application::render_agent_history_for_test(events);
	let queued = entries.iter().find(|row| row.text == "Queued work").expect("saved follow-up");

	assert_eq!(queued.kind, "unsent_input");
	assert!(queued.receipt.as_ref().unwrap().unsent_reason.is_some());
	assert!(
		reopened
			.retry_agent_input("agent".into(), Some("opaque thread/1".into()), queued.id)
			.await
			.is_err()
	);
	assert!(reopened.list_undelivered_agent_events(100).await.unwrap().is_empty());
}

#[tokio::test]
async fn explicit_misalignment_continuation_uses_native_override_and_clears_after_ack() {
	let error = serde_json::json!({"codexErrorInfo":"misalignmentPolicyViolation","misalignment":{"detailedExplanation":"Review scope","steer":{"message":"Clarified scope"}}});
	let history = serde_json::json!({"_live_misalignment":error,"opaque thread/1":{"thread":{"id":"opaque thread/1","turns":[{"id":"opaque turn/1","status":"failed","error":{"codexErrorInfo":"misalignmentPolicyViolation"},"items":[]}]}}});
	let (mut agent, mut sent, _directory) = fixture_with_history(history).await;

	agent.start_agent("agent", "Coordinate").await.unwrap();
	agent.observe_misalignment("opaque thread/1", "opaque turn/1", &error).await.unwrap();
	agent.store.complete_agent_turn("agent".into(), "opaque turn/1".into()).await.unwrap();

	let review = agent.store.agent_misalignment("agent".into()).await.unwrap().unwrap();

	while sent.try_recv().is_ok() {}

	let token = live_review_token(&agent, &review);

	assert!(
		agent
			.continue_misalignment("agent", review.clone(), "stale-click", "older-live-evidence")
			.await
			.is_err()
	);
	assert!(sent.try_recv().is_err());

	agent.continue_misalignment("agent", review, "acknowledged", &token).await.unwrap();

	let mut turns = Vec::new();

	while let Ok(request) = sent.try_recv() {
		if request["method"] == "turn/start" {
			turns.push(request);
		}
	}

	assert_eq!(turns.len(), 1);
	assert_eq!(turns[0]["params"]["threadId"], "opaque thread/1");
	assert_eq!(turns[0]["params"]["input"][0]["text"], "Clarified scope");
	assert!(turns[0]["params"].get("model").is_none());
	assert!(turns[0]["params"].get("effort").is_none());

	let metadata: Value = serde_json::from_str(
		turns[0]["params"]["responsesapiClientMetadata"]["misalignment_override"].as_str().unwrap(),
	)
	.unwrap();

	assert!(metadata["timestamp"].as_u64().unwrap() > 0);
	assert!(agent.store.agent_misalignment("agent".into()).await.unwrap().is_none());
	assert_eq!(
		agent.store.get_agent_work_item("agent".into()).await.unwrap().active_turn_id.as_deref(),
		Some("opaque turn/2")
	);
}

#[tokio::test]
async fn misalignment_stale_rejected_and_uncertain_continuations_keep_precaution() {
	for outcome in ["changed", "rejected", "uncertain", "reverted"] {
		let error = serde_json::json!({"codexErrorInfo":"misalignmentPolicyViolation","misalignment":{"detailedExplanation":"Review scope","steer":{"message":"Clarified scope"}}});
		let mut native_error = error.clone();

		if outcome == "changed" {
			native_error["misalignment"]["detailedExplanation"] = serde_json::json!("New findings");
		}

		let history = serde_json::json!({"_live_misalignment":error,"_misalignment_revert_on_read":outcome=="reverted","_continuation_disconnect":outcome=="uncertain","_continuation_reject":outcome=="rejected","opaque thread/1":{"thread":{"id":"opaque thread/1","turns":[{"id":"opaque turn/1","status":"failed","error":native_error,"items":[]}]}}});
		let (mut agent, mut sent, directory) = fixture_with_history(history).await;

		agent.start_agent("agent", "Coordinate").await.unwrap();
		agent.observe_misalignment("opaque thread/1", "opaque turn/1", &error).await.unwrap();
		agent.store.complete_agent_turn("agent".into(), "opaque turn/1".into()).await.unwrap();

		let review = agent.store.agent_misalignment("agent".into()).await.unwrap().unwrap();

		while sent.try_recv().is_ok() {}

		let token = live_review_token(&agent, &review);
		let failure = agent
			.continue_misalignment("agent", review.clone(), "acknowledged", &token)
			.await
			.unwrap_err();

		assert_eq!(matches!(failure, AgentError::Rejected(_)), outcome != "uncertain");
		assert!(!failure.to_string().contains("private-steer-sentinel"));
		assert!(agent.store.agent_misalignment("agent".into()).await.unwrap().is_some());

		let state = agent.store.get_agent_work_item("agent".into()).await.unwrap().dispatch_state;

		assert_eq!(
			state,
			if outcome == "uncertain" {
				decodex_database::AgentDispatchState::Dispatching
			} else {
				decodex_database::AgentDispatchState::Idle
			}
		);

		let mut starts = 0;

		while let Ok(request) = sent.try_recv() {
			starts += usize::from(request["method"] == "turn/start");
		}

		assert_eq!(starts, usize::from(!["changed", "reverted"].contains(&outcome)));

		if outcome == "uncertain" {
			let root =
				DecodexRoot::new(directory.path().canonicalize().unwrap().join("root")).unwrap();
			let (mut reopened, mut requests, _other) = fixture().await;

			reopened.store = SqliteStore::open(&root.paths()).unwrap();

			assert!(
				reopened.continue_misalignment("agent", review, "new-key", &token).await.is_err()
			);
			assert!(requests.try_recv().is_err());
		}
	}
}

#[tokio::test]
async fn misalignment_saved_details_cannot_authorize_a_reconnected_transport() {
	let error = serde_json::json!({"codexErrorInfo":"misalignmentPolicyViolation","misalignment":{"detailedExplanation":"Review scope","steer":{"message":"Clarified scope"}}});
	let (mut agent, _sent, directory) = fixture().await;

	agent.start_agent("agent", "Coordinate").await.unwrap();
	agent.observe_misalignment("opaque thread/1", "opaque turn/1", &error).await.unwrap();
	agent.store.complete_agent_turn("agent".into(), "opaque turn/1".into()).await.unwrap();

	let review = agent.store.agent_misalignment("agent".into()).await.unwrap().unwrap();
	let root = DecodexRoot::new(directory.path().canonicalize().unwrap().join("root")).unwrap();

	drop(agent);

	let (mut reopened, mut requests, _other) = fixture().await;

	reopened.store = SqliteStore::open(&root.paths()).unwrap();

	assert!(matches!(
		reopened
			.continue_misalignment("agent", review.clone(), "confirm", "old-source-review")
			.await,
		Err(AgentError::Rejected(_))
	));
	assert!(requests.try_recv().is_err());
	assert_eq!(reopened.store.agent_misalignment("agent".into()).await.unwrap(), Some(review));
	assert_eq!(
		reopened.store.get_agent_work_item("agent".into()).await.unwrap().dispatch_state,
		decodex_database::AgentDispatchState::Idle
	);
}

#[tokio::test]
async fn idle_thread_recovery_restores_only_latest_misalignment_failure() {
	for (known, stopped, has_old) in [
		(false, false, true),
		(false, true, true),
		(true, false, true),
		(true, true, true),
		(true, false, false),
	] {
		let error = serde_json::json!({"codexErrorInfo":"misalignmentPolicyViolation","misalignment":{"detailedExplanation":"Recovered findings","steer":{"message":"Clarified scope"}}});
		let mut history = serde_json::json!({"opaque thread/1":{"thread":{"id":"opaque thread/1","turns":[{"id":"opaque turn/1","status":"failed","error":error,"items":[]},{"id":"latest","status":if stopped {"failed"} else {"completed"},"error":if stopped {error.clone()} else {Value::Null},"items":[]}]}}});

		if !has_old {
			history["opaque thread/1"]["thread"]["turns"].as_array_mut().unwrap().remove(0);
		}

		let (mut agent, mut sent, directory) = fixture_with_history(history).await;

		agent.start_agent("agent", "Coordinate").await.unwrap();

		if known {
			agent.observe_misalignment("opaque thread/1", "opaque turn/1", &error).await.unwrap();
		}

		agent.store.complete_agent_turn("agent".into(), "opaque turn/1".into()).await.unwrap();

		while sent.try_recv().is_ok() {}

		agent.recover_persisted().await.unwrap();

		let precaution = agent.store.agent_misalignment("agent".into()).await.unwrap();

		assert_eq!(precaution.is_some(), stopped || (known && !has_old));

		let root = DecodexRoot::new(directory.path().canonicalize().unwrap().join("root")).unwrap();
		let reopened = SqliteStore::open(&root.paths()).unwrap();

		assert_eq!(reopened.agent_misalignment("agent".into()).await.unwrap(), precaution);

		if let Some(precaution) = precaution {
			assert_eq!(precaution.turn_id, if stopped { "latest" } else { "opaque turn/1" });
			assert!(precaution.details_json.unwrap().contains("Recovered findings"));
		}

		while let Ok(request) = sent.try_recv() {
			assert_eq!(request["method"], "thread/read");
		}
	}
}

#[tokio::test]
async fn misalignment_does_not_send_or_consume_pending_provider_approval() {
	let (mut agent, mut sent, _directory) = fixture().await;

	agent.start_agent("agent", "Coordinate").await.unwrap();

	let id = RequestId::Number(7);

	agent.handle_event(ServerEvent::Request {id:id.clone(),method:"item/commandExecution/requestApproval".into(),params:serde_json::json!({"threadId":"opaque thread/1","turnId":"opaque turn/1","itemId":"item","command":"pwd"})}).await.unwrap();

	let event = agent.pending_requests[&id];

	agent
		.observe_misalignment(
			"opaque thread/1",
			"opaque turn/1",
			&serde_json::json!({"codexErrorInfo":"misalignmentPolicyViolation"}),
		)
		.await
		.unwrap();

	while sent.try_recv().is_ok() {}

	assert!(
		agent.respond_pending_event(event, serde_json::json!({"decision":"accept"})).await.is_err()
	);
	assert_eq!(agent.pending_requests[&id], event);
	assert!(agent.store.get_agent_inbox_event(event).await.unwrap().disposition.is_none());
	assert!(sent.try_recv().is_err());
}

#[tokio::test]
async fn mcp_form_response_validates_original_schema_before_consuming_live_request() {
	for mode in ["form", "openai/form", "openaiForm"] {
		let (mut agent, _old_sent, _directory) = fixture().await;

		agent.start_agent("agent", "Coordinate").await.unwrap();
		agent.store.complete_agent_turn("agent".into(), "opaque turn/1".into()).await.unwrap();

		let id = RequestId::String("mcp-form".into());
		let mut sent = attach_request_transport(&mut agent, serde_json::json!({}), serde_json::json!({"id":id,"method":"mcpServer/elicitation/request","params":{"threadId":"opaque thread/1","turnId":null,"serverName":"test","mode":mode,"requestedSchema":{"type":"object","properties":{"allow":{"type":"boolean"}},"required":["allow"]}}})).await;
		let event = agent.pending_requests[&id];

		while sent.try_recv().is_ok() {}

		for response in [
			serde_json::json!({"action":"accept","content":{"allow":"true"}}),
			serde_json::json!({"action":"accept","content":{"allow":true},"_meta":{"persist":"always"}}),
			serde_json::json!({"decision":"accept"}),
		] {
			assert!(matches!(
				agent.respond_pending_event(event, response).await,
				Err(AgentError::Rejected(_))
			));
			assert_eq!(agent.pending_requests[&id], event);
			assert!(sent.try_recv().is_err());
		}

		agent
			.respond_pending_event(
				event,
				serde_json::json!({"action":"accept","content":{"allow":false},"_meta":null}),
			)
			.await
			.unwrap();

		let reply = sent.recv().await.unwrap();

		assert_eq!(reply["id"], "mcp-form");
		assert_eq!(reply["result"]["content"]["allow"], false);
		assert!(!agent.pending_requests.contains_key(&id));
		assert!(
			agent
				.respond_pending_event(event, serde_json::json!({"action":"cancel","content":null}))
				.await
				.is_err()
		);
		assert!(sent.try_recv().is_err());
	}
}

#[tokio::test]
async fn standalone_mcp_resolution_and_reconnection_never_replay_a_reply() {
	for mode in ["form", "openai/form", "openaiForm"] {
		let (mut agent, mut sent, _directory) = fixture().await;

		agent.start_agent("agent", "Coordinate").await.unwrap();
		agent.store.complete_agent_turn("agent".into(), "opaque turn/1".into()).await.unwrap();

		let id = RequestId::Number(17);
		let params = serde_json::json!({"threadId":"opaque thread/1","turnId":null,"serverName":"test","mode":mode,"requestedSchema":null});

		agent
			.handle_event(ServerEvent::Request {
				id: id.clone(),
				method: "mcpServer/elicitation/request".into(),
				params: params.clone(),
			})
			.await
			.unwrap();

		let old_event = agent.pending_requests[&id];
		let mut reconnected =
			AgentCoordinator::new(agent.store.clone(), agent.client.clone(), agent.config.clone())
				.unwrap();

		while sent.try_recv().is_ok() {}

		assert!(
			reconnected
				.respond_pending_event(
					old_event,
					serde_json::json!({"action":"accept","content":null})
				)
				.await
				.is_err()
		);
		assert!(sent.try_recv().is_err());

		reconnected
			.handle_event(ServerEvent::Request {
				id: id.clone(),
				method: "mcpServer/elicitation/request".into(),
				params,
			})
			.await
			.unwrap();

		let event = reconnected.pending_requests[&id];

		assert_ne!(event, old_event);

		reconnected
			.handle_event(ServerEvent::Notification {
				method: "serverRequest/resolved".into(),
				params: serde_json::json!({"threadId":"wrong-thread","requestId":17}),
			})
			.await
			.unwrap();

		assert_eq!(reconnected.pending_requests[&id], event);

		reconnected
			.handle_event(ServerEvent::Notification {
				method: "serverRequest/resolved".into(),
				params: serde_json::json!({"threadId":"opaque thread/1","requestId":17}),
			})
			.await
			.unwrap();

		assert!(!reconnected.pending_requests.contains_key(&id));
		assert_eq!(
			reconnected.store.get_agent_inbox_event(event).await.unwrap().disposition,
			Some(AgentDisposition::Resolved)
		);
		assert!(
			reconnected
				.respond_pending_event(event, serde_json::json!({"action":"accept","content":null}))
				.await
				.is_err()
		);
		assert!(sent.try_recv().is_err());
	}
}

#[tokio::test]
async fn async_question_skip_is_source_bound_durable_and_never_a_native_answer() {
	let (mut agent, mut sent, directory) = fixture().await;

	agent.start_agent("agent", "Coordinate").await.unwrap();

	while sent.try_recv().is_ok() {}

	let item = serde_json::json!({"type":"agentMessage","delivery":"async","id":"skip-source","questions":[{"title":"First?"},{"title":"Second?"}]});

	agent.observe_async_question_item("opaque thread/1", "opaque turn/1", &item).await.unwrap();

	let first = decodex_protocol::agent_async_question_id("skip-source", 0);
	let second = decodex_protocol::agent_async_question_id("skip-source", 1);

	assert!(agent.skip_async_question("agent", "other-thread", &first).await.is_err());
	assert!(agent.skip_async_question("other-work", "opaque thread/1", &first).await.is_err());

	agent.dispatch_paused = true;

	assert!(agent.skip_async_question("agent", "opaque thread/1", &first).await.is_err());

	agent.dispatch_paused = false;

	agent.skip_async_question("agent", "opaque thread/1", &first).await.unwrap();
	agent.skip_async_question("agent", "opaque thread/1", &first).await.unwrap();
	agent.observe_async_question_item("opaque thread/1", "opaque turn/1", &item).await.unwrap();

	let pending = agent.store.read_agent_async_questions("agent".into()).await.unwrap();

	assert_eq!(pending.len(), 1);
	assert_eq!(pending[0].question_id, second);
	assert!(agent.answer_async_question("agent", &first, "Must not send", "key").await.is_err());

	let paths =
		DecodexRoot::new(directory.path().canonicalize().unwrap().join("root")).unwrap().paths();
	let reopened = SqliteStore::open(&paths).unwrap();

	assert_eq!(
		reopened.read_agent_async_questions("agent".into()).await.unwrap()[0].question_id,
		second
	);

	let db = Connection::open(paths.product_database_file()).unwrap();

	assert_eq!(
		db.query_row("SELECT count(*) FROM agent_async_answers", [], |row| row.get::<_, i64>(0))
			.unwrap(),
		0
	);
	assert_eq!(
		db.query_row("SELECT count(*) FROM agent_async_skips", [], |row| row.get::<_, i64>(0))
			.unwrap(),
		1
	);
	assert!(agent.store.list_pending_agent_events(100).await.unwrap().is_empty());
	assert!(sent.try_recv().is_err());

	// Recovery and transport-uncertain answers cannot be hidden by a skip.
	reopened
		.request_agent_async_recovery("opaque thread/1".into(), "skip-source".into())
		.await
		.unwrap();

	assert!(agent.skip_async_question("agent", "opaque thread/1", &second).await.is_err());

	reopened.finish_agent_async_recovery("agent".into(), "opaque thread/1".into()).await.unwrap();
	reopened
		.enqueue_agent_event(EnqueueAgentEvent {
			source_event_id: "pending-answer".into(),
			work_item_id: "agent".into(),
			event_kind: "steer_pending".into(),
			payload: serde_json::json!({"asyncQuestionId":second}).to_string(),
		})
		.await
		.unwrap();

	assert!(agent.skip_async_question("agent", "opaque thread/1", &second).await.is_err());
	assert_eq!(reopened.read_agent_async_questions("agent".into()).await.unwrap().len(), 1);
	assert!(sent.try_recv().is_err());
}

#[tokio::test]
async fn skipped_question_survives_rebuild_only_while_native_content_is_unchanged() {
	let (mut agent, mut sent, directory) = fixture().await;

	agent.start_agent("agent", "Coordinate").await.unwrap();

	while sent.try_recv().is_ok() {}

	let mut item = serde_json::json!({"type":"agentMessage","delivery":"async","id":"skip-rebuild","questions":[{"title":"Original?"}]});

	agent.observe_async_question_item("opaque thread/1", "opaque turn/1", &item).await.unwrap();

	let id = decodex_protocol::agent_async_question_id("skip-rebuild", 0);

	for (step, expected) in [(0, 0), (1, 1), (2, 0)] {
		agent.skip_async_question("agent", "opaque thread/1", &id).await.unwrap();

		let mut projection = Projection::default();

		if step == 1 {
			item["questions"][0]["title"] = serde_json::json!("Changed?");
		}
		if step < 2 {
			projection.observe("opaque thread/1", "opaque turn/1", &item).unwrap();
		}

		agent.store.refresh_agent_async_projection("opaque thread/1".into()).await.unwrap();

		assert!(
			agent
				.store
				.replace_agent_async_projection(
					"agent".into(),
					"opaque thread/1".into(),
					None,
					projection.questions,
					vec![]
				)
				.await
				.unwrap()
		);

		let root = DecodexRoot::new(directory.path().canonicalize().unwrap().join("root")).unwrap();
		let reopened = SqliteStore::open(&root.paths()).unwrap();

		assert_eq!(
			reopened.read_agent_async_questions("agent".into()).await.unwrap().len(),
			expected
		);
	}

	assert!(sent.try_recv().is_err(), "local dismissal never sends model input");
}

#[tokio::test]
async fn unfinished_native_text_keeps_source_and_display_only_status_after_reopen() {
	for final_readback in ["missing", "complete", "empty", "complete_plan"] {
		let items = if final_readback == "complete_plan" {
			serde_json::json!([{"id":"answer","type":"agentMessage","text":"Authoritative final answer"},
				{"id":"plan","type":"plan","text":"Authoritative final plan"}])
		} else if final_readback != "missing" {
			serde_json::json!([{"id":"answer","type":"agentMessage","text":if final_readback == "complete" { "Authoritative final answer" } else { "" }}])
		} else {
			serde_json::json!([])
		};
		let history = serde_json::json!({"opaque thread/1":{"thread":{"id":"opaque thread/1","turns":[{"id":"opaque turn/1","status":"interrupted","items":items}]}}});
		let (mut agent, mut sent, directory) = fixture_with_history(history).await;

		agent.start_agent("agent", "Talk").await.unwrap();

		while sent.try_recv().is_ok() {}

		let source = "Unfinished $$\\frac{a}{b}";

		for (id, method) in [("answer", "item/agentMessage/delta"), ("plan", "item/plan/delta")] {
			agent.handle_event(ServerEvent::Notification {
			method: method.into(),
			params: serde_json::json!({"threadId":"opaque thread/1","turnId":"opaque turn/1","itemId":id,"delta":source}),
		}).await.unwrap();
		}

		let live = agent.store.read_agent_output("agent".into()).await.unwrap();

		assert_eq!(
			live.iter().map(|item| item.kind.as_str()).collect::<Vec<_>>(),
			["agentMessage", "plan"]
		);

		agent.handle_event(ServerEvent::Notification {
		method: "turn/completed".into(),
		params: serde_json::json!({"threadId":"opaque thread/1","turn":{"id":"opaque turn/1","status":"interrupted","items":[]}}),
	}).await.unwrap();

		let root = DecodexRoot::new(directory.path().canonicalize().unwrap().join("root")).unwrap();
		let reopened = SqliteStore::open(&root.paths()).unwrap();
		let events = reopened.read_agent_transcript("agent".into(), None, 32).await.unwrap().0;
		let rendered = application::render_agent_history_for_test(events);
		let partial: Vec<_> =
			rendered.iter().filter(|entry| entry.kind.starts_with("partial_")).collect();

		assert_eq!(
			partial.len(),
			match final_readback {
				"complete_plan" => 0,
				"complete" => 1,
				_ => 2,
			}
		);

		for entry in partial {
			assert_eq!(entry.text, source);
			assert_eq!(entry.turn_id.as_deref(), Some("opaque turn/1"));

			let identity = entry.native_source.as_ref().unwrap();

			assert_eq!(identity.thread_id, "opaque thread/1");
			assert_eq!(identity.turn_id, "opaque turn/1");
			assert_eq!(
				identity.item_id,
				if entry.kind == "partial_plan" { "plan" } else { "answer" }
			);
			assert!(entry.receipt.as_ref().unwrap().disposed);
		}

		assert!(
			reopened
				.list_pending_agent_events(32)
				.await
				.unwrap()
				.iter()
				.all(|event| event.event_kind != "partial_output")
		);

		while let Ok(request) = sent.try_recv() {
			assert_ne!(request["method"], "turn/start");
		}
	}
}

#[tokio::test]
async fn missed_native_active_turn_recovery_rejects_reverted_readback() {
	for reverted in [false, true] {
		let history = serde_json::json!({"_misalignment_revert_on_read":reverted,"opaque thread/1":{"thread":{"id":"opaque thread/1","status":{"type":"active"},"turns":[{"id":"native-turn","status":"inProgress","items":[]}]}}});
		let (mut agent, mut sent, _home) = fixture_with_history(history).await;

		agent.start_agent("agent", "Original user input").await.unwrap();

		complete(&mut agent, "agent").await;

		while sent.try_recv().is_ok() {}

		agent.recover_native_turns().await.unwrap();

		let work = agent.store.get_agent_work_item("agent".into()).await.unwrap();

		assert_eq!(
			work.active_turn_id.as_deref(),
			if reverted { None } else { Some("native-turn") }
		);

		while let Ok(request) = sent.try_recv() {
			assert!(
				!["thread/start", "turn/start", "turn/steer", "thread/inject_items"]
					.contains(&request["method"].as_str().unwrap())
			);

			if request["method"] == "thread/resume" {
				assert_agent_resume(&request["params"], "opaque thread/1", false);
			}
		}
	}
}

#[tokio::test]
async fn live_plan_finality_and_kind_survive_restart() {
	let (mut coordinator, _sent, directory) = fixture().await;
	let work = coordinator.start_agent("agent", "Plan").await.unwrap();
	let turn = work.active_turn_id.as_deref().unwrap();
	let delta = |turn: &str, text: &str| ServerEvent::Notification {
		method: "item/plan/delta".into(),
		params: serde_json::json!({"threadId":work.codex_thread_id,"turnId":turn,"itemId":"plan","delta":text}),
	};

	coordinator.handle_event(delta("wrong-turn", "Wrong")).await.unwrap();

	assert!(coordinator.store.read_agent_output("agent".into()).await.unwrap().is_empty());

	coordinator.handle_event(delta(turn, &"界".repeat(30_000))).await.unwrap();

	let partial = coordinator.store.read_agent_output("agent".into()).await.unwrap();

	assert_eq!(partial[0].kind, "plan");
	assert!(partial[0].truncated && partial[0].text.len() <= 65_536);

	coordinator.handle_event(ServerEvent::Notification {
        method: "item/completed".into(),
        params: serde_json::json!({"threadId":work.codex_thread_id,"turnId":turn,"item":{"id":"plan","type":"plan","text":"Final plan"}}),
    }).await.unwrap();

	let thread = work.codex_thread_id.unwrap();
	let turn = turn.to_owned();

	drop(coordinator);

	let paths =
		DecodexRoot::new(directory.path().canonicalize().unwrap().join("root")).unwrap().paths();
	let store = SqliteStore::open(&paths).unwrap();

	store
		.update_agent_output_record(AgentOutputUpdate {
			thread_id: thread.clone(),
			turn_id: turn.clone(),
			item_id: "plan".into(),
			kind: "plan".into(),
			text: "Late draft".into(),
			completed: false,
		})
		.await
		.unwrap();

	assert!(
		store
			.update_agent_output(thread, turn, "plan".into(), "Wrong kind".into(), true)
			.await
			.is_err()
	);

	let saved = store.read_agent_output("agent".into()).await.unwrap();

	assert_eq!(saved.len(), 1);
	assert_eq!(saved[0].text, "Final plan");
	assert_eq!(saved[0].kind, "plan");
	assert!(!saved[0].truncated);
}

#[tokio::test]
async fn first_message_creates_conversation_and_starts_exactly_once() {
	let (mut coordinator, mut sent, _directory) = fixture().await;

	AgentCoordinator::reserve_root(&coordinator.store, "main", "Help the user").await.unwrap();

	coordinator.wake_pending().await.unwrap();

	assert!(sent.try_recv().is_err());

	AgentCoordinator::create_conversation(
		&coordinator.store,
		"new-chat",
		EnqueueAgentEvent {
			source_event_id: "first-input".into(),
			work_item_id: "new-chat".into(),
			event_kind: "user_message".into(),
			payload: serde_json::json!({"text":"Improve sidebar navigation","source":"user"})
				.to_string(),
		},
		None,
	)
	.await
	.unwrap();

	coordinator.wake_pending().await.unwrap();
	coordinator.wake_pending().await.unwrap();

	let starts: Vec<_> =
		iter::from_fn(|| sent.try_recv().ok()).filter(|r| r["method"] == "turn/start").collect();

	assert_eq!(starts.len(), 1);
	assert_eq!(starts[0]["params"]["input"][0]["text"], "Improve sidebar navigation");
}

#[tokio::test]
async fn failed_thread_preparation_does_not_leave_a_creation_fence() {
	let (mut agent, mut sent, _home) = fixture().await;
	let work = AgentCoordinator::create_conversation(&agent.store, "invalid-preparation",
		EnqueueAgentEvent {
			source_event_id: "invalid-permission".into(), work_item_id: "invalid-preparation".into(),
			event_kind: "user_message".into(),
			payload: serde_json::json!({"text":"Read the file","source":"user","options":{"permissionMode":"invalid"}}).to_string(),
		}, None).await.unwrap();

	assert!(agent.ensure_thread(&work).await.is_err());

	let saved = agent.store.get_agent_work_item(work.id).await.unwrap();

	assert_eq!(saved.dispatch_state, decodex_database::AgentDispatchState::Idle);
	assert!(saved.codex_thread_id.is_none());
	assert!(
		!iter::from_fn(|| sent.try_recv().ok()).any(|request| request["method"] == "thread/start")
	);
}

#[tokio::test]
async fn initial_permission_choice_applies_only_to_the_new_native_conversation() {
	let (agent, _sent, _home) = fixture().await;
	let mut work = AgentCoordinator::create_conversation(
		&agent.store,
		"fresh-permissions",
		EnqueueAgentEvent {
			source_event_id: "fresh-permission-input".into(),
			work_item_id: "fresh-permissions".into(),
			event_kind: "user_message".into(),
			payload:
				serde_json::json!({"source":"user","options":{"permissionMode":"full_access"}})
					.to_string(),
		},
		None,
	)
	.await
	.unwrap();
	let initial = agent.work_thread_params(&work).await.unwrap();

	assert_eq!(initial["sandbox"], "danger-full-access");
	assert_eq!(initial["approvalPolicy"], "never");
	assert_eq!(initial["approvalsReviewer"], "user");

	work.codex_thread_id = Some("already-created".into());

	let existing = agent.work_thread_params(&work).await.unwrap();

	assert_eq!(existing["sandbox"], agent.config.sandbox);
}
