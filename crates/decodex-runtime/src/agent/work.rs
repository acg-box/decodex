//! Business coordination through the existing native input and inbox owners.
mod delivery;
use delivery::Evidence;
use std::{fs::File, path::Path};

use crate::agent::{self, AgentCoordinator, AgentError, AgentWorkItem, Value, native_subagents};
use decodex_core::work::{
	InputEvidence, InputState, KeptResponse, ResultSource, WorkCommand, WorkQuery, WorkResult,
};

/// Contribution previews and delivery checks read the same public text.
fn output_text(item: &Value) -> Option<&str> {
	match item["type"].as_str()? {
		"agentMessage" => crate::agent_message_history::assistant_text(item),
		"plan" => item["text"].as_str(),
		_ => None,
	}
}

pub(super) fn list_query(args: &Value) -> Result<WorkQuery, AgentError> {
	match args.get("query") {
		None => Ok(WorkQuery::default()),
		Some(q) => serde_json::from_value::<WorkQuery>(q.clone())
			.ok()
			.filter(WorkQuery::is_valid)
			.ok_or_else(|| AgentError::Invalid("Invalid Work query".into())),
	}
}

pub(super) fn list_schema() -> Value {
	serde_json::json!({
		"type":"object","additionalProperties":false,
		"properties":{
			"search":{"type":"string"},"project_id":{"type":"string"},
			"after":{"type":"string","description":"Pass next_after from the previous Work page."},
			"filter":{"type":"string","enum":["all","decision","due","inputs","open","paused","blocked","ready","waiting","review","completed","cancelled"]}
		}
	})
}

impl AgentCoordinator {
	pub(super) async fn agent_directory(&self) -> Result<Vec<Value>, AgentError> {
		Ok(self
			.store
			.persistent_agents()
			.await?
			.into_iter()
			.map(|(id, name)| serde_json::json!({"id":id,"name":name}))
			.collect())
	}

	pub(super) async fn work_tool(
		&mut self,
		agent: &AgentWorkItem,
		name: &str,
		args: &Value,
	) -> Result<Value, AgentError> {
		if name == "work_read" {
			if let Some(id) = args["nativeContributionId"].as_str() {
				return self.native_contribution_outputs(agent, id, args["cursor"].as_str()).await;
			}

			let turn = agent
				.active_turn_id
				.clone()
				.ok_or_else(|| AgentError::Invalid("Agent has no active turn".into()))?;
			let selection = args.get("workId");
			let portfolio = match selection {
				Some(Value::String(id)) if !id.trim().is_empty() && !args["query"].is_object() =>
					serde_json::json!(
						self.store.agent_work_portfolio(agent.id.clone(), Some(id.clone())).await?
					),
				Some(_) =>
					return Err(AgentError::Invalid("Select one Work or list a page".into())),
				None => serde_json::json!(
					self.store.agent_work_page(agent.id.clone(), list_query(args)?).await?
				),
			};
			let (events, outputs) =
				self.store.read_agent_transcript(agent.id.clone(), None, 20).await?;
			let mut result = serde_json::json!({
				"portfolio":portfolio,
				"nativeIdentity":{"agentId":agent.id,"threadId":agent.codex_thread_id,"turnId":turn},
				"commandContract":include_str!("work_manage.md").trim(),
				"agents": self.agent_directory().await?,
				"projects":self.store.projects().await?.into_iter()
					.filter(|p|p.lead_agent_id.as_ref()==Some(&agent.id) || p.agent_ids.contains(&agent.id))
					.map(|p|serde_json::json!({"id":p.id,"name":p.name})).collect::<Vec<_>>(),
				"inbox":self.store.list_agent_events_for_turn(agent.id.clone(),turn,100).await?,
				"decisionEvents":events.into_iter()
					.filter(|e| matches!(e.event_kind.as_str(),"user_message"|"async_question_answer"))
					.map(|e|serde_json::json!({"eventId":e.id,"kind":e.event_kind,"deliveredTurnId":e.delivered_turn_id})).collect::<Vec<_>>(),
			});
			if selection.is_some()
				&& portfolio["works"].as_array().is_some_and(|works| !works.is_empty())
			{
				result["publicOutputs"]=Value::Array(outputs.into_iter().map(|output|serde_json::json!({
					"turnId":output.turn_id,"itemId":output.item_id,"kind":output.kind,"text":output.text,"truncated":output.truncated
				})).collect());
			}
			return Ok(result);
		}
		if args["command"]["operation"].as_str() == Some("message_thread") {
			return self.thread_command(agent, args).await;
		}
		if args["command"]["operation"].as_str() == Some("propose_feedback") {
			return self.propose_feedback(agent, args).await;
		}

		let command: WorkCommand = serde_json::from_value(args["command"].clone())
			.map_err(|e| AgentError::Invalid(format!("invalid Work command: {e}")))?;
		let command_id = agent::exact(args, "/commandId")?;
		let mut receipt = serde_json::json!({
			"recorded":true,
			"completion":"Only a current owner assessment completes Work. Native delivery, acceptance and returned evidence remain separate."
		});
		if matches!(
			command,
			WorkCommand::KeepResponse { .. }
				| WorkCommand::ResolvePlan { .. }
				| WorkCommand::StartPlan { .. }
				| WorkCommand::Assign { .. }
				| WorkCommand::Start { .. }
				| WorkCommand::PlanReview { .. }
				| WorkCommand::CancelReview { .. }
				| WorkCommand::RecordFeedback { .. }
				| WorkCommand::LinkInput { .. }
				| WorkCommand::UnlinkInput { .. }
				| WorkCommand::CheckInput { .. }
				| WorkCommand::AnswerDecision { .. }
				| WorkCommand::SetHold { .. }
				| WorkCommand::ShareOverview { .. }
		) {
			return Err(AgentError::Rejected(
				"This choice must come directly from the user".into(),
			));
		}

		if let WorkCommand::ProposePlan { .. } = &command {
			receipt["proposalId"] = command_id.clone().into();
			receipt["status"] =
				"Choose Review plan below this reply or in Work. No assignments have started."
					.into();
		}
		if let WorkCommand::PrepareSubagent { contribution } = &command {
			receipt["nativePrompt"] = contribution.native_prompt().into();
			receipt["nativeTaskName"] = contribution.native_task_name().into();
			receipt["nativeSpawnInstructions"] = "For a new native helper, use nativeTaskName as task_name and nativePrompt as message. Reuse the existing child for a follow-up. Never respawn for a missing binding.".into();
		}

		if !self
			.store
			.work_command_applied(agent.id.clone(), command_id.clone(), command.clone())
			.await?
		{
			if matches!(command, WorkCommand::Complete { .. }) {
				return self
					.review_delivery(&agent.id, command_id, command, args.get("reviewId"))
					.await;
			}
			self.verify_work_command(&agent.id, &command).await?;
			self.store.apply_work_command(agent.id.clone(), command_id, command, false).await?;
		}

		Ok(receipt)
	}

	async fn propose_feedback(
		&self,
		agent: &AgentWorkItem,
		args: &Value,
	) -> Result<Value, AgentError> {
		let (Some(thread), Some(turn)) = (&agent.codex_thread_id, &agent.active_turn_id) else {
			return Err(AgentError::Invalid("Agent has no active reply.".into()));
		};
		let command = agent::exact(args, "/commandId")?;
		let mut entry = args["command"]["entry"].clone();
		let fields = entry
			.as_object_mut()
			.ok_or_else(|| AgentError::Invalid("Include a feedback entry.".into()))?;
		let id = decodex_core::BlobHash::digest(
			serde_json::json!(["feedback", agent.id, thread, turn, command]).to_string().as_bytes(),
		)
		.to_hex();
		fields.insert("id".into(), id.into());
		let entry = serde_json::from_value(entry)
			.map_err(|e| AgentError::Invalid(format!("Invalid feedback draft: {e}")))?;
		self.store
			.propose_work_feedback(agent.id.clone(), thread.clone(), turn.clone(), command, entry)
			.await?;
		Ok(serde_json::json!({
			"recorded":false,"draft":true,
			"next":"The user can review the draft below this reply and save it. Keep the button labels exact if mentioned: \"Review feedback\", \"Save feedback\". The original delivery is unchanged."
		}))
	}

	async fn verify_input(&self, actor: &str, command: &WorkCommand) -> Result<(), AgentError> {
		if let WorkCommand::CheckInput {
			work_id,
			expected_requirements,
			link_id,
			expected_input_requirements,
			evidence: InputEvidence::Result { id, .. },
			..
		} = command
		{
			// Only an explicit local choice reaches this path. A model cannot follow a private
			// link.
			let consumer = self.store.work_portfolio(Some(work_id.clone())).await?;
			if !consumer
				.works
				.iter()
				.any(|w| w.owner_agent_id == actor && w.requirements.id == *expected_requirements)
			{
				return Err(AgentError::Rejected("The consumer has changed".into()));
			}
			let input = consumer
				.links
				.iter()
				.find(|l| {
					l.id == *link_id
						&& !l.downstream
						&& l.state == InputState::Review
						&& l.related_requirements_id == *expected_input_requirements
				})
				.ok_or_else(|| AgentError::Rejected("The input has changed".into()))?;
			let result = self.store.work_result(input.related_work_id.clone(), id.clone()).await?;
			self.verify_work_result(&result.agent_id, &result).await?;
		}
		Ok(())
	}

	pub(crate) async fn verify_work_command(
		&self,
		actor: &str,
		command: &WorkCommand,
	) -> Result<(), AgentError> {
		if let WorkCommand::KeepResponse { response } = command {
			let source = self.store.get_agent_work_item(actor.into()).await?;
			if source.codex_thread_id.as_ref() != Some(&response.thread_id) {
				return Err(AgentError::Rejected("Select the original conversation".into()));
			}
			let history =
				self.client.thread_read_turn(&response.thread_id, &response.turn_id).await?;
			if !matches_kept_response(&history, response) {
				return Err(AgentError::Rejected(
					"The completed response could not be verified".into(),
				));
			}
		}
		if matches!(command, WorkCommand::CheckInput { .. }) {
			return self.verify_input(actor, command).await;
		}
		if let WorkCommand::Complete { work_id, expected_requirements, assessment } = command {
			self.inspect_delivery(actor, work_id, expected_requirements, assessment).await?;
		}
		if let WorkCommand::RecordResult { result } = command {
			self.verify_work_result(actor, result).await?;
		}
		if let WorkCommand::BindSubagent {
			contribution_id,
			parent_turn_id,
			parent_item_id,
			child_thread_id,
		} = command
		{
			let b = self.store.native_contribution(contribution_id.clone()).await?;
			let portfolio =
				self.store.agent_work_portfolio(actor.into(), Some(b.work_id.clone())).await?;

			if !portfolio
				.works
				.iter()
				.any(|w| w.owner_agent_id == actor && w.requirements.id == b.requirements_id)
			{
				return Err(AgentError::Rejected(
					"Contribution belongs to another owner or requirements revision".into(),
				));
			}

			let parent = self
				.store
				.get_agent_work_item(actor.into())
				.await?
				.codex_thread_id
				.ok_or_else(|| AgentError::Rejected("Agent has no native thread".into()))?;
			let actual =
				native_subagents::request_owner(&self.store, &self.client, child_thread_id).await?;

			if actual.id != actor {
				return Err(AgentError::Rejected("Native child belongs to another Agent".into()));
			}

			let history = self.client.thread_read_turn(&parent, parent_turn_id).await?;
			let dispatch = self.store.native_work_dispatch(contribution_id.clone()).await?;
			let delivered = dispatch.as_ref().is_some_and(|(root, turn, call)| {
				root == &parent && turn == parent_turn_id && call == parent_item_id
			});
			let found = history["thread"]["turns"].as_array().is_some_and(|turns| {
				turns.iter().any(|turn| {
					turn["id"] == *parent_turn_id
						&& turn["items"].as_array().is_some_and(|items| {
							items.iter().any(|item| {
								item["id"] == *parent_item_id
									&& assignment_activity(
										item,
										&parent,
										child_thread_id,
										&b.native_prompt(),
										delivered,
									)
							})
						})
				})
			});

			if history.pointer("/thread/id").and_then(Value::as_str) != Some(&parent) || !found {
				return Err(AgentError::Rejected("Exact native assignment evidence is unavailable. Reconcile history before another spawn.".into()));
			}
		}

		Ok(())
	}

	pub(crate) async fn verify_work_result(
		&self,
		agent: &str,
		result: &WorkResult,
	) -> Result<(), AgentError> {
		self.inspect_work_result(agent, result).await.map(|_| ())
	}

	async fn inspect_work_result(
		&self,
		agent: &str,
		result: &WorkResult,
	) -> Result<Evidence, AgentError> {
		if result.agent_id != agent {
			return Err(AgentError::Rejected("Result contributor differs from caller".into()));
		}

		let owner = self.store.get_agent_work_item(agent.into()).await?;
		let root = owner
			.codex_thread_id
			.ok_or_else(|| AgentError::Rejected("Agent has no native conversation".into()))?;

		match &result.source {
			ResultSource::NativeItem { thread_id, turn_id, item_id } => {
				if thread_id != &root
					&& !self.store.agent_previous_threads(agent.into()).await?.contains(thread_id)
				{
					if result.native_contribution_id.is_none()
						&& self
							.store
							.managed_work_turn(
								agent.into(),
								thread_id.clone(),
								turn_id.clone(),
								result.work_id.clone(),
								result.requirements_id.clone(),
							)
							.await?
					{
						return self.verify_native_result_item(thread_id, turn_id, item_id).await;
					}

					let id = result.native_contribution_id.as_ref().ok_or_else(|| {
						AgentError::Rejected(
							"Native Subagent Results require a bound Work contribution".into(),
						)
					})?;
					let binding = self.store.native_contribution(id.clone()).await?;

					if binding.work_id != result.work_id
						|| binding.requirements_id != result.requirements_id
						|| binding.child_thread_id.as_ref() != Some(thread_id)
					{
						return Err(AgentError::Rejected(
							"Result differs from its native Work assignment".into(),
						));
					}

					let history = self.client.thread_read_turn(thread_id, turn_id).await?;
					let dispatch = self.store.native_work_dispatch(id.clone()).await?;
					let delivery = self.store.native_work_delivery(id.clone()).await?;

					if !history["thread"]["turns"].as_array().is_some_and(|turns| {
						turns.iter().any(|t| {
							t["id"] == *turn_id
								&& (assignment_turn(t, &binding.native_prompt())
									|| dispatch
										.as_ref()
										.is_some_and(|(_, parent, _)| t["rootTurnId"] == *parent))
								&& delivery.as_ref().is_none_or(|d| &d.child_turn_id == turn_id)
						})
					}) {
						return Err(AgentError::Rejected(
							"Result turn has no exact instruction for this Work contribution"
								.into(),
						));
					}

					let actual =
						native_subagents::history_owner(&self.store, &self.client, thread_id)
							.await?;

					if actual.id != agent {
						return Err(AgentError::Rejected(
							"Result is not from this Agent or a genuine native Subagent".into(),
						));
					}
				}

				self.verify_native_result_item(thread_id, turn_id, item_id).await
			},
			ResultSource::Artifact { path, sha256 } => {
				let directory = self.native_chat_directory(&root).await?;
				let root = Path::new(&directory)
					.canonicalize()
					.map_err(|_| AgentError::Rejected("Agent directory is unavailable".into()))?;
				let path = Path::new(path)
					.canonicalize()
					.map_err(|_| AgentError::Rejected("Result artifact is unavailable".into()))?;

				if !path.starts_with(root) || !path.is_file() {
					return Err(AgentError::Rejected(
						"Result artifact is outside this Agent's directory".into(),
					));
				}

				let file = File::open(path)
					.map_err(|_| AgentError::Rejected("Result artifact is unavailable".into()))?;
				let expected = sha256.clone();
				tokio::task::spawn_blocking(move || Evidence::artifact(file, &expected))
					.await
					.map_err(|_| AgentError::Rejected("Could not check the Result file.".into()))?
			},
		}
	}
}

impl AgentCoordinator {
	pub(super) async fn recover_native_contribution(
		&self,
		thread: &str,
		turn: &str,
		item: &Value,
	) -> Result<(), AgentError> {
		if !((item["type"] == "collabAgentToolCall" && item["status"] == "completed")
			|| (item["type"] == "subAgentActivity"
				&& matches!(item["kind"].as_str(), Some("started" | "interacted" | "completed"))))
		{
			return Ok(());
		}

		let Some(owner) = self
			.store
			.list_agent_work_items()
			.await?
			.into_iter()
			.find(|a| a.codex_thread_id.as_deref() == Some(thread))
		else {
			return Ok(());
		};
		let child = if item["type"] == "subAgentActivity" {
			item["agentThreadId"].as_str()
		} else {
			item["receiverThreadIds"]
				.as_array()
				.filter(|ids| ids.len() == 1)
				.and_then(|ids| ids[0].as_str())
		};
		let Some(child) = child else { return Ok(()) };
		let portfolio = self.store.agent_work_portfolio(owner.id.clone(), None).await?;
		let mut matches = Vec::new();

		for c in &portfolio.native_contributions {
			if c.child_thread_id.is_some() {
				continue;
			}

			let dispatch = self.store.native_work_dispatch(c.id.clone()).await?;
			let call = if item["prompt"] == c.native_prompt()
				|| dispatch.as_ref().is_some_and(|(root, parent_turn, call)| {
					root == thread && parent_turn == turn && item["id"] == *call
				}) {
				Some(super::exact(item, "/id")?)
			} else {
				let witnessed = self
					.native_delivery_activity(&c.id, thread, turn, child)
					.await?
					.and_then(|activity| activity["id"].as_str().map(str::to_owned));

				match witnessed {
					Some(call) => Some(call),
					None => self.named_native_dispatch(c, thread, turn, child).await?,
				}
			};

			if let Some(call) = call {
				matches.push((c, call));
			}
		}

		if matches.len() != 1 {
			return Ok(());
		}

		let (contribution, call) = &matches[0];
		let command = WorkCommand::BindSubagent {
			contribution_id: contribution.id.clone(),
			parent_turn_id: turn.into(),
			parent_item_id: call.clone(),
			child_thread_id: child.into(),
		};

		if self.verify_work_command(&owner.id, &command).await.is_ok() {
			self.store
				.apply_work_command(
					owner.id,
					format!("native-binding:{}", contribution.id),
					command,
					false,
				)
				.await?;
		}

		Ok(())
	}
}

impl AgentCoordinator {
	async fn verify_native_result_item(
		&self,
		thread_id: &str,
		turn_id: &str,
		item_id: &str,
	) -> Result<Evidence, AgentError> {
		let item =
			self.client.thread_read_item(thread_id, turn_id, item_id).await?.ok_or_else(|| {
				AgentError::Rejected("Exact native Result item was not available".into())
			})?;
		Evidence::native(&item)
	}
}

impl AgentCoordinator {
	async fn native_contribution_outputs(
		&self,
		agent: &AgentWorkItem,
		id: &str,
		cursor: Option<&str>,
	) -> Result<Value, AgentError> {
		let mut binding = self.store.native_contribution(id.into()).await?;
		let portfolio = self
			.store
			.agent_work_portfolio(agent.id.clone(), Some(binding.work_id.clone()))
			.await?;

		if !portfolio.works.iter().any(|w| w.owner_agent_id == agent.id) {
			return Err(AgentError::Rejected(
				"Native contribution belongs to another Agent".into(),
			));
		}
		if binding.child_thread_id.is_none()
			&& let Some(parent) = &agent.codex_thread_id
		{
			let page = self.client.thread_history_page(parent, None, 5).await?;

			for turn in page["turns"].as_array().into_iter().flatten() {
				let Some(turn_id) = turn["id"].as_str() else {
					continue;
				};

				for item in turn["items"]
					.as_array()
					.into_iter()
					.flatten()
					.filter(|i| i["type"] == "subAgentActivity")
				{
					self.recover_native_contribution(parent, turn_id, item).await?;
				}
			}

			binding = self.store.native_contribution(id.into()).await?;
		}

		let delivery = self.store.native_work_delivery(binding.id.clone()).await?;

		if binding.child_thread_id.is_none()
			&& let Some(d) = &delivery
			&& let Some(activity) = self
				.native_delivery_activity(
					&binding.id,
					&d.parent_thread_id,
					&d.parent_turn_id,
					&d.child_thread_id,
				)
				.await?
		{
			self.recover_native_contribution(&d.parent_thread_id, &d.parent_turn_id, &activity)
				.await?;

			binding = self.store.native_contribution(id.into()).await?;
		}

		let dispatch = self.store.native_work_dispatch(binding.id.clone()).await?;
		let Some(child) = binding.child_thread_id.as_ref() else {
			return Ok(
				serde_json::json!({"nativeTaskName":binding.native_task_name(),"contribution":binding,"dispatch":dispatch,"delivery":delivery,"outputs":[],"limits":"Child binding is unconfirmed. Reconcile exact native activity before another spawn."}),
			);
		};

		if native_subagents::history_owner(&self.store, &self.client, child).await?.id != agent.id {
			return Err(AgentError::Rejected("Native child ownership changed".into()));
		}

		let page = self.client.thread_history_page(child, cursor, 5).await?;
		let mut outputs = Vec::new();

		for turn in page["turns"].as_array().into_iter().flatten().filter(|t| {
			delivery.as_ref().is_none_or(|d| t["id"] == d.child_turn_id)
				&& (assignment_turn(t, &binding.native_prompt())
					|| dispatch.as_ref().is_some_and(|(_, parent, _)| t["rootTurnId"] == *parent))
		}) {
			for item in turn["items"].as_array().into_iter().flatten().filter(|i| {
				matches!(
					i["type"].as_str(),
					Some(
						"agentMessage"
							| "plan"
							| "fileChange"
							| "commandExecution"
							| "mcpToolCall"
							| "webSearch"
					)
				)
			}) {
				let text = output_text(item).map(|s| s.chars().take(4_096).collect::<String>());
				outputs.push(
					serde_json::json!({"threadId":child,"turnId":turn["id"],"itemId":item["id"],
					"kind":item["type"],"status":turn["status"],"text":text}),
				);
			}
		}

		Ok(
			serde_json::json!({"nativeTaskName":binding.native_task_name(),"contribution":binding,"delivery":delivery,"outputs":outputs,"nextCursor":page["nextCursor"],"limits":"Exact native receiving-turn attribution. Native task-name proof does not verify encrypted instruction text. Output text is a preview; read the exact native item or artifact before assessment. A native completed turn does not complete Work."}),
		)
	}
}

impl AgentCoordinator {
	pub(super) async fn observe_native_work_dispatch(
		&self,
		params: &Value,
	) -> Result<(), AgentError> {
		let item = &params["item"];

		if item["type"] == "agent_message" {
			return self.observe_native_work_delivery(params).await;
		}
		if item["type"] != "function_call"
			|| !matches!(
				item["name"].as_str(),
				Some("spawn_agent" | "send_input" | "send_message" | "followup_task")
			) {
			return Ok(());
		}

		let Some(thread) = params["threadId"].as_str() else { return Ok(()) };
		let Some(turn) = params["turnId"].as_str() else { return Ok(()) };
		let Some(arguments) = item["arguments"].as_str().filter(|s| s.len() <= 65_536) else {
			return Ok(());
		};
		let Ok(args) = serde_json::from_str::<Value>(arguments) else { return Ok(()) };
		let Some(prompt) = args["message"].as_str() else { return Ok(()) };
		let Some(owner) = self
			.store
			.list_agent_work_items()
			.await?
			.into_iter()
			.find(|a| a.codex_thread_id.as_deref() == Some(thread))
		else {
			return Ok(());
		};
		let portfolio = self.store.agent_work_portfolio(owner.id, None).await?;

		for contribution in
			portfolio.native_contributions.iter().filter(|c| c.native_prompt() == prompt)
		{
			self.store
				.record_native_work_dispatch(
					contribution.id.clone(),
					thread.into(),
					turn.into(),
					super::exact(item, "/call_id")?,
				)
				.await?;
		}

		Ok(())
	}
}

pub(super) fn tools() -> Vec<Value> {
	vec![
		serde_json::json!({"name":"work_read","description":"List Work owned by or shared with this Agent. Use query.search to filter the list. Includes this Agent’s identity, inbox, decision event IDs and projects, the Agent directory and the work_manage contract. Listing Work does not open other conversations. Read before assigning, recovering or assessing Work. Ordinary chat and native subagents need no Work records.","inputSchema":{"type":"object","properties":{"query":list_schema(),"workId":{"type":"string","description":"Read evidence for a single authorized Work instead of listing headers."},"nativeContributionId":{"type":"string"},"cursor":{"type":"string"}},"additionalProperties":false}}),
		serde_json::json!({"name":"work_manage","description":"Apply a Work command. Read work_read.commandContract for the operation fields and example, and work_read.nativeIdentity.agentId for your owner identity. Use a stable commandId for retries.","inputSchema":{"type":"object","properties":{"commandId":{"type":"string"},"reviewId":{"type":"string","description":"For complete only, return this after comparing the evidence with the requirements."},"command":{"type":"object","properties":{"operation":{"type":"string"}},"required":["operation"],"additionalProperties":true}},"required":["commandId","command"],"additionalProperties":false}}),
	]
}

/// Match the actual native user input, never a quotation in an assistant answer.
fn assignment_turn(turn: &Value, prompt: &str) -> bool {
	turn["items"].as_array().is_some_and(|items| {
		items.iter().any(|i| {
			i["type"] == "userMessage"
				&& i["content"].as_array().is_some_and(|parts| {
					parts.iter().any(|p| p["type"] == "text" && p["text"] == prompt)
				})
		})
	})
}

fn assignment_activity(
	item: &Value,
	parent: &str,
	child: &str,
	prompt: &str,
	delivered: bool,
) -> bool {
	if item["type"] == "collabAgentToolCall" {
		item["status"] == "completed"
			&& matches!(
				item["tool"].as_str(),
				Some("spawnAgent" | "sendInput" | "followupTask" | "sendMessage")
			)
			&& item["senderThreadId"] == parent
			&& item["receiverThreadIds"]
				.as_array()
				.is_some_and(|ids| ids.iter().any(|id| id == child))
			&& item["prompt"] == prompt
	} else {
		item["type"] == "subAgentActivity"
			&& matches!(item["kind"].as_str(), Some("started" | "interacted" | "completed"))
			&& item["agentThreadId"] == child
			&& delivered
	}
}

fn matches_kept_response(history: &Value, response: &KeptResponse) -> bool {
	let thread = &history["thread"];
	if thread["id"].as_str() != Some(&response.thread_id) {
		return false;
	}
	let Some(turns) = thread["turns"].as_array() else { return false };
	let mut found = turns.iter().filter(|t| t["id"].as_str() == Some(&response.turn_id));
	let Some(turn) = found.next() else { return false };
	if found.next().is_some() || turn["status"] != "completed" {
		return false;
	}
	let Some(items) = turn["items"].as_array() else { return false };
	let mut found = items.iter().filter(|i| i["id"].as_str() == Some(&response.item_id));
	let Some(item) = found.next() else { return false };
	found.next().is_none()
		&& item["type"] == "agentMessage"
		&& item["phase"] != "commentary"
		&& !response.excerpt.is_empty()
		&& crate::agent_message_history::assistant_text(item)
			.is_some_and(|text| KeptResponse::excerpt(text) == response.excerpt)
}

#[cfg(test)]
mod kept_response_tests {
	use super::*;
	use serde_json::json;

	#[test]
	fn keep_requires_a_unique_completed_public_reply_in_the_exact_thread_and_turn() {
		let capture = KeptResponse {
			id: "outcome".into(),
			project_id: None,
			title: "Forecast".into(),
			criteria: "Check the next filing".into(),
			thread_id: "primary".into(),
			turn_id: "turn".into(),
			item_id: "answer".into(),
			excerpt: "Expected growth".into(),
		};
		let history = json!({"thread":{"id":"primary","turns":[{"id":"turn","status":"completed","items":[
			{"id":"answer","type":"agentMessage","phase":"final_answer","text":"Expected growth"}
		]}]}});
		assert!(matches_kept_response(&history, &capture));
		for (path, value) in [
			("/thread/id", "foreign"),
			("/thread/turns/0/status", "inProgress"),
			("/thread/turns/0/status", "failed"),
			("/thread/turns/0/id", "other"),
			("/thread/turns/0/items/0/id", "other"),
			("/thread/turns/0/items/0/phase", "commentary"),
			("/thread/turns/0/items/0/type", "userMessage"),
			("/thread/turns/0/items/0/text", "Changed reply"),
		] {
			let mut invalid = history.clone();
			*invalid.pointer_mut(path).unwrap() = json!(value);
			assert!(!matches_kept_response(&invalid, &capture), "{path}");
		}
		let mut duplicate = history.clone();
		duplicate["thread"]["turns"][0]["items"]
			.as_array_mut()
			.unwrap()
			.push(history["thread"]["turns"][0]["items"][0].clone());
		assert!(!matches_kept_response(&duplicate, &capture));
	}
}
