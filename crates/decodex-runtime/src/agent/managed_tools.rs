//! The native MCP tools shared by newly created and registered Agents.
//! Native item/started binds the MCP call ID to the actual turn and arguments.
use std::{collections::HashMap, net::Ipv4Addr, time::Duration};

use axum::Router;
use futures_util::{StreamExt as _, stream::FuturesUnordered};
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
	task::JoinHandle,
	time,
};

use crate::agent::{
	AgentCoordinator, AgentError, ServerEvent, assistant,
	task_history::{self, WorkSearch},
};

type CallKey = (String, String);

// Long read-only searches return to their caller without blocking turn interrupts
// or taking ownership of the coordinator. Mutations still finish on the actor.
enum ToolOutput {
	Complete(Value),
	Search(WorkSearch),
	Drafts(Box<DraftBatch>),
}

struct DraftBatch {
	replies: Vec<oneshot::Receiver<Value>>,
	titles: Vec<String>,
	client: super::AppServerClient,
	turn: String,
}

type ToolResponse = oneshot::Receiver<Result<ToolOutput, String>>;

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

	pub(super) fn observe(&self, method: &str, params: &Value) {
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
			catalog: Catalog { tx, observed: rx_observed },
			observed,
			rx,
		}
	}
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
impl ServerHandler for Catalog {
	fn get_info(&self) -> ServerConfig {
		ServerConfig::new(ServerCapabilities::builder().enable_tools().build()).with_instructions(
			"For independent writers, separate file assignments or same-name alternatives, \
				 use Decodex work_read, then work_manage (create if needed, then write_drafts) \
				 before writing. Use merge_drafts for a combined delivery. Sibling folders share access. If blocked, report it. Show the \
				 returned files and wait for the user's choice before acceptance. For shared \
				 work use native helpers as usual.",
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
			Ok(ToolOutput::Search(search)) => self.search(&key, search, &ctx).await,
			Ok(ToolOutput::Complete(value)) => Ok(value),
			Ok(ToolOutput::Drafts(batch)) => Ok(collect_drafts(&ctx, &key, *batch).await),
			Err(reason) => Err(reason),
		};
		Ok(match result {
			Ok(value) => CallToolResult::success(vec![ContentBlock::text(value.to_string())]),
			Err(reason) => CallToolResult::error(vec![ContentBlock::text(reason)]),
		}
		.into())
	}
}

// Report settled writers in completion order, but keep the original order in the receipt.
async fn collect_drafts(
	ctx: &RequestContext<RoleServer>,
	key: &CallKey,
	batch: DraftBatch,
) -> Value {
	let DraftBatch { replies, titles, client, turn } = batch;
	let deadline = time::Instant::now() + Duration::from_secs(40);
	let mut drafts = vec![
		serde_json::json!({"state":"pending","next":"Check work_read for this draft. Do not start another copy."});
		replies.len()
	];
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
		  Some((i,value))=pending.next()=>if let Ok(row)=value{drafts[i]=row},
		  ()=time::sleep_until(deadline)=>break,
		  ()=ctx.ct.cancelled()=>break,
		}
	}
	serde_json::json!({"drafts":drafts})
}

pub(super) fn writer_titles(arguments: &Value) -> Vec<String> {
	arguments["command"]["drafts"]
		.as_array()
		.into_iter()
		.flatten()
		.enumerate()
		.map(|(i, s)| {
			let name = s["title"].as_str().unwrap_or_default().trim();
			if name.is_empty()
				|| decodex_core::contains_credential_material(name)
				|| name.chars().any(char::is_control)
			{
				format!("Draft {}", i + 1)
			} else {
				name.chars().take(23).collect()
			}
		})
		.collect()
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

		if call.tool == "agent_read_work" && task_history::is_work_search(&call.arguments) {
			return Ok(ToolOutput::Search(WorkSearch::new(self, &item, &call.arguments)));
		}

		if call.tool == "work_manage" && call.arguments["command"]["operation"] == "write_drafts" {
			let replies = self.write_drafts(&item, &call.arguments).await?;
			let titles = writer_titles(&call.arguments);
			return Ok(ToolOutput::Drafts(Box::new(DraftBatch {
				replies,
				titles,
				client: self.client.clone(),
				turn: call.turn,
			})));
		}
		self.tool(&item, &call.tool, &call.arguments).await.map(ToolOutput::Complete)
	}
}

pub(crate) enum Input {
	Native(ServerEvent),
	Tool(Call),
}

#[cfg(test)]
#[path = "managed_tools_tests.rs"]
mod tests;
