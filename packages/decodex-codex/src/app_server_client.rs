//! Multiplexed app-server stdio transport. The caller owns authorization, environment,
//! event consumption, and process lifetime. Raw requests are never retried. The resume helper
//! retries only exact native closing refusals on the same connection.

mod app_link_settings;
mod app_tool_exposure;
mod archive;
mod attachment_owners;
mod attachments;
mod context_preferences;
mod dispatch_refusal;
mod goals;
mod guardian_settings;
mod history;
mod history_item;
mod history_summary;
mod hooks;
mod initialize;
mod integrations;
mod item_context;
mod live_reviews;
mod live_settings;
mod mcp_progress;
mod memory;
mod model_defaults;
mod model_recovery;
mod observed_timing;
mod output_rate;
mod permission_observations;
mod permissions;
mod prediction;
mod projects;
mod prompt_edit;
mod provider_recovery;
mod provider_wait;
mod read_state;
mod realtime_preferences;
mod recovery_auth;
mod resume;
mod sample;
mod saved_history;
mod search;
mod search_preferences;
mod server_requests;
mod settings_guard;
mod task_settings;
mod temporary_events;
mod temporary_structured;
mod thread_fork;
mod thread_model_selection;
mod thread_model_settings;
mod thread_plugins;
mod timeline;
mod transcript;
mod usage;

pub use self::{
	app_link_settings::AppLinkSettings,
	app_tool_exposure::{
		AppToolExposureSettings, AppToolExposureWrite, is_app_tool_exposure_write,
	},
	archive::{THREAD_DELETE_TIMEOUT, ThreadArchiveState},
	attachment_owners::{ThreadAttachmentOwner, ThreadAttachmentOwnerPage},
	attachments::{ThreadAttachment, ThreadAttachmentAddOutcome, ThreadAttachmentAddResult},
	context_preferences::{CONTEXT_FEATURES, NativeContextSettings, is_context_preference_write},
	dispatch_refusal::{NativeDispatchRefusal, classify_dispatch_refusal},
	goals::{
		NativeGoalUpdate, NativeThreadGoal, NativeThreadGoalStatus, is_goal_attachment_write,
		is_native_goal_update,
	},
	history::{HISTORY_ITEM_PAGE_SIZE, ThreadMessageItems, answer_is_visible, assistant_text},
	history_item::is_thread_image_read,
	hooks::{HookSettingsChange, HookSettingsReview, HookSettingsWrite, is_hook_settings_write},
	initialize::InitializeCapabilities,
	live_settings::{
		LiveModelUpdate, LiveReviewer, LiveSettingsOutcome, is_live_model_update,
		is_live_reviewer_update,
	},
	model_defaults::{NativeExecutionDefaults, NativeModelDefaults},
	model_recovery::{
		ThreadModelRecoveryQueued, ThreadModelRecoveryUpdate, is_thread_model_recovery_update,
	},
	observed_timing::ObservedTurnTiming,
	output_rate::ObservedOutputRate,
	permissions::{
		NativePermissionProfile, NativeTaskPermissions, ThreadPermissionSelection,
		ThreadPermissionSelectionQueued, is_thread_permission_selection,
	},
	prediction::{NativePredictionThread, is_prediction_fork},
	prompt_edit::PromptEditCandidate,
	provider_recovery::{NativeProviderRefusal, ProviderRecovery},
	read_state::{NativeReadState, NativeUnreadPosition, is_thread_read_state_update},
	realtime_preferences::{NativeVoiceOption, NativeVoiceSettings},
	recovery_auth::NativeRecoveryAuth,
	sample::{
		MAX_SAMPLE_OUTPUT_BYTES, MAX_SAMPLE_PROMPT_BYTES, NativeThreadSample,
		NativeThreadSampleOutcome, is_request_cancel, is_thread_sample,
	},
	search_preferences::{NativeSearchSettings, is_search_mode_write},
	server_requests::{HistoryGuard, ServerRequestGuard, invalidates_question_state},
	task_settings::NativeTaskModelSettings,
	temporary_structured::{TemporaryStructuredOptions, TemporaryStructuredThread},
	thread_fork::{ThreadForkBoundary, is_fork_workspace_roots},
	thread_model_selection::{
		ThreadModelSelection, ThreadModelSelectionQueued, is_thread_model_selection,
	},
	thread_model_settings::NativeThreadModelSettings,
	thread_plugins::NativeTaskPlugins,
	usage::{RATE_LIMITS_UPDATED, ThreadUsageEstimate, ThreadUsageEstimateGroup},
};
pub use guardian_settings::is_thread_reviewer_selection;
pub use mcp_progress::MCP_PROGRESS_METHOD;
pub use memory::MAX_MEMORY_SUMMARY_BYTES;
pub use projects::{
	is_project_create, is_project_list, is_project_read, is_thread_name_selection,
	is_thread_project_assignment,
};
pub use search::SEARCH_PARTIAL_METHOD;

use std::{
	collections::{HashMap, VecDeque},
	error::Error,
	fmt::{self, Debug, Display, Formatter},
	path::{Path, PathBuf},
	process::{self, Stdio},
	sync::{Arc, OnceLock},
	time::Duration,
};

use serde::{Deserialize, Serialize};
use serde_json::Value;
use tokio::{
	io::{AsyncBufReadExt, AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, BufReader},
	process::{Child, Command},
	sync::{
		mpsc::{self, error::TrySendError},
		oneshot, watch,
	},
	task::JoinHandle,
	time,
};

use decodex_core::MAX_NATIVE_MESSAGE_BYTES;
use search::CANCEL;
use server_requests::ServerRequests;

type Reply = oneshot::Sender<Result<Value, ClientError>>;

/// Shared JSON-RPC frame bound for direct and admitted native process transports.
pub const MAX_FRAME_BYTES: usize = MAX_NATIVE_MESSAGE_BYTES;

const MAX_PENDING_REQUESTS: usize = 256;
const MAX_BUFFERED_EVENTS: usize = 256;

/// Server request identifiers must be echoed without conversion.
#[derive(Clone, Debug, Eq, Hash, PartialEq, Deserialize, Serialize)]
#[serde(untagged)]
pub enum RequestId {
	/// Numeric JSON-RPC identity.
	Number(i64),
	/// Opaque string identity; never parse it as a number.
	String(String),
}

/// A transport failure after submission is an unknown dispatch outcome, never retry authority.
#[derive(Clone, Debug)]
pub enum ClientError {
	/// The server request guard is stale or foreign; no request or reply bytes were sent.
	StaleRequest,
	/// The expected native history changed; this request was rejected before transport write.
	StaleHistory,
	/// The local request exceeded the wire bound before any bytes were sent.
	RequestTooLarge,
	/// The local request queue was full; this request was not sent.
	RequestQueueFull,
	/// The connection has closed or was revoked.
	Closed,
	/// An input/output operation failed; details are intentionally omitted.
	Io,
	/// A frame did not conform to the JSON-RPC contract.
	InvalidFrame,
	/// A frame exceeded the fixed wire bound.
	FrameTooLarge,
	/// A request or event queue exceeded its bound.
	CapacityExceeded,
	/// The provider rejected a request.
	Remote(RpcError),
}
impl Error for ClientError {}

impl Display for ClientError {
	fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
		write!(f, "app-server: {self:?}")
	}
}

/// The owner must continuously consume this stream. It contains server notifications,
/// approval requests, and tool requests; no default approval response is sent.
/// Adjacent text deltas for the same thread, turn, and item can arrive together.
/// A full event queue closes the connection with CapacityExceeded rather than silently
/// dropping events and continuing with incomplete execution evidence.
pub enum ServerEvent {
	/// One asynchronous notification, correlated by its provider parameters.
	Notification {
		/// Provider method name.
		method: String,
		/// Notification parameters; the owner controls disclosure.
		params: Value,
	},
	/// A server request that needs an explicit owner response.
	Request {
		/// Exact identity to echo in the response.
		id: RequestId,
		/// Provider method name.
		method: String,
		/// Request parameters; no implied approval is granted.
		params: Value,
	},
	/// A response with no local waiter. Late private reads must not publish their payload.
	UnmatchedResponse {
		/// Unmatched provider identity.
		id: RequestId,
	},
	/// Terminal connection failure.
	Closed(ClientError),
}
impl ServerEvent {
	/// Whether this notification adds visible voice text to its native thread.
	/// A transcript can change the conversation without starting a task turn.
	pub fn has_voice_transcript(&self) -> bool {
		let Self::Notification { method, params } = self else { return false };

		if !matches!(params["role"].as_str(), Some("user" | "assistant")) {
			return false;
		}

		let field = match method.as_str() {
			"thread/realtime/transcript/delta" => "delta",
			"thread/realtime/transcript/done" => "text",
			_ => return false,
		};

		params[field].as_str().is_some_and(|text| !text.is_empty())
	}
}

enum Guard {
	Request(ServerRequestGuard),
	History(HistoryGuard),
}
impl Guard {
	fn validate(&self, requests: &ServerRequests) -> Result<(), ClientError> {
		match self {
			Self::Request(guard) if guard.belongs_to(requests) && guard.is_live() => Ok(()),
			Self::History(guard) if guard.belongs_to(requests) && guard.is_live() => Ok(()),
			Self::History(_) => Err(ClientError::StaleHistory),
			Self::Request(_) => Err(ClientError::StaleRequest),
		}
	}
}

enum Outbound {
	Request {
		method: String,
		params: Value,
		reply: Reply,
		guard: Option<Guard>,
		written: Option<oneshot::Sender<RequestId>>,
		partials: Option<mpsc::Sender<Vec<Value>>>,
	},
	Message {
		value: Value,
		reply: Reply,
		guard: Option<Guard>,
	},
	Shutdown {
		reply: Reply,
	},
}

enum FrameSink {
	Io(Box<dyn AsyncWrite + Unpin + Send>, JoinHandle<()>),
	Channel(mpsc::Sender<Value>),
}
impl FrameSink {
	async fn write(&mut self, value: Value) -> Result<(), ClientError> {
		match self {
			Self::Io(writer, _) => write_frame(writer, value).await,
			Self::Channel(sender) => {
				if serde_json::to_vec(&value).map_err(|_| ClientError::InvalidFrame)?.len()
					> MAX_FRAME_BYTES
				{
					return Err(ClientError::FrameTooLarge);
				}

				sender.try_send(value).map_err(|error| match error {
					TrySendError::Full(_) => ClientError::CapacityExceeded,
					TrySendError::Closed(_) => ClientError::Closed,
				})
			},
		}
	}
}

impl Drop for FrameSink {
	fn drop(&mut self) {
		// Release both halves of a split stream before waiting for anyone to
		// read the last events. A peer may be waiting for EOF before it returns.
		if let Self::Io(_, reader) = self {
			reader.abort();
		}
	}
}

// Start has no identity before its reply. Intervening publications invalidate hydration.
enum PermissionHydration {
	Start { revision: u64 },
	Resume { thread: String, guard: Box<HistoryGuard> },
}
impl PermissionHydration {
	fn observe(self, response: &Value, requests: &ServerRequests) {
		match self {
			Self::Start { revision } => {
				if let Some(thread) = response["thread"]["id"].as_str()
					&& revision != u64::MAX
					&& revision == requests.permission_revision()
				{
					requests.observe_permission_hydration(thread, response);
				}
			},
			Self::Resume { thread, guard } => {
				if guard.is_live() && response["thread"]["id"].as_str() == Some(&thread) {
					requests.observe_permission_hydration(&thread, response);
				}
			},
		}
	}
}

/// Error payloads are available to the caller but are never included in Debug or Display.
#[derive(Clone, Deserialize, Serialize)]
pub struct RpcError {
	/// Provider error code safe for diagnostics.
	pub code: i64,
	/// Provider message, which can contain private request context.
	pub message: String,
	/// Optional private error details.
	pub data: Option<Value>,
}
impl Debug for RpcError {
	fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
		f.debug_struct("RpcError").field("code", &self.code).finish_non_exhaustive()
	}
}

/// Clones share one connection and one request-ID namespace across independent threads.
#[derive(Clone)]
pub struct AppServerClient {
	connection_identity: String,
	native_home: Arc<OnceLock<PathBuf>>,
	outbound: mpsc::Sender<Outbound>,
	closed: watch::Sender<bool>,
	server_requests: ServerRequests,
	temporary_events: temporary_events::TemporaryEvents,
}
impl AppServerClient {
	/// Check the complete JSON-RPC request before an earlier related side effect.
	/// Reserve the longest positive numeric ID used by this transport.
	pub fn preflight_request(method: &str, params: &Value) -> Result<(), ClientError> {
		let envelope = serde_json::json!({"id":i64::MAX,"method":method,"params":params});
		let bytes = serde_json::to_vec(&envelope).map_err(|_| ClientError::InvalidFrame)?;

		if bytes.len() > MAX_FRAME_BYTES {
			return Err(ClientError::RequestTooLarge);
		}

		Ok(())
	}

	/// Bind the native host home reported by initialization or attested process admission.
	pub fn bind_native_home(&self, home: PathBuf) -> Result<(), ClientError> {
		if !home.is_absolute() {
			return Err(ClientError::InvalidFrame);
		}
		if self.native_home.set(home.clone()).is_err() && self.native_home.get() != Some(&home) {
			return Err(ClientError::InvalidFrame);
		}

		Ok(())
	}

	/// Native host home reported by this connection.
	pub fn native_home(&self) -> Option<&Path> {
		self.native_home.get().map(PathBuf::as_path)
	}

	/// Opaque identity of this transport, shared by clones and distinct after reconnect.
	pub fn connection_identity(&self) -> &str {
		&self.connection_identity
	}

	/// Read the latest configured permissions, which may differ from an active step capture.
	pub fn configured_task_permissions(
		&self,
		thread: &str,
	) -> Option<(NativeTaskPermissions, HistoryGuard)> {
		if *self.closed.borrow() || self.outbound.is_closed() {
			return None;
		}

		self.server_requests.configured_permissions(thread)
	}

	/// Return latest transport-observed native permissions with a read-to-write guard.
	/// No resume or other request is sent. Missing/stale facts remain unavailable.
	pub fn observed_task_permissions(
		&self,
		thread: &str,
	) -> Option<(NativeTaskPermissions, HistoryGuard)> {
		if *self.closed.borrow() || self.outbound.is_closed() {
			return None;
		}

		self.server_requests.permission_observation(thread)
	}

	/// Read saved plugin exclusions, which activate on a subsequent admitted turn.
	pub fn configured_task_plugins(
		&self,
		thread: &str,
	) -> Option<(NativeTaskPlugins, HistoryGuard)> {
		if *self.closed.borrow() || self.outbound.is_closed() {
			return None;
		}

		self.server_requests.configured_plugins(thread)
	}

	/// Read idle plugin exclusions with a source guard, without resuming the task.
	pub fn observed_task_plugins(&self, thread: &str) -> Option<(NativeTaskPlugins, HistoryGuard)> {
		if *self.closed.borrow() || self.outbound.is_closed() {
			return None;
		}

		self.server_requests.plugin_observation(thread)
	}

	/// Read configured models, which can differ from the model captured by an active step.
	pub fn configured_task_models(
		&self,
		thread: &str,
	) -> Option<(NativeTaskModelSettings, HistoryGuard)> {
		if *self.closed.borrow() || self.outbound.is_closed() {
			return None;
		}

		self.server_requests.configured_models(thread)
	}

	/// Read complete idle model settings with a source guard, without resuming the task.
	pub fn observed_task_models(
		&self,
		thread: &str,
	) -> Option<(NativeTaskModelSettings, HistoryGuard)> {
		if *self.closed.borrow() || self.outbound.is_closed() {
			return None;
		}

		self.server_requests.model_observation(thread)
	}

	/// The caller supplies executable, arguments, cwd, and environment. This function
	/// never reads or writes authentication. Stderr is discarded to prevent secret logging.
	pub fn spawn(
		command: &mut Command,
	) -> Result<(Self, mpsc::Receiver<ServerEvent>, AppServerProcess), ClientError> {
		let mut child = command
			.stdin(Stdio::piped())
			.stdout(Stdio::piped())
			.stderr(Stdio::null())
			.kill_on_drop(false)
			.spawn()
			.map_err(|_| ClientError::Io)?;
		let stdin = child.stdin.take().ok_or(ClientError::Io)?;
		let stdout = child.stdout.take().ok_or(ClientError::Io)?;
		let (client, events) = Self::from_io(stdout, stdin);
		let process = AppServerProcess { child, client: client.clone() };

		Ok((client, events, process))
	}

	/// Attach an existing transport. Useful for caller-owned processes and tests.
	pub fn from_io<R, W>(reader: R, writer: W) -> (Self, mpsc::Receiver<ServerEvent>)
	where
		R: AsyncRead + Unpin + Send + 'static,
		W: AsyncWrite + Unpin + Send + 'static,
	{
		let (outbound, commands) = mpsc::channel(64);
		let (events, receiver) = mpsc::channel(1);
		let (closed, cancellation) = watch::channel(false);
		let server_requests = ServerRequests::default();
		let temporary_events = temporary_events::TemporaryEvents::default();

		tokio::spawn(run(
			reader,
			writer,
			commands,
			events,
			cancellation,
			EventRouter { requests: server_requests.clone(), temporary: temporary_events.clone() },
		));

		(
			Self {
				connection_identity: new_connection_identity(),
				native_home: Default::default(),
				outbound,
				closed,
				server_requests,
				temporary_events,
			},
			receiver,
		)
	}

	/// Attach a caller-owned framed transport after its private initialization. The caller
	/// must remove credential callbacks before forwarding frames and enforce wire bounds.
	/// `next_request_id` is the first unused ID on this connection.
	pub fn from_framed(
		next_request_id: i64,
		incoming: mpsc::Receiver<Result<Value, ClientError>>,
		outgoing: mpsc::Sender<Value>,
	) -> Result<(Self, mpsc::Receiver<ServerEvent>), ClientError> {
		if next_request_id < 1 {
			return Err(ClientError::InvalidFrame);
		}

		let (outbound, commands) = mpsc::channel(64);
		let (events, receiver) = mpsc::channel(1);
		let (closed, cancellation) = watch::channel(false);
		let server_requests = ServerRequests::default();
		let temporary_events = temporary_events::TemporaryEvents::default();

		tokio::spawn(run_frames(
			FrameSink::Channel(outgoing),
			commands,
			events,
			incoming,
			next_request_id - 1,
			cancellation,
			EventRouter { requests: server_requests.clone(), temporary: temporary_events.clone() },
		));

		Ok((
			Self {
				connection_identity: new_connection_identity(),
				native_home: Default::default(),
				outbound,
				closed,
				server_requests,
				temporary_events,
			},
			receiver,
		))
	}

	/// Revoke all clones without waiting. Already submitted requests remain ambiguous.
	pub fn close(&self) {
		self.server_requests.clear();
		self.closed.send_replace(true);
	}

	/// The default model catalog changed on this connection. The next read starts at page one.
	pub fn model_catalog_revision(&self) -> u32 {
		self.server_requests.model_catalog_revision()
	}

	/// Connection-local history invalidation counter, observed before queued owner events.
	/// Any native thread revert invalidates cached history on this connection.
	pub fn history_revision(&self) -> u64 {
		self.server_requests.history_revision()
	}

	/// Connection-local revision of committed inputs and history reverts affecting questions.
	pub fn question_revision(&self) -> u64 {
		self.server_requests.question_revision()
	}

	/// Protect a question answer against committed inputs and reverts observed before write.
	pub fn question_guard(&self, revision: u64) -> Option<HistoryGuard> {
		if *self.closed.borrow() || self.outbound.is_closed() {
			return None;
		}

		self.server_requests.question_guard(revision)
	}

	/// Capture a caller-observed history version on this exact connection.
	pub fn history_guard(&self, revision: u64) -> Option<HistoryGuard> {
		if *self.closed.borrow() || self.outbound.is_closed() {
			return None;
		}

		self.server_requests.history_guard(revision)
	}

	/// Protect one task's settings and history from read through the outbound write.
	/// Settings from unrelated tasks do not invalidate this guard.
	pub fn thread_settings_guard(&self, thread: &str) -> Option<HistoryGuard> {
		if *self.closed.borrow() || self.outbound.is_closed() {
			return None;
		}

		self.server_requests.thread_settings_guard(thread)
	}

	/// Add a task-settings constraint without replacing an existing question/history version.
	pub fn with_thread_settings_guard(
		&self,
		thread: &str,
		guard: HistoryGuard,
	) -> Option<HistoryGuard> {
		if *self.closed.borrow() || self.outbound.is_closed() {
			return None;
		}

		self.server_requests.with_thread_settings_guard(thread, guard)
	}

	/// Add a title-only name fence without invalidating permission, model or recap observations.
	pub fn with_thread_name_guard(
		&self,
		thread: &str,
		guard: HistoryGuard,
	) -> Option<HistoryGuard> {
		if *self.closed.borrow() || self.outbound.is_closed() {
			return None;
		}

		self.server_requests.with_thread_name_guard(thread, guard)
	}

	/// Capture continuation details received live on this connection, invalidated by new input,
	/// a new turn, history changes, or connection closure. Never reconstructed from history.
	pub fn live_misalignment_review(
		&self,
		thread: &str,
		turn: &str,
	) -> Option<(Value, HistoryGuard)> {
		if *self.closed.borrow() || self.outbound.is_closed() {
			return None;
		}

		self.server_requests.live_misalignment_review(thread, turn)
	}

	/// Send only if the captured native history is still current immediately before writing.
	pub async fn request_with_history(
		&self,
		method: &str,
		params: Value,
		guard: HistoryGuard,
	) -> Result<Value, ClientError> {
		if *self.closed.borrow() {
			return Err(ClientError::Closed);
		}

		let (reply, result) = oneshot::channel();

		self.outbound
			.send(Outbound::Request {
				method: method.into(),
				params,
				reply,
				guard: Some(Guard::History(guard)),
				written: None,
				partials: None,
			})
			.await
			.map_err(|_| ClientError::Closed)?;

		result.await.unwrap_or(Err(ClientError::Closed))
	}

	/// Capture the exact request while the transport, rather than the owner queue, sees it live.
	pub fn server_request_guard(
		&self,
		id: &RequestId,
		method: &str,
		params: &Value,
	) -> Option<ServerRequestGuard> {
		if *self.closed.borrow() || self.outbound.is_closed() {
			return None;
		}

		self.server_requests.guard(id, method, params)
	}

	/// Submit one effect only while the originating native request remains live.
	pub async fn request_guarded(
		&self,
		method: &str,
		params: Value,
		guard: ServerRequestGuard,
	) -> Result<Value, ClientError> {
		if *self.closed.borrow() {
			return Err(ClientError::Closed);
		}

		let (reply, result) = oneshot::channel();

		self.outbound
			.send(Outbound::Request {
				method: method.into(),
				params,
				reply,
				guard: Some(Guard::Request(guard)),
				written: None,
				partials: None,
			})
			.await
			.map_err(|_| ClientError::Closed)?;

		result.await.unwrap_or(Err(ClientError::Closed))
	}

	/// Reply only if the original exact request remains unresolved on this connection.
	pub async fn respond_guarded(
		&self,
		id: RequestId,
		result: Value,
		guard: ServerRequestGuard,
	) -> Result<(), ClientError> {
		if !guard.matches_id(&id) {
			return Err(ClientError::InvalidFrame);
		}
		if *self.closed.borrow() {
			return Err(ClientError::Closed);
		}

		let (reply, receipt) = oneshot::channel();

		self.outbound
			.send(Outbound::Message {
				value: serde_json::json!({"id":id,"result":result}),
				reply,
				guard: Some(Guard::Request(guard)),
			})
			.await
			.map_err(|_| ClientError::Closed)?;

		receipt.await.unwrap_or(Err(ClientError::Closed)).map(|_| ())
	}

	/// Send one RPC and await its correlated reply without automatic retry.
	pub async fn request(
		&self,
		method: impl Into<String>,
		params: Value,
	) -> Result<Value, ClientError> {
		if *self.closed.borrow() {
			return Err(ClientError::Closed);
		}

		let (reply, result) = oneshot::channel();

		self.outbound
			.send(Outbound::Request {
				method: method.into(),
				params,
				reply,
				guard: None,
				written: None,
				partials: None,
			})
			.await
			.map_err(|_| ClientError::Closed)?;

		result.await.unwrap_or(Err(ClientError::Closed))
	}

	async fn message(&self, value: Value) -> Result<(), ClientError> {
		if *self.closed.borrow() {
			return Err(ClientError::Closed);
		}

		let (reply, result) = oneshot::channel();

		self.outbound
			.send(Outbound::Message { value, reply, guard: None })
			.await
			.map_err(|_| ClientError::Closed)?;

		result.await.unwrap_or(Err(ClientError::Closed)).map(|_| ())
	}

	/// Complete the initialization handshake on a fresh connection only.
	pub async fn initialize(&self, params: Value) -> Result<Value, ClientError> {
		let result = self.request("initialize", params).await?;

		if let Some(home) = result["codexHome"].as_str() {
			self.bind_native_home(PathBuf::from(home))?;
		}

		self.notify("initialized", Value::Null).await?;

		Ok(result)
	}

	/// Send a notification without allocating a request identity.
	pub async fn notify(&self, method: &str, params: Value) -> Result<(), ClientError> {
		self.message(serde_json::json!({"method": method, "params": params})).await
	}

	/// Return a result for one exact server request.
	pub async fn respond(&self, id: RequestId, result: Value) -> Result<(), ClientError> {
		self.message(serde_json::json!({"id": id, "result": result})).await
	}

	/// Return an explicit error for one exact server request.
	pub async fn respond_error(&self, id: RequestId, error: RpcError) -> Result<(), ClientError> {
		self.message(serde_json::json!({"id": id, "error": error})).await
	}

	/// Request a new independent provider thread.
	pub async fn thread_start(&self, params: Value) -> Result<Value, ClientError> {
		self.request("thread/start", params).await
	}

	/// Resume an existing thread; native queued work or active goals can continue.
	/// Retry only explicit closing-thread refusals, never uncertain acceptance.
	pub async fn thread_resume(&self, params: Value) -> Result<Value, ClientError> {
		resume::resume(self, params).await
	}

	/// Read provider thread evidence without executing work.
	pub async fn thread_read(&self, params: Value) -> Result<Value, ClientError> {
		self.request("thread/read", params).await
	}

	/// Submit one turn; the owner must fence uncertain acceptance.
	pub async fn turn_start(&self, params: Value) -> Result<Value, ClientError> {
		self.request("turn/start", params).await
	}

	/// Send additional input to the exact active turn selected by the owner.
	pub async fn turn_steer(&self, params: Value) -> Result<Value, ClientError> {
		self.request("turn/steer", params).await
	}

	/// Request interruption of an exact turn without terminating peer threads.
	pub async fn turn_interrupt(&self, params: Value) -> Result<Value, ClientError> {
		self.request("turn/interrupt", params).await
	}

	/// Close this connection for all clones. Does not itself terminate an owned process.
	pub async fn shutdown(&self) -> Result<(), ClientError> {
		let (reply, result) = oneshot::channel();

		self.outbound.send(Outbound::Shutdown { reply }).await.map_err(|_| ClientError::Closed)?;

		result.await.unwrap_or(Err(ClientError::Closed)).map(|_| ())
	}
}

/// Explicit process owner. Dropping a client or completing a turn never kills this process.
#[must_use = "Keep the process owner and explicitly shut it down when the session ends"]
pub struct AppServerProcess {
	child: Child,
	client: AppServerClient,
}
impl AppServerProcess {
	/// Return the exact child PID while the process owner retains it.
	pub fn id(&self) -> Option<u32> {
		self.child.id()
	}

	/// Stop the exact child if still live, reap it, and close the transport.
	pub async fn shutdown(&mut self) -> Result<(), ClientError> {
		match self.child.try_wait().map_err(|_| ClientError::Io)? {
			Some(_) => {},
			None => {
				self.child.start_kill().map_err(|_| ClientError::Io)?;
				self.child.wait().await.map_err(|_| ClientError::Io)?;
			},
		}

		let _ = self.client.shutdown().await;

		Ok(())
	}
}

struct PendingReply {
	reply: Reply,
	partials: Option<mpsc::Sender<Vec<Value>>>,
	permissions: Option<PermissionHydration>,
	provider_thread: Option<String>,
}

struct EventRouter {
	requests: ServerRequests,
	temporary: temporary_events::TemporaryEvents,
}

// Leave one event ready for the consumer. Keep the rest of the existing bounded
// queue here so adjacent text can share a delivery while the consumer is busy.
// The reader must still correlate RPC replies when that consumer awaits one.
struct EventQueue {
	sender: mpsc::Sender<ServerEvent>,
	waiting: VecDeque<ServerEvent>,
}
impl EventQueue {
	fn push(&mut self, event: ServerEvent) -> Result<(), ClientError> {
		if self.sender.is_closed() {
			return Err(ClientError::Closed);
		}

		if let Some(last) = self.waiting.back_mut()
			&& append_text_delta(last, &event)
		{
			return Ok(());
		}

		if self.waiting.is_empty()
			&& let Ok(slot) = self.sender.try_reserve()
		{
			slot.send(event);

			return Ok(());
		}
		if self.waiting.len() >= MAX_BUFFERED_EVENTS - 1 {
			return Err(ClientError::CapacityExceeded);
		}

		self.waiting.push_back(event);

		Ok(())
	}

	async fn finish(self, reason: ClientError) {
		for event in self.waiting {
			if self.sender.send(event).await.is_err() {
				return;
			}
		}

		let _ = self.sender.send(ServerEvent::Closed(reason)).await;
	}
}

fn new_connection_identity() -> String {
	static SEQUENCE: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

	format!(
		"{}:{:?}:{}",
		process::id(),
		std::time::SystemTime::now(),
		SEQUENCE.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
	)
}

// Only the native text delta shape is additive. Keep unknown fields and all
// item, request, and turn boundaries intact, even across interleaved threads.
fn append_text_delta(previous: &mut ServerEvent, next: &ServerEvent) -> bool {
	let (
		ServerEvent::Notification { method, params },
		ServerEvent::Notification { method: next_method, params: next_params },
	) = (previous, next)
	else {
		return false;
	};

	if method != next_method
		|| !matches!(method.as_str(), "item/agentMessage/delta" | "item/plan/delta")
		|| !params.as_object().is_some_and(|object| object.len() == 4)
		|| !next_params.as_object().is_some_and(|object| object.len() == 4)
		|| !["threadId", "turnId", "itemId"]
			.iter()
			.all(|key| params[*key].is_string() && params[*key] == next_params[*key])
	{
		return false;
	}

	let (Some(Value::String(text)), Some(delta)) =
		(params.get_mut("delta"), next_params["delta"].as_str())
	else {
		return false;
	};

	if text.len() + delta.len() > MAX_FRAME_BYTES {
		return false;
	}

	text.push_str(delta);

	true
}

fn dispatch(
	frame: Value,
	pending: &mut HashMap<RequestId, PendingReply>,
	events: &mut EventQueue,
	router: &EventRouter,
) -> Result<(), ClientError> {
	let server_requests = &router.requests;

	// Only the account service consumes this advisory. Never publish account data
	// to the conversation event queue or use an empty token-count event as a quota.
	if frame["method"] == RATE_LIMITS_UPDATED && frame.get("id").is_none() {
		let limits = &frame["params"]["rateLimits"];

		if [
			"primary",
			"secondary",
			"credits",
			"individualLimit",
			"spendControlReached",
			"rateLimitReachedType",
		]
		.iter()
		.any(|key| !limits[*key].is_null())
		{
			server_requests.rate_limit_updates().send_modify(|n| *n = n.wrapping_add(1));
		}

		return Ok(());
	}
	// Provisional matches can contain unrelated conversation text. Route them only to
	// the originating search, never through the shared event queue or saved history.
	if frame["method"] == SEARCH_PARTIAL_METHOD && frame.get("id").is_none() {
		search::route(frame, pending);

		return Ok(());
	}

	let object = frame.as_object().ok_or(ClientError::InvalidFrame)?;
	let id = object
		.get("id")
		.map(|id| {
			serde_json::from_value::<RequestId>(id.clone()).map_err(|_| ClientError::InvalidFrame)
		})
		.transpose()?;
	let event = if let Some(method) = object.get("method") {
		if object.contains_key("result") || object.contains_key("error") {
			return Err(ClientError::InvalidFrame);
		}

		let method = method.as_str().ok_or(ClientError::InvalidFrame)?.to_owned();
		let params = object.get("params").cloned().unwrap_or(Value::Null);

		match id {
			Some(id) => ServerEvent::Request { id, method, params },
			None => ServerEvent::Notification { method, params },
		}
	} else {
		let id = id.ok_or(ClientError::InvalidFrame)?;
		let result = match (object.get("result"), object.get("error")) {
			(Some(result), None) => Ok(result.clone()),
			(None, Some(error)) => Err(serde_json::from_value::<RpcError>(error.clone())
				.map_err(|_| ClientError::InvalidFrame)?),
			_ => return Err(ClientError::InvalidFrame),
		};

		if let Some(pending) = pending.remove(&id) {
			if let Some(thread) = pending.provider_thread {
				server_requests.observe_provider_result(&thread, &result);
			}
			if let (Some(hydration), Ok(response)) = (pending.permissions, &result) {
				hydration.observe(response, server_requests);
			}

			let _ = pending.reply.send(result.map_err(ClientError::Remote));

			return Ok(());
		}

		ServerEvent::UnmatchedResponse { id }
	};

	// Progress has no delivery obligations. Only public item starts can open a slot.
	if let ServerEvent::Notification { method, params } = &event
		&& method == MCP_PROGRESS_METHOD
	{
		server_requests.mcp_progress().update(params);

		return Ok(());
	}

	if !server_requests.admit(&event)? {
		return Ok(());
	}

	let Some(event) = router.temporary.route(event, server_requests)? else {
		return Ok(());
	};

	server_requests.observe(&event)?;

	events.push(event)
}

fn has_request_capacity(
	pending: &mut HashMap<RequestId, PendingReply>,
	method: &str,
	params: &Value,
	streaming: bool,
) -> bool {
	// A live search needs room for both the original response and its
	// cancellation. Only its own cancel can spend the second slot.
	if method == CANCEL
		&& let Some(id) = params["requestId"].as_i64()
		&& let Some(search) = pending.get_mut(&RequestId::Number(id))
	{
		search.partials = None;
	}

	let mut slots = 1 + usize::from(streaming);

	pending.retain(|_, request| {
		if request.reply.is_closed() {
			return false;
		}

		slots += 1 + usize::from(request.partials.is_some());

		true
	});

	slots <= MAX_PENDING_REQUESTS
}

async fn write_frame<W>(writer: &mut W, value: Value) -> Result<(), ClientError>
where
	W: AsyncWrite + Unpin,
{
	let mut bytes = serde_json::to_vec(&value).map_err(|_| ClientError::InvalidFrame)?;

	if bytes.len() > MAX_FRAME_BYTES {
		return Err(ClientError::FrameTooLarge);
	}

	bytes.push(b'\n');

	time::timeout(Duration::from_secs(30), async {
		writer.write_all(&bytes).await.map_err(|_| ClientError::Io)?;

		writer.flush().await.map_err(|_| ClientError::Io)
	})
	.await
	.map_err(|_| ClientError::Io)?
}

async fn run<R, W>(
	reader: R,
	writer: W,
	commands: mpsc::Receiver<Outbound>,
	events: mpsc::Sender<ServerEvent>,
	cancellation: watch::Receiver<bool>,
	router: EventRouter,
) where
	R: AsyncRead + Unpin + Send + 'static,
	W: AsyncWrite + Unpin + Send + 'static,
{
	let (frames_tx, frames) = mpsc::channel(64);
	// A dedicated reader makes cancellation of the actor select safe, even mid-frame.
	let reader_task = tokio::spawn(async move {
		let mut reader = BufReader::new(reader);

		loop {
			let mut bytes = Vec::new();
			let read = (&mut reader)
				.take((MAX_FRAME_BYTES + 1) as u64)
				.read_until(b'\n', &mut bytes)
				.await;
			let frame = match read {
				Err(_) => Err(ClientError::Io),
				Ok(0) => Err(ClientError::Closed),
				Ok(_) if bytes.strip_suffix(b"\n").unwrap_or(&bytes).len() > MAX_FRAME_BYTES =>
					Err(ClientError::FrameTooLarge),
				Ok(_) if bytes.last() != Some(&b'\n') => Err(ClientError::InvalidFrame),
				Ok(_) =>
					serde_json::from_slice::<Value>(&bytes).map_err(|_| ClientError::InvalidFrame),
			};
			let terminal = frame.is_err();

			if frames_tx.send(frame).await.is_err() || terminal {
				break;
			}
		}
	});

	run_frames(
		FrameSink::Io(Box::new(writer), reader_task),
		commands,
		events,
		frames,
		0,
		cancellation,
		router,
	)
	.await;
}

async fn run_frames(
	mut writer: FrameSink,
	mut commands: mpsc::Receiver<Outbound>,
	events: mpsc::Sender<ServerEvent>,
	mut frames: mpsc::Receiver<Result<Value, ClientError>>,
	mut sequence: i64,
	mut cancellation: watch::Receiver<bool>,
	router: EventRouter,
) {
	let server_requests = &router.requests;
	let mut pending: HashMap<RequestId, PendingReply> = HashMap::new();
	let delivery = events.clone();
	let mut events = EventQueue { sender: events, waiting: VecDeque::new() };
	let reason = 'transport: loop {
		tokio::select! {
					biased;

					_ = cancellation.changed() => { break ClientError::Closed; },
					command = commands.recv() => {
						let Some(command) = command else { break ClientError::Closed; };
						let guard=match &command {Outbound::Request{guard,..}|Outbound::Message{guard,..}=>guard.as_ref(),_=>None};

						if let Some(guard)=guard {
							// Apply already queued inbound resolutions before a guarded side effect.
							for _ in 0..frames.len() {
								let frame=match frames.try_recv() {Ok(Ok(frame))=>frame,Ok(Err(error))=>break 'transport error,Err(_)=>break};

								if let Err(error)=dispatch(frame,&mut pending,&mut events,&router) {break 'transport error;}
							}

							if let Err(error) = guard.validate(server_requests) {
								let reply=match command {Outbound::Request{reply,..}|Outbound::Message{reply,..}|Outbound::Shutdown{reply}=>reply};
								let _=reply.send(Err(error));

								continue;
							}
						}

						match command {
							Outbound::Shutdown { reply } => {
								let _ = reply.send(Ok(Value::Null));

								break ClientError::Closed;
							},
							Outbound::Message { value, reply, .. } => {
								let response_id = value.get("method").is_none().then(|| serde_json::from_value::<RequestId>(value["id"].clone()).ok()).flatten();

								if let Some(id) = &response_id
									&& let Err(error) = server_requests.admit_reply(id)
								{
									let _ = reply.send(Err(error));

									continue;
								}

								let result = writer.write(value).await;

								if result.is_ok() && let Some(id) = &response_id { server_requests.timing_response_written(id); }

								let _ = reply.send(result.clone().map(|_| Value::Null));

								if let Err(error) = result { break error; }
							},
							Outbound::Request { method, params, reply, written, partials, .. } => {
								if !has_request_capacity(&mut pending, &method, &params, partials.is_some()) {
		   let _ = reply.send(Err(ClientError::RequestQueueFull));

		   continue;
		}

		let Some(next) = sequence.checked_add(1) else { break ClientError::Closed; };

								sequence = next;

								let id = RequestId::Number(sequence);
								let provider_thread = matches!(method.as_str(), "thread/resume" | "turn/start")
									.then(|| params["threadId"].as_str().map(str::to_owned)).flatten();
								let permissions=match method.as_str() {
									"thread/start"|"thread/fork"=>Some(PermissionHydration::Start{revision:server_requests.permission_revision()}),
									"thread/resume"=>params["threadId"].as_str().and_then(|thread|server_requests.thread_settings_guard(thread).map(|guard|PermissionHydration::Resume{thread:thread.into(),guard:Box::new(guard)})),
									_=>None,
								};
								let result = writer.write(serde_json::json!({"id": id, "method": method, "params": params})).await;
								let refusal = match &result {
									Err(ClientError::FrameTooLarge) => Some(ClientError::RequestTooLarge),
									Err(ClientError::CapacityExceeded) => Some(ClientError::RequestQueueFull),
									_ => None,
								};

								if let Some(refusal) = refusal {
									// Both sinks reject these requests before forwarding any bytes.
									let _ = reply.send(Err(refusal));

									continue;
								}

								pending.insert(id.clone(), PendingReply{reply,permissions,provider_thread,partials});

								if let Err(error) = result { break error; }

								if let Some(written) = written { let _ = written.send(id); }
							},
						}
					},
					slot = delivery.reserve(), if !events.waiting.is_empty() => {
						let Ok(slot) = slot else {break ClientError::Closed};

						if let Some(event) = events.waiting.pop_front() {
							slot.send(event);
						}
					},
					frame = frames.recv() => {
						let frame = match frame { Some(Ok(frame)) => frame, Some(Err(error)) => break error, None => break ClientError::Closed };

						if let Err(error) = dispatch(frame, &mut pending, &mut events, &router) { break error; }
					},
				}
	};

	drop(frames);

	server_requests.clear();
	router.temporary.close(&reason);

	finish_frame_stream(writer, commands, events, pending, reason).await;
}

async fn finish_frame_stream(
	writer: FrameSink,
	mut commands: mpsc::Receiver<Outbound>,
	events: EventQueue,
	pending: HashMap<RequestId, PendingReply>,
	reason: ClientError,
) {
	drop(writer);

	commands.close();

	for (_, pending) in pending {
		let _ = pending.reply.send(Err(reason.clone()));
	}

	while let Some(command) = commands.recv().await {
		let reply = match command {
			Outbound::Request { reply, .. }
			| Outbound::Message { reply, .. }
			| Outbound::Shutdown { reply } => reply,
		};
		let _ = reply.send(Err(reason.clone()));
	}

	events.finish(reason).await;
}

#[cfg(test)]
mod tests {

	use std::env;

	use tokio::{
		io::{
			self, AsyncBufReadExt as _, AsyncReadExt as _, AsyncWriteExt as _, DuplexStream,
			ReadHalf, WriteHalf,
		},
		task,
		time::{self, Duration},
	};

	use crate::app_server_client::{
		self, AppServerClient, BufReader, ClientError, Command, MAX_BUFFERED_EVENTS,
		MAX_FRAME_BYTES, MAX_PENDING_REQUESTS, RequestId, RpcError, ServerEvent, Value, mpsc,
	};

	#[test]
	fn request_preflight_counts_envelope_and_escaping_at_the_native_boundary() {
		let empty = serde_json::json!({"input":""});
		let overhead = serde_json::to_vec(
			&serde_json::json!({"id":i64::MAX,"method":"turn/start","params":empty}),
		)
		.unwrap()
		.len();
		let mut params = serde_json::json!({"input":"x".repeat(super::MAX_FRAME_BYTES - overhead)});

		super::AppServerClient::preflight_request("turn/start", &params).unwrap();

		params["input"] = serde_json::json!("x".repeat(super::MAX_FRAME_BYTES - overhead + 1));

		assert!(matches!(
			super::AppServerClient::preflight_request("turn/start", &params),
			Err(super::ClientError::RequestTooLarge)
		));

		let escaped = serde_json::json!({"input":"\n".repeat(super::MAX_FRAME_BYTES / 2)});

		assert!(matches!(
			super::AppServerClient::preflight_request("turn/start", &escaped),
			Err(super::ClientError::RequestTooLarge)
		));
	}

	fn connection() -> (
		AppServerClient,
		mpsc::Receiver<ServerEvent>,
		BufReader<ReadHalf<DuplexStream>>,
		WriteHalf<DuplexStream>,
	) {
		let (client, server) = io::duplex(65_536);
		let (read, write) = io::split(client);
		let (client, events) = AppServerClient::from_io(read, write);
		let (read, write) = io::split(server);

		(client, events, BufReader::new(read), write)
	}

	#[test]
	fn queued_text_never_crosses_native_identity_or_schema_boundaries() {
		let delta = |method: &str, params: Value| ServerEvent::Notification {
			method: method.into(),
			params,
		};
		let params = serde_json::json!({"threadId":"a","turnId":"b","itemId":"c","delta":"one"});
		let mut previous = delta("item/plan/delta", params.clone());

		for field in ["threadId", "turnId", "itemId", "other"] {
			let mut next = params.clone();

			next[field] = Value::from("changed");

			assert!(!app_server_client::append_text_delta(
				&mut previous,
				&delta("item/plan/delta", next)
			));
		}

		assert!(!app_server_client::append_text_delta(
			&mut previous,
			&delta("item/agentMessage/delta", params.clone())
		));
		assert!(app_server_client::append_text_delta(
			&mut previous,
			&delta("item/plan/delta", params)
		));
		assert!(
			matches!(previous,ServerEvent::Notification{params,..} if params["delta"]=="oneone")
		);
	}

	#[tokio::test]
	async fn conflicting_replay_cannot_replace_a_live_server_request() {
		let (_client, mut events, _reader, mut writer) = connection();
		let request = serde_json::json!({
			"id":7,"method":"item/tool/requestUserInput","params":{"threadId":"thread","turnId":"turn"}
		});

		app_server_client::write_frame(&mut writer, request.clone()).await.unwrap();

		assert!(matches!(events.recv().await, Some(ServerEvent::Request { .. })));

		app_server_client::write_frame(&mut writer, request).await.unwrap();

		let conflict = serde_json::json!({
			"id":7,"method":"item/tool/requestUserInput","params":{"threadId":"thread","turnId":"other"}
		});

		app_server_client::write_frame(&mut writer, conflict).await.unwrap();

		assert!(matches!(
			time::timeout(Duration::from_secs(2), events.recv()).await.unwrap(),
			Some(ServerEvent::Closed(ClientError::InvalidFrame))
		));
	}

	#[tokio::test]
	async fn yielded_request_uses_exact_liveness_after_its_origin_turn_completes() {
		let (client, mut events, _reader, mut writer) = connection();

		app_server_client::write_frame(
			&mut writer,
			serde_json::json!({"method":"turn/completed","params":{"threadId":"thread","turn":{"id":"origin"}}}),
		)
		.await
		.unwrap();

		let _ = events.recv().await.unwrap();

		app_server_client::write_frame(
			&mut writer,
			serde_json::json!({"method":"turn/started","params":{"threadId":"thread","turn":{"id":"successor"}}}),
		)
		.await
		.unwrap();

		let _ = events.recv().await.unwrap();
		let id = RequestId::String("late-approval".into());
		let params =
			serde_json::json!({"threadId":"thread","turnId":"origin","serverName":"codex_apps"});

		app_server_client::write_frame(
			&mut writer,
			serde_json::json!({"id":id,"method":"mcpServer/elicitation/request","params":params}),
		)
		.await
		.unwrap();

		let _ = events.recv().await.unwrap();
		let guard =
			client.server_request_guard(&id, "mcpServer/elicitation/request", &params).unwrap();

		assert!(guard.is_live());

		let mut changed = params.clone();

		changed["turnId"] = serde_json::json!("successor");

		assert!(
			client.server_request_guard(&id, "mcpServer/elicitation/request", &changed).is_none()
		);

		app_server_client::write_frame(
			&mut writer,
			serde_json::json!({"method":"serverRequest/resolved","params":{"threadId":"thread","requestId":id}}),
		)
		.await
		.unwrap();

		let _ = events.recv().await.unwrap();

		assert!(!guard.is_live());
		assert!(
			client
				.respond_guarded(id, serde_json::json!({"action":"accept"}), guard)
				.await
				.is_err()
		);
	}

	async fn read(reader: &mut BufReader<ReadHalf<DuplexStream>>) -> Value {
		let mut line = String::new();

		time::timeout(Duration::from_secs(2), reader.read_line(&mut line)).await.unwrap().unwrap();

		serde_json::from_str(&line).unwrap()
	}

	#[tokio::test]
	async fn rate_limit_hints_wake_only_the_connected_account_and_never_reach_chat() {
		let (incoming, frames) = mpsc::channel(8);
		let (outgoing, _writes) = mpsc::channel(8);
		let (client, mut events) = AppServerClient::from_framed(1, frames, outgoing).unwrap();
		let (_other, frames) = mpsc::channel(8);
		let (outgoing, _other_writes) = mpsc::channel(8);
		let (other, _events) = AppServerClient::from_framed(1, frames, outgoing).unwrap();
		let guard = client.history_guard(0).unwrap();
		let updates = client.observe_rate_limit_updates();
		let unrelated = other.observe_rate_limit_updates();

		for limits in [
			serde_json::json!({"limitId":"codex","primary":null,"secondary":null}),
			serde_json::json!({"primary":{"usedPercent":45}}),
			serde_json::json!({"spendControlReached":false}),
		] {
			incoming
				.send(Ok(serde_json::json!({
					"method":"account/rateLimits/updated", "params":{"rateLimits":limits}
				})))
				.await
				.unwrap();
		}

		// The next public notification is a barrier for all three private frames.
		incoming
			.send(Ok(serde_json::json!({"method":"turn/completed","params":{}})))
			.await
			.unwrap();

		let event = time::timeout(Duration::from_secs(2), events.recv()).await.unwrap().unwrap();

		assert!(
			matches!(event, ServerEvent::Notification {method,..} if method == "turn/completed")
		);
		assert_eq!(*updates.borrow(), 2);
		assert_eq!(*unrelated.borrow(), 0);
		assert!(guard.is_live());
	}

	#[tokio::test]
	async fn catalog_notifications_are_connection_local_and_preserve_history() {
		let (incoming, frames) = mpsc::channel(8);
		let (outgoing, _writes) = mpsc::channel(8);
		let (client, mut events) = AppServerClient::from_framed(1, frames, outgoing).unwrap();
		let (_other, frames) = mpsc::channel(8);
		let (outgoing, _writes) = mpsc::channel(8);
		let (replacement, _events) = AppServerClient::from_framed(1, frames, outgoing).unwrap();
		let guard = client.history_guard(0).unwrap();

		for (params, expected) in [
			(serde_json::json!({}), 0),
			(serde_json::json!({"modelProvider":"openai"}), 1),
			(serde_json::json!({"modelProvider":"other"}), 2),
		] {
			incoming
				.send(Ok(serde_json::json!({"method":"model/list/changed","params":params})))
				.await
				.unwrap();

			time::timeout(Duration::from_secs(2), events.recv()).await.unwrap().unwrap();

			assert_eq!(client.model_catalog_revision(), expected);
		}

		assert!(guard.is_live());
		assert_eq!(client.question_revision(), 0);
		assert_eq!(replacement.model_catalog_revision(), 0);
	}

	#[tokio::test]
	async fn committed_input_invalidates_questions_without_invalidating_history_pages() {
		for item in [
			serde_json::json!({"id":"input","type":"userMessage","content":[{"type":"text","text":"new input"}]}),
			serde_json::json!({"id":"input","type":"functionCallOutput","namespace":"decodex","name":"work_instruction","output":"The user selected Maple."}),
		] {
			let (incoming, frames) = mpsc::channel(8);
			let (outgoing, mut writes) = mpsc::channel(8);
			let (client, _events) = AppServerClient::from_framed(1, frames, outgoing).unwrap();
			let history = client.history_guard(0).unwrap();
			let question = client.question_guard(0).unwrap();

			incoming.send(Ok(serde_json::json!({"method":"item/completed","params":{"threadId":"thread","turnId":"turn","item":item}}))).await.unwrap();

			assert!(matches!(
				time::timeout(
					Duration::from_secs(2),
					client.request_with_history("turn/steer", serde_json::json!({}), question)
				)
				.await,
				Ok(Err(ClientError::StaleHistory))
			));
			assert!(writes.try_recv().is_err());
			assert_eq!(client.question_revision(), 1);
			assert_eq!(client.history_revision(), 0);
			assert!(history.is_live());
			assert!(client.question_guard(0).is_none());
			assert!(client.question_guard(1).is_some());
		}
	}

	#[tokio::test]
	async fn history_guard_drains_reverts_before_write_and_is_connection_bound() {
		let (incoming, frames) = mpsc::channel(8);
		let (outgoing, mut writes) = mpsc::channel(8);
		let (client, _events) = AppServerClient::from_framed(1, frames, outgoing).unwrap();
		let guard = client.history_guard(0).unwrap();

		incoming
			.send(Ok(
				serde_json::json!({"method":"thread/reverted","params":{"threadId":"thread"}}),
			))
			.await
			.unwrap();

		assert!(matches!(
			client
				.request_with_history("turn/start", serde_json::json!({"threadId":"thread"}), guard)
				.await,
			Err(ClientError::StaleHistory)
		));
		assert!(writes.try_recv().is_err());
		assert!(client.history_guard(0).is_none());

		let (other, _events, _reader, _writer) = connection();

		assert!(matches!(
			client
				.request_with_history(
					"turn/steer",
					serde_json::json!({}),
					other.history_guard(0).unwrap()
				)
				.await,
			Err(ClientError::StaleHistory)
		));
		assert!(writes.try_recv().is_err());

		let live = client.history_guard(1).unwrap();
		let request = tokio::spawn(async move {
			client
				.request_with_history("turn/start", serde_json::json!({"threadId":"thread"}), live)
				.await
		});
		let wire = writes.recv().await.unwrap();

		incoming
			.send(Ok(serde_json::json!({"id":wire["id"],"result":{"turn":{"id":"accepted"}}})))
			.await
			.unwrap();

		assert_eq!(request.await.unwrap().unwrap()["turn"]["id"], "accepted");
	}

	#[tokio::test]
	async fn resolved_request_guard_prevents_effect_before_owner_consumes_notification() {
		for method in ["serverRequest/resolved", "thread/reverted"] {
			let (client, mut events, mut reader, mut writer) = connection();
			let id = RequestId::String("suggestion".into());
			let params =
				serde_json::json!({"threadId":"thread","turnId":"turn","message":"Install"});

			app_server_client::write_frame(
				&mut writer,
				serde_json::json!({"id":id,"method":"mcpServer/elicitation/request","params":params}),
			)
			.await
			.unwrap();

			let _ = events.recv().await.unwrap();
			let guard =
				client.server_request_guard(&id, "mcpServer/elicitation/request", &params).unwrap();

			assert!(
				client
					.server_request_guard(
						&id,
						"mcpServer/elicitation/request",
						&serde_json::json!({"threadId":"other"})
					)
					.is_none()
			);

			let rpc = {
				let client = client.clone();

				tokio::spawn(
					async move { client.request("plugin/list", serde_json::json!({})).await },
				)
			};
			let request = read(&mut reader).await;

			app_server_client::write_frame(
				&mut writer,
				serde_json::json!({"method":method,"params":{"threadId":"other","requestId":id}}),
			)
			.await
			.unwrap();
			app_server_client::write_frame(
				&mut writer,
				serde_json::json!({"id":request["id"],"result":{}}),
			)
			.await
			.unwrap();

			rpc.await.unwrap().unwrap();

			assert!(guard.is_live(), "another thread cannot resolve this request");
			assert_eq!(client.history_revision(), u64::from(method == "thread/reverted"));

			let rpc = {
				let client = client.clone();

				tokio::spawn(
					async move { client.request("plugin/read", serde_json::json!({})).await },
				)
			};
			let request = read(&mut reader).await;

			app_server_client::write_frame(
				&mut writer,
				serde_json::json!({"method":method,"params":{"threadId":"thread","requestId":id}}),
			)
			.await
			.unwrap();
			app_server_client::write_frame(
				&mut writer,
				serde_json::json!({"id":request["id"],"result":{}}),
			)
			.await
			.unwrap();

			rpc.await.unwrap().unwrap();

			// Both notifications are still unread in the owner's event queue.
			assert!(!guard.is_live());
			assert_eq!(client.history_revision(), 2 * u64::from(method == "thread/reverted"));
			assert!(
				client
					.request_guarded("plugin/install", serde_json::json!({}), guard.clone())
					.await
					.is_err()
			);
			assert!(
				client
					.respond_guarded(id, serde_json::json!({"action":"accept"}), guard)
					.await
					.is_err()
			);

			let mut line = String::new();

			assert!(
				time::timeout(Duration::from_millis(25), reader.read_line(&mut line))
					.await
					.is_err(),
				"no guarded write may reach native"
			);
		}
	}

	#[tokio::test]
	async fn interleaved_threads_out_of_order_replies_and_parent_completion_preserve_peer() {
		let (client, mut events, mut reader, mut writer) = connection();
		let parent = client.clone();
		let first = tokio::spawn(async move {
			parent.turn_start(serde_json::json!({"threadId":"parent"})).await
		});
		let first_wire = read(&mut reader).await;
		let peer = client.clone();
		let second =
			tokio::spawn(
				async move { peer.turn_start(serde_json::json!({"threadId":"peer"})).await },
			);
		let second_wire = read(&mut reader).await;

		assert_ne!(first_wire["id"], second_wire["id"]);

		app_server_client::write_frame(
			&mut writer,
			serde_json::json!({"id": second_wire["id"], "result":{"turn":{"id":"peer-turn"}}}),
		)
		.await
		.unwrap();
		app_server_client::write_frame(
			&mut writer,
			serde_json::json!({"method":"turn/completed","params":{"threadId":"parent"}}),
		)
		.await
		.unwrap();
		app_server_client::write_frame(
			&mut writer,
			serde_json::json!({"method":"item/agentMessage/delta","params":{"threadId":"peer","delta":"still working"}}),
		)
		.await
		.unwrap();
		app_server_client::write_frame(
			&mut writer,
			serde_json::json!({"id": first_wire["id"], "result":{"turn":{"id":"parent-turn"}}}),
		)
		.await
		.unwrap();

		assert_eq!(second.await.unwrap().unwrap()["turn"]["id"], "peer-turn");
		assert_eq!(first.await.unwrap().unwrap()["turn"]["id"], "parent-turn");
		assert!(
			matches!(events.recv().await, Some(ServerEvent::Notification { method, params }) if method == "turn/completed" && params["threadId"] == "parent")
		);
		assert!(
			matches!(events.recv().await, Some(ServerEvent::Notification { params, .. }) if params["threadId"] == "peer")
		);

		let next_client = client.clone();
		let next = tokio::spawn(async move {
			next_client
				.turn_steer(
					serde_json::json!({"threadId":"peer","expectedTurnId":"peer-turn","input":[]}),
				)
				.await
		});
		let next_wire = read(&mut reader).await;

		assert_eq!(next_wire["method"], "turn/steer");

		app_server_client::write_frame(
			&mut writer,
			serde_json::json!({"id":next_wire["id"],"result":{}}),
		)
		.await
		.unwrap();

		next.await.unwrap().unwrap();
		client.shutdown().await.unwrap();
	}

	#[tokio::test]
	async fn approval_requests_are_preserved_and_only_explicitly_answered() {
		let (client, mut events, mut reader, mut writer) = connection();

		assert!(matches!(
			client.respond(RequestId::Number(17), serde_json::json!({})).await,
			Err(ClientError::StaleRequest)
		));

		app_server_client::write_frame(&mut writer, serde_json::json!({"id":"approval-1","method":"item/commandExecution/requestApproval","params":{"threadId":"peer","command":"echo test"}})).await.unwrap();

		let event = events.recv().await.unwrap();
		let ServerEvent::Request { id, method, params } = event else {
			panic!("expected request");
		};

		assert_eq!(method, "item/commandExecution/requestApproval");
		assert_eq!(params["threadId"], "peer");

		// There is no automatic response, including for an unknown request method.
		let mut byte = [0];

		assert!(time::timeout(Duration::from_millis(20), reader.read(&mut byte)).await.is_err());

		client.respond(id.clone(), serde_json::json!({"decision":"decline"})).await.unwrap();

		assert_eq!(
			read(&mut reader).await,
			serde_json::json!({"id":"approval-1","result":{"decision":"decline"}})
		);
		assert!(matches!(
			client.respond(id, serde_json::json!({"decision":"decline"})).await,
			Err(ClientError::StaleRequest)
		));

		client.shutdown().await.unwrap();
	}

	#[tokio::test]
	async fn eof_drains_every_pending_request_without_replay() {
		let (client, mut events, mut reader, writer) = connection();
		let first_client = client.clone();
		let first = tokio::spawn(async move {
			first_client.thread_read(serde_json::json!({"threadId":"one"})).await
		});

		read(&mut reader).await;

		let second_client = client.clone();
		let second = tokio::spawn(async move {
			second_client.turn_start(serde_json::json!({"threadId":"two"})).await
		});

		read(&mut reader).await;
		drop(writer);
		drop(reader);

		assert!(matches!(
			time::timeout(Duration::from_secs(2), first).await.unwrap().unwrap(),
			Err(ClientError::Closed)
		));
		assert!(matches!(second.await.unwrap(), Err(ClientError::Closed)));
		assert!(matches!(events.recv().await, Some(ServerEvent::Closed(ClientError::Closed))));
		assert!(matches!(
			client.thread_start(serde_json::json!({})).await,
			Err(ClientError::Closed)
		));
	}

	#[tokio::test]
	async fn malformed_response_fails_pending_requests() {
		let (client, mut events, mut reader, mut writer) = connection();
		let requester = client.clone();
		let request =
			tokio::spawn(async move { requester.thread_start(serde_json::json!({})).await });
		let wire = read(&mut reader).await;

		app_server_client::write_frame(
			&mut writer,
			serde_json::json!({"id":wire["id"], "result":{}, "error":{"code":1,"message":"private"}}),
		)
		.await
		.unwrap();

		assert!(matches!(request.await.unwrap(), Err(ClientError::InvalidFrame)));
		assert!(matches!(
			events.recv().await,
			Some(ServerEvent::Closed(ClientError::InvalidFrame))
		));
	}

	#[tokio::test]
	async fn framed_attachment_preserves_initialization_ids_and_revokes_clones() {
		let (incoming, frames) = mpsc::channel(4);
		let (outgoing, mut requests) = mpsc::channel(4);
		let (client, _events) = AppServerClient::from_framed(41, frames, outgoing).unwrap();
		let first_client = client.clone();
		let first = tokio::spawn(async move {
			first_client.thread_read(serde_json::json!({"threadId":"one"})).await
		});
		let frame = requests.recv().await.unwrap();

		assert_eq!(frame["id"], 41);

		incoming.send(Ok(serde_json::json!({"id":41,"result":{}}))).await.unwrap();
		first.await.unwrap().unwrap();

		let peer = client.clone();
		let pending =
			tokio::spawn(
				async move { peer.turn_start(serde_json::json!({"threadId":"two"})).await },
			);

		assert_eq!(requests.recv().await.unwrap()["id"], 42);

		client.close();

		assert!(matches!(pending.await.unwrap(), Err(ClientError::Closed)));
		assert!(matches!(
			client.thread_start(serde_json::json!({})).await,
			Err(ClientError::Closed)
		));
	}

	#[tokio::test]
	async fn oversized_request_preserves_pending_requests_and_connection() {
		let (client, mut events, mut reader, mut writer) = connection();
		let peer = client.clone();
		let pending = tokio::spawn(async move { peer.thread_read(serde_json::json!({})).await });
		let request = read(&mut reader).await;

		assert!(matches!(
			client.turn_start(serde_json::json!({"text":"x".repeat(MAX_FRAME_BYTES)})).await,
			Err(ClientError::RequestTooLarge)
		));
		assert!(!pending.is_finished());

		app_server_client::write_frame(
			&mut writer,
			serde_json::json!({"id":request["id"],"result":{"retained":true}}),
		)
		.await
		.unwrap();

		assert_eq!(pending.await.unwrap().unwrap()["retained"], true);

		let peer = client.clone();
		let next = tokio::spawn(async move { peer.thread_read(serde_json::json!({})).await });
		let request = read(&mut reader).await;

		assert_eq!(request["method"], "thread/read");

		app_server_client::write_frame(
			&mut writer,
			serde_json::json!({"id":request["id"],"result":{}}),
		)
		.await
		.unwrap();

		next.await.unwrap().unwrap();

		assert!(events.try_recv().is_err());

		client.shutdown().await.unwrap();
	}

	#[tokio::test]
	async fn oversized_framed_request_is_never_forwarded_or_sent_to_pending_peers() {
		let (incoming, frames) = mpsc::channel(4);
		let (outgoing, mut requests) = mpsc::channel(4);
		let (client, mut events) = AppServerClient::from_framed(1, frames, outgoing).unwrap();
		let peer = client.clone();
		let pending = tokio::spawn(async move { peer.thread_read(serde_json::json!({})).await });
		let request = requests.recv().await.unwrap();

		assert!(matches!(
			client.turn_start(serde_json::json!({"text":"x".repeat(MAX_FRAME_BYTES)})).await,
			Err(ClientError::RequestTooLarge)
		));
		assert!(requests.try_recv().is_err());
		assert!(!pending.is_finished());

		incoming
			.send(Ok(serde_json::json!({"id":request["id"],"result":{"retained":true}})))
			.await
			.unwrap();

		assert_eq!(pending.await.unwrap().unwrap()["retained"], true);
		assert!(events.try_recv().is_err());

		client.shutdown().await.unwrap();
	}

	#[tokio::test]
	async fn outbound_queue_refusal_is_local_but_inbound_overflow_is_uncertain() {
		let (incoming, frames) = mpsc::channel(4);
		let (outgoing, mut requests) = mpsc::channel(1);
		let (client, mut events) = AppServerClient::from_framed(1, frames, outgoing).unwrap();
		let peer = client.clone();
		let first =
			tokio::spawn(
				async move { peer.turn_start(serde_json::json!({"threadId":"first"})).await },
			);

		time::timeout(Duration::from_secs(2), async {
			while requests.is_empty() {
				task::yield_now().await;
			}
		})
		.await
		.unwrap();

		assert!(matches!(
			client.turn_start(serde_json::json!({"threadId":"refused"})).await,
			Err(ClientError::RequestQueueFull)
		));
		assert!(!first.is_finished());

		let request = requests.recv().await.unwrap();

		assert_eq!(request["params"]["threadId"], "first");

		incoming
			.send(Ok(serde_json::json!({"id":request["id"],"result":{"turn":{"id":"accepted"}}})))
			.await
			.unwrap();
		first.await.unwrap().unwrap();

		assert!(events.try_recv().is_err());

		let next = tokio::spawn(async move {
			client.turn_start(serde_json::json!({"threadId":"uncertain"})).await
		});

		requests.recv().await.unwrap();
		incoming.send(Err(ClientError::FrameTooLarge)).await.unwrap();

		assert!(matches!(next.await.unwrap(), Err(ClientError::FrameTooLarge)));
		assert!(matches!(
			events.recv().await,
			Some(ServerEvent::Closed(ClientError::FrameTooLarge))
		));
	}

	#[tokio::test]
	async fn canceled_requests_release_capacity_without_server_replies() {
		let (incoming, frames) = mpsc::channel(4);
		let (outgoing, mut requests) = mpsc::channel(4);
		let (client, mut events) = AppServerClient::from_framed(1, frames, outgoing).unwrap();
		let mut canceled_ids = Vec::new();

		for _ in 0..MAX_PENDING_REQUESTS {
			let peer = client.clone();
			let task = tokio::spawn(async move { peer.thread_read(serde_json::json!({})).await });
			let request = requests.recv().await.unwrap();

			canceled_ids.push(request["id"].clone());
			task.abort();

			assert!(task.await.unwrap_err().is_cancelled());
		}

		let peer = client.clone();
		let mut task = tokio::spawn(async move { peer.thread_read(serde_json::json!({})).await });
		let request = tokio::select! {
			request = requests.recv() => request.unwrap(),
			result = &mut task => panic!("canceled requests must not exhaust capacity: {result:?}"),
		};

		incoming
			.send(Ok(serde_json::json!({"id":canceled_ids[0],"result":{"late":true}})))
			.await
			.unwrap();

		assert!(matches!(
			events.recv().await,
			Some(ServerEvent::UnmatchedResponse { id }) if serde_json::json!(id) == canceled_ids[0]
		));
		assert!(!task.is_finished());

		incoming
			.send(Ok(serde_json::json!({"id":request["id"],"result":{"current":true}})))
			.await
			.unwrap();

		assert_eq!(task.await.unwrap().unwrap()["current"], true);
		assert!(requests.try_recv().is_err());

		client.shutdown().await.unwrap();
	}

	#[tokio::test]
	async fn pending_request_limit_refuses_only_the_new_request() {
		let (incoming, frames) = mpsc::channel(4);
		let (outgoing, mut requests) = mpsc::channel(4);
		let (client, mut events) = AppServerClient::from_framed(1, frames, outgoing).unwrap();
		let mut pending = Vec::new();

		for _ in 0..MAX_PENDING_REQUESTS {
			let peer = client.clone();
			let task = tokio::spawn(async move { peer.thread_read(serde_json::json!({})).await });
			let request = requests.recv().await.unwrap();

			pending.push((request["id"].clone(), task));
		}

		assert!(matches!(
			client.turn_start(serde_json::json!({})).await,
			Err(ClientError::RequestQueueFull)
		));
		assert!(requests.try_recv().is_err());

		for (id, task) in pending {
			incoming.send(Ok(serde_json::json!({"id":id,"result":{}}))).await.unwrap();
			task.await.unwrap().unwrap();
		}

		assert!(events.try_recv().is_err());

		client.shutdown().await.unwrap();
	}

	#[tokio::test]
	async fn exact_frame_body_limit_excludes_the_line_delimiter() {
		let (client, mut events, _reader, mut writer) = connection();
		let mut frame = serde_json::json!({"method":"tick","params":{"text":""}});
		let overhead = serde_json::to_vec(&frame).unwrap().len();

		frame["params"]["text"] = serde_json::json!("x".repeat(MAX_FRAME_BYTES - overhead));

		app_server_client::write_frame(&mut writer, frame).await.unwrap();

		assert!(matches!(
			time::timeout(Duration::from_secs(2), events.recv()).await.unwrap(),
			Some(ServerEvent::Notification { method, params })
				if method == "tick" && params["text"].as_str().unwrap().len() == MAX_FRAME_BYTES - overhead
		));

		client.shutdown().await.unwrap();
	}

	#[tokio::test]
	async fn unterminated_frames_at_and_beyond_the_body_limit_are_rejected() {
		for size in [MAX_FRAME_BYTES, MAX_FRAME_BYTES + 1] {
			let (_client, mut events, _reader, mut writer) = connection();

			writer.write_all(&vec![b' '; size]).await.unwrap();
			writer.shutdown().await.unwrap();

			let event = time::timeout(Duration::from_secs(2), events.recv()).await.unwrap();

			if size == MAX_FRAME_BYTES {
				assert!(matches!(event, Some(ServerEvent::Closed(ClientError::InvalidFrame))));
			} else {
				assert!(matches!(event, Some(ServerEvent::Closed(ClientError::FrameTooLarge))));
			}
		}
	}

	#[tokio::test]
	async fn stalled_transcript_reader_preserves_burst_order_and_rpc_replies() {
		let (incoming, frames) = mpsc::channel(1_024);
		let (outgoing, mut writes) = mpsc::channel(1);
		let (client, mut events) = AppServerClient::from_framed(1, frames, outgoing).unwrap();
		let peer = client.clone();
		let request = tokio::spawn(async move { peer.turn_start(serde_json::json!({})).await });
		let id = writes.recv().await.unwrap()["id"].clone();
		// A caller awaiting its RPC cannot drain the transcript until the reply arrives.
		let mut expected = String::new();

		for n in 0..851 {
			let text = format!("竹{n}\n");

			expected.push_str(&text);
			incoming
				.try_send(Ok(serde_json::json!({"method":"item/agentMessage/delta",
				"params":{"threadId":"a","turnId":"b","itemId":"c","delta":text}})))
				.unwrap();
		}
		for frame in [
			serde_json::json!({"method":"item/agentMessage/delta","params":{"threadId":"a","turnId":"b","itemId":"d","delta":"next"}}),
			serde_json::json!({"method":"item/completed","params":{"threadId":"a","turnId":"b","item":{"type":"agentMessage","id":"d","text":"next"}}}),
			serde_json::json!({"method":"turn/completed","params":{"threadId":"a","turn":{"id":"b","status":"completed"}}}),
			serde_json::json!({"id":id,"result":{"ok":true}}),
		] {
			incoming.try_send(Ok(frame)).unwrap();
		}

		let result = time::timeout(Duration::from_secs(2), request).await.unwrap().unwrap();

		assert_eq!(result.unwrap()["ok"], true);

		let mut received = String::new();

		loop {
			let Some(ServerEvent::Notification { method, params }) = events.recv().await else {
				panic!("lost transcript")
			};

			assert_eq!(method, "item/agentMessage/delta");

			if params["itemId"] == "d" {
				assert_eq!(params["delta"], "next");

				break;
			}

			received.push_str(params["delta"].as_str().unwrap());
		}

		assert_eq!(received, expected);

		for boundary in ["item/completed", "turn/completed"] {
			assert!(
				matches!(events.recv().await,Some(ServerEvent::Notification{method,..}) if method==boundary)
			);
		}

		client.shutdown().await.unwrap();
	}

	#[tokio::test]
	async fn event_overflow_closes_connection_with_explicit_failure() {
		let (client, mut events, mut reader, mut writer) = connection();
		let request = tokio::spawn(async move { client.turn_start(serde_json::json!({})).await });

		read(&mut reader).await;

		for _ in 0..=MAX_BUFFERED_EVENTS {
			app_server_client::write_frame(
				&mut writer,
				serde_json::json!({"method":"tick","params":{}}),
			)
			.await
			.unwrap();
		}

		assert!(matches!(
			time::timeout(Duration::from_secs(2), request).await.unwrap().unwrap(),
			Err(ClientError::CapacityExceeded)
		));

		for _ in 0..MAX_BUFFERED_EVENTS {
			assert!(matches!(events.recv().await, Some(ServerEvent::Notification { .. })));
		}

		assert!(matches!(
			events.recv().await,
			Some(ServerEvent::Closed(ClientError::CapacityExceeded))
		));
	}

	#[cfg(unix)]
	#[tokio::test]
	async fn process_survives_turn_completion_until_explicit_shutdown() {
		let mut command = Command::new("/bin/sh");

		command.args(["-c", "printf '%s\\n' '{\"method\":\"turn/completed\",\"params\":{\"threadId\":\"parent\"}}'; exec cat"]);

		let (_client, mut events, mut process) = AppServerClient::spawn(&mut command).unwrap();

		assert!(
			matches!(time::timeout(Duration::from_secs(2), events.recv()).await.unwrap(), Some(ServerEvent::Notification { method, .. }) if method == "turn/completed")
		);
		assert!(process.child.try_wait().unwrap().is_none());

		process.shutdown().await.unwrap();

		assert!(process.child.try_wait().unwrap().is_some());
	}

	/// Explicit paid smoke: set DECODEX_SMOKE_MODEL and DECODEX_SMOKE_CWD, then select
	/// this ignored test by exact name. No alternate model is selected.
	#[tokio::test]
	#[ignore = "explicitly submits two small provider turns using the configured account"]
	async fn real_two_thread_smoke() {
		let model = env::var("DECODEX_SMOKE_MODEL").expect("set DECODEX_SMOKE_MODEL");
		let cwd = env::var("DECODEX_SMOKE_CWD").expect("set DECODEX_SMOKE_CWD");
		let executable = env::var("DECODEX_SMOKE_CODEX").unwrap_or_else(|_| "codex".into());
		let mut command = Command::new(executable);

		command.arg("app-server").current_dir(&cwd);

		let (client, mut events, mut process) = AppServerClient::spawn(&mut command).unwrap();
		let mut created_threads = Vec::new();
		let result = time::timeout(Duration::from_secs(120), async {
            client.initialize(serde_json::json!({"clientInfo":{"name":"decodex-transport-smoke","version":"0.1.0"},"capabilities":{"experimentalApi":true}})).await?;

            let models = client.request("model/list", serde_json::json!({})).await?;

            if !models["data"].as_array().is_some_and(|models| models.iter().any(|entry| entry["model"] == model)) {
                return Err(ClientError::InvalidFrame);
            }

            let params = serde_json::json!({"model":model,"cwd":cwd,"sandbox":"read-only","approvalPolicy":"never","historyMode":"paginated","config":{"model_reasoning_effort":"medium"}});
            let (one, two) = tokio::try_join!(client.thread_start(params.clone()), client.thread_start(params))?;

            for thread in [&one, &two] {
                if thread["model"] != model || thread["reasoningEffort"] != "medium" {
                    return Err(ClientError::InvalidFrame);
                }
            }

            let one = one["thread"]["id"].as_str().ok_or(ClientError::InvalidFrame)?;
            let two = two["thread"]["id"].as_str().ok_or(ClientError::InvalidFrame)?;

            created_threads.extend([one.to_owned(), two.to_owned()]);

            if one == two { return Err(ClientError::InvalidFrame); }

            let input = serde_json::json!([{"type":"text","text":"Reply with exactly OK. Do not use any tools."}]);

            tokio::try_join!(client.turn_start(serde_json::json!({"threadId":one,"input":input,"effort":"medium"})), client.turn_start(serde_json::json!({"threadId":two,"input":input,"effort":"medium"})))?;

            let mut completed = std::collections::HashSet::new();
            let mut usage_seen = std::collections::HashSet::new();

            while completed.len() < 2 {
                match events.recv().await {
                    Some(ServerEvent::Notification { method, params }) if method == "thread/tokenUsage/updated" => {
                        let usage: crate::ThreadTokenUsage = serde_json::from_value(params["tokenUsage"].clone()).map_err(|_| ClientError::InvalidFrame)?;

                        if !usage.is_valid() { return Err(ClientError::InvalidFrame); }

                        usage_seen.insert((params["threadId"].as_str().ok_or(ClientError::InvalidFrame)?.to_owned(), params["turnId"].as_str().ok_or(ClientError::InvalidFrame)?.to_owned()));
                    },
                    Some(ServerEvent::Notification { method, params }) if method == "turn/completed" => {
                        let thread = params["threadId"].as_str().ok_or(ClientError::InvalidFrame)?;

                        if thread != one && thread != two { return Err(ClientError::InvalidFrame); }
                        if params["turn"]["status"] != "completed" { return Err(ClientError::InvalidFrame); }

                        let turn = params["turn"]["id"].as_str().ok_or(ClientError::InvalidFrame)?;

                        if !usage_seen.contains(&(thread.to_owned(), turn.to_owned())) { return Err(ClientError::InvalidFrame); }

                        let history = client.thread_read_turn(thread, turn).await?;

                        if history["thread"]["turns"][0]["id"] != turn
                            || !history["thread"]["turns"][0]["items"].as_array().is_some_and(|items| items.iter().any(|item| item["type"] == "agentMessage" && item["text"].as_str().is_some_and(|text| text.contains("OK")))) {
                            return Err(ClientError::InvalidFrame);
                        }

                        completed.insert(thread.to_owned());
                    },
                    Some(ServerEvent::Request { id, .. }) => {
                        client.respond_error(id, RpcError { code: -32_601, message: "Smoke test does not execute tools".into(), data: None }).await?;
                    },
                    Some(ServerEvent::Closed(error)) => return Err(error),
                    None => return Err(ClientError::Closed),
                    _ => {},
                }
            }

            client.thread_read(serde_json::json!({"threadId":two})).await?;

            Ok::<_, ClientError>(())
        }).await;

		for thread in created_threads {
			client.request("thread/archive", serde_json::json!({"threadId":thread})).await.unwrap();
		}

		process.shutdown().await.unwrap();

		assert!(matches!(result, Ok(Ok(()))), "live smoke failed: {result:?}");
	}

	/// Opt in with cargo test -p decodex-codex app_server_client::tests::real_app_server_smoke --
	/// --ignored. This only initializes the installed server; it does not submit a provider turn.
	#[tokio::test]
	#[ignore = "requires an installed codex executable"]
	async fn real_app_server_smoke() {
		let mut command = Command::new("codex");

		command.arg("app-server");

		let (client, _events, mut process) = AppServerClient::spawn(&mut command).unwrap();
		let result = time::timeout(Duration::from_secs(15), client.initialize(serde_json::json!({"clientInfo":{"name":"decodex-transport-smoke","version":"0.1.0"},"capabilities":{"experimentalApi":true}}))).await;

		process.shutdown().await.unwrap();

		assert!(matches!(result, Ok(Ok(_))));
	}
}
