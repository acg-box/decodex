//! The native MCP tools shared by newly created and registered Agents.
//! Native item/started binds the MCP call ID to the actual turn and arguments.
use std::{collections::HashMap, net::Ipv4Addr, time::Duration};

use axum::Router;
use futures_util::{StreamExt as _, future::Shared, stream::FuturesUnordered};
use rmcp::{
	ErrorData, RoleServer, ServerHandler,
	model::{
		CallToolRequestParams, CallToolResponse, CallToolResult, ContentBlock, ListToolsResult,
		PaginatedRequestParams, ProgressNotificationParam, ServerCapabilities, ServerConfig, Tool,
	},
	service::RequestContext,
	transport::streamable_http_server::{
		StreamableHttpServerConfig, StreamableHttpService, session::local::LocalSessionManager,
	},
};
use serde_json::Value;
use tokio::{
	net::TcpListener,
	sync::{OnceCell, mpsc, oneshot, watch},
	task::{JoinHandle, JoinSet},
	time,
};

use crate::agent::{
	AgentCoordinator, AgentError, AppServerClient, ServerEvent, assistant,
	task_history::{self, WorkSearch},
};

pub(super) type DraftReply = Shared<oneshot::Receiver<Value>>;

type CallKey = (String, String);

type ToolResponse = oneshot::Receiver<Result<ToolOutput, String>>;

// Reserve time for the handoff before Codex's default five-minute MCP deadline.
const DRAFT_WAIT: Duration = Duration::from_secs(240);

pub(crate) enum Input {
	Native(ServerEvent),
	Tool(Call),
	Evidence(Result<bool, AgentError>),
}

// Long read-only searches return to their caller without blocking turn interrupts
// or taking ownership of the coordinator. Mutations still finish on the actor.
enum ToolOutput {
	Complete(Value),
	Search(Box<WorkSearch>),
	Drafts(Box<DraftBatch>),
	#[cfg(target_os = "macos")]
	Grok(super::grok::Approval),
}

pub(crate) struct Call {
	key: CallKey,
	native: NativeCall,
	admit: oneshot::Sender<ToolResponse>,
}

pub(super) struct ManagedTools {
	endpoint: OnceCell<Endpoint>,
	catalog: Catalog,
	observed: watch::Sender<HashMap<CallKey, NativeCall>>,
	rx: mpsc::Receiver<Call>,
	pub(super) background: JoinSet<Result<bool, AgentError>>,
	#[cfg(target_os = "macos")]
	searches: HashMap<CallKey, std::sync::Weak<tokio_util::sync::CancellationToken>>,
}
impl ManagedTools {
	pub(super) async fn configure(
		&self,
		params: &mut Value,
		personal_assistant: bool,
	) -> Result<(), AgentError> {
		let endpoint = self
			.endpoint
			.get_or_try_init(|| async {
				let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))
					.await
					.map_err(|e| AgentError::Invalid(e.to_string()))?;
				let addr = listener.local_addr().map_err(|e| AgentError::Invalid(e.to_string()))?;
				let path = format!(
					"/{}",
					decodex_core::ServerIdentity::generate()
						.map_err(|e| AgentError::Invalid(e.to_string()))?
				);
				let catalog = self.catalog.clone();
				let config = StreamableHttpServerConfig::default().enforce_origin_validation();
				let service: StreamableHttpService<Catalog, LocalSessionManager> =
					StreamableHttpService::new(
						move || Ok(catalog.clone()),
						Default::default(),
						config,
					);
				let app = Router::new().nest_service(&path, service);
				let task = tokio::spawn(async move {
					let _ = axum::serve(listener, app).await;
				});

				Ok::<_, AgentError>(Endpoint { url: format!("http://{addr}{path}"), task })
			})
			.await?;

		params["config"]["mcp_servers.decodex"] = serde_json::json!({"url":endpoint.url,"required":true,"default_tools_approval_mode":"approve"});

		if !personal_assistant {
			let private =
				assistant::tools().into_iter().map(|tool| tool["name"].clone()).collect::<Vec<_>>();

			params["config"]["mcp_servers.decodex"]["disabled_tools"] = serde_json::json!(private);
		}

		Ok(())
	}

	#[cfg(target_os = "macos")]
	pub(super) fn grok_cancel(
		&mut self,
		thread: &str,
		turn: &str,
	) -> std::sync::Arc<tokio_util::sync::CancellationToken> {
		self.searches.retain(|_, stop| stop.strong_count() != 0);

		let slot = self.searches.entry((thread.into(), turn.into())).or_default();
		let stop = slot.upgrade().unwrap_or_default();

		*slot = std::sync::Arc::downgrade(&stop);

		stop
	}

	pub(super) fn observe(&mut self, method: &str, params: &Value) {
		if matches!(
			method,
			"turn/completed"
				| "thread/closed"
				| "thread/archived"
				| "thread/deleted"
				| "thread/reverted"
		) {
			let Some(thread) = params["threadId"].as_str() else { return };
			let turn = params["turn"]["id"].as_str();

			#[cfg(target_os = "macos")]
			if matches!(method, "thread/archived" | "thread/deleted" | "thread/reverted")
				|| (method == "turn/completed" && params["turn"]["status"] == "interrupted")
			{
				for ((owner, origin), stop) in &self.searches {
					if owner == thread
						&& (method != "turn/completed" || Some(origin.as_str()) == turn)
						&& let Some(token) = stop.upgrade()
					{
						token.cancel();
					}
				}
			}

			self.observed.send_if_modified(|calls| {
				let before = calls.len();

				calls.retain(|(owner, _), call| {
					owner != thread
						|| (method == "turn/completed" && Some(call.turn.as_str()) != turn)
				});

				calls.len() != before
			});

			return;
		}
		if !matches!(method, "item/started" | "item/completed") {
			return;
		}

		let item = &params["item"];

		if item["type"] != "mcpToolCall" || item["server"] != "decodex" {
			return;
		}

		let (Some(thread), Some(turn), Some(id), Some(tool)) = (
			params["threadId"].as_str(),
			params["turnId"].as_str(),
			item["id"].as_str(),
			item["tool"].as_str(),
		) else {
			return;
		};
		let key = (thread.to_owned(), id.to_owned());

		self.observed.send_modify(|calls| {
			if method == "item/started" {
				calls.insert(
					key,
					NativeCall {
						claimed: false,
						turn: turn.into(),
						tool: tool.into(),
						arguments: item["arguments"].clone(),
					},
				);
			} else {
				calls.remove(&key);
			}
		});
	}
}

impl Default for ManagedTools {
	fn default() -> Self {
		let (observed, rx_observed) = watch::channel(HashMap::new());
		let (tx, rx) = mpsc::channel(32);

		Self {
			endpoint: OnceCell::new(),
			background: Default::default(),
			#[cfg(target_os = "macos")]
			searches: Default::default(),
			catalog: Catalog { tx, observed: rx_observed },
			observed,
			rx,
		}
	}
}

struct DraftBatch {
	work: String,
	replies: Vec<DraftReply>,
	titles: Vec<String>,
	client: AppServerClient,
	turn: String,
}

#[derive(Clone, PartialEq)]
struct NativeCall {
	claimed: bool,
	turn: String,
	tool: String,
	arguments: Value,
}

#[derive(Clone)]
struct Catalog {
	tx: mpsc::Sender<Call>,
	observed: watch::Receiver<HashMap<CallKey, NativeCall>>,
}
impl Catalog {
	// The MCP caller owns this read. Ending the call drops the corresponding native
	// stream, without changing the completion contract for admitted mutations.
	async fn search(
		&self,
		key: &CallKey,
		search: WorkSearch,
		ctx: &RequestContext<RoleServer>,
	) -> Result<Value, String> {
		let mut observed = self.observed.clone();
		let run = search.run(|| async {
			if let Some(token) = ctx.meta.get_progress_token() {
				let progress = ProgressNotificationParam::new(token, 1.)
					.with_message("Checking matching conversations…");
				let _ = ctx.peer.notify_progress(progress).await;
			}
		});

		tokio::select! {
			biased;

			_ = ctx.ct.cancelled() => Err("Search cancelled".into()),
			_ = observed.wait_for(|calls| !calls.get(key).is_some_and(|call| call.claimed)) =>
				Err("Native call ended".into()),
			result = run => result.map_err(|e| e.to_string()),
		}
	}
}

impl ServerHandler for Catalog {
	fn get_info(&self) -> ServerConfig {
		// Codex shows at most 250 characters of the first line for a deferred namespace.
		ServerConfig::new(ServerCapabilities::builder().enable_tools().build()).with_instructions(
			"For multiple outcomes use a native plan. Honor delegation and \
			 approval choices. Verify results for one combined answer. For isolated writers use \
			 work_read, work_manage (create if needed, then write_drafts). Combine with merge_drafts.",
		)
	}

	async fn list_tools(
		&self,
		_: Option<PaginatedRequestParams>,
		_: RequestContext<RoleServer>,
	) -> Result<ListToolsResult, ErrorData> {
		let tools: Vec<Tool> = serde_json::from_value(super::tools())
			.map_err(|_| ErrorData::internal_error("Invalid Decodex tool catalog", None))?;

		Ok(ListToolsResult::with_all_items(tools))
	}

	async fn call_tool(
		&self,
		req: CallToolRequestParams,
		ctx: RequestContext<RoleServer>,
	) -> Result<CallToolResponse, ErrorData> {
		// Queueing and writer startup consume the same budget.
		let deadline = time::Instant::now() + DRAFT_WAIT;
		let id = |name| ctx.meta.get(name).and_then(Value::as_str).map(str::to_owned);
		let (Some(thread), Some(call_id)) = (id("threadId"), id("callId")) else {
			return Ok(CallToolResult::error(vec![ContentBlock::text(
				"Missing native call identity",
			)])
			.into());
		};
		let key = (thread, call_id);
		let (admit, mut admitted) = oneshot::channel();
		let enqueue = async {
			let mut observed = self.observed.clone();
			let native = time::timeout(
				Duration::from_secs(5),
				observed.wait_for(|calls| calls.contains_key(&key)),
			)
			.await
			.map_err(|_| "No matching native tool call")?
			.map_err(|_| "Connection closed")?
			.get(&key)
			.filter(|call| !call.claimed)
			.cloned()
			.ok_or("Native call ended")?;

			if native.tool != req.name
				|| native.arguments != Value::Object(req.arguments.unwrap_or_default())
			{
				return Err("Tool call does not match its native item");
			}

			self.tx
				.send(Call { key: key.clone(), native, admit })
				.await
				.map_err(|_| "Connection closed")?;

			(&mut admitted).await.map_err(|_| "Connection closed")
		};
		let admission = tokio::select! {
			_ = ctx.ct.cancelled() => Err("Tool call cancelled before dispatch"),
			result = time::timeout(Duration::from_secs(30), enqueue) =>
				result.unwrap_or(Err("Decodex tool queue timed out")),
		};
		let response = admission.or_else(|reason| {
			// Closing excludes a late dispatch. A concurrent successful admission
			// already supplied the response and must return its actual outcome.
			admitted.close();

			admitted.try_recv().map_err(|_| reason)
		});
		let result = match response {
			Ok(response) => response.await.unwrap_or_else(|_| Err("Connection closed".into())),
			Err(reason) => Err(reason.into()),
		};
		let result = match result {
			Ok(ToolOutput::Search(search)) => self.search(&key, *search, &ctx).await,
			Ok(ToolOutput::Complete(value)) => Ok(value),
			#[cfg(target_os = "macos")]
			Ok(ToolOutput::Grok(approval)) => {
				let mut observed = self.observed.clone();

				tokio::select! {
					biased;

					_ = ctx.ct.cancelled() => Err("Tool call cancelled".into()),
					_ = observed.wait_for(|calls| !calls.get(&key).is_some_and(|call| call.claimed)) => Err("Native call ended".into()),
					result = time::timeout_at(deadline, approval.confirm(&ctx)) =>
						result.unwrap_or_else(|_|Err("Grok confirmation expired.".into())),
				}
			},
			Ok(ToolOutput::Drafts(batch)) => {
				let mut observed = self.observed.clone();

				tokio::select! {
					result = collect_drafts(&ctx, &key, *batch, deadline) => Ok(result),
					_ = ctx.ct.cancelled() => Err("Tool call cancelled".into()),
					_ = observed.wait_for(|calls| !calls.get(&key).is_some_and(|call| call.claimed)) =>
						Err("Native call ended".into()),
				}
			},
			Err(reason) => Err(reason),
		};

		Ok(match result {
			Ok(value) => tool_success(&req.name, value),
			Err(reason) => CallToolResult::error(vec![ContentBlock::text(reason)]),
		}
		.into())
	}
}

struct Endpoint {
	url: String,
	task: JoinHandle<()>,
}
impl Drop for Endpoint {
	fn drop(&mut self) {
		self.task.abort();
	}
}

impl AgentCoordinator {
	pub(crate) async fn next_input(&mut self, events: &mut mpsc::Receiver<ServerEvent>) -> Input {
		tokio::select! {
			event = events.recv() => Input::Native(event.unwrap_or(ServerEvent::Closed(super::ClientError::Closed))),
			Some(call) = self.managed_tools.rx.recv() => Input::Tool(call),
			Some(result)=self.managed_tools.background.join_next() =>
				Input::Evidence(result.unwrap_or_else(|_|Err(AgentError::Invalid("An Assistant search stopped.".into())))),
		}
	}

	#[cfg(test)]
	pub(crate) async fn next_event(
		&mut self,
		events: &mut mpsc::Receiver<ServerEvent>,
	) -> ServerEvent {
		loop {
			match self.next_input(events).await {
				Input::Native(event) => return event,
				Input::Tool(call) => self.finish_managed_tool(call).await,
				Input::Evidence(result) =>
					if result.unwrap() {
						self.wake_pending().await.unwrap();
					},
			}
		}
	}

	pub(crate) async fn finish_managed_tool(&mut self, call: Call) {
		let mut live = false;

		self.managed_tools.observed.send_modify(|calls| {
			if let Some(current) = calls.get_mut(&call.key)
				&& !current.claimed
				&& current == &call.native
			{
				// Keep the identity until native completes the item or ends its turn.
				current.claimed = true;
				current.arguments = Value::Null;
				live = true;
			}
		});

		let (reply, response) = oneshot::channel();

		if call.admit.send(response).is_err() {
			return;
		}

		let result = if live {
			self.authorized_tool(call.key.0, call.native).await
		} else {
			Err(AgentError::Rejected("Native call has ended".into()))
		};
		let _ = reply.send(result.map_err(|e| e.to_string()));
	}

	async fn authorized_tool(
		&mut self,
		thread: String,
		call: NativeCall,
	) -> Result<ToolOutput, AgentError> {
		let item =
			self.store.agent_work_item_for_thread(thread.clone()).await?.ok_or_else(|| {
				AgentError::Rejected("This conversation has no Agent tools.".into())
			})?;

		if item.codex_thread_id.as_ref() != Some(&thread)
			|| item.active_turn_id.as_ref() != Some(&call.turn)
			|| !self.is_manager(&item.id).await?
		{
			return Err(AgentError::Rejected(
				"This tool does not belong to the current Agent turn.".into(),
			));
		}

		let generation = self.native_generation.as_ref().map(|g| g.as_str().to_owned());

		if !self.store.agent_thread_is_owned(item.id.clone(), thread, generation).await? {
			return Err(AgentError::Rejected("The Agent process has changed.".into()));
		}

		if let Some(kind) = self.store.chat_wake_kind(item.id.clone(), call.turn.clone()).await? {
			let permitted = match kind.as_str() {
				"grok_result" =>
					return Err(AgentError::Rejected(
						"Only report the Grok search result in this chat.".into(),
					)),
				"assistant_result" =>
					call.tool == "work_manage"
						&& call.arguments["command"]["operation"] == "review_reply",
				"followup_due" if call.tool == "agent_read_work" => {
					if !task_history::is_work_search(&call.arguments) {
						let history = self.read_chat_turns(&item, &call.arguments, true).await?;

						return Ok(ToolOutput::Complete(history));
					}
					if call.arguments["recent"] == true && call.arguments["archived"] != true {
						let search = WorkSearch::new(self, &item, &call.arguments).watched_only();

						return Ok(ToolOutput::Search(Box::new(search)));
					}

					false
				},
				_ => false,
			};

			if !permitted {
				return Err(AgentError::Rejected(
					"This check can only review its own replies or read the watched chats.".into(),
				));
			}
		}

		#[cfg(target_os = "macos")]
		if call.tool == "grok_x_search" {
			return Ok(ToolOutput::Grok(self.grok_search(&item, &call.arguments).await?));
		}
		if call.tool == "agent_read_work" && task_history::is_work_search(&call.arguments) {
			return Ok(ToolOutput::Search(Box::new(WorkSearch::new(self, &item, &call.arguments))));
		}

		let batch = if call.tool == "work_manage"
			&& call.arguments["command"]["operation"] == "write_drafts"
		{
			let work = super::exact(&call.arguments, "/command/work_id")?;
			let replies = self.write_drafts(&item, &call.arguments).await?;

			Some((work, writer_titles(&call.arguments), replies))
		} else if call.tool == "work_read" && call.arguments["waitForDrafts"] == true {
			let work = super::exact(&call.arguments, "/workId")?;
			let pending = self.pending_drafts(&item, &work);

			// If the writers finished between calls, read the current evidence as usual.
			(!pending.is_empty()).then(|| {
				let (titles, replies) = pending
					.into_iter()
					.enumerate()
					.map(|(i, (name, rx))| (writer_title(i, name), rx))
					.unzip();

				(work, titles, replies)
			})
		} else {
			None
		};

		if let Some((work, titles, replies)) = batch {
			return Ok(ToolOutput::Drafts(Box::new(DraftBatch {
				work,
				replies,
				titles,
				client: self.client.clone(),
				turn: call.turn,
			})));
		}

		let result = self.tool(&item, &call.tool, &call.arguments).await?;

		Ok(ToolOutput::Complete(result))
	}
}

// Keep display metadata out of the model's evidence. Only the verified
// conversation binding supplies a title, never an argument from the caller.
pub(super) fn tool_success(tool: &str, mut value: Value) -> CallToolResult {
	let title = if matches!(tool, "agent_read_work" | "work_manage") {
		value.as_object_mut().and_then(|data| data.remove("referenceTitle"))
	} else {
		None
	};
	let mut result = CallToolResult::success(vec![ContentBlock::text(value.to_string())]);

	if let Some(title) = title {
		result.meta.get_or_insert_default().insert("decodex/referenceTitle".into(), title);
	}

	result
}

pub(super) fn writer_titles(arguments: &Value) -> Vec<String> {
	arguments["command"]["drafts"]
		.as_array()
		.into_iter()
		.flatten()
		.enumerate()
		.map(|(i, s)| writer_title(i, s["title"].as_str().unwrap_or_default()))
		.collect()
}

fn writer_title(i: usize, name: &str) -> String {
	let name = name.trim();

	if name.is_empty()
		|| decodex_core::contains_credential_material(name)
		|| name.chars().any(char::is_control)
	{
		format!("Draft {}", i + 1)
	} else {
		name.chars().take(23).collect()
	}
}

fn writer_progress(titles: &[String], rows: &[Value]) -> String {
	titles
		.iter()
		.zip(rows)
		.map(|(name, row)| {
			let state = match row["state"].as_str() {
				Some("pending" | "writing" | "preparing") => "writing",
				Some("ready" | "published") => "ready",
				Some("saving") => "saving",
				_ => "needs review",
			};

			format!("{name} {state}")
		})
		.collect::<Vec<_>>()
		.join(", ")
}

// Report settled writers in completion order, but keep the original order in the receipt.
async fn collect_drafts(
	ctx: &RequestContext<RoleServer>,
	key: &CallKey,
	batch: DraftBatch,
	deadline: time::Instant,
) -> Value {
	let DraftBatch { work, replies, titles, client, turn } = batch;
	let mut drafts = vec![serde_json::json!({"state":"pending"}); replies.len()];
	let mut pending = replies
		.into_iter()
		.enumerate()
		.map(|(i, rx)| async move { (i, rx.await) })
		.collect::<FuturesUnordered<_>>();

	while !pending.is_empty() {
		let message = writer_progress(&titles, &drafts);

		client.report_local_mcp_progress(&key.0, &turn, &key.1, &message);

		if let Some(token) = ctx.meta.get_progress_token() {
			let progress =
				ProgressNotificationParam::new(token, (1 + drafts.len() - pending.len()) as f64)
					.with_message(message);
			let _ =
				time::timeout(Duration::from_millis(500), ctx.peer.notify_progress(progress)).await;
		}

		tokio::select! {
			Some((i, value)) = pending.next() => {
				drafts[i] = value.unwrap_or_else(|_| serde_json::json!({
					"state":"unknown", "next":"Check work_read before taking another action."
				}));
			},
			() = time::sleep_until(deadline) => return serde_json::json!({
				"drafts":drafts,
				"next":"Keep this turn open. Call work_read with these arguments to wait for the same writers. Do not restart them.",
				"work_read":{"workId":work,"waitForDrafts":true}
			}),
		}
	}

	serde_json::json!({"drafts":drafts,"workId":work})
}

#[cfg(test)]
#[path = "managed_tools_tests.rs"]
mod tests;
