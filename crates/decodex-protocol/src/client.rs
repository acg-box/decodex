//! Bounded API-only client transport and profile projection.

#[path = "client_inspection.rs"] mod inspection;
#[path = "client_request.rs"] mod request_pages;

use std::{
	fmt::{Debug, Display, Formatter},
	io::ErrorKind,
	sync::atomic::{AtomicBool, Ordering},
	time::Duration,
};

use futures_util::{Sink, SinkExt, Stream, StreamExt};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use tokio::{sync::watch::Sender, time};
use tokio_tungstenite::{
	self, WebSocketStream,
	tungstenite::{Message, protocol::WebSocketConfig},
};

use crate::{
	AGENT_APP_UI_CHUNK_BYTES, AGENT_APP_UI_RECEIPT_CHUNK_BYTES, AGENT_MEDIA_CHUNK_BYTES,
	AccountInitialSelectionResult, AccountInspectResult, AccountLoginRequest,
	AccountLoginRequestEnvelope, AccountLoginStart, AccountLoginStatus, AccountObservationSignal,
	AccountProfileEmailDto, AccountProfileResult, AccountRecoveryAction,
	AccountRecoveryNudgeResult, AccountRecoveryPreparation, AccountRecoveryResult,
	AccountResetCardOperationResult, AccountsResult, AgentActionDto, AgentActivityDetailCursor,
	AgentActivityDetailResult, AgentAppExposureResult, AgentAppUiCall, AgentAppUiCallReview,
	AgentAppUiReceiptRequest, AgentAppUiReceiptResult, AgentAppUiRequest, AgentAppUiResult,
	AgentArchiveResult, AgentAutomationHistoryResult, AgentAutomationSchedule,
	AgentCapabilitiesResult, AgentContextSettingsResult, AgentDeliveriesResult, AgentDeliveryQuery,
	AgentExchangesResult, AgentExecutionOverrides, AgentGuardianDetailResult,
	AgentGuardianReviewsResult, AgentHistoryResult, AgentHookSettingsState,
	AgentInputReceiptsResult, AgentInstallState, AgentIntegrationsResult, AgentLiveReviewerState,
	AgentMediaRequest, AgentMediaResult, AgentModelSelectionState, AgentModelSettingsResult,
	AgentNativeGoalResult, AgentOutputResult, AgentPendingAppUiCall, AgentPermissionState,
	AgentReadStateResult, AgentRequestResult, AgentResourcesResult, AgentSampleStatus,
	AgentScheduledFollowupResult, AgentSearchSettingsResult, AgentSkillsResult, AgentSkillsTarget,
	AgentSnapshotResult, AgentSteerIdentity, AgentSteerReceiptResult, AgentTimelineResult,
	AgentTranscriptRequest, AgentTranscriptResult, AgentUsageEstimateResult, AgentVoiceRequest,
	AgentVoiceSettingsResult, AgentVoiceStatus, CURRENT_VERSION, ClientCommandId, ClientHello,
	ClientMessage, CodexAuthProjectionResult, CommandEnvelope, CommandError, CommandOutcome,
	CommandPayload, CommandResultEnvelope, CorrelationId, DeferredCodexAccountSwitchDto,
	DictationRequest, DictationStatus, DoctorReport, EntityId, EntityRevision, IdempotencyKey,
	InitialModelCatalogRequest, InitialModelCatalogResult, MAX_AGENT_APP_UI_BYTES,
	MAX_AGENT_APP_UI_RECEIPT_BYTES, MAX_AGENT_MEDIA_BYTES, MAX_AUTOMATION_HISTORY_RUNS,
	MAX_SCHEDULED_FOLLOWUP_OCCURRENCES, MAX_TRANSCRIPT_BYTES, McpLoginRequest, McpLoginStatus,
	NativeAgentsResult, PrivateReviewDetailsResult, PromptDraft, PromptEditStatus,
	PromptForkResult, PromptInputSendIdentity, PromptInputSendStatus, PromptInputUpload,
	PromptInputUploadStatus, ProtocolVersion, QueryEnvelope, QueryId, QueryPayload,
	QueryResultPayload, ReceiptDisposition, Refusal, RefusalEnvelope, ResetCardDescriptorDto,
	ResetCardInventoryResult, ResetCardOperationResult, ResultPayload, RetainedSessionConfig,
	RetainedSessionFailure, ServerId, ServerMessage, Sha256Digest, TRANSCRIPT_CHUNK_BYTES,
	TaskRecapStatus, WireText, WorkDetailResult,
	local_transport::{LocalTransportAuthority, LocalTransportRefusal, LocalTransportStream},
	work::WorkPortfolio,
};
use decodex_core::{
	BlobHash, ConfigError, DecodexClientConfig, DecodexPaths, DecodexRoot,
	MAX_NATIVE_MESSAGE_BYTES, PathError, ServerIdentity, ServerProfile,
};

type OneShotSocket = WebSocketStream<LocalTransportStream>;

const CLIENT_TIMEOUT: Duration = Duration::from_secs(5);
// Account-scoped catalogs may start a short-lived native process on a cold workspace.
const NATIVE_CATALOG_TIMEOUT: Duration = Duration::from_secs(40);
// Native file-detail reads have an eight-second budget.
const REQUEST_CLIENT_TIMEOUT: Duration = Duration::from_secs(10);
// Doctor revalidates the complete local database and runtime-authority contract.
// Keep its bounded read budget separate from ordinary cached UI queries.
const DOCTOR_CLIENT_TIMEOUT: Duration = Duration::from_secs(15);
const RESET_CARD_CLIENT_TIMEOUT: Duration = Duration::from_secs(35);
const ONE_SHOT_CLOSE_TIMEOUT: Duration = Duration::from_secs(1);
const MAX_CLIENT_MESSAGE_BYTES: usize = 256 * 1_024;
const MAX_INTERLEAVED_MESSAGES: usize = 64;
// This URI is WebSocket handshake metadata only. The client passes an already
// admitted Unix stream, so this value cannot resolve or dial a TCP endpoint.
const LOCAL_WEBSOCKET_URI: &str = "ws://localhost/v1/ws";

/// Whether one selected client profile targets the same host or a different host.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ProfileKind {
	/// Same-UID service on the client host.
	Local,
	/// Explicit different-host service with a mandatory identity pin.
	Remote,
}

/// Validated client-only projection of one selected server profile.
///
/// This type cannot carry a repository, database, credential, or other
/// server-host-only value.
#[derive(Clone, Eq, PartialEq)]
pub struct ClientProfile {
	profile_name: String,
	kind: ProfileKind,
	local_transport: Option<LocalTransportAuthority>,
	expected_server_id: ServerId,
}
impl ClientProfile {
	pub(crate) fn from_local_authority(
		local_transport: LocalTransportAuthority,
		expected_server_id: ServerId,
	) -> Self {
		Self {
			profile_name: "retained-account-observation".into(),
			kind: ProfileKind::Local,
			local_transport: Some(local_transport),
			expected_server_id,
		}
	}

	/// Load the active or explicitly named profile from the platform default root.
	pub fn load_default(selected: Option<&str>) -> Result<Self, ClientFailure> {
		let root = DecodexRoot::platform_default().map_err(map_root_error)?;

		Self::load(root.as_path(), selected)
	}

	/// Load the active or explicitly named profile from one typed Decodex root.
	pub fn load(root: &std::path::Path, selected: Option<&str>) -> Result<Self, ClientFailure> {
		let paths = DecodexRoot::new(root).map_err(map_root_error)?.paths();
		let config = DecodexClientConfig::load(&paths).map_err(map_config_error)?;
		Self::from_config(paths, &config, selected)
	}

	/// Load the bundled desktop profile or provision a new local installation.
	#[cfg(target_os = "macos")]
	pub fn load_bundled_default() -> Result<Self, ClientFailure> {
		let root = DecodexRoot::platform_default().map_err(map_root_error)?;
		let paths = root.paths();
		let config =
			DecodexClientConfig::load_or_initialize_local(&paths).map_err(map_config_error)?;
		Self::from_config(paths, &config, None)
	}

	fn from_config(
		paths: DecodexPaths,
		config: &DecodexClientConfig,
		selected: Option<&str>,
	) -> Result<Self, ClientFailure> {
		let (profile_name, profile) =
			config.selected_profile(selected).map_err(map_config_error)?;
		let profile_name = profile_name.as_str().to_owned();

		match profile {
			ServerProfile::Local(profile) => {
				let local_transport = LocalTransportAuthority::new(
					paths.clone(),
					profile.policy(),
					profile.service_owner_uid(),
				)
				.map_err(map_local_transport_failure)?;
				let expected = match profile.expected_server_identity() {
					Some(identity) => identity.clone(),
					None => ServerIdentity::load(&paths).map_err(map_identity_error)?,
				};

				Ok(Self {
					profile_name,
					kind: ProfileKind::Local,
					local_transport: Some(local_transport),
					expected_server_id: server_id(&expected)?,
				})
			},
			ServerProfile::Remote(profile) => Ok(Self {
				profile_name,
				kind: ProfileKind::Remote,
				local_transport: None,
				expected_server_id: server_id(profile.expected_server_identity())?,
			}),
		}
	}

	/// Local or remote profile classification.
	pub const fn kind(&self) -> ProfileKind {
		self.kind
	}

	/// Selected validated profile name.
	pub fn name(&self) -> &str {
		&self.profile_name
	}

	/// Stable server identity expected by this client profile.
	pub const fn expected_server_id(&self) -> &ServerId {
		&self.expected_server_id
	}

	/// Opaque stable namespace for local unsent drafts, bound to this exact profile.
	/// Includes native endpoint authority without exposing its path or owner identity.
	pub fn draft_scope_key(&self) -> String {
		let kind = match self.kind {
			ProfileKind::Local => "local",
			ProfileKind::Remote => "remote",
		};
		let authority = self
			.local_transport
			.as_ref()
			.map(LocalTransportAuthority::draft_scope_key)
			.unwrap_or_default();
		let server = self.expected_server_id.as_str();
		let identity = format!(
			"desktop-draft-v1:{kind}:{}:{}:{}:{server}:{authority}",
			self.profile_name.len(),
			self.profile_name,
			server.len()
		);

		BlobHash::digest(identity.as_bytes()).to_hex()
	}

	/// Apply a stricter caller-retained server-identity pin.
	pub fn with_expected_server_id(mut self, expected_server_id: ServerId) -> Self {
		self.expected_server_id = expected_server_id;

		self
	}

	/// Project this selected typed profile into the retained-session boundary.
	///
	/// Remote profiles remain fail-closed while retained sessions are same-UID local only.
	pub fn retained_session_config(&self) -> Result<RetainedSessionConfig, RetainedSessionFailure> {
		let local_transport =
			self.local_transport.clone().ok_or(RetainedSessionFailure::RemoteTransportDisabled)?;

		Ok(RetainedSessionConfig::new(local_transport, self.expected_server_id.clone()))
	}

	#[cfg(test)]
	fn fixture(local_transport: LocalTransportAuthority, expected_server_id: ServerId) -> Self {
		Self {
			profile_name: "fixture".into(),
			kind: ProfileKind::Local,
			local_transport: Some(local_transport),
			expected_server_id,
		}
	}
}

impl Debug for ClientProfile {
	fn fmt(&self, formatter: &mut Formatter<'_>) -> std::fmt::Result {
		formatter
			.debug_struct("ClientProfile")
			.field("profile_selected", &true)
			.field("kind", &self.kind)
			.field("endpoint", &"<redacted>")
			.field("identity_pinned", &true)
			.finish()
	}
}

/// Verified acceptance of one Agent command. Acceptance does not mean work completion.
#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(tag = "outcome", content = "data", rename_all = "snake_case")]
pub enum AgentCommandResponse {
	/// The service accepted the exact work identity.
	Accepted {
		/// Exact durable work identity accepted by the service.
		work_id: EntityId,
	},
	/// The service rejected the command without acceptance.
	Rejected {
		/// Typed reason for definite rejection.
		error: CommandError,
	},
	/// A send was attempted; the client cannot prove whether the service accepted it.
	PotentiallyDispatched {
		/// Evidence gap; does not authorize replay.
		failure: ClientFailure,
	},
}

/// Agent client over the existing same-UID, server-pinned transport.
pub struct AgentClient {
	transport: ResetCardClient,
}
impl AgentClient {
	/// Reconcile an exact send by reading its queue receipt. Never submit or retry it.
	pub async fn prompt_input_send_status(
		&self,
		identity: PromptInputSendIdentity,
	) -> Result<PromptInputSendStatus, ClientFailure> {
		self.transport.require_local_profile()?;

		if identity.send.input_id <= 0
			|| identity.edit_receipt_id <= 0
			|| identity.thread_id.as_str().is_empty()
		{
			return Err(ClientFailure::ProtocolMalformed);
		}

		let completed = time::timeout(
			CLIENT_TIMEOUT,
			self.transport.query_inner(
				"agent-prompt-send",
				QueryPayload::GetAgentPromptInputSend { identity: identity.clone() },
			),
		)
		.await
		.map_err(|_| ClientFailure::ProtocolTimeout)??;

		close_one_shot_socket(completed.socket).await;

		match completed.value {
			QueryResultPayload::AgentPromptInputSend(status)
				if status.identity == identity
					&& status.accepted_event_id.is_none_or(|id| id > 0) =>
				Ok(status),
			_ => Err(ClientFailure::ProtocolMalformed),
		}
	}

	/// Resolve relative local media against the exact retained native process.
	/// Preserve all other parts and fields; this method never submits input.
	pub async fn resolve_prompt_media(
		&self,
		work: EntityId,
		thread: WireText,
		input: &PromptDraft,
	) -> Result<PromptDraft, ClientFailure> {
		self.transport.require_local_profile()?;

		let relative: Vec<_> = input
			.parts()
			.iter()
			.enumerate()
			.filter_map(|(index, part)| {
				matches!(part["type"].as_str(), Some("localImage" | "localAudio"))
					.then_some(part["path"].as_str())
					.flatten()
					.filter(|path| std::path::Path::new(path).is_relative())
					.map(|path| (index, path))
			})
			.collect();

		if relative.is_empty() {
			return Ok(input.clone());
		}

		let completed = time::timeout(
			CLIENT_TIMEOUT,
			self.transport.query_inner(
				"agent-prompt-directory",
				QueryPayload::GetAgentPromptInputDirectory {
					work_id: work.clone(),
					thread_id: thread.clone(),
				},
			),
		)
		.await
		.map_err(|_| ClientFailure::ProtocolTimeout)??;

		close_one_shot_socket(completed.socket).await;

		let QueryResultPayload::AgentPromptInputDirectory {
			work_id,
			thread_id,
			directory: Some(directory),
		} = completed.value
		else {
			return Err(ClientFailure::ProtocolViolation);
		};

		if work_id != work
			|| thread_id != thread
			|| !std::path::Path::new(directory.as_str()).is_absolute()
		{
			return Err(ClientFailure::ProtocolMalformed);
		}

		let mut resolved = input.clone();

		for (index, path) in relative {
			let mut part = input.parts()[index].clone();

			part["path"] = serde_json::json!(
				std::path::Path::new(directory.as_str())
					.join(path)
					.to_str()
					.ok_or(ClientFailure::ProtocolMalformed)?
			);

			resolved.replace_part(index, part).map_err(|_| ClientFailure::ProtocolMalformed)?;
		}

		Ok(resolved)
	}

	/// Check edited input against fresh thread settings without changing native history.
	pub async fn preflight_prompt_input(
		&self,
		work: EntityId,
		thread: WireText,
		input: &PromptDraft,
		execution: &AgentExecutionOverrides,
	) -> Result<(), ClientFailure> {
		self.transport.require_local_profile()?;
		input.validate_native_input().map_err(|_| ClientFailure::ProtocolViolation)?;

		let AgentModelSettingsResult::Available {
			work_id, thread_id, model, reasoning_effort, ..
		} = self.model_settings(work.clone()).await?
		else {
			return Err(ClientFailure::ProtocolViolation);
		};

		if work_id != work || thread_id.as_str() != thread.as_str() {
			return Err(ClientFailure::ProtocolMalformed);
		}

		let mut params = serde_json::json!({"threadId":thread,"input":input,"turnTrigger":"user"});

		execution.apply_to_native_turn(&mut params);

		if params.get("model").is_none() {
			let Some(model) = model else {
				return Err(ClientFailure::ProtocolViolation);
			};

			params["model"] = serde_json::json!(model.as_str());
		}
		if params.get("effort").is_none()
			&& let Some(effort) = reasoning_effort
		{
			params["effort"] = serde_json::json!(effort.as_str());
		}

		// Match the native transport envelope, including its longest positive request ID.
		let envelope = serde_json::json!({"id":i64::MAX,"method":"turn/start","params":params});

		if serde_json::to_vec(&envelope).map_err(|_| ClientFailure::ProtocolMalformed)?.len()
			> MAX_NATIVE_MESSAGE_BYTES
		{
			return Err(ClientFailure::ProtocolViolation);
		}

		Ok(())
	}

	/// Stage complete input with durable progress. This never submits a model turn.
	/// Reuse the same upload identity to resume after interruption.
	pub async fn stage_prompt_input(
		&self,
		upload: PromptInputUpload,
		input: &PromptDraft,
	) -> Result<i64, ClientFailure> {
		self.transport.require_local_profile()?;
		input.validate().map_err(|_| ClientFailure::ProtocolMalformed)?;

		let encoded = serde_json::to_string(input).map_err(|_| ClientFailure::ProtocolMalformed)?;

		if !upload.is_valid()
			|| encoded.len() as u64 != upload.total_bytes
			|| input.fingerprint().map_err(|_| ClientFailure::ProtocolMalformed)? != upload.sha256
		{
			return Err(ClientFailure::ProtocolMalformed);
		}

		time::timeout(Duration::from_secs(120), self.transfer_prompt_input(upload, encoded))
			.await
			.map_err(|_| ClientFailure::ProtocolTimeout)?
	}

	async fn transfer_prompt_input(
		&self,
		upload: PromptInputUpload,
		encoded: String,
	) -> Result<i64, ClientFailure> {
		let mut status = self.prompt_input_upload_status(upload.clone()).await?;

		// At most 129 UTF-8 chunks for an 8 MiB input, plus finalization/readback.
		for _ in 0..131 {
			let offset = match status {
				PromptInputUploadStatus::Ready { input_id, .. } => return Ok(input_id),
				PromptInputUploadStatus::Receiving { received_bytes, .. } =>
					received_bytes as usize,
				PromptInputUploadStatus::Unavailable { .. } =>
					return Err(ClientFailure::ProtocolViolation),
			};

			if !encoded.is_char_boundary(offset) {
				return Err(ClientFailure::ProtocolMalformed);
			}

			let complete = offset == encoded.len();
			let action = if complete {
				AgentActionDto::CompletePromptInputUpload { upload: upload.clone() }
			} else {
				let mut end = (offset + 65_536).min(encoded.len());

				while !encoded.is_char_boundary(end) {
					end -= 1;
				}

				AgentActionDto::UploadPromptInput {
					upload: upload.clone(),
					offset: offset as u64,
					fragment: encoded[offset..end].into(),
				}
			};
			// Hash the full action so chunk and finalization keys cannot collide or truncate.
			let bytes =
				serde_json::to_vec(&action).map_err(|_| ClientFailure::ProtocolMalformed)?;
			let key = IdempotencyKey::new(BlobHash::digest(&bytes).to_hex())
				.map_err(|_| ClientFailure::ProtocolMalformed)?;

			match self.execute(action, key).await? {
				AgentCommandResponse::Rejected { .. } =>
					return Err(ClientFailure::ProtocolViolation),
				AgentCommandResponse::Accepted { .. }
				| AgentCommandResponse::PotentiallyDispatched { .. } => {},
			}

			status = self.prompt_input_upload_status(upload.clone()).await?;

			if let PromptInputUploadStatus::Receiving { received_bytes, .. } = &status
				&& (complete || *received_bytes <= offset as u64)
			{
				// Do not spin or infer acceptance from an inconclusive command reply.
				return Err(ClientFailure::ApplicationAcceptanceUnknown);
			}
		}

		Err(ClientFailure::ProtocolMalformed)
	}

	/// Read complete canonical edit input through bounded pages. Never confirms or retries an edit.
	pub async fn prompt_edit(
		&self,
		work_id: EntityId,
		thread_id: WireText,
	) -> Result<(PromptEditStatus, Option<Vec<Value>>), ClientFailure> {
		self.transport.require_local_profile()?;

		time::timeout(Duration::from_secs(60), self.read_prompt_edit(work_id, thread_id))
			.await
			.map_err(|_| ClientFailure::ProtocolTimeout)?
	}

	async fn read_prompt_edit(
		&self,
		work: EntityId,
		thread: WireText,
	) -> Result<(PromptEditStatus, Option<Vec<Value>>), ClientFailure> {
		let first = self.prompt_edit_page(work.clone(), thread.clone(), None, 0).await?;
		let Some(expected) = first.evidence.clone() else {
			return Ok((first, None));
		};
		let mut page = first.clone();
		let mut content = String::new();

		for _ in 0..129 {
			let evidence = page.evidence.as_ref().ok_or(ClientFailure::ProtocolMalformed)?;

			if page.phase != first.phase
				|| evidence.review_token != expected.review_token
				|| evidence.receipt_id != expected.receipt_id
				|| evidence.before_turn_id != expected.before_turn_id
				|| evidence.item_id != expected.item_id
				|| evidence.removed_turns != expected.removed_turns
				|| evidence.content_bytes != expected.content_bytes
				|| evidence.offset != content.len() as u64
			{
				return Err(ClientFailure::ProtocolMalformed);
			}

			content.push_str(&evidence.fragment);

			if content.len() as u64 == expected.content_bytes {
				let values: Vec<Value> =
					serde_json::from_str(&content).map_err(|_| ClientFailure::ProtocolMalformed)?;

				if values.is_empty() || values.iter().any(|v| !v.is_object()) {
					return Err(ClientFailure::ProtocolMalformed);
				}

				return Ok((first, Some(values)));
			}

			page = self
				.prompt_edit_page(
					work.clone(),
					thread.clone(),
					Some(expected.review_token.clone()),
					content.len() as u64,
				)
				.await?;
		}

		Err(ClientFailure::ProtocolMalformed)
	}

	/// Read durable staging progress without finalizing or submitting input.
	pub async fn prompt_input_upload_status(
		&self,
		upload: PromptInputUpload,
	) -> Result<PromptInputUploadStatus, ClientFailure> {
		self.transport.require_local_profile()?;

		if !upload.is_valid() {
			return Err(ClientFailure::ProtocolMalformed);
		}

		let completed = time::timeout(
			CLIENT_TIMEOUT,
			self.transport.query_inner(
				"agent-prompt-upload",
				QueryPayload::GetAgentPromptInputUpload { upload: upload.clone() },
			),
		)
		.await
		.map_err(|_| ClientFailure::ProtocolTimeout)??;

		close_one_shot_socket(completed.socket).await;

		match completed.value {
			QueryResultPayload::AgentPromptInputUpload(status)
				if status.upload() == &upload && status.is_valid() =>
				Ok(status),
			_ => Err(ClientFailure::ProtocolMalformed),
		}
	}

	async fn prompt_edit_page(
		&self,
		work: EntityId,
		thread: WireText,
		review: Option<WireText>,
		offset: u64,
	) -> Result<PromptEditStatus, ClientFailure> {
		let completed = self
			.transport
			.query_inner(
				"agent-prompt-edit",
				QueryPayload::GetAgentPromptEdit {
					work_id: work.clone(),
					thread_id: thread.clone(),
					review_token: review,
					offset,
				},
			)
			.await?;

		close_one_shot_socket(completed.socket).await;

		match completed.value {
			QueryResultPayload::AgentPromptEdit(status)
				if status.work_id == work && status.thread_id == thread && status.is_valid() =>
				Ok(status),
			_ => Err(ClientFailure::ProtocolMalformed),
		}
	}

	/// Read an exact branch receipt without replaying native creation.
	pub async fn prompt_fork(
		&self,
		work: EntityId,
		review: WireText,
	) -> Result<PromptForkResult, ClientFailure> {
		self.transport.require_local_profile()?;

		let completed = time::timeout(
			CLIENT_TIMEOUT,
			self.transport.query_inner(
				"agent-prompt-fork",
				QueryPayload::GetAgentPromptFork {
					work_id: work.clone(),
					review_token: review.clone(),
				},
			),
		)
		.await
		.map_err(|_| ClientFailure::ProtocolTimeout)??;

		close_one_shot_socket(completed.socket).await;

		match completed.value {
			QueryResultPayload::AgentPromptFork(result) => {
				if let PromptForkResult::Available(Some(status)) = &result
					&& (status.work_id != work || status.review_token != review)
				{
					return Err(ClientFailure::ProtocolMalformed);
				}

				Ok(result)
			},
			_ => Err(ClientFailure::ProtocolMalformed),
		}
	}

	/// Read retained attached branches without creating a native request.
	pub async fn attached_branches(
		&self,
		work: EntityId,
	) -> Result<crate::AttachedBranchesResult, ClientFailure> {
		self.transport.require_local_profile()?;

		let completed = time::timeout(
			CLIENT_TIMEOUT,
			self.transport.query_inner(
				"attached-branches",
				QueryPayload::GetAttachedBranches { work_id: work.clone() },
			),
		)
		.await
		.map_err(|_| ClientFailure::ProtocolTimeout)??;

		close_one_shot_socket(completed.socket).await;

		match completed.value {
			QueryResultPayload::AttachedBranches(result) => {
				if let crate::AttachedBranchesResult::Available { branches, .. } = &result
					&& (branches.len() > 100
						|| branches.iter().any(|b| b.work_id != work || !b.boundary.is_side_chat()))
				{
					return Err(ClientFailure::ProtocolMalformed);
				}

				Ok(result)
			},
			_ => Err(ClientFailure::ProtocolMalformed),
		}
	}

	/// Read the latest explicit sample; polling never starts inference.
	pub async fn sample(&self, work_id: EntityId) -> Result<AgentSampleStatus, ClientFailure> {
		self.transport.require_local_profile()?;

		let completed = time::timeout(
			CLIENT_TIMEOUT,
			self.transport.query_inner(
				"agent-sample",
				QueryPayload::GetAgentSample { work_id: work_id.clone() },
			),
		)
		.await
		.map_err(|_| ClientFailure::ProtocolTimeout)??;

		close_one_shot_socket(completed.socket).await;

		match completed.value {
			QueryResultPayload::AgentSample(status)
				if status.work_id == work_id && status.is_valid() =>
				Ok(status),
			_ => Err(ClientFailure::ProtocolMalformed),
		}
	}

	/// Read the existing recap; this method never starts a model request.
	pub async fn recap(&self, work_id: EntityId) -> Result<TaskRecapStatus, ClientFailure> {
		self.transport.require_local_profile()?;

		let completed = time::timeout(
			CLIENT_TIMEOUT,
			self.transport.query_inner(
				"agent-recap",
				QueryPayload::GetAgentRecap { work_id: work_id.clone() },
			),
		)
		.await
		.map_err(|_| ClientFailure::ProtocolTimeout)??;

		close_one_shot_socket(completed.socket).await;

		match completed.value {
			QueryResultPayload::AgentRecap(status)
				if status.work_id == work_id && status.is_valid() =>
				Ok(status),
			_ => Err(ClientFailure::ProtocolMalformed),
		}
	}

	/// Read the connected account's voice catalog and selection.
	pub async fn voice_settings(
		&self,
		work_id: EntityId,
	) -> Result<AgentVoiceSettingsResult, ClientFailure> {
		self.transport.require_local_profile()?;

		let transport = ResetCardClient {
			profile: self.transport.profile.clone(),
			timeout: Duration::from_secs(35),
		};
		let completed = time::timeout(
			Duration::from_secs(35),
			transport.query_inner(
				"agent-voice-settings",
				QueryPayload::GetAgentVoiceSettings { work_id: work_id.clone() },
			),
		)
		.await
		.map_err(|_| ClientFailure::ProtocolTimeout)??;

		close_one_shot_socket(completed.socket).await;

		match completed.value {
			QueryResultPayload::AgentVoiceSettings(result) => {
				if let AgentVoiceSettingsResult::Available { work_id: actual, .. } = &result
					&& actual != &work_id
				{
					return Err(ClientFailure::ProtocolMalformed);
				}

				Ok(result)
			},
			_ => Err(ClientFailure::ProtocolMalformed),
		}
	}

	/// Read enabled skills from the requested native source without starting work.
	pub async fn skills(
		&self,
		target: AgentSkillsTarget,
		filter: WireText,
	) -> Result<AgentSkillsResult, ClientFailure> {
		self.transport.require_local_profile()?;

		let transport = ResetCardClient {
			profile: self.transport.profile.clone(),
			timeout: Duration::from_secs(40),
		};
		let completed = time::timeout(
			Duration::from_secs(40),
			transport.query_inner(
				"agent-skills",
				QueryPayload::GetAgentSkills { target: target.clone(), filter },
			),
		)
		.await
		.map_err(|_| ClientFailure::ProtocolTimeout)??;

		close_one_shot_socket(completed.socket).await;

		match completed.value {
			QueryResultPayload::AgentSkills(result) => {
				if let AgentSkillsResult::Available { target: actual, .. } = &result
					&& actual != &target
				{
					return Err(ClientFailure::ProtocolMalformed);
				}

				Ok(result)
			},
			_ => Err(ClientFailure::ProtocolMalformed),
		}
	}

	/// Read the current task's search defaults and permitted modes.
	pub async fn search_settings(
		&self,
		work_id: EntityId,
	) -> Result<AgentSearchSettingsResult, ClientFailure> {
		self.transport.require_local_profile()?;

		let transport = ResetCardClient {
			profile: self.transport.profile.clone(),
			timeout: Duration::from_secs(35),
		};
		let completed = time::timeout(
			Duration::from_secs(35),
			transport.query_inner(
				"agent-search-settings",
				QueryPayload::GetAgentSearchSettings { work_id: work_id.clone() },
			),
		)
		.await
		.map_err(|_| ClientFailure::ProtocolTimeout)??;

		close_one_shot_socket(completed.socket).await;

		match completed.value {
			QueryResultPayload::AgentSearchSettings(result) => {
				if let AgentSearchSettingsResult::Available { work_id: actual, .. } = &result
					&& actual != &work_id
				{
					return Err(ClientFailure::ProtocolMalformed);
				}

				Ok(result)
			},
			_ => Err(ClientFailure::ProtocolMalformed),
		}
	}

	/// Read the current task's context defaults for new conversations.
	pub async fn context_settings(
		&self,
		work_id: EntityId,
	) -> Result<AgentContextSettingsResult, ClientFailure> {
		self.transport.require_local_profile()?;

		let transport = ResetCardClient {
			profile: self.transport.profile.clone(),
			timeout: Duration::from_secs(35),
		};
		let completed = time::timeout(
			Duration::from_secs(35),
			transport.query_inner(
				"agent-context-settings",
				QueryPayload::GetAgentContextSettings { work_id: work_id.clone() },
			),
		)
		.await
		.map_err(|_| ClientFailure::ProtocolTimeout)??;

		close_one_shot_socket(completed.socket).await;

		match completed.value {
			QueryResultPayload::AgentContextSettings(result) => {
				if let AgentContextSettingsResult::Available { work_id: actual, .. } = &result
					&& actual != &work_id
				{
					return Err(ClientFailure::ProtocolMalformed);
				}

				Ok(result)
			},
			_ => Err(ClientFailure::ProtocolMalformed),
		}
	}

	/// Read connector exposure from the current task source.
	pub async fn app_tool_exposure(
		&self,
		work_id: EntityId,
		connector_id: WireText,
	) -> Result<AgentAppExposureResult, ClientFailure> {
		self.transport.require_local_profile()?;

		let transport = ResetCardClient {
			profile: self.transport.profile.clone(),
			timeout: Duration::from_secs(45),
		};
		let completed = time::timeout(
			transport.timeout,
			transport.query_inner(
				"agent-app-exposure",
				QueryPayload::GetAgentAppExposure {
					work_id: work_id.clone(),
					connector_id: connector_id.clone(),
				},
			),
		)
		.await
		.map_err(|_| ClientFailure::ProtocolTimeout)??;

		close_one_shot_socket(completed.socket).await;

		match completed.value {
			QueryResultPayload::AgentAppExposure(result) => {
				if matches!(&result,AgentAppExposureResult::Available {work_id: actual,connector_id: connector,..} if actual != &work_id || connector != &connector_id)
				{
					return Err(ClientFailure::ProtocolMalformed);
				}

				Ok(result)
			},
			_ => Err(ClientFailure::ProtocolMalformed),
		}
	}

	/// Read a native read receipt for the exact task and native thread.
	pub async fn read_state(
		&self,
		work_id: EntityId,
		thread_id: EntityId,
	) -> Result<AgentReadStateResult, ClientFailure> {
		self.transport.require_local_profile()?;

		let expected = (work_id.clone(), thread_id.clone());
		let transport = ResetCardClient {
			profile: self.transport.profile.clone(),
			timeout: Duration::from_secs(45),
		};
		let completed = time::timeout(
			transport.timeout,
			transport.query_inner(
				"agent-read-state",
				QueryPayload::GetAgentReadState { work_id, thread_id },
			),
		)
		.await
		.map_err(|_| ClientFailure::ProtocolTimeout)??;

		close_one_shot_socket(completed.socket).await;

		match completed.value {
			QueryResultPayload::AgentReadState(result) => {
				if matches!(&result,AgentReadStateResult::Available{work_id,thread_id,..} if (work_id,thread_id)!=(&expected.0,&expected.1))
				{
					return Err(ClientFailure::ProtocolMalformed);
				}

				Ok(result)
			},
			_ => Err(ClientFailure::ProtocolMalformed),
		}
	}

	/// Read a native goal for the exact task and native thread.
	pub async fn native_goal(
		&self,
		work_id: EntityId,
		thread_id: EntityId,
	) -> Result<AgentNativeGoalResult, ClientFailure> {
		self.transport.require_local_profile()?;

		let expected = (work_id.clone(), thread_id.clone());
		let transport = ResetCardClient {
			profile: self.transport.profile.clone(),
			timeout: Duration::from_secs(45),
		};
		let completed = time::timeout(
			transport.timeout,
			transport.query_inner(
				"agent-native-goal",
				QueryPayload::GetAgentNativeGoal { work_id, thread_id },
			),
		)
		.await
		.map_err(|_| ClientFailure::ProtocolTimeout)??;

		close_one_shot_socket(completed.socket).await;

		match completed.value {
			QueryResultPayload::AgentNativeGoal(result) => {
				if matches!(&result,AgentNativeGoalResult::Available{work_id,thread_id,goal,..} if (work_id,thread_id)!=(&expected.0,&expected.1) || goal.as_ref().is_some_and(|g|g.thread_id!=expected.1.as_str()))
				{
					return Err(ClientFailure::ProtocolMalformed);
				}

				Ok(result)
			},
			_ => Err(ClientFailure::ProtocolMalformed),
		}
	}

	/// Inspect one live task and its last local settings publication.
	pub async fn live_settings(
		&self,
		work_id: EntityId,
		include_models: bool,
	) -> Result<AgentLiveReviewerState, ClientFailure> {
		self.transport.require_local_profile()?;

		let transport = ResetCardClient {
			profile: self.transport.profile.clone(),
			timeout: Duration::from_secs(45),
		};
		let completed = time::timeout(
			Duration::from_secs(45),
			transport.query_inner(
				"agent-live-reviewer",
				QueryPayload::GetAgentLiveReviewer { work_id, include_models },
			),
		)
		.await
		.map_err(|_| ClientFailure::ProtocolTimeout)??;

		close_one_shot_socket(completed.socket).await;

		match completed.value {
			QueryResultPayload::AgentLiveReviewer(result) => Ok(result),
			_ => Err(ClientFailure::ProtocolMalformed),
		}
	}

	/// Inspect shared hook settings and the last durable edit.
	pub async fn hook_settings(
		&self,
		work_id: EntityId,
	) -> Result<AgentHookSettingsState, ClientFailure> {
		self.transport.require_local_profile()?;

		let transport = ResetCardClient {
			profile: self.transport.profile.clone(),
			timeout: Duration::from_secs(45),
		};
		let completed = time::timeout(
			Duration::from_secs(45),
			transport
				.query_inner("agent-hook-settings", QueryPayload::GetAgentHookSettings { work_id }),
		)
		.await
		.map_err(|_| ClientFailure::ProtocolTimeout)??;

		close_one_shot_socket(completed.socket).await;

		match completed.value {
			QueryResultPayload::AgentHookSettings(result) => Ok(result),
			_ => Err(ClientFailure::ProtocolMalformed),
		}
	}

	/// Inspect native model settings and advertised choices.
	pub async fn model_selection(
		&self,
		work_id: EntityId,
	) -> Result<AgentModelSelectionState, ClientFailure> {
		self.transport.require_local_profile()?;

		let transport = ResetCardClient {
			profile: self.transport.profile.clone(),
			timeout: Duration::from_secs(45),
		};
		let completed = time::timeout(
			Duration::from_secs(45),
			transport.query_inner(
				"agent-model-selection",
				QueryPayload::GetAgentModelSelection { work_id },
			),
		)
		.await
		.map_err(|_| ClientFailure::ProtocolTimeout)??;

		close_one_shot_socket(completed.socket).await;

		match completed.value {
			QueryResultPayload::AgentModelSelection(result) => Ok(result),
			_ => Err(ClientFailure::ProtocolMalformed),
		}
	}

	/// Inspect native permission facts and profiles.
	pub async fn permission_profiles(
		&self,
		work_id: EntityId,
	) -> Result<AgentPermissionState, ClientFailure> {
		self.transport.require_local_profile()?;

		let transport = ResetCardClient {
			profile: self.transport.profile.clone(),
			timeout: Duration::from_secs(45),
		};
		let completed = time::timeout(
			Duration::from_secs(45),
			transport.query_inner(
				"agent-permission-profiles",
				QueryPayload::GetAgentPermissionProfiles { work_id },
			),
		)
		.await
		.map_err(|_| ClientFailure::ProtocolTimeout)??;

		close_one_shot_socket(completed.socket).await;

		match completed.value {
			QueryResultPayload::AgentPermissionProfiles(result) => Ok(result),
			_ => Err(ClientFailure::ProtocolMalformed),
		}
	}

	/// Observe coalesced native output over one retained local connection.
	/// Dropping the receiver cancels the observation; it never starts or resumes work.
	pub async fn observe_output(
		&self,
		work_id: EntityId,
		updates: Sender<Option<AgentOutputResult>>,
	) -> Result<(), ClientFailure> {
		self.transport.require_local_profile()?;

		let transport = ResetCardClient {
			profile: self.transport.profile.clone(),
			timeout: Duration::from_secs(25),
		};

		tokio::select! {
			_ = updates.closed() => Ok(()),
			result = async {
				let mut socket = transport.connect().await?;
				let query_id = QueryId::new("agent-output-stream").expect("fixed query id");
				let mut after_revision = None;

				loop {
					transport.send(&mut socket, ClientMessage::Query(QueryEnvelope {
						version: CURRENT_VERSION, query_id: query_id.clone(),
						payload: QueryPayload::WaitForAgentOutput { work_id: work_id.clone(), after_revision },
					})).await?;

					let mut received = false;

					for _ in 0..MAX_INTERLEAVED_MESSAGES {
						match transport.receive(&mut socket).await? {
							ServerMessage::QueryResult(result) => {
								transport.verify_version_and_server(result.version, &result.server_id)?;

								if result.query_id != query_id { return Err(ClientFailure::ProtocolMalformed); }

								let QueryResultPayload::AgentOutput(value) = result.payload else { return Err(ClientFailure::ProtocolMalformed); };

								match &value {
									AgentOutputResult::Available { revision, work_id: owner, .. } if owner == &work_id => after_revision = Some(*revision),
									_ => return Err(ClientFailure::ProtocolMalformed),
								}

								updates.send_if_modified(|saved| { if saved.as_ref() == Some(&value) { false } else { *saved = Some(value); true } });
								received = true; break;
							},
							ServerMessage::Event(event) => transport.verify_version_and_server(event.version, &event.server_id)?,
							ServerMessage::Refusal(refusal) => return Err(transport.refusal_failure(refusal)),
							_ => return Err(ClientFailure::ProtocolMalformed),
						}
					}

					if !received { return Err(ClientFailure::ProtocolBackpressure); }
				}
			} => result,
		}
	}

	/// Read positive acceptance evidence for one exact steering submission.
	pub async fn steer_receipt(
		&self,
		identity: AgentSteerIdentity,
	) -> Result<AgentSteerReceiptResult, ClientFailure> {
		self.transport.require_local_profile()?;

		let completed = time::timeout(
			CLIENT_TIMEOUT,
			self.transport.query_inner(
				"agent-steer-receipt",
				QueryPayload::GetAgentSteerReceipt { identity: identity.clone() },
			),
		)
		.await
		.map_err(|_| ClientFailure::ProtocolTimeout)??;

		close_one_shot_socket(completed.socket).await;

		let QueryResultPayload::AgentSteerReceipt(result) = completed.value else {
			return Err(ClientFailure::ProtocolMalformed);
		};

		if let AgentSteerReceiptResult::Confirmed { identity: actual } = &result
			&& actual != &identity
		{
			return Err(ClientFailure::ProtocolMalformed);
		}

		Ok(result)
	}

	/// Exchange one explicit voice operation. The caller must poll after a lost start response.
	pub async fn voice(
		&self,
		request: AgentVoiceRequest,
	) -> Result<AgentVoiceStatus, ClientFailure> {
		self.transport.require_local_profile()?;

		let session = request.session_id().clone();
		let completed = time::timeout(
			CLIENT_TIMEOUT,
			self.transport.query_inner("agent-voice", QueryPayload::ExchangeAgentVoice { request }),
		)
		.await
		.map_err(|_| ClientFailure::ProtocolTimeout)??;

		close_one_shot_socket(completed.socket).await;

		match completed.value {
			QueryResultPayload::AgentVoice(result) if result.session_id == session => Ok(result),
			_ => Err(ClientFailure::ProtocolMalformed),
		}
	}

	/// Stream dictation without submitting agent work.
	pub async fn dictation(
		&self,
		request: DictationRequest,
	) -> Result<DictationStatus, ClientFailure> {
		self.transport.require_local_profile()?;

		let session = request.session_id().clone();
		let completed = time::timeout(
			CLIENT_TIMEOUT,
			self.transport.query_inner("dictation", QueryPayload::ExchangeDictation { request }),
		)
		.await
		.map_err(|_| ClientFailure::ProtocolTimeout)??;

		close_one_shot_socket(completed.socket).await;

		match completed.value {
			QueryResultPayload::Dictation(result) if result.session_id == session => Ok(result),
			_ => Err(ClientFailure::ProtocolMalformed),
		}
	}

	/// Read the selected fields of one exact unresolved request.
	pub async fn request(&self, event_id: i64) -> Result<AgentRequestResult, ClientFailure> {
		self.transport.require_local_profile()?;

		let completed = time::timeout(
			REQUEST_CLIENT_TIMEOUT,
			self.transport.query_inner("agent-request", QueryPayload::GetAgentRequest { event_id }),
		)
		.await
		.map_err(|_| ClientFailure::ProtocolTimeout)??;

		close_one_shot_socket(completed.socket).await;

		match completed.value {
			QueryResultPayload::AgentRequest(result) => time::timeout(
				Duration::from_secs(60),
				request_pages::collect(self, event_id, result),
			)
			.await
			.map_err(|_| ClientFailure::ProtocolTimeout)?,
			_ => Err(ClientFailure::ProtocolMalformed),
		}
	}

	/// List directly interactive native conversations for the current account.
	/// A connected service returns `None` when its native catalog is unavailable.
	pub async fn native_threads(
		&self,
		cursor: Option<String>,
		search: Option<String>,
	) -> Result<Option<crate::NativeThreadPage>, ClientFailure> {
		self.transport.require_local_profile()?;
		let cursor =
			cursor.map(WireText::new).transpose().map_err(|_| ClientFailure::ProtocolMalformed)?;
		let search =
			search.map(WireText::new).transpose().map_err(|_| ClientFailure::ProtocolMalformed)?;
		self.native_catalog_page(QueryPayload::ListNativeThreads { cursor, search }).await
	}

	/// Read all pages before publishing the new sidebar membership.
	pub async fn pinned_threads(&self) -> Result<Vec<crate::NativeThreadCandidate>, ClientFailure> {
		self.transport.require_local_profile()?;
		let mut threads = Vec::new();
		let mut seen = std::collections::HashSet::new();
		let mut cursor = None;
		loop {
			let page = self
				.native_catalog_page(QueryPayload::ListPinnedThreads { cursor })
				.await?
				.ok_or(ClientFailure::ProtocolDisconnected)?;
			threads.extend(page.threads);
			let Some(next) = page.next_cursor else {
				return Ok(threads);
			};
			if !seen.insert(next.clone()) {
				return Err(ClientFailure::ProtocolMalformed);
			}
			cursor = Some(WireText::new(next).map_err(|_| ClientFailure::ProtocolMalformed)?);
		}
	}

	async fn native_catalog_page(
		&self,
		query: QueryPayload,
	) -> Result<Option<crate::NativeThreadPage>, ClientFailure> {
		let transport = ResetCardClient {
			profile: self.transport.profile.clone(),
			timeout: NATIVE_CATALOG_TIMEOUT,
		};
		let completed =
			time::timeout(transport.timeout, transport.query_inner("native-threads", query))
				.await
				.map_err(|_| ClientFailure::ProtocolTimeout)??;
		close_one_shot_socket(completed.socket).await;
		match completed.value {
			QueryResultPayload::NativeThreads(page) => Ok(page),
			_ => Err(ClientFailure::ProtocolMalformed),
		}
	}

	/// Read published posts for one registered native tree without loading its agents.
	pub async fn native_board(
		&self,
		work_id: EntityId,
		root: EntityId,
		after: i64,
	) -> Result<Option<crate::NativeBoardPage>, ClientFailure> {
		self.transport.require_local_profile()?;
		let response = time::timeout(
			CLIENT_TIMEOUT,
			self.transport.query_inner(
				"native-board",
				QueryPayload::GetNativeBoard { work_id, root: root.clone(), after },
			),
		)
		.await
		.map_err(|_| ClientFailure::ProtocolTimeout)??;
		close_one_shot_socket(response.socket).await;
		match response.value {
			QueryResultPayload::NativeBoard(page)
				if page.as_ref().is_none_or(|p| p.root == root.as_str() && p.after >= after) =>
				Ok(page),
			_ => Err(ClientFailure::ProtocolMalformed),
		}
	}

	/// Inspect native descendants without creating local execution records.
	pub async fn native_agents(
		&self,
		work_id: EntityId,
		thread_id: Option<WireText>,
		cursor: Option<WireText>,
	) -> Result<NativeAgentsResult, ClientFailure> {
		self.transport.require_local_profile()?;

		let completed = time::timeout(
			CLIENT_TIMEOUT,
			self.transport.query_inner(
				"native-agents",
				QueryPayload::GetNativeAgents { work_id, thread_id, cursor },
			),
		)
		.await
		.map_err(|_| ClientFailure::ProtocolTimeout)??;

		close_one_shot_socket(completed.socket).await;

		match completed.value {
			QueryResultPayload::NativeAgents(result) => Ok(result),
			_ => Err(ClientFailure::ProtocolMalformed),
		}
	}

	/// Read recent delivery milestones without starting or resuming any conversation.
	pub async fn deliveries(
		&self,
		query: AgentDeliveryQuery,
	) -> Result<AgentDeliveriesResult, ClientFailure> {
		self.transport.require_local_profile()?;

		let completed = time::timeout(
			CLIENT_TIMEOUT,
			self.transport
				.query_inner("agent-deliveries", QueryPayload::GetAgentDeliveries { query }),
		)
		.await
		.map_err(|_| ClientFailure::ProtocolTimeout)??;

		close_one_shot_socket(completed.socket).await;

		match completed.value {
			QueryResultPayload::AgentDeliveries(result) => Ok(result),
			_ => Err(ClientFailure::ProtocolMalformed),
		}
	}

	/// Read source-bound collaboration receipts. Reads never authorize a retry or assessment.
	pub async fn exchanges(
		&self,
		before: Option<i64>,
	) -> Result<AgentExchangesResult, ClientFailure> {
		self.transport.require_local_profile()?;

		let completed = time::timeout(
			CLIENT_TIMEOUT,
			self.transport
				.query_inner("agent-exchanges", QueryPayload::GetAgentExchanges { before }),
		)
		.await
		.map_err(|_| ClientFailure::ProtocolTimeout)??;

		close_one_shot_socket(completed.socket).await;

		match completed.value {
			QueryResultPayload::AgentExchanges(result) => Ok(result),
			_ => Err(ClientFailure::ProtocolMalformed),
		}
	}

	/// Read the latest bounded visible history for the selected work.
	pub async fn history(&self, work_id: EntityId) -> Result<AgentHistoryResult, ClientFailure> {
		self.history_page(work_id, None).await
	}

	/// Read an older immutable event page or the current live head.
	pub async fn history_page(
		&self,
		work_id: EntityId,
		before: Option<i64>,
	) -> Result<AgentHistoryResult, ClientFailure> {
		self.transport.require_local_profile()?;

		let completed = time::timeout(
			CLIENT_TIMEOUT,
			self.transport
				.query_inner("agent-history", QueryPayload::GetAgentHistory { work_id, before }),
		)
		.await
		.map_err(|_| ClientFailure::ProtocolTimeout)??;

		close_one_shot_socket(completed.socket).await;

		match completed.value {
			QueryResultPayload::AgentHistory(result) => Ok(result),
			_ => Err(ClientFailure::ProtocolMalformed),
		}
	}

	/// Construct a client for one declared service profile.
	pub const fn new(profile: ClientProfile) -> Self {
		Self { transport: ResetCardClient { profile, timeout: CLIENT_TIMEOUT } }
	}

	/// Read one exact tool item through the service-owned source connection.
	pub async fn activity_detail(
		&self,
		work_id: EntityId,
		turn_id: WireText,
		item_id: WireText,
		cursor: Option<AgentActivityDetailCursor>,
	) -> Result<AgentActivityDetailResult, ClientFailure> {
		self.transport.require_local_profile()?;

		let completed = time::timeout(
			CLIENT_TIMEOUT,
			self.transport.query_inner(
				"agent-detail",
				QueryPayload::GetAgentActivityDetail {
					work_id,
					turn_id,
					item_id,
					cursor: cursor.clone(),
				},
			),
		)
		.await
		.map_err(|_| ClientFailure::ProtocolTimeout)??;

		close_one_shot_socket(completed.socket).await;

		match completed.value {
			QueryResultPayload::AgentActivityDetail(result)
				if result.matches_cursor(cursor.as_ref()) =>
				Ok(result),
			_ => Err(ClientFailure::ProtocolMalformed),
		}
	}

	/// Inspect the exact native thread without loading it or running a turn.
	pub async fn install_state(
		&self,
		work_id: EntityId,
		event_id: i64,
	) -> Result<AgentInstallState, ClientFailure> {
		self.transport.require_local_profile()?;

		let transport = ResetCardClient {
			profile: self.transport.profile.clone(),
			timeout: Duration::from_secs(45),
		};
		let completed = time::timeout(
			Duration::from_secs(45),
			transport.query_inner(
				"agent-install",
				QueryPayload::GetAgentInstallState { work_id, event_id },
			),
		)
		.await
		.map_err(|_| ClientFailure::ProtocolTimeout)??;

		close_one_shot_socket(completed.socket).await;

		match completed.value {
			QueryResultPayload::AgentInstallState(result) => Ok(result),
			_ => Err(ClientFailure::ProtocolMalformed),
		}
	}

	/// Inspect the exact native thread without loading it or running a turn.
	pub async fn archive_state(
		&self,
		work_id: EntityId,
	) -> Result<AgentArchiveResult, ClientFailure> {
		self.transport.require_local_profile()?;

		let transport = ResetCardClient {
			profile: self.transport.profile.clone(),
			timeout: Duration::from_secs(12),
		};
		let completed = time::timeout(
			Duration::from_secs(12),
			transport.query_inner("agent-archive", QueryPayload::GetAgentArchiveState { work_id }),
		)
		.await
		.map_err(|_| ClientFailure::ProtocolTimeout)??;

		close_one_shot_socket(completed.socket).await;

		match completed.value {
			QueryResultPayload::AgentArchiveState(result) => Ok(result),
			_ => Err(ClientFailure::ProtocolMalformed),
		}
	}

	/// Read saved Guardian reviews without loading or running the native thread.
	pub async fn guardian_reviews(
		&self,
		work_id: EntityId,
		before: Option<i64>,
	) -> Result<AgentGuardianReviewsResult, ClientFailure> {
		self.transport.require_local_profile()?;

		let completed = time::timeout(
			CLIENT_TIMEOUT,
			self.transport.query_inner(
				"agent-guardian-reviews",
				QueryPayload::GetAgentGuardianReviews { work_id, before },
			),
		)
		.await
		.map_err(|_| ClientFailure::ProtocolTimeout)??;

		close_one_shot_socket(completed.socket).await;

		match completed.value {
			QueryResultPayload::AgentGuardianReviews(result) => Ok(result),
			_ => Err(ClientFailure::ProtocolMalformed),
		}
	}

	/// Read a complete selected Work with digest-bound paging. Does not resume an Agent.
	pub async fn work_detail(&self, work_id: EntityId) -> Result<WorkPortfolio, ClientFailure> {
		self.transport.require_local_profile()?;

		let mut offset = 0;
		let mut digest: Option<String> = None;
		let mut complete = String::new();

		loop {
			let completed = time::timeout(
				CLIENT_TIMEOUT,
				self.transport.query_inner(
					"decodex-work-detail",
					QueryPayload::GetWorkDetail {
						work_id: work_id.clone(),
						digest: digest
							.clone()
							.map(WireText::new)
							.transpose()
							.map_err(|_| ClientFailure::ProtocolMalformed)?,
						offset,
					},
				),
			)
			.await
			.map_err(|_| ClientFailure::ProtocolTimeout)??;

			close_one_shot_socket(completed.socket).await;

			let QueryResultPayload::WorkDetail(page) = completed.value else {
				return Err(ClientFailure::ProtocolMalformed);
			};

			if !page.matches_request(digest.as_deref(), offset) {
				return Err(ClientFailure::ProtocolMalformed);
			}

			let WorkDetailResult::Page { digest: observed, text, next_offset, .. } = page else {
				return Err(ClientFailure::ProtocolMalformed);
			};

			digest = Some(observed);

			complete.push_str(&text);

			if let Some(next) = next_offset {
				offset = next;
			} else {
				return serde_json::from_str(&complete)
					.map_err(|_| ClientFailure::ProtocolMalformed);
			}
		}
	}

	/// Read one selected private reviewer record, preserving explicit UTF-8 paging.
	pub async fn private_review_details(
		&self,
		thread: WireText,
		turn: WireText,
		item: WireText,
		offset: usize,
	) -> Result<PrivateReviewDetailsResult, ClientFailure> {
		self.transport.require_local_profile()?;

		let completed = time::timeout(
			CLIENT_TIMEOUT,
			self.transport.query_inner(
				"decodex-private-review",
				QueryPayload::GetPrivateReviewDetails {
					reviewer_thread_id: thread,
					reviewer_turn_id: turn,
					item_id: item,
					offset,
				},
			),
		)
		.await
		.map_err(|_| ClientFailure::ProtocolTimeout)??;

		close_one_shot_socket(completed.socket).await;

		match completed.value {
			QueryResultPayload::PrivateReviewDetails(result) => Ok(result),
			_ => Err(ClientFailure::ProtocolMalformed),
		}
	}

	/// Read one page of the exact saved Guardian action and rationale.
	pub async fn guardian_detail(
		&self,
		work_id: EntityId,
		review_row: i64,
		review_digest: WireText,
		offset: usize,
	) -> Result<AgentGuardianDetailResult, ClientFailure> {
		self.transport.require_local_profile()?;

		let expected_digest = review_digest.as_str().to_owned();
		let completed = time::timeout(
			CLIENT_TIMEOUT,
			self.transport.query_inner(
				"agent-guardian-detail",
				QueryPayload::GetAgentGuardianDetail { work_id, review_row, review_digest, offset },
			),
		)
		.await
		.map_err(|_| ClientFailure::ProtocolTimeout)??;

		close_one_shot_socket(completed.socket).await;

		match completed.value {
			QueryResultPayload::AgentGuardianDetail(result)
				if result.matches_request(review_row, &expected_digest, offset) =>
				Ok(result),
			_ => Err(ClientFailure::ProtocolMalformed),
		}
	}

	/// Read native resource associations without loading or running the thread.
	pub async fn resources(
		&self,
		work_id: EntityId,
	) -> Result<AgentResourcesResult, ClientFailure> {
		self.transport.require_local_profile()?;

		let completed = time::timeout(
			CLIENT_TIMEOUT,
			self.transport
				.query_inner("agent-resources", QueryPayload::GetAgentResources { work_id }),
		)
		.await
		.map_err(|_| ClientFailure::ProtocolTimeout)??;

		close_one_shot_socket(completed.socket).await;

		match completed.value {
			QueryResultPayload::AgentResources(result) => Ok(result),
			_ => Err(ClientFailure::ProtocolMalformed),
		}
	}

	/// Search visible native messages without resuming the conversation.
	pub async fn search_conversation(
		&self,
		work_id: EntityId,
		thread_id: EntityId,
		term: WireText,
		cursor: Option<WireText>,
	) -> Result<Option<crate::ConversationMatches>, ClientFailure> {
		self.search_conversation_with_options(work_id, thread_id, term, Default::default(), cursor)
			.await
	}

	/// Search visible native messages with the selected literal matching options.
	pub async fn search_conversation_with_options(
		&self,
		work_id: EntityId,
		thread_id: EntityId,
		term: WireText,
		options: crate::ConversationSearchOptions,
		cursor: Option<WireText>,
	) -> Result<Option<crate::ConversationMatches>, ClientFailure> {
		self.transport.require_local_profile()?;
		let completed = time::timeout(
			Duration::from_secs(30),
			self.transport.query_inner(
				"conversation-search",
				QueryPayload::SearchConversation { work_id, thread_id, term, options, cursor },
			),
		)
		.await
		.map_err(|_| ClientFailure::ProtocolTimeout)??;
		close_one_shot_socket(completed.socket).await;
		match completed.value {
			QueryResultPayload::ConversationMatches(page) => Ok(page),
			_ => Err(ClientFailure::ProtocolMalformed),
		}
	}

	/// Read a bounded native window around a known item without resuming it.
	pub async fn item_context(
		&self,
		request: crate::ItemContextRequest,
	) -> Result<crate::ItemContextResult, ClientFailure> {
		self.transport.require_local_profile()?;
		let completed = time::timeout(
			Duration::from_secs(30),
			self.transport.query_inner(
				"item-context",
				QueryPayload::GetItemContext { request: request.clone() },
			),
		)
		.await
		.map_err(|_| ClientFailure::ProtocolTimeout)??;
		close_one_shot_socket(completed.socket).await;
		match completed.value {
			QueryResultPayload::ItemContext(result) => {
				if matches!(&result, crate::ItemContextResult::Available { request: actual, .. } if actual != &request)
				{
					return Err(ClientFailure::ProtocolMalformed);
				}
				Ok(result)
			},
			_ => Err(ClientFailure::ProtocolMalformed),
		}
	}

	/// Read one page of native resource associations without creating an executor.
	pub async fn resource_owners(
		&self,
		request: crate::ResourceOwnersRequest,
	) -> Result<crate::ResourceOwnersResult, ClientFailure> {
		self.transport.require_local_profile()?;
		let completed = time::timeout(
			Duration::from_secs(30),
			self.transport.query_inner(
				"resource-owners",
				QueryPayload::GetResourceOwners { request: request.clone() },
			),
		)
		.await
		.map_err(|_| ClientFailure::ProtocolTimeout)??;
		close_one_shot_socket(completed.socket).await;
		match completed.value {
			QueryResultPayload::ResourceOwners(result) => {
				if matches!(&result, crate::ResourceOwnersResult::Available { request: actual, .. } if actual != &request)
				{
					return Err(ClientFailure::ProtocolMalformed);
				}
				Ok(result)
			},
			_ => Err(ClientFailure::ProtocolMalformed),
		}
	}

	/// Start or poll one ephemeral native sign-in without retained command receipts.
	pub async fn mcp_login(
		&self,
		request: McpLoginRequest,
	) -> Result<McpLoginStatus, ClientFailure> {
		self.transport.require_local_profile()?;

		let session = request.session_id().clone();
		let transport = ResetCardClient {
			profile: self.transport.profile.clone(),
			timeout: Duration::from_secs(40),
		};
		let completed = time::timeout(
			transport.timeout,
			transport.query_inner("mcp-login", QueryPayload::ExchangeMcpLogin { request }),
		)
		.await
		.map_err(|_| ClientFailure::ProtocolTimeout)??;

		close_one_shot_socket(completed.socket).await;

		match completed.value {
			QueryResultPayload::McpLogin(status) if status.session_id == session => Ok(status),
			_ => Err(ClientFailure::ProtocolMalformed),
		}
	}

	/// Read task estimates with enough time for the native bounded billing request.
	pub async fn usage_estimate(
		&self,
		work_id: EntityId,
	) -> Result<AgentUsageEstimateResult, ClientFailure> {
		self.transport.require_local_profile()?;

		let expected = work_id.clone();
		let transport = ResetCardClient {
			profile: self.transport.profile.clone(),
			timeout: Duration::from_secs(75),
		};
		let completed = time::timeout(
			transport.timeout,
			transport.query_inner(
				"agent-usage-estimate",
				QueryPayload::GetAgentUsageEstimate { work_id },
			),
		)
		.await
		.map_err(|_| ClientFailure::ProtocolTimeout)??;

		close_one_shot_socket(completed.socket).await;

		match completed.value {
			QueryResultPayload::AgentUsageEstimate(result) => {
				if matches!(&result,AgentUsageEstimateResult::Available {work_id,..} if work_id!=&expected)
				{
					return Err(ClientFailure::ProtocolMalformed);
				}

				Ok(result)
			},
			_ => Err(ClientFailure::ProtocolMalformed),
		}
	}

	/// Read configured model settings without activating the task.
	pub async fn model_settings(
		&self,
		work_id: EntityId,
	) -> Result<AgentModelSettingsResult, ClientFailure> {
		self.transport.require_local_profile()?;

		let transport = ResetCardClient {
			profile: self.transport.profile.clone(),
			timeout: Duration::from_secs(45),
		};
		let completed = time::timeout(
			Duration::from_secs(45),
			transport.query_inner(
				"agent-model-settings",
				QueryPayload::GetAgentModelSettings { work_id: work_id.clone() },
			),
		)
		.await
		.map_err(|_| ClientFailure::ProtocolTimeout)??;

		close_one_shot_socket(completed.socket).await;

		match completed.value {
			QueryResultPayload::AgentModelSettings(result) => {
				if matches!(&result, AgentModelSettingsResult::Available {work_id: owner,..} | AgentModelSettingsResult::ProviderMismatch {work_id: owner,..} if owner != &work_id)
				{
					return Err(ClientFailure::ProtocolMalformed);
				}

				Ok(result)
			},
			_ => Err(ClientFailure::ProtocolMalformed),
		}
	}

	/// Check exact queue acceptance. False remains unknown and does not permit replay.
	pub async fn message_received(
		&self,
		work_id: EntityId,
		key: IdempotencyKey,
	) -> Result<bool, ClientFailure> {
		self.transport.require_local_profile()?;

		let completed = time::timeout(
			CLIENT_TIMEOUT,
			self.transport.query_inner(
				"agent-message-receipt",
				QueryPayload::GetAgentMessageReceipt { work_id, key },
			),
		)
		.await
		.map_err(|_| ClientFailure::ProtocolTimeout)??;

		close_one_shot_socket(completed.socket).await;

		match completed.value {
			QueryResultPayload::AgentMessageReceived(received) => Ok(received),
			_ => Err(ClientFailure::ProtocolMalformed),
		}
	}

	/// Read a current page of unconfirmed input for one exact local task.
	pub async fn input_receipts(
		&self,
		work_id: EntityId,
		after: Option<i64>,
	) -> Result<AgentInputReceiptsResult, ClientFailure> {
		self.transport.require_local_profile()?;

		if after.is_some_and(|id| id < 1) {
			return Err(ClientFailure::ProtocolMalformed);
		}

		let completed = time::timeout(
			CLIENT_TIMEOUT,
			self.transport.query_inner(
				"agent-input-receipts",
				QueryPayload::GetAgentInputReceipts { work_id: work_id.clone(), after },
			),
		)
		.await
		.map_err(|_| ClientFailure::ProtocolTimeout)??;

		close_one_shot_socket(completed.socket).await;

		let QueryResultPayload::AgentInputReceipts(result) = completed.value else {
			return Err(ClientFailure::ProtocolMalformed);
		};

		if let AgentInputReceiptsResult::Available { work_id: actual, entries, next_after, .. } =
			&result
			&& (actual != &work_id
				|| entries.len() > 32
				|| entries.iter().any(|entry| {
					entry.id <= after.unwrap_or(0)
						|| !entry.receipt.as_ref().is_some_and(|receipt| {
							!receipt.disposed
								&& receipt.delivered_turn_id.is_none()
								&& matches!(
									receipt.event_kind.as_str(),
									"user_message" | "async_question_answer" | "work_instruction"
								)
						})
				})
				|| entries.windows(2).any(|pair| pair[0].id >= pair[1].id)
				|| next_after
					.is_some_and(|next| entries.last().is_none_or(|entry| entry.id != next))
				|| serde_json::to_vec(&result).map_or(true, |encoded| encoded.len() > 64 * 1_024))
		{
			return Err(ClientFailure::ProtocolMalformed);
		}

		Ok(result)
	}

	/// Download one complete Markdown transcript without changing the conversation.
	pub async fn transcript(
		&self,
		work_id: EntityId,
		thread_id: EntityId,
	) -> Result<String, ClientFailure> {
		self.transport.require_local_profile()?;

		let transport = ResetCardClient {
			profile: self.transport.profile.clone(),
			timeout: Duration::from_secs(70),
		};
		let mut request = AgentTranscriptRequest { work_id, thread_id, offset: 0, token: None };
		let mut output = Vec::new();
		let mut expected = None;

		loop {
			let completed = time::timeout(
				transport.timeout,
				transport.query_inner(
					"agent-transcript",
					QueryPayload::GetAgentTranscript { request: request.clone() },
				),
			)
			.await
			.map_err(|_| ClientFailure::ProtocolTimeout)??;

			close_one_shot_socket(completed.socket).await;

			let QueryResultPayload::AgentTranscript(AgentTranscriptResult::Available {
				request: actual,
				account_id,
				token,
				total_bytes,
				bytes,
			}) = completed.value
			else {
				return Err(ClientFailure::ProtocolMalformed);
			};

			if actual != request
				|| bytes.is_empty()
				|| bytes.len() > TRANSCRIPT_CHUNK_BYTES
				|| total_bytes as usize > MAX_TRANSCRIPT_BYTES
				|| output.len() + bytes.len() > total_bytes as usize
				|| expected
					.as_ref()
					.is_some_and(|value| value != &(account_id.clone(), token.clone(), total_bytes))
			{
				return Err(ClientFailure::ProtocolMalformed);
			}

			expected = Some((account_id, token.clone(), total_bytes));

			output.extend_from_slice(&bytes);

			if output.len() == total_bytes as usize {
				return String::from_utf8(output).map_err(|_| ClientFailure::ProtocolMalformed);
			}

			request.offset = output.len() as u32;
			request.token = Some(token);
		}
	}

	/// Read a bounded native attachment chunk without executing the thread.
	pub async fn media(
		&self,
		request: AgentMediaRequest,
	) -> Result<AgentMediaResult, ClientFailure> {
		self.transport.require_local_profile()?;

		let transport = ResetCardClient {
			profile: self.transport.profile.clone(),
			timeout: Duration::from_secs(30),
		};
		let completed = time::timeout(
			transport.timeout,
			transport.query_inner(
				"agent-media",
				QueryPayload::GetAgentMedia { request: request.clone() },
			),
		)
		.await
		.map_err(|_| ClientFailure::ProtocolTimeout)??;

		close_one_shot_socket(completed.socket).await;

		match completed.value {
			QueryResultPayload::AgentMedia(result) => {
				if let AgentMediaResult::Available {
					request: actual,
					fingerprint,
					mime_type,
					total_bytes,
					bytes,
					..
				} = &result
					&& (actual.as_ref() != &request
						|| bytes.is_empty()
						|| bytes.len() > AGENT_MEDIA_CHUNK_BYTES
						|| *total_bytes as usize > MAX_AGENT_MEDIA_BYTES
						|| u64::from(request.offset) + bytes.len() as u64 > u64::from(*total_bytes)
						|| fingerprint.as_str().len() != 64
						|| !fingerprint.as_str().bytes().all(|b| b.is_ascii_hexdigit())
						|| request
							.fingerprint
							.as_ref()
							.is_some_and(|expected| expected != fingerprint)
						|| mime_type.len() > 128)
				{
					return Err(ClientFailure::ProtocolMalformed);
				}

				Ok(result)
			},
			_ => Err(ClientFailure::ProtocolMalformed),
		}
	}

	/// Discover saved unresolved widget calls without contacting the native server.
	pub async fn pending_app_ui_call(
		&self,
		work_id: EntityId,
	) -> Result<AgentPendingAppUiCall, ClientFailure> {
		self.transport.require_local_profile()?;

		let completed = time::timeout(
			CLIENT_TIMEOUT,
			self.transport.query_inner(
				"agent-pending-app-ui-call",
				QueryPayload::GetAgentPendingAppUiCall { work_id: work_id.clone() },
			),
		)
		.await
		.map_err(|_| ClientFailure::ProtocolTimeout)??;

		close_one_shot_socket(completed.socket).await;

		let QueryResultPayload::AgentPendingAppUiCall(result) = completed.value else {
			return Err(ClientFailure::ProtocolMalformed);
		};

		if let AgentPendingAppUiCall::Available { work_id: actual, .. } = &result
			&& actual != &work_id
		{
			return Err(ClientFailure::ProtocolMalformed);
		}

		Ok(result)
	}

	/// Read exact native callback evidence for a later user confirmation.
	pub async fn review_app_ui_call(
		&self,
		request: AgentAppUiCall,
	) -> Result<AgentAppUiCallReview, ClientFailure> {
		self.transport.require_local_profile()?;

		let transport = ResetCardClient {
			profile: self.transport.profile.clone(),
			timeout: Duration::from_secs(40),
		};
		let completed = time::timeout(
			transport.timeout,
			transport.query_inner(
				"agent-app-ui-review",
				QueryPayload::ReviewAgentAppUiCall { request: request.clone() },
			),
		)
		.await
		.map_err(|_| ClientFailure::ProtocolTimeout)??;

		close_one_shot_socket(completed.socket).await;

		let QueryResultPayload::AgentAppUiCallReview(result) = completed.value else {
			return Err(ClientFailure::ProtocolMalformed);
		};

		if let AgentAppUiCallReview::Available { request: actual, review_token, .. } = &result
			&& (actual.as_ref() != &request
				|| review_token.as_str().len() != 64
				|| !review_token.as_str().bytes().all(|b| b.is_ascii_hexdigit()))
		{
			return Err(ClientFailure::ProtocolMalformed);
		}

		Ok(result)
	}

	/// Check the displayed widget source without reading resources or starting model work.
	pub async fn app_ui_source(
		&self,
		work_id: EntityId,
		thread_id: EntityId,
		fingerprint: EntityId,
	) -> Result<bool, ClientFailure> {
		self.transport.require_local_profile()?;

		let transport = ResetCardClient {
			profile: self.transport.profile.clone(),
			timeout: Duration::from_secs(3),
		};
		let completed = time::timeout(
			transport.timeout,
			transport.query_inner(
				"agent-app-ui-source",
				QueryPayload::GetAgentAppUiSource { work_id, thread_id, fingerprint },
			),
		)
		.await
		.map_err(|_| ClientFailure::ProtocolTimeout)??;

		close_one_shot_socket(completed.socket).await;

		match completed.value {
			QueryResultPayload::AgentAppUiSource(current) => Ok(current),
			_ => Err(ClientFailure::ProtocolMalformed),
		}
	}

	/// Read a bounded native App UI document chunk without executing the thread.
	pub async fn app_ui(
		&self,
		request: AgentAppUiRequest,
	) -> Result<AgentAppUiResult, ClientFailure> {
		self.transport.require_local_profile()?;

		let transport = ResetCardClient {
			profile: self.transport.profile.clone(),
			timeout: Duration::from_secs(30),
		};
		let completed = time::timeout(
			transport.timeout,
			transport.query_inner(
				"agent-app-ui",
				QueryPayload::GetAgentAppUi { request: request.clone() },
			),
		)
		.await
		.map_err(|_| ClientFailure::ProtocolTimeout)??;

		close_one_shot_socket(completed.socket).await;

		match completed.value {
			QueryResultPayload::AgentAppUi(result) => {
				if let AgentAppUiResult::Available {
					request: actual,
					source_fingerprint,
					fingerprint,
					total_bytes,
					bytes,
					..
				} = &result
					&& (actual.as_ref() != &request
						|| source_fingerprint.as_str().len() != 64
						|| !source_fingerprint.as_str().bytes().all(|b| b.is_ascii_hexdigit())
						|| bytes.is_empty()
						|| bytes.len() > AGENT_APP_UI_CHUNK_BYTES
						|| *total_bytes as usize > MAX_AGENT_APP_UI_BYTES
						|| u64::from(request.offset) + bytes.len() as u64 > u64::from(*total_bytes)
						|| fingerprint.as_str().len() != 64
						|| !fingerprint.as_str().bytes().all(|b| b.is_ascii_hexdigit())
						|| request
							.fingerprint
							.as_ref()
							.is_some_and(|expected| expected != fingerprint))
				{
					return Err(ClientFailure::ProtocolMalformed);
				}

				Ok(result)
			},
			_ => Err(ClientFailure::ProtocolMalformed),
		}
	}

	/// Read a bounded durable App UI call receipt chunk without executing the thread.
	pub async fn app_ui_receipt(
		&self,
		request: AgentAppUiReceiptRequest,
	) -> Result<AgentAppUiReceiptResult, ClientFailure> {
		self.transport.require_local_profile()?;

		let transport = ResetCardClient {
			profile: self.transport.profile.clone(),
			timeout: Duration::from_secs(30),
		};
		let completed = time::timeout(
			transport.timeout,
			transport.query_inner(
				"agent-app-ui-receipt",
				QueryPayload::GetAgentAppUiReceipt { request: request.clone() },
			),
		)
		.await
		.map_err(|_| ClientFailure::ProtocolTimeout)??;

		close_one_shot_socket(completed.socket).await;

		match completed.value {
			QueryResultPayload::AgentAppUiReceipt(result) => {
				if let AgentAppUiReceiptResult::Available {
					request: actual,
					fingerprint,
					total_bytes,
					bytes,
					..
				} = &result
					&& (actual.as_ref() != &request
						|| bytes.is_empty()
						|| bytes.len() > AGENT_APP_UI_RECEIPT_CHUNK_BYTES
						|| *total_bytes as usize > MAX_AGENT_APP_UI_RECEIPT_BYTES
						|| u64::from(request.offset) + bytes.len() as u64 > u64::from(*total_bytes)
						|| fingerprint.as_str().len() != 64
						|| !fingerprint.as_str().bytes().all(|b| b.is_ascii_hexdigit())
						|| request
							.fingerprint
							.as_ref()
							.is_some_and(|expected| expected != fingerprint))
				{
					return Err(ClientFailure::ProtocolMalformed);
				}

				Ok(result)
			},
			_ => Err(ClientFailure::ProtocolMalformed),
		}
	}

	/// Read one native timeline page for an exact task binding, without running it.
	pub async fn timeline(
		&self,
		work_id: EntityId,
		thread_id: EntityId,
		cursor: Option<WireText>,
	) -> Result<AgentTimelineResult, ClientFailure> {
		self.transport.require_local_profile()?;

		let transport = ResetCardClient {
			profile: self.transport.profile.clone(),
			timeout: Duration::from_secs(45),
		};
		let completed = time::timeout(
			transport.timeout,
			transport.query_inner(
				"agent-timeline",
				QueryPayload::GetAgentTimeline {
					work_id: work_id.clone(),
					thread_id: thread_id.clone(),
					cursor,
				},
			),
		)
		.await
		.map_err(|_| ClientFailure::ProtocolTimeout)??;

		close_one_shot_socket(completed.socket).await;

		match completed.value {
			QueryResultPayload::AgentTimeline(result) => {
				if let AgentTimelineResult::Available { work_id: actual, page, .. } = &result
					&& (actual != &work_id || page.thread_id != thread_id.as_str())
				{
					return Err(ClientFailure::ProtocolMalformed);
				}
				if let AgentTimelineResult::Summary {
					work_id: actual,
					thread_id: actual_thread,
					..
				}
				| AgentTimelineResult::Saved {
					work_id: actual, thread_id: actual_thread, ..
				} = &result
					&& (actual != &work_id || actual_thread != thread_id.as_str())
				{
					return Err(ClientFailure::ProtocolMalformed);
				}

				Ok(result)
			},
			_ => Err(ClientFailure::ProtocolMalformed),
		}
	}

	/// Read the recorded scheduled deliveries that triggered one native turn.
	pub async fn scheduled_followup(
		&self,
		work_id: EntityId,
		thread_id: EntityId,
		turn_id: EntityId,
		after: Option<i64>,
	) -> Result<AgentScheduledFollowupResult, ClientFailure> {
		self.transport.require_local_profile()?;
		if after.is_some_and(|id| id <= 0) {
			return Err(ClientFailure::ProtocolMalformed);
		}
		let completed = time::timeout(
			CLIENT_TIMEOUT,
			self.transport.query_inner(
				"scheduled-followup-details",
				QueryPayload::GetAgentScheduledFollowup {
					work_id: work_id.clone(),
					thread_id: thread_id.clone(),
					turn_id: turn_id.clone(),
					after,
				},
			),
		)
		.await
		.map_err(|_| ClientFailure::ProtocolTimeout)??;
		close_one_shot_socket(completed.socket).await;

		let QueryResultPayload::AgentScheduledFollowup(result) = completed.value else {
			return Err(ClientFailure::ProtocolMalformed);
		};
		if let AgentScheduledFollowupResult::Available {
			work_id: actual_work,
			thread_id: actual_thread,
			turn_id: actual_turn,
			occurrences,
			next_after,
		} = &result
		{
			if actual_work != &work_id
				|| actual_thread != &thread_id
				|| actual_turn != &turn_id
				|| occurrences.len() > MAX_SCHEDULED_FOLLOWUP_OCCURRENCES
				|| next_after.is_some_and(|id| {
					occurrences.last().is_none_or(|last| id != last.occurrence_id)
				}) {
				return Err(ClientFailure::ProtocolMalformed);
			}
			let mut previous = after.unwrap_or(0);
			for occurrence in occurrences {
				if occurrence.occurrence_id <= previous
					|| occurrence.due_at_micros <= 0
					|| occurrence.interval_seconds == Some(0)
					|| occurrence.origin.owner_id().as_str().is_empty()
				{
					return Err(ClientFailure::ProtocolMalformed);
				}
				previous = occurrence.occurrence_id;
			}
		}

		Ok(result)
	}

	/// Read a page of recorded Decodex automation deliveries, newest first.
	pub async fn automation_history(
		&self,
		before: Option<i64>,
	) -> Result<AgentAutomationHistoryResult, ClientFailure> {
		self.read_automation_history(before, None).await
	}

	/// Read only the recorded deliveries for this exact Decodex schedule, newest first.
	pub async fn automation_schedule_history(
		&self,
		schedule: AgentAutomationSchedule,
		before: Option<i64>,
	) -> Result<AgentAutomationHistoryResult, ClientFailure> {
		if !schedule.is_valid() {
			return Err(ClientFailure::ProtocolMalformed);
		}
		self.read_automation_history(before, Some(schedule)).await
	}

	async fn read_automation_history(
		&self,
		before: Option<i64>,
		schedule: Option<AgentAutomationSchedule>,
	) -> Result<AgentAutomationHistoryResult, ClientFailure> {
		self.transport.require_local_profile()?;
		if before.is_some_and(|id| id <= 0) {
			return Err(ClientFailure::ProtocolMalformed);
		}
		let payload = match &schedule {
			Some(schedule) => QueryPayload::GetAgentAutomationScheduleHistory {
				schedule: schedule.clone(),
				before,
			},
			None => QueryPayload::GetAgentAutomationHistory { before },
		};
		let completed = time::timeout(
			CLIENT_TIMEOUT,
			self.transport.query_inner("automation-history", payload),
		)
		.await
		.map_err(|_| ClientFailure::ProtocolTimeout)??;
		close_one_shot_socket(completed.socket).await;

		let QueryResultPayload::AgentAutomationHistory(result) = completed.value else {
			return Err(ClientFailure::ProtocolMalformed);
		};
		if let AgentAutomationHistoryResult::Available { runs, next_before } = &result {
			if runs.len() > MAX_AUTOMATION_HISTORY_RUNS
				|| next_before.is_some_and(|id| {
					runs.last().is_none_or(|last| id != last.occurrence.occurrence_id)
				}) {
				return Err(ClientFailure::ProtocolMalformed);
			}
			let mut upper = before;
			for run in runs {
				let occurrence = &run.occurrence;
				if occurrence.occurrence_id <= 0
					|| upper.is_some_and(|id| occurrence.occurrence_id >= id)
					|| occurrence.due_at_micros <= 0
					|| occurrence.interval_seconds.is_some_and(|seconds| seconds < 60)
					|| schedule.as_ref().is_some_and(|schedule| {
						occurrence.origin != schedule.origin
							|| occurrence.task_id != schedule.task_id
					}) {
					return Err(ClientFailure::ProtocolMalformed);
				}
				upper = Some(occurrence.occurrence_id);
			}
		}

		Ok(result)
	}

	/// Read source-bound native integration observations without running the thread.
	pub async fn integrations(
		&self,
		work_id: EntityId,
	) -> Result<AgentIntegrationsResult, ClientFailure> {
		self.transport.require_local_profile()?;

		let transport = ResetCardClient {
			profile: self.transport.profile.clone(),
			timeout: Duration::from_secs(40),
		};
		let completed = time::timeout(
			transport.timeout,
			transport
				.query_inner("agent-integrations", QueryPayload::GetAgentIntegrations { work_id }),
		)
		.await
		.map_err(|_| ClientFailure::ProtocolTimeout)??;

		close_one_shot_socket(completed.socket).await;

		match completed.value {
			QueryResultPayload::AgentIntegrations(result) => Ok(result),
			_ => Err(ClientFailure::ProtocolMalformed),
		}
	}

	/// Read native capabilities without starting a model turn.
	pub async fn initial_model_catalog(
		&self,
		request: InitialModelCatalogRequest,
	) -> Result<InitialModelCatalogResult, ClientFailure> {
		self.transport.require_local_profile()?;

		let transport = ResetCardClient {
			profile: self.transport.profile.clone(),
			timeout: NATIVE_CATALOG_TIMEOUT,
		};
		let completed = time::timeout(
			transport.timeout,
			transport.query_inner(
				"initial-model-catalog",
				QueryPayload::GetInitialModelCatalog { request },
			),
		)
		.await
		.map_err(|_| ClientFailure::ProtocolTimeout)??;

		close_one_shot_socket(completed.socket).await;

		match completed.value {
			QueryResultPayload::InitialModelCatalog(result) => Ok(result),
			_ => Err(ClientFailure::ProtocolMalformed),
		}
	}

	/// Read native capabilities on the retained Agent process.
	pub async fn capabilities(&self) -> Result<AgentCapabilitiesResult, ClientFailure> {
		self.transport.require_local_profile()?;

		let completed = time::timeout(
			CLIENT_TIMEOUT,
			self.transport.query_inner("agent-capabilities", QueryPayload::GetAgentCapabilities),
		)
		.await
		.map_err(|_| ClientFailure::ProtocolTimeout)??;

		close_one_shot_socket(completed.socket).await;

		match completed.value {
			QueryResultPayload::AgentCapabilities(result) => Ok(result),
			_ => Err(ClientFailure::ProtocolMalformed),
		}
	}

	/// Read the active graph without changing native execution.
	pub async fn query(&self) -> Result<AgentSnapshotResult, ClientFailure> {
		self.query_snapshot(false).await
	}

	/// Read retained archived agents only when the archive browser needs them.
	pub async fn archive_catalog(&self) -> Result<AgentSnapshotResult, ClientFailure> {
		self.query_snapshot(true).await
	}

	/// Read one complete bounded Agent projection without changing work or runtime state.
	async fn query_snapshot(&self, archived: bool) -> Result<AgentSnapshotResult, ClientFailure> {
		self.transport.require_local_profile()?;

		let completed = time::timeout(
			CLIENT_TIMEOUT,
			self.transport.query_inner(
				"decodex-agent-snapshot",
				if archived {
					QueryPayload::GetAgentArchiveCatalog
				} else {
					QueryPayload::GetAgentSnapshot
				},
			),
		)
		.await
		.map_err(|_| ClientFailure::ProtocolTimeout)??;

		close_one_shot_socket(completed.socket).await;

		match completed.value {
			QueryResultPayload::AgentSnapshot(result) => {
				if matches!(&result, AgentSnapshotResult::Available(snapshot) if !snapshot.is_valid())
				{
					return Err(ClientFailure::ProtocolMalformed);
				}

				Ok(result)
			},
			_ => Err(ClientFailure::ProtocolMalformed),
		}
	}

	/// Submit once. A timeout after the send boundary never authorizes an automatic retry.
	pub async fn execute(
		&self,
		action: AgentActionDto,
		idempotency_key: IdempotencyKey,
	) -> Result<AgentCommandResponse, ClientFailure> {
		self.transport.require_local_profile()?;

		let attempted = AtomicBool::new(false);
		let extended_timeout = match &action {
			AgentActionDto::OpenSideChat { .. }
			| AgentActionDto::CloseSideChat { .. }
			| AgentActionDto::ConfirmAppUiTool { .. } => Some(Duration::from_secs(100)),
			AgentActionDto::SetAppToolExposure { .. }
			| AgentActionDto::SetThreadReadState { .. }
			| AgentActionDto::EditNativeGoal { .. }
			| AgentActionDto::SetVoicePreference { .. }
			| AgentActionDto::SetSearchPreference { .. }
			| AgentActionDto::SetContextPreference { .. } => Some(Duration::from_secs(65)),
			AgentActionDto::ArchiveNativeThread { .. }
			| AgentActionDto::DeleteNativeThread { .. }
			| AgentActionDto::RestoreArchivedThread { .. }
			| AgentActionDto::DeleteArchivedThread { .. } => Some(RESET_CARD_CLIENT_TIMEOUT),
			_ => None,
		};
		let timeout = extended_timeout.unwrap_or(RESET_CARD_CLIENT_TIMEOUT);
		let executor = Self {
			transport: ResetCardClient {
				profile: self.transport.profile.clone(),
				timeout: extended_timeout.unwrap_or(self.transport.timeout),
			},
		};
		let result =
			time::timeout(timeout, executor.execute_inner(action, idempotency_key, &attempted))
				.await;
		let failure = match result {
			Ok(Ok(completed)) => {
				close_one_shot_socket(completed.socket).await;

				return Ok(completed.value);
			},
			Ok(Err(failure)) => failure,
			Err(_) => ClientFailure::ProtocolTimeout,
		};

		if attempted.load(Ordering::Acquire) {
			Ok(AgentCommandResponse::PotentiallyDispatched { failure })
		} else {
			Err(failure)
		}
	}

	async fn execute_inner(
		&self,
		action: AgentActionDto,
		idempotency_key: IdempotencyKey,
		attempted: &AtomicBool,
	) -> Result<CompletedOneShot<AgentCommandResponse>, ClientFailure> {
		let socket = self.transport.connect().await?;
		let client_command_id = ClientCommandId::new(idempotency_key.as_str())
			.map_err(|_| ClientFailure::ProtocolMalformed)?;
		let correlation_id = CorrelationId::new(idempotency_key.as_str())
			.map_err(|_| ClientFailure::ProtocolMalformed)?;
		let command = ClientMessage::Command(CommandEnvelope {
			version: CURRENT_VERSION,
			client_command_id: client_command_id.clone(),
			idempotency_key: idempotency_key.clone(),
			expected_revision: None,
			correlation_id,
			causation_id: None,
			payload: CommandPayload::Agent { action: Box::new(action.clone()) },
		});
		let mut socket = socket;

		attempted.store(true, Ordering::Release);
		self.transport.send(&mut socket, command).await?;

		let mut receipt_disposition = None;

		for _ in 0..MAX_INTERLEAVED_MESSAGES {
			match self.transport.receive(&mut socket).await? {
				ServerMessage::CommandReceipt(receipt) => {
					self.transport
						.verify_version_and_server(receipt.version, &receipt.server_id)?;

					if receipt_disposition.is_some()
						|| receipt.client_command_id != client_command_id
						|| receipt.idempotency_key != idempotency_key
						|| (receipt.disposition != ReceiptDisposition::Duplicate
							&& receipt.original_client_command_id != client_command_id)
					{
						return Err(ClientFailure::ProtocolMalformed);
					}

					receipt_disposition = Some(receipt.disposition);
				},
				ServerMessage::CommandResult(result) => {
					self.transport.verify_version_and_server(result.version, &result.server_id)?;

					let Some(disposition) = receipt_disposition else {
						return Err(ClientFailure::ProtocolMalformed);
					};

					if result.client_command_id != client_command_id
						|| result.idempotency_key != idempotency_key
						|| (disposition == ReceiptDisposition::Refused
							&& result.outcome != CommandOutcome::Rejected)
					{
						return Err(ClientFailure::ProtocolMalformed);
					}

					let response = match (
						result.outcome,
						result.entity_revision,
						result.payload,
						result.error,
					) {
						(
							CommandOutcome::Succeeded,
							Some(_),
							Some(ResultPayload::AgentAccepted { work_id }),
							None,
						) if matches!(
							action,
							AgentActionDto::AddProject { .. }
								| AgentActionDto::CreateAssistant { .. }
						) || &work_id == agent_action_work_id(&action) =>
							AgentCommandResponse::Accepted { work_id },
						(CommandOutcome::Rejected, None, None, Some(error))
							if !matches!(error, CommandError::AcceptanceUnknown) =>
							AgentCommandResponse::Rejected { error },
						(
							CommandOutcome::AcceptanceUnknown,
							None,
							None,
							Some(CommandError::AcceptanceUnknown),
						) => AgentCommandResponse::PotentiallyDispatched {
							failure: ClientFailure::ApplicationAcceptanceUnknown,
						},
						_ => return Err(ClientFailure::ProtocolMalformed),
					};

					return Ok(CompletedOneShot::new(response, socket));
				},
				ServerMessage::Event(event) =>
					self.transport.verify_version_and_server(event.version, &event.server_id)?,
				ServerMessage::Refusal(refusal) =>
					return Err(self.transport.refusal_failure(refusal)),
				_ => return Err(ClientFailure::ProtocolMalformed),
			}
		}

		Err(ClientFailure::ProtocolBackpressure)
	}
}

/// Reusable bounded WebSocket client for authoritative doctor/status queries.
pub struct DoctorClient {
	transport: ResetCardClient,
}
impl DoctorClient {
	/// Build a client with the fixed production timeout and bounded wire limits.
	pub const fn new(profile: ClientProfile) -> Self {
		Self { transport: ResetCardClient { profile, timeout: DOCTOR_CLIENT_TIMEOUT } }
	}

	/// Selected client profile.
	pub const fn profile(&self) -> &ClientProfile {
		&self.transport.profile
	}

	/// Negotiate the current protocol, verify the stable server identity, and
	/// return one fresh authoritative doctor report.
	pub async fn query(&self) -> Result<DoctorReport, ClientFailure> {
		let completed = time::timeout(self.transport.timeout, self.query_inner())
			.await
			.map_err(|_| ClientFailure::ProtocolTimeout)??;

		close_one_shot_socket(completed.socket).await;

		Ok(completed.value)
	}

	async fn query_inner(&self) -> Result<CompletedOneShot<DoctorReport>, ClientFailure> {
		let local_transport = self
			.transport
			.profile
			.local_transport
			.as_ref()
			.ok_or(ClientFailure::RemoteTransportDisabled)?;
		let config = WebSocketConfig::default()
			.read_buffer_size(16 * 1_024)
			.write_buffer_size(16 * 1_024)
			.max_write_buffer_size(MAX_CLIENT_MESSAGE_BYTES)
			.max_message_size(Some(MAX_CLIENT_MESSAGE_BYTES))
			.max_frame_size(Some(MAX_CLIENT_MESSAGE_BYTES));
		let stream = time::timeout(self.transport.timeout, local_transport.connect())
			.await
			.map_err(|_| ClientFailure::ProtocolTimeout)?
			.map_err(map_local_transport_failure)?;
		let (mut socket, _) = time::timeout(
			self.transport.timeout,
			tokio_tungstenite::client_async_with_config(LOCAL_WEBSOCKET_URI, stream, Some(config)),
		)
		.await
		.map_err(|_| ClientFailure::ProtocolTimeout)?
		.map_err(map_connect_error)?;
		let hello = ClientMessage::Hello(ClientHello {
			version: CURRENT_VERSION,
			expected_server_id: Some(self.transport.profile.expected_server_id.clone()),
			resume: None,
		});

		self.transport.send(&mut socket, hello).await?;

		let welcome = match self.transport.receive(&mut socket).await? {
			ServerMessage::Welcome(welcome) => welcome,
			ServerMessage::Refusal(refusal) => return Err(self.refusal_failure(refusal)),
			_ => return Err(ClientFailure::ProtocolMalformed),
		};

		if welcome.version != CURRENT_VERSION {
			return Err(version_failure(welcome.version));
		}

		self.verify_server(&welcome.server_id)?;

		let snapshot = match self.transport.receive(&mut socket).await? {
			ServerMessage::Snapshot(snapshot) => snapshot,
			ServerMessage::Refusal(refusal) => return Err(self.refusal_failure(refusal)),
			_ => return Err(ClientFailure::ProtocolMalformed),
		};

		if snapshot.version != CURRENT_VERSION {
			return Err(version_failure(snapshot.version));
		}

		self.verify_server(&snapshot.server_id)?;

		let query_id =
			QueryId::new("decodex-cli-doctor").expect("the fixed doctor query identity is bounded");
		let query = ClientMessage::Query(QueryEnvelope {
			version: CURRENT_VERSION,
			query_id: query_id.clone(),
			payload: QueryPayload::GetDoctorStatus,
		});

		self.transport.send(&mut socket, query).await?;

		for _ in 0..MAX_INTERLEAVED_MESSAGES {
			match self.transport.receive(&mut socket).await? {
				ServerMessage::QueryResult(result) => {
					if result.version != CURRENT_VERSION {
						return Err(version_failure(result.version));
					}

					self.verify_server(&result.server_id)?;

					if result.query_id != query_id {
						return Err(ClientFailure::ProtocolMalformed);
					}

					let QueryResultPayload::DoctorStatus(report) = result.payload else {
						return Err(ClientFailure::ProtocolMalformed);
					};

					if report.version() != CURRENT_VERSION {
						return Err(version_failure(report.version()));
					}

					self.verify_server(report.server_id())?;

					if !report.has_current_component_set() {
						return Err(ClientFailure::ProtocolMalformed);
					}

					return Ok(CompletedOneShot::new(report, socket));
				},
				ServerMessage::Event(event) => {
					if event.version != CURRENT_VERSION {
						return Err(version_failure(event.version));
					}

					self.verify_server(&event.server_id)?;
				},
				ServerMessage::Refusal(refusal) => return Err(self.refusal_failure(refusal)),
				_ => return Err(ClientFailure::ProtocolMalformed),
			}
		}

		Err(ClientFailure::ProtocolBackpressure)
	}

	fn verify_server(&self, actual: &ServerId) -> Result<(), ClientFailure> {
		if actual == &self.transport.profile.expected_server_id {
			Ok(())
		} else {
			Err(ClientFailure::ServerIdentityMismatch)
		}
	}

	fn refusal_failure(&self, refusal: RefusalEnvelope) -> ClientFailure {
		match self.verify_server(&refusal.server_id) {
			Ok(()) => map_refusal(refusal.refusal),
			Err(failure) => failure,
		}
	}
}

/// Verified response to one reset-card consume command.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ResetCardConsumeResponse {
	/// The daemon durably accepted the operation or replayed its durable state.
	Accepted {
		/// Canonical vNext account UUID.
		account_id: EntityId,
		/// Public descriptor selected by the operator.
		descriptor: ResetCardDescriptorDto,
		/// Current durable operation state.
		state: ResetCardOperationResult,
		/// Exact account revision accepted by the command.
		entity_revision: EntityRevision,
	},
	/// Protocol or application guards rejected the command before acceptance.
	Rejected {
		/// Closed typed command rejection.
		error: CommandError,
	},
	/// The command send was attempted, so transport failure cannot prove non-dispatch.
	PotentiallyDispatched {
		/// Closed local transport or protocol failure.
		failure: ClientFailure,
	},
}

/// Bounded reset-card client over the pinned, versioned local daemon protocol.
///
/// Every operation uses one connection and sends each consume command exactly
/// once. Callers can poll [`Self::status`] without replaying a mutation.
pub struct ResetCardClient {
	profile: ClientProfile,
	timeout: Duration,
}
impl ResetCardClient {
	/// Build a reset-card client with a deadline longer than the daemon's typed query deadline.
	pub const fn new(profile: ClientProfile) -> Self {
		Self { profile, timeout: RESET_CARD_CLIENT_TIMEOUT }
	}

	/// Selected client profile.
	pub const fn profile(&self) -> &ClientProfile {
		&self.profile
	}

	/// Read one fresh public reset-card observation with explicit detail completeness.
	pub async fn list(
		&self,
		account_id: EntityId,
	) -> Result<ResetCardInventoryResult, ClientFailure> {
		self.require_local_profile()?;

		let expected_account_id = account_id.clone();
		let completed = time::timeout(
			// This query reads the daemon-owned observation cache. It must not inherit
			// the longer budget used by reset-card effects and recovery.
			CLIENT_TIMEOUT,
			self.query_inner("decodex-reset-card-list", QueryPayload::GetResetCards { account_id }),
		)
		.await
		.map_err(|_| ClientFailure::ProtocolTimeout)??;

		close_one_shot_socket(completed.socket).await;

		let payload = completed.value;

		match payload {
			QueryResultPayload::ResetCards(result) => {
				let mismatched = match &result {
					ResetCardInventoryResult::Available { account_id, .. }
					| ResetCardInventoryResult::ObservationFailed { account_id, .. } =>
						account_id != &expected_account_id,
					ResetCardInventoryResult::Unavailable { .. } => false,
				};

				if mismatched { Err(ClientFailure::ProtocolMalformed) } else { Ok(result) }
			},
			_ => Err(ClientFailure::ProtocolMalformed),
		}
	}

	/// Recover the latest operation from the daemon; clients need no persistent journal.
	pub async fn latest_operation(
		&self,
		account_id: EntityId,
	) -> Result<AccountResetCardOperationResult, ClientFailure> {
		self.require_local_profile()?;

		let completed = time::timeout(
			self.timeout,
			self.query_inner(
				"decodex-reset-card-recovery",
				QueryPayload::GetAccountResetCardOperation { account_id: account_id.clone() },
			),
		)
		.await
		.map_err(|_| ClientFailure::ProtocolTimeout)??;

		close_one_shot_socket(completed.socket).await;

		match completed.value {
			QueryResultPayload::AccountResetCardOperation(result) => {
				if matches!(&result, AccountResetCardOperationResult::Found(operation) if operation.account_id != account_id)
				{
					return Err(ClientFailure::ProtocolMalformed);
				}

				Ok(result)
			},
			_ => Err(ClientFailure::ProtocolMalformed),
		}
	}

	/// Read the current durable state of one reset-card operation.
	pub async fn status(
		&self,
		idempotency_key: IdempotencyKey,
	) -> Result<ResetCardOperationResult, ClientFailure> {
		self.require_local_profile()?;

		let completed = time::timeout(
			self.timeout,
			self.query_inner(
				"decodex-reset-card-status",
				QueryPayload::GetResetCardOperation { idempotency_key },
			),
		)
		.await
		.map_err(|_| ClientFailure::ProtocolTimeout)??;

		close_one_shot_socket(completed.socket).await;

		let payload = completed.value;

		match payload {
			QueryResultPayload::ResetCardOperation(result) => Ok(result),
			_ => Err(ClientFailure::ProtocolMalformed),
		}
	}

	/// Send one consume command exactly once and return its durable acceptance.
	///
	/// `expected_revision` is mandatory at this API boundary. This method does
	/// not reconnect or retry after the command is sent. An error guarantees
	/// that no send was attempted. Failure after a send attempt is returned as
	/// [`ResetCardConsumeResponse::PotentiallyDispatched`].
	pub async fn consume(
		&self,
		account_id: EntityId,
		descriptor: ResetCardDescriptorDto,
		expected_revision: EntityRevision,
		idempotency_key: IdempotencyKey,
	) -> Result<ResetCardConsumeResponse, ClientFailure> {
		self.require_local_profile()?;

		let dispatch_attempted = AtomicBool::new(false);
		let result = time::timeout(
			self.timeout,
			self.consume_inner(
				account_id,
				descriptor,
				expected_revision,
				idempotency_key,
				&dispatch_attempted,
			),
		)
		.await;
		let result = match result {
			Ok(Ok(completed)) => {
				close_one_shot_socket(completed.socket).await;

				Ok(completed.value)
			},
			Ok(Err(failure)) => Err(failure),
			Err(_) => Err(ClientFailure::ProtocolTimeout),
		};

		match result {
			Ok(response) => Ok(response),
			Err(failure) if dispatch_attempted.load(Ordering::Acquire) =>
				Ok(ResetCardConsumeResponse::PotentiallyDispatched { failure }),
			Err(failure) => Err(failure),
		}
	}

	fn require_local_profile(&self) -> Result<(), ClientFailure> {
		if self.profile.kind() == ProfileKind::Local {
			Ok(())
		} else {
			Err(ClientFailure::RemoteMutationUnsupported)
		}
	}

	async fn query_inner(
		&self,
		query_identity: &'static str,
		payload: QueryPayload,
	) -> Result<CompletedOneShot<QueryResultPayload>, ClientFailure> {
		let socket = self.connect().await?;
		let query_id =
			QueryId::new(query_identity).expect("fixed query identity is bounded and nonempty");
		let mut socket = socket;

		self.send(
			&mut socket,
			ClientMessage::Query(QueryEnvelope {
				version: CURRENT_VERSION,
				query_id: query_id.clone(),
				payload,
			}),
		)
		.await?;

		for _ in 0..MAX_INTERLEAVED_MESSAGES {
			match self.receive(&mut socket).await? {
				ServerMessage::QueryResult(result) => {
					self.verify_version_and_server(result.version, &result.server_id)?;

					if result.query_id != query_id {
						return Err(ClientFailure::ProtocolMalformed);
					}

					return Ok(CompletedOneShot::new(result.payload, socket));
				},
				ServerMessage::Event(event) =>
					self.verify_version_and_server(event.version, &event.server_id)?,
				ServerMessage::Refusal(refusal) => return Err(self.refusal_failure(refusal)),
				_ => return Err(ClientFailure::ProtocolMalformed),
			}
		}

		Err(ClientFailure::ProtocolBackpressure)
	}

	async fn consume_inner(
		&self,
		account_id: EntityId,
		descriptor: ResetCardDescriptorDto,
		expected_revision: EntityRevision,
		idempotency_key: IdempotencyKey,
		dispatch_attempted: &AtomicBool,
	) -> Result<CompletedOneShot<ResetCardConsumeResponse>, ClientFailure> {
		let socket = self.connect().await?;
		let command_identity = format!("reset-card-use:{}", idempotency_key.as_str());
		let client_command_id = ClientCommandId::new(command_identity.clone())
			.map_err(|_| ClientFailure::ProtocolMalformed)?;
		let correlation_id =
			CorrelationId::new(command_identity).map_err(|_| ClientFailure::ProtocolMalformed)?;
		let command = ClientMessage::Command(CommandEnvelope {
			version: CURRENT_VERSION,
			client_command_id: client_command_id.clone(),
			idempotency_key: idempotency_key.clone(),
			expected_revision: Some(expected_revision),
			correlation_id,
			causation_id: None,
			payload: CommandPayload::ConsumeResetCard {
				account_id: account_id.clone(),
				descriptor,
			},
		});
		let mut socket = socket;

		dispatch_attempted.store(true, Ordering::Release);
		self.send(&mut socket, command).await?;

		let mut receipt_disposition = None;

		for _ in 0..MAX_INTERLEAVED_MESSAGES {
			match self.receive(&mut socket).await? {
				ServerMessage::CommandReceipt(receipt) => {
					self.verify_version_and_server(receipt.version, &receipt.server_id)?;

					if receipt_disposition.is_some()
						|| receipt.client_command_id != client_command_id
						|| receipt.idempotency_key != idempotency_key
						|| (receipt.disposition != ReceiptDisposition::Duplicate
							&& receipt.original_client_command_id != client_command_id)
					{
						return Err(ClientFailure::ProtocolMalformed);
					}

					receipt_disposition = Some(receipt.disposition);
				},
				ServerMessage::CommandResult(result) => {
					self.verify_version_and_server(result.version, &result.server_id)?;

					let Some(receipt_disposition) = receipt_disposition else {
						return Err(ClientFailure::ProtocolMalformed);
					};

					if result.client_command_id != client_command_id
						|| result.idempotency_key != idempotency_key
						|| (receipt_disposition == ReceiptDisposition::Refused
							&& result.outcome != CommandOutcome::Rejected)
					{
						return Err(ClientFailure::ProtocolMalformed);
					}

					let response = reset_card_consume_response(
						result,
						account_id,
						descriptor,
						expected_revision,
					);

					return response.map(|value| CompletedOneShot::new(value, socket));
				},
				ServerMessage::Event(event) =>
					self.verify_version_and_server(event.version, &event.server_id)?,
				ServerMessage::Refusal(refusal) => return Err(self.refusal_failure(refusal)),
				_ => return Err(ClientFailure::ProtocolMalformed),
			}
		}

		Err(ClientFailure::ProtocolBackpressure)
	}

	async fn connect(&self) -> Result<OneShotSocket, ClientFailure> {
		let local_transport =
			self.profile.local_transport.as_ref().ok_or(ClientFailure::RemoteTransportDisabled)?;
		let config = WebSocketConfig::default()
			.read_buffer_size(16 * 1_024)
			.write_buffer_size(16 * 1_024)
			.max_write_buffer_size(MAX_CLIENT_MESSAGE_BYTES)
			.max_message_size(Some(MAX_CLIENT_MESSAGE_BYTES))
			.max_frame_size(Some(MAX_CLIENT_MESSAGE_BYTES));
		let stream = time::timeout(self.timeout, local_transport.connect())
			.await
			.map_err(|_| ClientFailure::ProtocolTimeout)?
			.map_err(map_local_transport_failure)?;
		let (mut socket, _) = time::timeout(
			self.timeout,
			tokio_tungstenite::client_async_with_config(LOCAL_WEBSOCKET_URI, stream, Some(config)),
		)
		.await
		.map_err(|_| ClientFailure::ProtocolTimeout)?
		.map_err(map_connect_error)?;

		self.send(
			&mut socket,
			ClientMessage::Hello(ClientHello {
				version: CURRENT_VERSION,
				expected_server_id: Some(self.profile.expected_server_id.clone()),
				resume: None,
			}),
		)
		.await?;

		let welcome = match self.receive(&mut socket).await? {
			ServerMessage::Welcome(welcome) => welcome,
			ServerMessage::Refusal(refusal) => return Err(self.refusal_failure(refusal)),
			_ => return Err(ClientFailure::ProtocolMalformed),
		};

		self.verify_version_and_server(welcome.version, &welcome.server_id)?;

		for _ in 0..MAX_INTERLEAVED_MESSAGES {
			match self.receive(&mut socket).await? {
				ServerMessage::Snapshot(snapshot) => {
					self.verify_version_and_server(snapshot.version, &snapshot.server_id)?;

					return Ok(socket);
				},
				ServerMessage::Event(event) =>
					self.verify_version_and_server(event.version, &event.server_id)?,
				ServerMessage::Refusal(refusal) => return Err(self.refusal_failure(refusal)),
				_ => return Err(ClientFailure::ProtocolMalformed),
			}
		}

		Err(ClientFailure::ProtocolBackpressure)
	}

	async fn send<S>(&self, socket: &mut S, message: ClientMessage) -> Result<(), ClientFailure>
	where
		S: Sink<Message, Error = tokio_tungstenite::tungstenite::Error> + Unpin,
	{
		let encoded = serde_json::to_string(&message)
			.expect("typed bounded client message serialization cannot fail");

		time::timeout(self.timeout, socket.send(Message::Text(encoded.into())))
			.await
			.map_err(|_| ClientFailure::ProtocolTimeout)?
			.map_err(|_| ClientFailure::ProtocolDisconnected)
	}

	async fn receive<S>(&self, socket: &mut S) -> Result<ServerMessage, ClientFailure>
	where
		S: Stream<Item = Result<Message, tokio_tungstenite::tungstenite::Error>> + Unpin,
	{
		loop {
			let message = time::timeout(self.timeout, socket.next())
				.await
				.map_err(|_| ClientFailure::ProtocolTimeout)?
				.ok_or(ClientFailure::ProtocolDisconnected)?
				.map_err(map_receive_error)?;

			match message {
				Message::Text(text) => {
					return serde_json::from_str(&text)
						.map_err(|_| ClientFailure::ProtocolMalformed);
				},
				Message::Ping(_) | Message::Pong(_) => {},
				Message::Close(_) => return Err(ClientFailure::ProtocolDisconnected),
				Message::Binary(_) | Message::Frame(_) => {
					return Err(ClientFailure::ProtocolMalformed);
				},
			}
		}
	}

	fn verify_version_and_server(
		&self,
		version: ProtocolVersion,
		server_id: &ServerId,
	) -> Result<(), ClientFailure> {
		if server_id != &self.profile.expected_server_id {
			return Err(ClientFailure::ServerIdentityMismatch);
		}
		if version != CURRENT_VERSION {
			return Err(version_failure(version));
		}

		Ok(())
	}

	fn refusal_failure(&self, refusal: RefusalEnvelope) -> ClientFailure {
		if refusal.server_id != self.profile.expected_server_id {
			ClientFailure::ServerIdentityMismatch
		} else {
			map_refusal(refusal.refusal)
		}
	}
}

/// Short-lived local client for the daemon-owned memory-only account-login service.
pub struct AccountLoginClient {
	transport: ResetCardClient,
}
impl AccountLoginClient {
	/// Build a client that never uses the retained-session or client-cache path.
	pub const fn new(profile: ClientProfile) -> Self {
		Self { transport: ResetCardClient::new(profile) }
	}

	/// Start or idempotently read one exact daemon-owned login session.
	pub async fn start(
		&self,
		start: AccountLoginStart,
	) -> Result<AccountLoginStatus, ClientFailure> {
		self.exchange(
			"decodex-account-login-start",
			AccountLoginRequest::Start { start: Box::new(start) },
		)
		.await
	}

	/// Read one daemon-lifetime login status without retaining it in a client cache.
	pub async fn status(&self, session_id: EntityId) -> Result<AccountLoginStatus, ClientFailure> {
		self.exchange("decodex-account-login-status", AccountLoginRequest::Status { session_id })
			.await
	}

	/// Cancel one session and wait for daemon-owned terminal cleanup.
	pub async fn cancel(&self, session_id: EntityId) -> Result<AccountLoginStatus, ClientFailure> {
		self.exchange("decodex-account-login-cancel", AccountLoginRequest::Cancel { session_id })
			.await
	}

	async fn exchange(
		&self,
		request_identity: &'static str,
		request: AccountLoginRequest,
	) -> Result<AccountLoginStatus, ClientFailure> {
		self.transport.require_local_profile()?;

		if request.validate().is_err() {
			return Err(ClientFailure::ProtocolMalformed);
		}

		let completed =
			time::timeout(self.transport.timeout, self.exchange_inner(request_identity, request))
				.await
				.map_err(|_| ClientFailure::ProtocolTimeout)??;

		close_one_shot_socket(completed.socket).await;

		Ok(completed.value)
	}

	async fn exchange_inner(
		&self,
		request_identity: &'static str,
		request: AccountLoginRequest,
	) -> Result<CompletedOneShot<AccountLoginStatus>, ClientFailure> {
		let expected_session_id = request.session_id().clone();
		let socket = self.transport.connect().await?;
		let request_id = QueryId::new(request_identity)
			.expect("fixed account-login request identity is bounded and nonempty");
		let mut socket = socket;

		self.transport
			.send(
				&mut socket,
				ClientMessage::AccountLogin(AccountLoginRequestEnvelope {
					version: CURRENT_VERSION,
					request_id: request_id.clone(),
					request,
				}),
			)
			.await?;

		for _ in 0..MAX_INTERLEAVED_MESSAGES {
			match self.transport.receive(&mut socket).await? {
				ServerMessage::AccountLogin(response) => {
					self.transport
						.verify_version_and_server(response.version, &response.server_id)?;

					if response.request_id != request_id
						|| response.status.session_id != expected_session_id
						|| response.status.validate().is_err()
					{
						return Err(ClientFailure::ProtocolMalformed);
					}

					return Ok(CompletedOneShot::new(response.status, socket));
				},
				ServerMessage::Event(event) =>
					self.transport.verify_version_and_server(event.version, &event.server_id)?,
				ServerMessage::Refusal(refusal) => {
					return Err(self.transport.refusal_failure(refusal));
				},
				_ => return Err(ClientFailure::ProtocolMalformed),
			}
		}

		Err(ClientFailure::ProtocolBackpressure)
	}
}

/// Verified response to one versioned daemon-owned account command.
#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(tag = "outcome", content = "data", rename_all = "snake_case")]
pub enum AccountCommandResponse {
	/// The exact logical command completed or replayed its durable public result.
	Applied {
		/// Entity revision committed by the command.
		entity_revision: EntityRevision,
		/// Typed exact command result.
		result: Box<ResultPayload>,
	},
	/// A typed deterministic guard rejected the logical command.
	Rejected {
		/// Stable deterministic rejection.
		error: CommandError,
	},
	/// A send was attempted, so local transport failure cannot prove non-dispatch.
	PotentiallyDispatched {
		/// Sanitized local transport failure.
		failure: ClientFailure,
	},
}

/// Same-UID V2.17 client for daemon-owned account queries and lifecycle commands.
pub struct AccountClient {
	transport: ResetCardClient,
}
impl AccountClient {
	/// Build a local account client with the bounded account-operation deadline.
	pub const fn new(profile: ClientProfile) -> Self {
		Self { transport: ResetCardClient::new(profile) }
	}

	/// Read the canonical account skeleton and routing controls.
	pub async fn list(&self) -> Result<AccountsResult, ClientFailure> {
		self.transport.require_local_profile()?;

		let completed = time::timeout(
			CLIENT_TIMEOUT,
			self.transport.query_inner("decodex-accounts-list", QueryPayload::ListAccounts),
		)
		.await
		.map_err(|_| ClientFailure::ProtocolTimeout)??;

		close_one_shot_socket(completed.socket).await;

		let payload = completed.value;

		match payload {
			QueryResultPayload::Accounts(result) => Ok(result),
			_ => Err(ClientFailure::ProtocolMalformed),
		}
	}

	/// Inspect one exact account row without provider inventory work.
	pub async fn inspect(
		&self,
		account_id: EntityId,
	) -> Result<AccountInspectResult, ClientFailure> {
		self.transport.require_local_profile()?;

		let expected = account_id.clone();
		let completed = time::timeout(
			CLIENT_TIMEOUT,
			self.transport.query_inner(
				"decodex-account-inspect",
				QueryPayload::InspectAccount { account_id },
			),
		)
		.await
		.map_err(|_| ClientFailure::ProtocolTimeout)??;

		close_one_shot_socket(completed.socket).await;

		let payload = completed.value;

		match payload {
			QueryResultPayload::Account(result) => {
				if matches!(&result, AccountInspectResult::Available(account) if account.account_id != expected)
				{
					Err(ClientFailure::ProtocolMalformed)
				} else {
					Ok(result)
				}
			},
			_ => Err(ClientFailure::ProtocolMalformed),
		}
	}

	/// Read exact-revision recovery information without starting provider work.
	pub async fn recovery(
		&self,
		account_id: EntityId,
		account_revision: EntityRevision,
	) -> Result<AccountRecoveryResult, ClientFailure> {
		self.transport.require_local_profile()?;

		let expected = account_id.clone();
		let completed = time::timeout(
			CLIENT_TIMEOUT,
			self.transport.query_inner(
				"decodex-account-recovery",
				QueryPayload::GetAccountRecovery { account_id, account_revision },
			),
		)
		.await
		.map_err(|_| ClientFailure::ProtocolTimeout)??;

		close_one_shot_socket(completed.socket).await;

		match completed.value {
			QueryResultPayload::AccountRecovery(result)
				if result.valid_for(&expected, account_revision) =>
				Ok(result),
			_ => Err(ClientFailure::ProtocolMalformed),
		}
	}

	/// Read one requested notification or the latest receipt for its account and purpose.
	pub async fn recovery_nudge_status(
		&self,
		account_id: EntityId,
		action: AccountRecoveryAction,
		operation_key: Option<IdempotencyKey>,
	) -> Result<AccountRecoveryNudgeResult, ClientFailure> {
		self.transport.require_local_profile()?;

		let completed = time::timeout(
			CLIENT_TIMEOUT,
			self.transport.query_inner(
				"decodex-account-notification-status",
				QueryPayload::GetAccountRecoveryNudge {
					account_id: account_id.clone(),
					action,
					operation_key: operation_key.clone(),
				},
			),
		)
		.await
		.map_err(|_| ClientFailure::ProtocolTimeout)??;

		close_one_shot_socket(completed.socket).await;

		let QueryResultPayload::AccountRecoveryNudge(result) = completed.value else {
			return Err(ClientFailure::ProtocolMalformed);
		};

		if let AccountRecoveryNudgeResult::Found(operation) = &result
			&& (operation.account_id != account_id
				|| operation.action != action
				|| operation.account_revision.0 == 0
				|| operation.account_revision.0 > i64::MAX as u64
				|| operation.reserved_at_unix_micros <= 0
				|| operation_key.as_ref().is_some_and(|key| key != &operation.operation_key))
		{
			return Err(ClientFailure::ProtocolMalformed);
		}

		Ok(result)
	}

	/// Send one explicitly selected notification with a stable durable operation key.
	/// Uncertain delivery is read back with recovery_nudge_status; never retry with a new key
	/// automatically.
	pub async fn send_recovery_nudge(
		&self,
		source: AccountRecoveryResult,
		action: AccountRecoveryAction,
		operation_key: IdempotencyKey,
	) -> Result<AccountCommandResponse, ClientFailure> {
		if !source.allows_nudge(action) {
			return Err(ClientFailure::ProtocolMalformed);
		}

		let revision = source.account_revision;

		self.execute(
			CommandPayload::SendAccountRecoveryNudge { source: Box::new(source), action },
			Some(revision),
			operation_key,
		)
		.await
	}

	/// Prepare one explicitly selected recovery action without sending its effect.
	pub async fn prepare_recovery(
		&self,
		source: AccountRecoveryResult,
		action: AccountRecoveryAction,
	) -> Result<AccountRecoveryPreparation, ClientFailure> {
		self.transport.require_local_profile()?;

		let completed = time::timeout(
			CLIENT_TIMEOUT,
			self.transport.query_inner(
				"decodex-prepare-account-recovery",
				QueryPayload::PrepareAccountRecovery { source: Box::new(source.clone()), action },
			),
		)
		.await
		.map_err(|_| ClientFailure::ProtocolTimeout)??;

		close_one_shot_socket(completed.socket).await;

		match completed.value {
			QueryResultPayload::AccountRecoveryPreparation(result)
				if result.valid_for(&source, action) =>
				Ok(result),
			_ => Err(ClientFailure::ProtocolMalformed),
		}
	}

	/// Observe one bounded provider profile independently from Reset Card inventory.
	pub async fn profile(
		&self,
		account_id: EntityId,
		include_email: bool,
	) -> Result<AccountProfileResult, ClientFailure> {
		self.transport.require_local_profile()?;

		let expected = account_id.clone();
		let completed = time::timeout(
			CLIENT_TIMEOUT,
			self.transport.query_inner(
				"decodex-account-profile",
				QueryPayload::GetAccountProfile { account_id, include_email },
			),
		)
		.await
		.map_err(|_| ClientFailure::ProtocolTimeout)??;

		close_one_shot_socket(completed.socket).await;

		let payload = completed.value;

		match payload {
			QueryResultPayload::AccountProfile(result) => {
				let matches = match &result {
					AccountProfileResult::Current(profile)
					| AccountProfileResult::Cached { profile, .. } =>
						profile.account_id == expected
							&& (include_email
								|| matches!(profile.email, AccountProfileEmailDto::Redacted)),
					AccountProfileResult::Unavailable { email, .. } =>
						include_email || matches!(email, AccountProfileEmailDto::Redacted),
				};

				if matches { Ok(result) } else { Err(ClientFailure::ProtocolMalformed) }
			},
			_ => Err(ClientFailure::ProtocolMalformed),
		}
	}

	/// Evaluate fixed or balanced initial selection without creating work.
	pub async fn initial_selection(&self) -> Result<AccountInitialSelectionResult, ClientFailure> {
		self.transport.require_local_profile()?;

		let completed = time::timeout(
			self.transport.timeout,
			self.transport.query_inner(
				"decodex-account-initial-selection",
				QueryPayload::GetInitialAccountSelection,
			),
		)
		.await
		.map_err(|_| ClientFailure::ProtocolTimeout)??;

		close_one_shot_socket(completed.socket).await;

		let payload = completed.value;

		match payload {
			QueryResultPayload::InitialAccountSelection(result) => Ok(result),
			_ => Err(ClientFailure::ProtocolMalformed),
		}
	}

	/// Read the normal shared Codex auth projection without exposing credentials.
	pub async fn codex_auth_projection(&self) -> Result<CodexAuthProjectionResult, ClientFailure> {
		self.transport.require_local_profile()?;

		let completed = time::timeout(
			CLIENT_TIMEOUT,
			self.transport
				.query_inner("decodex-codex-auth-projection", QueryPayload::GetCodexAuthProjection),
		)
		.await
		.map_err(|_| ClientFailure::ProtocolTimeout)??;

		close_one_shot_socket(completed.socket).await;

		let payload = completed.value;

		match payload {
			QueryResultPayload::CodexAuthProjection(result) => Ok(result),
			_ => Err(ClientFailure::ProtocolMalformed),
		}
	}

	/// Read the pending shared Codex sign-in request owned by the local service.
	pub async fn deferred_codex_account_switch(
		&self,
	) -> Result<Option<DeferredCodexAccountSwitchDto>, ClientFailure> {
		self.transport.require_local_profile()?;
		let completed = time::timeout(
			CLIENT_TIMEOUT,
			self.transport.query_inner(
				"decodex-deferred-codex-account-switch",
				QueryPayload::GetDeferredCodexAccountSwitch,
			),
		)
		.await
		.map_err(|_| ClientFailure::ProtocolTimeout)??;
		close_one_shot_socket(completed.socket).await;
		match completed.value {
			QueryResultPayload::DeferredCodexAccountSwitch(result) => Ok(result),
			_ => Err(ClientFailure::ProtocolMalformed),
		}
	}

	/// Wait until daemon-owned account observations advance or return one bounded heartbeat.
	pub async fn wait_for_observation(
		&self,
		after_generation: u64,
	) -> Result<AccountObservationSignal, ClientFailure> {
		self.wait_for_observation_inner(after_generation, false).await
	}

	/// Ask the daemon to coalesce one observation round, then wait for its semantic generation.
	pub async fn request_observation_refresh(
		&self,
		after_generation: u64,
	) -> Result<AccountObservationSignal, ClientFailure> {
		self.wait_for_observation_inner(after_generation, true).await
	}

	async fn wait_for_observation_inner(
		&self,
		after_generation: u64,
		request_refresh: bool,
	) -> Result<AccountObservationSignal, ClientFailure> {
		self.transport.require_local_profile()?;

		let completed = time::timeout(
			self.transport.timeout,
			self.transport.query_inner(
				"decodex-account-observation-wait",
				QueryPayload::WaitForAccountObservation {
					after_generation,
					request_refresh: request_refresh.then_some(true),
				},
			),
		)
		.await
		.map_err(|_| ClientFailure::ProtocolTimeout)??;

		close_one_shot_socket(completed.socket).await;

		let payload = completed.value;

		match payload {
			QueryResultPayload::AccountObservation(signal) => Ok(signal),
			_ => Err(ClientFailure::ProtocolMalformed),
		}
	}

	/// Switch the shared Codex sign-in through the Account Service.
	pub async fn switch_codex_account(
		&self,
		account_id: EntityId,
		idempotency_key: IdempotencyKey,
	) -> Result<AccountCommandResponse, ClientFailure> {
		self.switch_codex_account_with_confirmation(account_id, None, idempotency_key).await
	}

	/// Switch with the confirmation from a previous refusal for this target and sign-in.
	pub async fn switch_codex_account_with_confirmation(
		&self,
		account_id: EntityId,
		replace_shared_login: Option<Sha256Digest>,
		idempotency_key: IdempotencyKey,
	) -> Result<AccountCommandResponse, ClientFailure> {
		self.execute(
			CommandPayload::SwitchCodexAccount { account_id, replace_shared_login },
			None,
			idempotency_key,
		)
		.await
	}

	/// Replace the complete deterministic account order under one routing-control revision.
	pub async fn set_account_order(
		&self,
		order: Vec<EntityId>,
		expected_routing_revision: EntityRevision,
		idempotency_key: IdempotencyKey,
	) -> Result<AccountCommandResponse, ClientFailure> {
		self.execute(
			CommandPayload::SetAccountOrder { order },
			Some(expected_routing_revision),
			idempotency_key,
		)
		.await
	}

	/// Execute one exact-current lifecycle command exactly once on one connection.
	pub async fn execute(
		&self,
		payload: CommandPayload,
		expected_revision: Option<EntityRevision>,
		idempotency_key: IdempotencyKey,
	) -> Result<AccountCommandResponse, ClientFailure> {
		self.transport.require_local_profile()?;

		if !matches!(
			&payload,
			CommandPayload::SendAccountRecoveryNudge { .. }
				| CommandPayload::EnrollAccountFromSharedCodex { .. }
				| CommandPayload::ImportAccountCredentialFile { .. }
				| CommandPayload::SetAccountEnabled { .. }
				| CommandPayload::LogoutAccount { .. }
				| CommandPayload::SwitchCodexAccount { .. }
				| CommandPayload::DeferCodexAccountSwitch { .. }
				| CommandPayload::CancelDeferredCodexAccountSwitch { .. }
				| CommandPayload::SetAccountOrder { .. }
				| CommandPayload::RefreshAccount { .. }
				| CommandPayload::RecoverAccountOperation { .. }
		) {
			return Err(ClientFailure::ProtocolMalformed);
		}

		let dispatch_attempted = AtomicBool::new(false);
		let result = time::timeout(
			self.transport.timeout,
			self.execute_inner(payload, expected_revision, idempotency_key, &dispatch_attempted),
		)
		.await;
		let result = match result {
			Ok(Ok(completed)) => {
				close_one_shot_socket(completed.socket).await;

				Ok(completed.value)
			},
			Ok(Err(failure)) => Err(failure),
			Err(_) => Err(ClientFailure::ProtocolTimeout),
		};

		match result {
			Ok(response) => Ok(response),
			Err(failure) if dispatch_attempted.load(Ordering::Acquire) =>
				Ok(AccountCommandResponse::PotentiallyDispatched { failure }),
			Err(failure) => Err(failure),
		}
	}

	async fn execute_inner(
		&self,
		payload: CommandPayload,
		expected_revision: Option<EntityRevision>,
		idempotency_key: IdempotencyKey,
		dispatch_attempted: &AtomicBool,
	) -> Result<CompletedOneShot<AccountCommandResponse>, ClientFailure> {
		let socket = self.transport.connect().await?;
		let client_command_id = ClientCommandId::new(idempotency_key.as_str().to_owned())
			.map_err(|_| ClientFailure::ProtocolMalformed)?;
		let correlation_id = CorrelationId::new(idempotency_key.as_str().to_owned())
			.map_err(|_| ClientFailure::ProtocolMalformed)?;
		let command = ClientMessage::Command(CommandEnvelope {
			version: CURRENT_VERSION,
			client_command_id: client_command_id.clone(),
			idempotency_key: idempotency_key.clone(),
			expected_revision,
			correlation_id,
			causation_id: None,
			payload: payload.clone(),
		});
		let mut socket = socket;

		dispatch_attempted.store(true, Ordering::Release);
		self.transport.send(&mut socket, command).await?;

		let mut receipt_disposition = None;

		for _ in 0..MAX_INTERLEAVED_MESSAGES {
			match self.transport.receive(&mut socket).await? {
				ServerMessage::CommandReceipt(receipt) => {
					self.transport
						.verify_version_and_server(receipt.version, &receipt.server_id)?;

					if receipt_disposition.is_some()
						|| receipt.client_command_id != client_command_id
						|| receipt.idempotency_key != idempotency_key
						|| (receipt.disposition != ReceiptDisposition::Duplicate
							&& receipt.original_client_command_id != client_command_id)
					{
						return Err(ClientFailure::ProtocolMalformed);
					}

					receipt_disposition = Some(receipt.disposition);
				},
				ServerMessage::CommandResult(result) => {
					self.transport.verify_version_and_server(result.version, &result.server_id)?;

					let Some(disposition) = receipt_disposition else {
						return Err(ClientFailure::ProtocolMalformed);
					};

					if result.client_command_id != client_command_id
						|| result.idempotency_key != idempotency_key
						|| (disposition == ReceiptDisposition::Refused
							&& result.outcome != CommandOutcome::Rejected)
					{
						return Err(ClientFailure::ProtocolMalformed);
					}

					let response = match (
						result.outcome,
						result.entity_revision,
						result.payload,
						result.error,
					) {
						(CommandOutcome::Succeeded, Some(entity_revision), Some(result), None)
							if account_result_matches(&payload, entity_revision, &result)
								&& !matches!(&result, ResultPayload::AccountRecoveryNudge { operation_key, .. } if operation_key != &idempotency_key)
								&& !matches!(&result, ResultPayload::DeferredCodexAccountSwitchChanged { pending: Some(pending) } if pending.request_id != idempotency_key) =>
							Ok(AccountCommandResponse::Applied {
								entity_revision,
								result: Box::new(result),
							}),
						(CommandOutcome::Rejected, None, None, Some(error))
							if !matches!(error, CommandError::AcceptanceUnknown) =>
							Ok(AccountCommandResponse::Rejected { error }),
						(
							CommandOutcome::AcceptanceUnknown,
							None,
							None,
							Some(CommandError::AcceptanceUnknown),
						) => Ok(AccountCommandResponse::PotentiallyDispatched {
							failure: ClientFailure::ApplicationAcceptanceUnknown,
						}),
						_ => Err(ClientFailure::ProtocolMalformed),
					};

					return response.map(|value| CompletedOneShot::new(value, socket));
				},
				ServerMessage::Event(event) =>
					self.transport.verify_version_and_server(event.version, &event.server_id)?,
				ServerMessage::Refusal(refusal) => {
					return Err(self.transport.refusal_failure(refusal));
				},
				_ => return Err(ClientFailure::ProtocolMalformed),
			}
		}

		Err(ClientFailure::ProtocolBackpressure)
	}
}

/// Closed client-side failures. External parser, socket, host, database, user,
/// and server-provided text cannot inhabit this type.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ClientFailure {
	/// The typed configuration file was absent.
	ConfigurationMissing,
	/// The client-visible configuration or profile was malformed.
	ConfigurationMalformed,
	/// The configuration schema version was unsupported.
	ConfigurationVersion,
	/// An explicitly selected profile was absent.
	ProfileMissing,
	/// The configuration root or private file boundary was unsafe.
	UnsafeHostPath,
	/// A local profile had neither a pin nor a readable stable host identity.
	ServerIdentityUnavailable,
	/// Reset-card operations are unavailable for remote profiles.
	RemoteMutationUnsupported,
	/// Durable local policy disables the local endpoint.
	LocalTransportDisabled,
	/// The selected remote transport remains outside this implementation.
	RemoteTransportDisabled,
	/// The platform has no accepted kernel peer-identity implementation.
	LocalTransportUnsupported,
	/// The local directory, lock, socket, or captured identity is unsafe.
	UnsafeLocalEndpoint,
	/// The kernel did not provide an unambiguous local peer identity.
	LocalPeerIdentityUnavailable,
	/// The process or connected peer does not match the configured service UID.
	LocalPeerUidMismatch,
	/// No usable daemon WebSocket connection was established or retained.
	ProtocolDisconnected,
	/// A bounded connection or response deadline elapsed.
	ProtocolTimeout,
	/// The server used a different protocol generation.
	ServiceVersionMismatch,
	/// The server did not match the selected stable identity pin.
	ServerIdentityMismatch,
	/// A server response was not a valid expected typed envelope.
	ProtocolMalformed,
	/// The server refused message ordering or query availability.
	ProtocolViolation,
	/// The bounded message allowance was exhausted.
	ProtocolBackpressure,
	/// The daemon could not establish whether application acceptance committed.
	ApplicationAcceptanceUnknown,
}
impl Display for ClientFailure {
	fn fmt(&self, formatter: &mut Formatter<'_>) -> std::fmt::Result {
		formatter.write_str(match self {
			Self::ConfigurationMissing => "configuration is missing",
			Self::ConfigurationMalformed => "configuration is malformed",
			Self::ConfigurationVersion => "configuration version is unsupported",
			Self::ProfileMissing => "selected profile is missing",
			Self::UnsafeHostPath => "client configuration path is unsafe",
			Self::ServerIdentityUnavailable => "stable server identity is unavailable",
			Self::RemoteMutationUnsupported =>
				"reset-card operations require a local pinned profile",
			Self::LocalTransportDisabled => "local daemon transport is disabled",
			Self::RemoteTransportDisabled => "remote daemon transport is disabled",
			Self::LocalTransportUnsupported =>
				"local daemon transport is unsupported on this platform",
			Self::UnsafeLocalEndpoint => "local daemon endpoint is unsafe",
			Self::LocalPeerIdentityUnavailable => "local daemon peer identity is unavailable",
			Self::LocalPeerUidMismatch => "local daemon peer UID does not match",
			Self::ProtocolDisconnected => "daemon protocol is disconnected",
			Self::ProtocolTimeout => "daemon protocol timed out",
			Self::ServiceVersionMismatch => "service_version_mismatch",
			Self::ServerIdentityMismatch => "stable server identity does not match",
			Self::ProtocolMalformed => "daemon protocol response is malformed",
			Self::ProtocolViolation => "daemon refused the protocol operation",
			Self::ProtocolBackpressure => "daemon protocol backpressure limit was reached",
			Self::ApplicationAcceptanceUnknown =>
				"daemon could not establish whether application acceptance committed",
		})
	}
}
impl std::error::Error for ClientFailure {}

struct CompletedOneShot<T> {
	value: T,
	socket: OneShotSocket,
}
impl<T> CompletedOneShot<T> {
	const fn new(value: T, socket: OneShotSocket) -> Self {
		Self { value, socket }
	}
}

fn agent_action_work_id(action: &AgentActionDto) -> &EntityId {
	match action {
		AgentActionDto::CreateAssistant { agent_id }
		| AgentActionDto::ManageAssistant { agent_id, .. }
		| AgentActionDto::ScheduleWake { agent_id, .. }
		| AgentActionDto::CancelWake { agent_id, .. } => agent_id,
		AgentActionDto::ManageWork { agent_id, .. } => agent_id,
		AgentActionDto::SetReviewDetails { settings_id, .. } => settings_id,
		AgentActionDto::SetProjectLead { project_id, .. } => project_id,
		AgentActionDto::AddProject { project_id, .. }
		| AgentActionDto::DeleteProject { project_id } => project_id,
		AgentActionDto::ArchiveNativeThread { thread_id }
		| AgentActionDto::DeleteNativeThread { thread_id }
		| AgentActionDto::RegisterNativeThread { thread_id, .. }
		| AgentActionDto::SetThreadPinned { thread_id, .. } => thread_id,
		AgentActionDto::NewConversation { work_id, .. }
		| AgentActionDto::RestoreChatFolder { work_id, .. }
		| AgentActionDto::CloseSideChat { work_id, .. }
		| AgentActionDto::DiscardEmptyWork { work_id } => work_id,
		AgentActionDto::AcknowledgeAppUiCall { work_id, .. } => work_id,
		AgentActionDto::OpenSideChat { target_work_id, .. }
		| AgentActionDto::ForkPromptEdit { target_work_id, .. } => target_work_id,
		AgentActionDto::ConfirmAppUiTool { request, .. } => &request.work_id,
		AgentActionDto::UploadPromptInput { upload, .. }
		| AgentActionDto::CompletePromptInputUpload { upload } => &upload.work_id,
		AgentActionDto::SendPromptInput { work_id, .. }
		| AgentActionDto::SetLiveModel { work_id, .. } => work_id,
		AgentActionDto::SelectPermissions { work_id, .. } => work_id,
		AgentActionDto::SetTaskModel { work_id, .. } => work_id,
		AgentActionDto::SetHookSetting { work_id, .. }
		| AgentActionDto::SetAppToolExposure { work_id, .. }
		| AgentActionDto::AcknowledgePromptEditDraft { work_id, .. }
		| AgentActionDto::PreparePromptEdit { work_id, .. }
		| AgentActionDto::ConfirmPromptEdit { work_id, .. }
		| AgentActionDto::RecoverPromptFork { work_id, .. }
		| AgentActionDto::RecoverPromptEdit { work_id, .. }
		| AgentActionDto::GenerateSample { work_id, .. }
		| AgentActionDto::CancelSample { work_id, .. }
		| AgentActionDto::GenerateRecap { work_id, .. }
		| AgentActionDto::CancelRecap { work_id, .. }
		| AgentActionDto::SetThreadReadState { work_id, .. }
		| AgentActionDto::EditNativeGoal { work_id, .. }
		| AgentActionDto::SetVoicePreference { work_id, .. }
		| AgentActionDto::SetSearchPreference { work_id, .. }
		| AgentActionDto::SetContextPreference { work_id, .. } => work_id,
		AgentActionDto::Start(start) | AgentActionDto::StartConfigured { start, .. } =>
			&start.root_id,
		AgentActionDto::Send { root_id, .. } | AgentActionDto::SendConfigured { root_id, .. } =>
			root_id,
		AgentActionDto::CancelCapacityRetry { work_id, .. }
		| AgentActionDto::RetryInput { work_id, .. }
		| AgentActionDto::NativeAgentInput { work_id, .. }
		| AgentActionDto::PrepareNativeAgent { work_id, .. }
		| AgentActionDto::ArchiveConversation { work_id, .. }
		| AgentActionDto::DeleteConversation { work_id, .. }
		| AgentActionDto::Interrupt { work_id, .. }
		| AgentActionDto::Respond { work_id, .. }
		| AgentActionDto::RespondWithRequestedDecision { work_id, .. }
		| AgentActionDto::AutomationResult { work_id, .. }
		| AgentActionDto::Steer { work_id, .. }
		| AgentActionDto::AnswerQuestion { work_id, .. }
		| AgentActionDto::SkipQuestion { work_id, .. }
		| AgentActionDto::ContinueMisalignment { work_id, .. }
		| AgentActionDto::ApproveGuardianDenial { work_id, .. }
		| AgentActionDto::RestoreArchivedThread { work_id, .. }
		| AgentActionDto::DeleteArchivedThread { work_id, .. }
		| AgentActionDto::AddResourceLink { work_id, .. }
		| AgentActionDto::RemoveResource { work_id, .. } => work_id,
	}
}

fn account_result_matches(
	command: &CommandPayload,
	entity_revision: EntityRevision,
	result: &ResultPayload,
) -> bool {
	if entity_revision.0 == 0 {
		return false;
	}

	match (command, result) {
		(
			CommandPayload::SendAccountRecoveryNudge { source, .. },
			ResultPayload::AccountRecoveryNudge { account_id, .. },
		) => account_id == &source.account_id && entity_revision == source.account_revision,

		(
			CommandPayload::EnrollAccountFromSharedCodex { account_id, .. },
			ResultPayload::AccountChanged { account },
		)
		| (
			CommandPayload::ImportAccountCredentialFile { account_id, .. },
			ResultPayload::AccountChanged { account },
		)
		| (
			CommandPayload::SetAccountEnabled { account_id, .. },
			ResultPayload::AccountChanged { account },
		)
		| (
			CommandPayload::RefreshAccount { account_id, .. },
			ResultPayload::AccountChanged { account },
		) => account_id == &account.account_id && entity_revision == account.account_revision,
		(
			CommandPayload::EnrollAccountFromSharedCodex { account_id, .. }
			| CommandPayload::ImportAccountCredentialFile { account_id, .. },
			ResultPayload::AccountRestored { requested_account_id, account },
		) =>
			account_id == requested_account_id
				&& account.account_id != *requested_account_id
				&& entity_revision == account.account_revision,
		(
			CommandPayload::LogoutAccount { account_id, .. },
			ResultPayload::AccountLoggedOut { account_id: result_id, tombstone_revision },
		) => account_id == result_id && *tombstone_revision == entity_revision,
		(
			CommandPayload::SwitchCodexAccount { account_id, .. },
			ResultPayload::CodexAccountSwitched { account, .. },
		) => account.account_id == *account_id && account.account_revision == entity_revision,
		(
			CommandPayload::DeferCodexAccountSwitch { account_id },
			ResultPayload::DeferredCodexAccountSwitchChanged { pending: Some(pending) },
		) => pending.account_id == *account_id,
		(
			CommandPayload::CancelDeferredCodexAccountSwitch { .. },
			ResultPayload::DeferredCodexAccountSwitchChanged { pending: None },
		) => true,
		(
			CommandPayload::SetAccountOrder { order },
			ResultPayload::AccountRoutingChanged { routing },
		) => routing.revision == entity_revision && routing.order.as_slice() == order.as_slice(),
		(
			CommandPayload::RecoverAccountOperation { operation_id, .. },
			ResultPayload::AccountOperationRecovered { operation_id: result_id, .. },
		) => operation_id == result_id,
		_ => false,
	}
}

fn server_id(identity: &ServerIdentity) -> Result<ServerId, ClientFailure> {
	ServerId::new(identity.as_str()).map_err(|_| ClientFailure::ServerIdentityUnavailable)
}

fn map_root_error(error: PathError) -> ClientFailure {
	match error {
		PathError::HomeUnavailable => ClientFailure::ConfigurationMissing,
		_ => ClientFailure::UnsafeHostPath,
	}
}

fn map_config_error(error: ConfigError) -> ClientFailure {
	match error {
		ConfigError::UnsupportedVersion => ClientFailure::ConfigurationVersion,
		ConfigError::MissingProfile => ClientFailure::ProfileMissing,
		ConfigError::Path(PathError::Io { kind: ErrorKind::NotFound, .. }) =>
			ClientFailure::ConfigurationMissing,
		ConfigError::Path(_) => ClientFailure::UnsafeHostPath,
		_ => ClientFailure::ConfigurationMalformed,
	}
}

fn map_identity_error(error: ConfigError) -> ClientFailure {
	match error {
		ConfigError::Path(PathError::Io { kind: ErrorKind::NotFound, .. })
		| ConfigError::InvalidServerIdentity => ClientFailure::ServerIdentityUnavailable,
		ConfigError::Path(_) => ClientFailure::UnsafeHostPath,
		_ => ClientFailure::ServerIdentityUnavailable,
	}
}

fn map_local_transport_failure(failure: LocalTransportRefusal) -> ClientFailure {
	match failure {
		LocalTransportRefusal::Disabled => ClientFailure::LocalTransportDisabled,
		LocalTransportRefusal::InvalidPolicy | LocalTransportRefusal::ConfigurationUnavailable =>
			ClientFailure::ConfigurationMalformed,
		LocalTransportRefusal::UnsupportedPlatform => ClientFailure::LocalTransportUnsupported,
		LocalTransportRefusal::EffectiveUidMismatch | LocalTransportRefusal::PeerUidMismatch =>
			ClientFailure::LocalPeerUidMismatch,
		LocalTransportRefusal::UnsafeDirectory
		| LocalTransportRefusal::UnsafeEndpoint
		| LocalTransportRefusal::EndpointReplaced => ClientFailure::UnsafeLocalEndpoint,
		LocalTransportRefusal::PeerCredentialsUnavailable =>
			ClientFailure::LocalPeerIdentityUnavailable,
		LocalTransportRefusal::EndpointUnavailable | LocalTransportRefusal::EndpointInUse =>
			ClientFailure::ProtocolDisconnected,
	}
}

fn map_connect_error(error: tokio_tungstenite::tungstenite::Error) -> ClientFailure {
	match error {
		tokio_tungstenite::tungstenite::Error::Capacity(_) => ClientFailure::ProtocolBackpressure,
		tokio_tungstenite::tungstenite::Error::Protocol(_)
		| tokio_tungstenite::tungstenite::Error::Utf8(_)
		| tokio_tungstenite::tungstenite::Error::Http(_) => ClientFailure::ProtocolMalformed,
		_ => ClientFailure::ProtocolDisconnected,
	}
}

fn map_receive_error(error: tokio_tungstenite::tungstenite::Error) -> ClientFailure {
	match error {
		tokio_tungstenite::tungstenite::Error::Capacity(_) => ClientFailure::ProtocolBackpressure,
		tokio_tungstenite::tungstenite::Error::Protocol(_)
		| tokio_tungstenite::tungstenite::Error::Utf8(_) => ClientFailure::ProtocolMalformed,
		_ => ClientFailure::ProtocolDisconnected,
	}
}

fn map_refusal(refusal: Refusal) -> ClientFailure {
	match refusal {
		Refusal::ServiceVersionMismatch { .. } => ClientFailure::ServiceVersionMismatch,
		Refusal::ServerIdentityMismatch { .. } => ClientFailure::ServerIdentityMismatch,
		Refusal::ProtocolViolation { .. } => ClientFailure::ProtocolViolation,
		Refusal::Backpressure { .. } => ClientFailure::ProtocolBackpressure,
	}
}

fn version_failure(_version: ProtocolVersion) -> ClientFailure {
	ClientFailure::ServiceVersionMismatch
}

fn reset_card_consume_response(
	result: CommandResultEnvelope,
	account_id: EntityId,
	descriptor: ResetCardDescriptorDto,
	expected_revision: EntityRevision,
) -> Result<ResetCardConsumeResponse, ClientFailure> {
	match (result.outcome, result.entity_revision, result.payload, result.error) {
		(
			CommandOutcome::Succeeded,
			Some(entity_revision),
			Some(ResultPayload::ResetCardOperationAccepted {
				account_id: result_account_id,
				descriptor: result_descriptor,
				state,
			}),
			None,
		) if result_account_id == account_id
			&& result_descriptor == descriptor
			&& entity_revision == expected_revision =>
			Ok(ResetCardConsumeResponse::Accepted {
				account_id,
				descriptor,
				state,
				entity_revision,
			}),
		(
			CommandOutcome::Succeeded,
			Some(entity_revision),
			Some(ResultPayload::ResetCardConsumed {
				account_id: result_account_id,
				descriptor: result_descriptor,
				outcome,
			}),
			None,
		) if result_account_id == account_id
			&& result_descriptor == descriptor
			&& entity_revision == expected_revision =>
			Ok(ResetCardConsumeResponse::Accepted {
				account_id,
				descriptor,
				state: ResetCardOperationResult::Completed { outcome },
				entity_revision,
			}),
		(CommandOutcome::Rejected, None, None, Some(error))
			if !matches!(&error, CommandError::AcceptanceUnknown) =>
			Ok(ResetCardConsumeResponse::Rejected { error }),
		(CommandOutcome::AcceptanceUnknown, None, None, Some(CommandError::AcceptanceUnknown)) =>
			Ok(ResetCardConsumeResponse::PotentiallyDispatched {
				failure: ClientFailure::ApplicationAcceptanceUnknown,
			}),
		_ => Err(ClientFailure::ProtocolMalformed),
	}
}

async fn close_one_shot_socket(mut socket: OneShotSocket) {
	let close = async {
		if socket.send(Message::Close(None)).await.is_err() {
			return;
		}

		while let Some(message) = socket.next().await {
			match message {
				Ok(Message::Close(_)) | Err(_) => return,
				Ok(Message::Ping(payload)) => {
					if socket.send(Message::Pong(payload)).await.is_err() {
						return;
					}
				},
				Ok(Message::Pong(_)) => {},
				Ok(Message::Text(_) | Message::Binary(_) | Message::Frame(_)) => return,
			}
		}
	};
	// A completed application response remains authoritative if bounded cleanup fails.
	let _ = time::timeout(ONE_SHOT_CLOSE_TIMEOUT, close).await;
}

#[cfg(test)]
#[cfg(any(target_os = "linux", target_os = "macos"))]
mod tests {
	mod account_login;
	mod native_goal;
	mod prompt_edit;
	mod timeline;
	#[cfg(unix)] use std::os::unix::fs::PermissionsExt;
	use std::{fs, time::Duration};

	use futures_util::{SinkExt, StreamExt};
	use tempfile::TempDir;
	use tokio::{
		sync::{oneshot, watch},
		task::JoinHandle,
		time,
	};
	use tokio_tungstenite::{self, WebSocketStream, tungstenite::Message};

	use crate::{
		AGENT_APP_UI_CHUNK_BYTES, AGENT_APP_UI_RECEIPT_CHUNK_BYTES, AGENT_MEDIA_CHUNK_BYTES,
		AccountClient, AccountCommandResponse, AccountProfileDto, AccountProfileEmailDto,
		AccountProfileErrorDto, AccountProfileResult, AccountRecoveryAction, AccountRecoveryBanner,
		AccountRecoveryCta, AccountRecoveryNudgeOperation, AccountRecoveryNudgeResult,
		AccountRecoveryNudgeStatus, AccountRecoveryResult, AccountRecoveryState, AgentActionDto,
		AgentAppUiReceiptRequest, AgentAppUiReceiptResult, AgentAppUiRequest, AgentAppUiResult,
		AgentArchiveResult, AgentClient, AgentCommandResponse, AgentGuardianDetailResult,
		AgentGuardianReviewDto, AgentGuardianReviewsResult, AgentGuardianStatus,
		AgentGuardianSubmission, AgentHistoryEntryDto, AgentHistoryReceiptDto,
		AgentInputReceiptsResult, AgentLiveMessageDto, AgentMediaRequest, AgentMediaResult,
		AgentOutputResult, AgentRequestResult, AgentRequestText, AgentSteerIdentity,
		AgentSteerReceiptResult, AgentUsageEstimateResult, CURRENT_VERSION, Channel,
		ClientCommandId, ClientFailure, ClientMessage, ClientProfile, CommandError, CommandOutcome,
		CommandPayload, CommandReceipt, CommandResultEnvelope, ConversationWorkingDirectory,
		CorrelationId, Cursor, DoctorCheck, DoctorClient, DoctorComponent, DoctorIssue,
		DoctorReport, DoctorStatus, EntityId, EntityRevision, EventEnvelope, EventPayload,
		GUARDIAN_DETAIL_PAGE_BYTES, HistoryText, IdempotencyKey, InitialModelCatalogRequest,
		InitialModelCatalogResult, LocalTransportAuthority, LocalTransportStream,
		MAX_AGENT_APP_UI_BYTES, MAX_AGENT_APP_UI_RECEIPT_BYTES, MAX_AGENT_MEDIA_BYTES,
		McpAuthorizationUrl, McpLoginPhase, McpLoginRequest, McpLoginStatus, ModelCatalogPurpose,
		ProfileKind, ProtocolVersion, QueryEnvelope, QueryId, QueryPayload, QueryResultEnvelope,
		QueryResultPayload, ReceiptDisposition, ReconnectMode, Refusal, RefusalEnvelope,
		ResetCardClient, ResetCardConsumeResponse, ResetCardDescriptorDto,
		ResetCardOperationResult, ResultPayload, RetainedSession, RetainedSessionFailure, ServerId,
		ServerInstanceId, ServerMessage, ServerWelcome, SessionCancellation, SessionDelivery,
		SnapshotEnvelope, ThreadUsageEstimate, WireText,
	};
	use decodex_core::{DecodexRoot, LocalTrustPolicy, ServerIdentity};

	const SERVER_ID: &str = "018f0f9e-7b6e-4a31-8f4c-1d2e3f405162";

	fn typed(message: ServerMessage) -> Message {
		Message::Text(serde_json::to_string(&message).expect("test operation must succeed").into())
	}

	fn initial(server_id: &str) -> Vec<Message> {
		let server_id = ServerId::new(server_id).expect("test operation must succeed");

		vec![
			typed(ServerMessage::Welcome(ServerWelcome {
				version: CURRENT_VERSION,
				server_id: server_id.clone(),
				instance_id: None,
				cursor: Cursor(0),
				reconnect: ReconnectMode::Snapshot,
			})),
			typed(ServerMessage::Snapshot(SnapshotEnvelope {
				version: CURRENT_VERSION,
				server_id,
				cursor: Cursor(0),
				items: Vec::new(),
			})),
		]
	}

	fn report() -> DoctorReport {
		DoctorReport::new(
			ServerId::new(SERVER_ID).expect("test operation must succeed"),
			CURRENT_VERSION,
			DoctorComponent::ALL
				.into_iter()
				.map(|component| {
					DoctorCheck::new(component, DoctorStatus::Unavailable(DoctorIssue::NotProbed))
				})
				.collect(),
		)
		.expect("test operation must succeed")
	}

	fn profile_result(account_id: &str, email: AccountProfileEmailDto) -> AccountProfileResult {
		AccountProfileResult::Current(Box::new(AccountProfileDto {
			account_id: EntityId::new(account_id).expect("fixture account identity is bounded"),
			account_revision: EntityRevision(3),
			observed_at_unix_micros: 1_700_000_000_000_000,
			email,
			plan_type: Some(WireText::new("pro").expect("fixture plan is bounded")),
			display_name: Some(WireText::new("Iris").expect("fixture name is bounded")),
			username: None,
			lifetime_tokens: Some(10_000),
			peak_daily_tokens: None,
			longest_task_seconds: None,
			current_streak_days: None,
			longest_streak_days: None,
			daily_usage: Vec::new(),
		}))
	}

	fn notification_source() -> AccountRecoveryResult {
		AccountRecoveryResult {
			account_id: EntityId::new("40000000-0000-4000-8000-000000000001")
				.expect("notification fixture must be valid"),
			account_revision: EntityRevision(1),
			observed_at_unix_micros: Some(100),
			state: AccountRecoveryState::Current(Box::new(AccountRecoveryBanner {
				banner_type: WireText::new("limit").expect("notification fixture must be valid"),
				title: WireText::new("Limit").expect("notification fixture must be valid"),
				description: WireText::new("Description")
					.expect("notification fixture must be valid"),
				reset_at: None,
				model_slug: None,
				blocked_model_slug: None,
				fallback_model_slugs: Vec::new(),
				dismissible: false,
				actions: vec![AccountRecoveryCta {
					action: AccountRecoveryAction::NotifyOwner,
					label: WireText::new("Notify").expect("notification fixture must be valid"),
				}],
				request_url: None,
			})),
		}
	}

	fn result(report: DoctorReport) -> Message {
		typed(ServerMessage::QueryResult(QueryResultEnvelope {
			version: CURRENT_VERSION,
			server_id: ServerId::new(SERVER_ID).expect("test operation must succeed"),
			query_id: QueryId::new("decodex-cli-doctor").expect("test operation must succeed"),
			payload: QueryResultPayload::DoctorStatus(report),
		}))
	}

	fn event(version: ProtocolVersion, server_id: &str) -> Message {
		typed(ServerMessage::Event(EventEnvelope {
			version,
			server_id: ServerId::new(server_id).expect("test operation must succeed"),
			cursor: Cursor(1),
			channel: Channel::SystemHealth,
			entity_id: EntityId::new("system").expect("test operation must succeed"),
			entity_revision: EntityRevision(1),
			correlation_id: CorrelationId::new("doctor-correlation")
				.expect("test operation must succeed"),
			causation_id: None,
			payload: EventPayload::SystemObservationRefreshed {
				status: WireText::new("bounded").expect("test operation must succeed"),
			},
		}))
	}

	fn refusal(server_id: &str, refusal: Refusal) -> Message {
		typed(ServerMessage::Refusal(RefusalEnvelope {
			server_id: ServerId::new(server_id).expect("test operation must succeed"),
			refusal,
		}))
	}

	fn local_transport() -> (TempDir, LocalTransportAuthority) {
		let temp = TempDir::new().expect("test operation must succeed");
		let root = DecodexRoot::new(
			temp.path().canonicalize().expect("test operation must succeed").join(".decodex"),
		)
		.expect("test operation must succeed");
		let paths = root.paths();

		paths.ensure_layout().expect("test operation must succeed");

		// SAFETY: `geteuid` has no arguments or failure return.
		let service_owner_uid = unsafe { libc::geteuid() };
		let authority =
			LocalTransportAuthority::new(paths, LocalTrustPolicy::SameUid, Some(service_owner_uid))
				.expect("test operation must succeed");

		(temp, authority)
	}

	#[test]
	fn client_draft_scope_binds_profile_server_and_endpoint() {
		let (_first_root, first_transport) = local_transport();
		let (_second_root, second_transport) = local_transport();
		let first = ClientProfile::fixture(first_transport, ServerId::new(SERVER_ID).unwrap());
		let key = first.draft_scope_key();

		assert_eq!(key.len(), 64);
		assert!(key.bytes().all(|byte| byte.is_ascii_hexdigit()));
		assert_eq!(first.clone().draft_scope_key(), key);

		let other_endpoint =
			ClientProfile::fixture(second_transport, ServerId::new(SERVER_ID).unwrap());

		assert_ne!(other_endpoint.draft_scope_key(), key);
		assert_ne!(
			first
				.clone()
				.with_expected_server_id(ServerId::new("different-service").unwrap())
				.draft_scope_key(),
			key
		);

		let mut renamed = first.clone();

		renamed.profile_name = "another profile".into();

		assert_ne!(renamed.draft_scope_key(), key);

		let remote = ClientProfile {
			profile_name: first.profile_name.clone(),
			kind: ProfileKind::Remote,
			local_transport: None,
			expected_server_id: first.expected_server_id.clone(),
		};

		assert_ne!(remote.draft_scope_key(), key);
	}

	#[test]
	fn active_local_profile_uses_stable_identity_and_remote_uses_only_profile_data() {
		let temp = TempDir::new().expect("test operation must succeed");
		let root = DecodexRoot::new(
			temp.path().canonicalize().expect("test operation must succeed").join(".decodex"),
		)
		.expect("test operation must succeed");
		let paths = root.paths();

		paths.ensure_layout().expect("test operation must succeed");

		let identity = ServerIdentity::load_or_create(&paths).expect("test operation must succeed");
		// SAFETY: `geteuid` has no arguments or failure return.
		let service_owner_uid = unsafe { libc::geteuid() };
		let config = format!(
			r#"version = 1
active_profile = "local"

[profiles.local]
kind = "local"
policy = "same_uid"
service_owner_uid = {service_owner_uid}

[profiles.remote]
kind = "remote"
host = "server.example.test"
port = 49152
expected_server_identity = "{SERVER_ID}"

[cache]
max_entries = 0
max_bytes = 0
max_entry_bytes = 0
"#,
		);

		fs::write(paths.config_file(), config).expect("test operation must succeed");

		#[cfg(unix)]
		{
			fs::set_permissions(paths.config_file(), std::fs::Permissions::from_mode(0o600))
				.expect("test operation must succeed");
		}

		let local = ClientProfile::load(root.as_path(), None).expect("test operation must succeed");
		let remote = ClientProfile::load(root.as_path(), Some("remote"))
			.expect("test operation must succeed");

		assert_eq!(local.name(), "local");
		assert_eq!(local.kind(), ProfileKind::Local);
		assert_eq!(local.expected_server_id().as_str(), identity.as_str());
		assert_eq!(
			local
				.retained_session_config()
				.expect("the selected local profile projects into a retained session")
				.expected_server_id()
				.as_str(),
			identity.as_str()
		);
		assert_eq!(remote.name(), "remote");
		assert_eq!(remote.kind(), ProfileKind::Remote);
		assert_eq!(remote.expected_server_id().as_str(), SERVER_ID);

		let stricter = remote.clone().with_expected_server_id(
			ServerId::new("retained-authority").expect("test operation must succeed"),
		);

		assert_eq!(stricter.name(), "remote");
		assert_eq!(stricter.expected_server_id().as_str(), "retained-authority");
		assert_eq!(
			remote.retained_session_config(),
			Err(RetainedSessionFailure::RemoteTransportDisabled),
		);
		assert!(!format!("{remote:?}").contains("server.example.test"));
	}

	async fn next_client_message(
		socket: &mut WebSocketStream<LocalTransportStream>,
	) -> ClientMessage {
		let frame = socket.next().await.expect("client frame").expect("valid client frame");
		let Message::Text(text) = frame else { panic!("expected text client message") };

		serde_json::from_str(&text).expect("typed client message")
	}

	#[tokio::test]
	async fn initial_model_catalog_waits_beyond_the_ordinary_query_deadline() {
		let (temp, authority) = local_transport();
		let mut listener = authority.bind().await.unwrap();
		let profile = ClientProfile::fixture(authority, ServerId::new(SERVER_ID).unwrap());
		let request = InitialModelCatalogRequest {
			working_directory: ConversationWorkingDirectory::new("/tmp").unwrap(),
			purpose: ModelCatalogPurpose::Conversation,
			account_id: None,
		};
		let expected = request.clone();
		let server = tokio::spawn(async move {
			let _temp = temp;
			let mut socket =
				tokio_tungstenite::accept_async(listener.accept().await.unwrap()).await.unwrap();
			let _ = socket.next().await;

			for message in initial(SERVER_ID) {
				socket.send(message).await.unwrap();
			}

			let Message::Text(wire) = socket.next().await.unwrap().unwrap() else {
				panic!("query");
			};
			let ClientMessage::Query(query) = serde_json::from_str(&wire).unwrap() else {
				panic!("query");
			};

			assert!(
				matches!(query.payload, QueryPayload::GetInitialModelCatalog { request } if request == expected)
			);

			time::sleep(super::CLIENT_TIMEOUT + Duration::from_millis(100)).await;

			// A broken client may already have closed at the ordinary query deadline.
			let _ = socket
				.send(typed(ServerMessage::QueryResult(QueryResultEnvelope {
					version: CURRENT_VERSION,
					server_id: ServerId::new(SERVER_ID).unwrap(),
					query_id: query.query_id,
					payload: QueryResultPayload::InitialModelCatalog(
						InitialModelCatalogResult::Unavailable,
					),
				})))
				.await;

			drop(socket);

			listener.cleanup().unwrap();
		});
		let result = AgentClient::new(profile).initial_model_catalog(request).await;

		server.await.unwrap();

		assert_eq!(result, Ok(InitialModelCatalogResult::Unavailable));
	}

	#[tokio::test]
	async fn agent_output_stream_reuses_connection_and_cancels_without_replay() {
		let (temp, authority) = local_transport();
		let mut listener = authority.bind().await.unwrap();
		let profile = ClientProfile::fixture(authority, ServerId::new(SERVER_ID).unwrap());
		let server = tokio::spawn(async move {
			let _temp = temp;
			let stream = listener.accept().await.unwrap();
			let mut socket = tokio_tungstenite::accept_async(stream).await.unwrap();
			let _ = socket.next().await;

			for response in initial(SERVER_ID) {
				socket.send(response).await.unwrap();
			}
			for revision in 1..=3 {
				let Message::Text(frame) = socket.next().await.unwrap().unwrap() else {
					panic!("query")
				};
				let ClientMessage::Query(query) = serde_json::from_str(&frame).unwrap() else {
					panic!("read-only observation")
				};

				assert!(
					matches!(query.payload, QueryPayload::WaitForAgentOutput { work_id, after_revision }
					if work_id.as_str() == "root" && after_revision == (revision > 1).then_some(revision - 1))
				);

				socket
					.send(typed(ServerMessage::QueryResult(QueryResultEnvelope {
						version: CURRENT_VERSION,
						server_id: ServerId::new(SERVER_ID).unwrap(),
						query_id: query.query_id,
						payload: QueryResultPayload::AgentOutput(AgentOutputResult::Available {
							revision,
							work_id: EntityId::new("root").unwrap(),
							messages: vec![AgentLiveMessageDto {
								kind: Default::default(),
								turn_id: "turn".into(),
								item_id: "item".into(),
								text: "你好世界".chars().take(revision as usize).collect(),
								truncated: false,
							}],
						}),
					})))
					.await
					.unwrap();
			}

			// Dropping the observer closes this same connection, even during a wait.
			time::timeout(Duration::from_secs(2), async {
				while let Some(Ok(message)) = socket.next().await {
					if matches!(message, Message::Close(_)) {
						break;
					}
				}
			})
			.await
			.unwrap();

			listener.cleanup().unwrap();
		});
		let (sender, mut receiver) = watch::channel(None);
		let observer = tokio::spawn(async move {
			AgentClient::new(profile).observe_output(EntityId::new("root").unwrap(), sender).await
		});

		time::timeout(Duration::from_secs(2), async {
			loop {
				receiver.changed().await.unwrap();

				if let Some(AgentOutputResult::Available { revision: 3, messages, .. }) =
					receiver.borrow_and_update().as_ref()
				{
					assert_eq!(messages[0].text, "你好世");

					break;
				}
			}
		})
		.await
		.unwrap();

		drop(receiver);

		time::timeout(Duration::from_secs(2), observer).await.unwrap().unwrap().unwrap();

		server.await.unwrap();
	}

	#[tokio::test]
	async fn archive_state_is_bound_to_work_and_preserves_native_identity() {
		let (temp, authority) = local_transport();
		let mut listener = authority.bind().await.unwrap();
		let profile = ClientProfile::fixture(authority, ServerId::new(SERVER_ID).unwrap());
		let expected = AgentArchiveResult::Archived { thread_id: "native-exact".into() };
		let reply = expected.clone();
		let server = tokio::spawn(async move {
			let _temp = temp;
			let stream = listener.accept().await.unwrap();
			let mut socket = tokio_tungstenite::accept_async(stream).await.unwrap();
			let _ = socket.next().await;

			for response in initial(SERVER_ID) {
				socket.send(response).await.unwrap();
			}

			let Message::Text(request) = socket.next().await.unwrap().unwrap() else {
				panic!("query frame")
			};
			let ClientMessage::Query(query) = serde_json::from_str(&request).unwrap() else {
				panic!("query")
			};

			assert!(
				matches!(query.payload,QueryPayload::GetAgentArchiveState {work_id} if work_id.as_str()=="root")
			);

			time::sleep(Duration::from_millis(5_100)).await;

			socket
				.send(typed(ServerMessage::QueryResult(QueryResultEnvelope {
					version: CURRENT_VERSION,
					server_id: ServerId::new(SERVER_ID).unwrap(),
					query_id: query.query_id,
					payload: QueryResultPayload::AgentArchiveState(reply),
				})))
				.await
				.unwrap();

			drop(socket);

			listener.cleanup().unwrap();
		});
		let result =
			AgentClient::new(profile).archive_state(EntityId::new("root").unwrap()).await.unwrap();

		server.await.unwrap();

		assert_eq!(result, expected);
	}

	#[tokio::test]
	async fn guardian_review_query_preserves_cursor_and_separate_submission_receipt() {
		let (temp, authority) = local_transport();
		let mut listener = authority.bind().await.unwrap();
		let profile = ClientProfile::fixture(authority, ServerId::new(SERVER_ID).unwrap());
		let expected = AgentGuardianReviewsResult::Available {
			reviews: vec![AgentGuardianReviewDto {
				row_id: 42,
				digest: "digest".into(),
				action_label: "Network access".into(),
				status: AgentGuardianStatus::Denied,
				risk_level: Some("high".into()),
				user_authorization: Some("low".into()),
				rationale: Some("Not requested".into()),
				action_json: Some("{}".into()),
				details_unavailable: None,
				details_paged: false,
				current_process: false,
				submission: Some(AgentGuardianSubmission::Pending),
				submission_key: Some("exact-command".into()),
				can_approve: false,
				approval_unavailable: Some("Unconfirmed".into()),
			}],
			next_before: Some(42),
		};
		let reply = expected.clone();
		let server = tokio::spawn(async move {
			let _temp = temp;
			let stream = listener.accept().await.unwrap();
			let mut socket = tokio_tungstenite::accept_async(stream).await.unwrap();
			let _ = socket.next().await;

			for response in initial(SERVER_ID) {
				socket.send(response).await.unwrap();
			}

			let Message::Text(request) = socket.next().await.unwrap().unwrap() else {
				panic!("query frame")
			};
			let ClientMessage::Query(query) = serde_json::from_str(&request).unwrap() else {
				panic!("query")
			};

			assert!(
				matches!(query.payload,QueryPayload::GetAgentGuardianReviews {work_id,before:Some(64)} if work_id.as_str()=="root")
			);

			socket
				.send(typed(ServerMessage::QueryResult(QueryResultEnvelope {
					version: CURRENT_VERSION,
					server_id: ServerId::new(SERVER_ID).unwrap(),
					query_id: query.query_id,
					payload: QueryResultPayload::AgentGuardianReviews(reply),
				})))
				.await
				.unwrap();

			drop(socket);

			listener.cleanup().unwrap();
		});
		let result = AgentClient::new(profile)
			.guardian_reviews(EntityId::new("root").unwrap(), Some(64))
			.await
			.unwrap();

		server.await.unwrap();

		assert_eq!(result, expected);
	}

	#[tokio::test]
	async fn guardian_detail_query_rejects_mismatched_native_evidence_pages() {
		for case in 0..6 {
			let (temp, authority) = local_transport();
			let mut listener = authority.bind().await.unwrap();
			let profile = ClientProfile::fixture(authority, ServerId::new(SERVER_ID).unwrap());
			let offset = if case == 3 { 0 } else { 3 };
			let text = if case == 5 {
				"x".repeat(GUARDIAN_DETAIL_PAGE_BYTES + 1)
			} else {
				"中文".into()
			};
			let reply = AgentGuardianDetailResult::Available {
				row_id: if case == 1 { 43 } else { 42 },
				digest: if case == 2 { "stale" } else { "exact" }.into(),
				offset,
				total_bytes: offset + text.len(),
				text,
				next_offset: (case == 4).then_some(9),
			};
			let server = tokio::spawn(async move {
				let _temp = temp;
				let mut socket = tokio_tungstenite::accept_async(listener.accept().await.unwrap())
					.await
					.unwrap();
				let _ = socket.next().await;

				for response in initial(SERVER_ID) {
					socket.send(response).await.unwrap();
				}

				let Message::Text(request) = socket.next().await.unwrap().unwrap() else {
					panic!("query frame");
				};
				let ClientMessage::Query(query) = serde_json::from_str(&request).unwrap() else {
					panic!("query");
				};

				assert!(
					matches!(query.payload, QueryPayload::GetAgentGuardianDetail { work_id, review_row: 42, review_digest, offset: 3 }
					if work_id.as_str() == "root" && review_digest.as_str() == "exact")
				);

				socket
					.send(typed(ServerMessage::QueryResult(QueryResultEnvelope {
						version: CURRENT_VERSION,
						server_id: ServerId::new(SERVER_ID).unwrap(),
						query_id: query.query_id,
						payload: QueryResultPayload::AgentGuardianDetail(reply),
					})))
					.await
					.unwrap();

				drop(socket);

				listener.cleanup().unwrap();
			});
			let result = AgentClient::new(profile)
				.guardian_detail(
					EntityId::new("root").unwrap(),
					42,
					WireText::new("exact").unwrap(),
					3,
				)
				.await;

			server.await.unwrap();

			assert_eq!(result.is_ok(), case == 0);

			if case != 0 {
				assert!(matches!(result, Err(ClientFailure::ProtocolMalformed)));
			}
		}
	}

	async fn agent_command_exchange(mode: &'static str) -> AgentCommandResponse {
		let revision = (!matches!(mode, "rejected" | "unknown" | "missing-revision"))
			.then_some(EntityRevision(if mode == "accepted-revision" { 42 } else { 0 }));
		let (temp, authority) = local_transport();
		let mut listener = authority.bind().await.expect("Agent protocol fixture succeeds");
		let profile = ClientProfile::fixture(
			authority,
			ServerId::new(SERVER_ID).expect("Agent protocol fixture succeeds"),
		);
		let task = tokio::spawn(async move {
			let _temp = temp;
			let stream = listener.accept().await.expect("Agent protocol fixture succeeds");
			let mut socket = tokio_tungstenite::accept_async(stream)
				.await
				.expect("Agent protocol fixture succeeds");
			let _ = socket.next().await;

			for response in initial(SERVER_ID) {
				socket.send(response).await.expect("Agent protocol fixture succeeds");
			}

			let ClientMessage::Command(command) = next_client_message(&mut socket).await else {
				panic!("command envelope");
			};

			assert!(matches!(command.payload, CommandPayload::Agent { .. }));
			assert_eq!(command.idempotency_key.as_str(), "agent-once");

			if mode != "dropped" {
				if mode != "missing-receipt" {
					socket
						.send(typed(ServerMessage::CommandReceipt(CommandReceipt {
							version: CURRENT_VERSION,
							server_id: ServerId::new(SERVER_ID)
								.expect("Agent protocol fixture succeeds"),
							client_command_id: command.client_command_id.clone(),
							idempotency_key: command.idempotency_key.clone(),
							disposition: ReceiptDisposition::Executed,
							original_client_command_id: command.client_command_id.clone(),
						})))
						.await
						.expect("Agent protocol fixture succeeds");
				}

				socket
					.send(typed(ServerMessage::CommandResult(CommandResultEnvelope {
						version: CURRENT_VERSION,
						server_id: ServerId::new(if mode == "wrong-server" {
							"018f0f9e-7b6e-4a31-8f4c-1d2e3f405163"
						} else {
							SERVER_ID
						})
						.expect("Agent protocol fixture succeeds"),
						client_command_id: command.client_command_id,
						idempotency_key: if mode == "wrong-key" {
							IdempotencyKey::new("other").expect("Agent protocol fixture succeeds")
						} else {
							command.idempotency_key
						},
						outcome: if mode == "rejected" {
							CommandOutcome::Rejected
						} else if mode == "unknown" {
							CommandOutcome::AcceptanceUnknown
						} else {
							CommandOutcome::Succeeded
						},
						entity_revision: revision,
						payload: if matches!(mode, "rejected" | "unknown") {
							None
						} else {
							Some(ResultPayload::AgentAccepted {
								work_id: EntityId::new(if mode == "wrong-work" {
									"another-root"
								} else {
									"personal"
								})
								.expect("Agent protocol fixture succeeds"),
							})
						},
						error: if mode == "rejected" {
							Some(CommandError::IdempotencyConflict)
						} else if mode == "unknown" {
							Some(CommandError::AcceptanceUnknown)
						} else {
							None
						},
					})))
					.await
					.expect("Agent protocol fixture succeeds");
			}

			drop(socket);

			assert!(
				time::timeout(Duration::from_millis(30), listener.accept()).await.is_err(),
				"client must not reconnect and retry"
			);

			listener.cleanup().expect("Agent protocol fixture succeeds");
		});
		let result = AgentClient::new(profile)
			.execute(
				AgentActionDto::Send {
					root_id: EntityId::new("personal").expect("Agent protocol fixture succeeds"),
					text: HistoryText::new("Hello").expect("Agent protocol fixture succeeds"),
				},
				IdempotencyKey::new("agent-once").expect("Agent protocol fixture succeeds"),
			)
			.await
			.expect("Agent protocol fixture succeeds");

		task.await.expect("Agent protocol fixture succeeds");

		result
	}

	#[tokio::test]
	async fn agent_command_requires_exact_receipt_server_and_work_identity_without_retry() {
		assert!(matches!(
			agent_command_exchange("rejected").await,
			AgentCommandResponse::Rejected { error: CommandError::IdempotencyConflict }
		));
		assert!(matches!(
			agent_command_exchange("unknown").await,
			AgentCommandResponse::PotentiallyDispatched {
				failure: ClientFailure::ApplicationAcceptanceUnknown
			}
		));
		assert!(
			matches!(agent_command_exchange("accepted").await, AgentCommandResponse::Accepted { work_id } if work_id.as_str() == "personal")
		);
		assert!(matches!(
			agent_command_exchange("accepted-revision").await,
			AgentCommandResponse::Accepted { .. }
		));

		for mode in [
			"wrong-work",
			"wrong-key",
			"wrong-server",
			"missing-receipt",
			"missing-revision",
			"dropped",
		] {
			assert!(
				matches!(
					agent_command_exchange(mode).await,
					AgentCommandResponse::PotentiallyDispatched { .. }
				),
				"{mode}"
			);
		}
	}

	async fn account_profile_query(
		result: AccountProfileResult,
		include_email: bool,
	) -> Result<AccountProfileResult, ClientFailure> {
		let (temp, authority) = local_transport();
		let mut listener = authority.bind().await.expect("test listener must bind");
		let task = tokio::spawn(async move {
			let _temp = temp;
			let stream = listener.accept().await.expect("test connection must arrive");
			let mut socket =
				tokio_tungstenite::accept_async(stream).await.expect("test socket must upgrade");
			let _ = socket.next().await;

			for response in initial(SERVER_ID) {
				socket.send(response).await.expect("initial response must send");
			}

			let request =
				socket.next().await.expect("query must arrive").expect("query must decode");
			let Message::Text(request) = request else { panic!("expected text query") };
			let ClientMessage::Query(query) =
				serde_json::from_str::<ClientMessage>(&request).expect("typed query must decode")
			else {
				panic!("expected typed query")
			};

			socket
				.send(typed(ServerMessage::QueryResult(QueryResultEnvelope {
					version: CURRENT_VERSION,
					server_id: ServerId::new(SERVER_ID).expect("fixture server ID is bounded"),
					query_id: query.query_id,
					payload: QueryResultPayload::AccountProfile(result),
				})))
				.await
				.expect("profile result must send");

			drop(socket);

			listener.cleanup().expect("test listener must clean up");
		});
		let profile = ClientProfile::fixture(
			authority,
			ServerId::new(SERVER_ID).expect("fixture server ID is bounded"),
		);
		let response = AccountClient::new(profile)
			.profile(
				EntityId::new("40000000-0000-4000-8000-000000000001")
					.expect("fixture account ID is bounded"),
				include_email,
			)
			.await;

		task.await.expect("test server must settle");

		response
	}

	async fn notification_command_exchange(mode: &'static str) -> AccountCommandResponse {
		let (temp, authority) = local_transport();
		let mut listener = authority.bind().await.expect("notification fixture must be valid");
		let profile = ClientProfile::fixture(
			authority,
			ServerId::new(SERVER_ID).expect("notification fixture must be valid"),
		);
		let task = tokio::spawn(async move {
			let _temp = temp;
			let mut socket = tokio_tungstenite::accept_async(
				listener.accept().await.expect("notification fixture must be valid"),
			)
			.await
			.expect("notification fixture must be valid");
			let _ = socket.next().await;

			for message in initial(SERVER_ID) {
				socket.send(message).await.expect("notification fixture must be valid");
			}

			let Message::Text(raw) = socket
				.next()
				.await
				.expect("notification fixture must be valid")
				.expect("notification fixture must be valid")
			else {
				panic!("command")
			};
			let ClientMessage::Command(command) =
				serde_json::from_str(&raw).expect("notification fixture must be valid")
			else {
				panic!("command")
			};

			assert_eq!(command.idempotency_key.as_str(), "notification-once");
			assert_eq!(command.expected_revision, Some(EntityRevision(1)));
			assert!(
				matches!(&command.payload, CommandPayload::SendAccountRecoveryNudge { source, action: AccountRecoveryAction::NotifyOwner } if **source == notification_source())
			);

			if mode != "drop-before-receipt" {
				if mode != "missing-receipt" {
					socket
						.send(typed(ServerMessage::CommandReceipt(CommandReceipt {
							version: CURRENT_VERSION,
							server_id: ServerId::new(SERVER_ID)
								.expect("notification fixture must be valid"),
							client_command_id: command.client_command_id.clone(),
							idempotency_key: command.idempotency_key.clone(),
							disposition: ReceiptDisposition::Executed,
							original_client_command_id: command.client_command_id.clone(),
						})))
						.await
						.expect("notification fixture must be valid");
				}
				if mode != "drop-after-receipt" {
					socket
						.send(typed(ServerMessage::CommandResult(CommandResultEnvelope {
							version: CURRENT_VERSION,
							server_id: ServerId::new(SERVER_ID)
								.expect("notification fixture must be valid"),
							client_command_id: command.client_command_id,
							idempotency_key: command.idempotency_key,
							outcome: CommandOutcome::Succeeded,
							entity_revision: Some(EntityRevision(if mode == "wrong-revision" {
								2
							} else {
								1
							})),
							payload: Some(ResultPayload::AccountRecoveryNudge {
								account_id: EntityId::new(if mode == "wrong-account" {
									"40000000-0000-4000-8000-000000000002"
								} else {
									"40000000-0000-4000-8000-000000000001"
								})
								.expect("notification fixture must be valid"),
								operation_key: IdempotencyKey::new(if mode == "wrong-key" {
									"other-notification"
								} else {
									"notification-once"
								})
								.expect("notification fixture must be valid"),
								status: AccountRecoveryNudgeStatus::Sent,
							}),
							error: None,
						})))
						.await
						.expect("notification fixture must be valid");
				}
			}

			drop(socket);

			assert!(
				time::timeout(Duration::from_millis(30), listener.accept()).await.is_err(),
				"notification transport must not reconnect to retry"
			);

			listener.cleanup().expect("notification fixture must be valid");
		});
		let result = AccountClient::new(profile)
			.send_recovery_nudge(
				notification_source(),
				AccountRecoveryAction::NotifyOwner,
				IdempotencyKey::new("notification-once")
					.expect("notification fixture must be valid"),
			)
			.await
			.expect("notification fixture must be valid");

		task.await.expect("notification fixture must be valid");

		result
	}

	#[tokio::test]
	async fn notification_command_requires_bound_receipt_and_never_retries_uncertainty() {
		for mode in [
			"good",
			"wrong-key",
			"wrong-account",
			"wrong-revision",
			"missing-receipt",
			"drop-before-receipt",
			"drop-after-receipt",
		] {
			let response = notification_command_exchange(mode).await;

			if mode == "good" {
				assert!(
					matches!(response, AccountCommandResponse::Applied { result, .. } if matches!(*result, ResultPayload::AccountRecoveryNudge { status: AccountRecoveryNudgeStatus::Sent, .. }))
				);
			} else {
				assert!(
					matches!(response, AccountCommandResponse::PotentiallyDispatched { .. }),
					"{mode}"
				);
			}
		}
	}

	#[tokio::test]
	async fn notification_status_transport_rejects_other_account_purpose_or_key() {
		let expected_account = "40000000-0000-4000-8000-000000000001";

		for (account, action, key, accepted) in [
			(expected_account, AccountRecoveryAction::NotifyOwner, "requested-key", true),
			(
				"40000000-0000-4000-8000-000000000002",
				AccountRecoveryAction::NotifyOwner,
				"requested-key",
				false,
			),
			(expected_account, AccountRecoveryAction::RequestIncrease, "requested-key", false),
			(expected_account, AccountRecoveryAction::NotifyOwner, "foreign-key", false),
		] {
			let (temp, authority) = local_transport();
			let mut listener = authority.bind().await.unwrap();
			let server = tokio::spawn(async move {
				let _temp = temp;
				let mut socket = tokio_tungstenite::accept_async(listener.accept().await.unwrap())
					.await
					.unwrap();
				let _ = socket.next().await;

				for frame in initial(SERVER_ID) {
					socket.send(frame).await.unwrap();
				}

				let Message::Text(raw) = socket.next().await.unwrap().unwrap() else {
					panic!("query")
				};
				let ClientMessage::Query(query) = serde_json::from_str(&raw).unwrap() else {
					panic!("query")
				};

				assert!(matches!(
					query.payload,
					QueryPayload::GetAccountRecoveryNudge {
						action: AccountRecoveryAction::NotifyOwner,
						operation_key: Some(_),
						..
					}
				));

				socket
					.send(typed(ServerMessage::QueryResult(QueryResultEnvelope {
						version: CURRENT_VERSION,
						server_id: ServerId::new(SERVER_ID).unwrap(),
						query_id: query.query_id,
						payload: QueryResultPayload::AccountRecoveryNudge(
							AccountRecoveryNudgeResult::Found(AccountRecoveryNudgeOperation {
								account_id: EntityId::new(account).unwrap(),
								account_revision: EntityRevision(1),
								action,
								operation_key: IdempotencyKey::new(key).unwrap(),
								reserved_at_unix_micros: 100,
								outcome: AccountRecoveryNudgeStatus::Uncertain,
							}),
						),
					})))
					.await
					.unwrap();

				drop(socket);

				listener.cleanup().unwrap();
			});
			let profile = ClientProfile::fixture(authority, ServerId::new(SERVER_ID).unwrap());
			let result = AccountClient::new(profile)
				.recovery_nudge_status(
					EntityId::new(expected_account).unwrap(),
					AccountRecoveryAction::NotifyOwner,
					Some(IdempotencyKey::new("requested-key").unwrap()),
				)
				.await;

			assert_eq!(result.is_ok(), accepted);

			server.await.unwrap();
		}
	}

	#[tokio::test]
	async fn independent_observation_wait_does_not_block_retained_queries() {
		let (temp, authority) = local_transport();
		let mut listener = authority.bind().await.unwrap();
		let profile = ClientProfile::fixture(authority, ServerId::new(SERVER_ID).unwrap());
		let config = profile.retained_session_config().unwrap();
		let (started, ready) = oneshot::channel();
		let server = tokio::spawn(async move {
			let _temp = temp;
			let mut main =
				tokio_tungstenite::accept_async(listener.accept().await.unwrap()).await.unwrap();
			let _ = main.next().await;

			for response in initial(SERVER_ID) {
				let Message::Text(raw) = response else { unreachable!() };
				let mut message: ServerMessage = serde_json::from_str(&raw).unwrap();

				if let ServerMessage::Welcome(welcome) = &mut message {
					welcome.instance_id = Some(
						ServerInstanceId::new("50000000-0000-4000-8000-000000000001").unwrap(),
					);
				}

				main.send(typed(message)).await.unwrap();
			}

			let mut wait =
				tokio_tungstenite::accept_async(listener.accept().await.unwrap()).await.unwrap();
			let _ = wait.next().await;

			for response in initial(SERVER_ID) {
				wait.send(response).await.unwrap();
			}

			let Message::Text(request) = wait.next().await.unwrap().unwrap() else {
				panic!("wait query")
			};
			let ClientMessage::Query(query) = serde_json::from_str(&request).unwrap() else {
				panic!("wait query")
			};

			assert!(matches!(
				query.payload,
				QueryPayload::WaitForAccountObservation { after_generation: 9, .. }
			));

			started.send(()).unwrap();

			// Deliberately leave this socket unanswered while serving the retained connection.
			let Message::Text(request) = main.next().await.unwrap().unwrap() else {
				panic!("main query")
			};
			let ClientMessage::Query(query) = serde_json::from_str(&request).unwrap() else {
				panic!("main query")
			};

			assert!(matches!(query.payload, QueryPayload::GetAccountRecovery { .. }));

			main.send(typed(ServerMessage::QueryResult(QueryResultEnvelope {
				version: CURRENT_VERSION,
				server_id: ServerId::new(SERVER_ID).unwrap(),
				query_id: query.query_id,
				payload: QueryResultPayload::AccountRecovery(AccountRecoveryResult {
					account_id: EntityId::new("40000000-0000-4000-8000-000000000001").unwrap(),
					account_revision: EntityRevision(1),
					observed_at_unix_micros: None,
					state: AccountRecoveryState::Unavailable,
				}),
			})))
			.await
			.unwrap();

			let closed = time::timeout(Duration::from_secs(2), wait.next()).await.unwrap();

			assert!(matches!(closed, None | Some(Err(_)) | Some(Ok(Message::Close(_)))));

			drop(main);

			listener.cleanup().unwrap();
		});
		let mut main = RetainedSession::connect(config.clone(), None, SessionCancellation::new())
			.await
			.unwrap();
		let SessionDelivery::Snapshot { confirmation, .. } = main.next().await.unwrap() else {
			panic!("snapshot")
		};

		main.confirm_applied(confirmation).unwrap();

		let wait =
			tokio::spawn(async move { config.account_client().wait_for_observation(9).await });

		time::timeout(Duration::from_secs(2), ready).await.unwrap().unwrap();

		let query_id = QueryId::new("main-remains-responsive").unwrap();

		main.send_query(QueryEnvelope {
			version: CURRENT_VERSION,
			query_id: query_id.clone(),
			payload: QueryPayload::GetAccountRecovery {
				account_id: EntityId::new("40000000-0000-4000-8000-000000000001").unwrap(),
				account_revision: EntityRevision(1),
			},
		})
		.await
		.unwrap();

		let result = time::timeout(Duration::from_secs(2), main.next()).await.unwrap().unwrap();

		assert!(
			matches!(result, SessionDelivery::QueryResult(result) if result.query_id == query_id)
		);
		assert!(!wait.is_finished());

		wait.abort();

		assert!(wait.await.unwrap_err().is_cancelled());

		server.await.unwrap();
	}

	#[tokio::test]
	async fn account_recovery_transport_rejects_wrong_account_and_revision() {
		for (account, revision, accepted) in [
			("40000000-0000-4000-8000-000000000001", 1, true),
			("40000000-0000-4000-8000-000000000002", 1, false),
			("40000000-0000-4000-8000-000000000001", 2, false),
		] {
			let (temp, authority) = local_transport();
			let mut listener = authority.bind().await.unwrap();
			let task = tokio::spawn(async move {
				let _temp = temp;
				let stream = listener.accept().await.unwrap();
				let mut socket = tokio_tungstenite::accept_async(stream).await.unwrap();
				let _ = socket.next().await;

				for response in initial(SERVER_ID) {
					socket.send(response).await.unwrap();
				}

				let Message::Text(request) = socket.next().await.unwrap().unwrap() else {
					panic!("query")
				};
				let ClientMessage::Query(query) = serde_json::from_str(&request).unwrap() else {
					panic!("query")
				};

				assert!(matches!(
					query.payload,
					QueryPayload::GetAccountRecovery { account_revision: EntityRevision(1), .. }
				));

				socket
					.send(typed(ServerMessage::QueryResult(QueryResultEnvelope {
						version: CURRENT_VERSION,
						server_id: ServerId::new(SERVER_ID).unwrap(),
						query_id: query.query_id,
						payload: QueryResultPayload::AccountRecovery(AccountRecoveryResult {
							account_id: EntityId::new(account).unwrap(),
							account_revision: EntityRevision(revision),
							observed_at_unix_micros: Some(100),
							state: AccountRecoveryState::Absent,
						}),
					})))
					.await
					.unwrap();

				drop(socket);

				listener.cleanup().unwrap();
			});
			let profile = ClientProfile::fixture(authority, ServerId::new(SERVER_ID).unwrap());
			let result = AccountClient::new(profile)
				.recovery(
					EntityId::new("40000000-0000-4000-8000-000000000001").unwrap(),
					EntityRevision(1),
				)
				.await;

			assert_eq!(result.is_ok(), accepted);

			task.await.unwrap();
		}
	}

	#[tokio::test]
	async fn agent_request_pages_preserve_complete_content_and_reject_changed_identity() {
		for failure in ["none", "digest", "offset", "expired", "content"] {
			let (temp, authority) = local_transport();
			let mut listener = authority.bind().await.unwrap();
			let text = serde_json::json!({"command":"界🙂\\\"".repeat(4_000)}).to_string();
			let expected = text.clone();
			let digest = decodex_core::BlobHash::digest(
				&serde_json::to_vec(&(7, "agent", "item/commandExecution/requestApproval", &text))
					.unwrap(),
			)
			.to_hex();
			let task = tokio::spawn(async move {
				let _temp = temp;
				let mut offset = 0;

				loop {
					let mut socket =
						tokio_tungstenite::accept_async(listener.accept().await.unwrap())
							.await
							.unwrap();
					let _ = socket.next().await;

					for response in initial(SERVER_ID) {
						socket.send(response).await.unwrap();
					}

					let ClientMessage::Query(query) = next_client_message(&mut socket).await else {
						panic!("query")
					};

					if offset == 0 {
						assert!(matches!(
							query.payload,
							QueryPayload::GetAgentRequest { event_id: 7 }
						));
					} else {
						assert!(
							matches!(query.payload, QueryPayload::GetAgentRequestPage { event_id:7, digest: returned, offset: requested } if requested==offset && returned.as_str()==digest)
						);
					}

					let mut end = (offset + 8_192).min(text.len());

					while !text.is_char_boundary(end) {
						end -= 1;
					}

					let fail = if failure == "content" {
						end == text.len()
					} else {
						offset > 0 && failure != "none"
					};
					let result = if fail && failure == "expired" {
						AgentRequestResult::Unavailable
					} else {
						AgentRequestResult::Page {
							event_id: 7,
							work_id: "agent".into(),
							method: "item/commandExecution/requestApproval".into(),
							digest: if fail && failure == "digest" {
								"b".repeat(64)
							} else {
								digest.clone()
							},
							offset: if fail && failure == "offset" { 0 } else { offset },
							total_bytes: text.len(),
							text: HistoryText::new(if fail && failure == "content" {
								let mut changed = text[offset..end].to_owned();

								changed.pop();
								changed.push(']');

								changed
							} else {
								text[offset..end].to_owned()
							})
							.unwrap(),
							next_offset: (end < text.len()).then_some(end),
						}
					};

					socket
						.send(typed(ServerMessage::QueryResult(QueryResultEnvelope {
							version: CURRENT_VERSION,
							server_id: ServerId::new(SERVER_ID).unwrap(),
							query_id: query.query_id,
							payload: QueryResultPayload::AgentRequest(result),
						})))
						.await
						.unwrap();

					drop(socket);

					if end == text.len() || fail {
						break;
					}

					offset = end;
				}

				listener.cleanup().unwrap();
			});
			let profile = ClientProfile::fixture(authority, ServerId::new(SERVER_ID).unwrap());
			let result = AgentClient::new(profile).request(7).await;

			task.await.unwrap();

			match failure {
				"none" => assert!(
					matches!(result, Ok(AgentRequestResult::Available { request_json, .. }) if request_json.as_str()==expected)
				),
				"expired" => assert_eq!(result.unwrap(), AgentRequestResult::Unavailable),
				_ => assert_eq!(result.unwrap_err(), ClientFailure::ProtocolMalformed),
			}
		}
	}

	#[tokio::test]
	async fn agent_request_transport_admits_mcp_forms_but_rejects_wrong_event_and_unknown_method() {
		for (method, returned, accepted) in [
			("mcpServer/elicitation/request", 7, true),
			("mcpServer/elicitation/request", 8, false),
			("unknown/request", 7, false),
		] {
			let (temp, authority) = local_transport();
			let mut listener = authority.bind().await.unwrap();
			let task = tokio::spawn(async move {
				let _temp = temp;
				let stream = listener.accept().await.unwrap();
				let mut socket = tokio_tungstenite::accept_async(stream).await.unwrap();
				let _ = socket.next().await;

				for response in initial(SERVER_ID) {
					socket.send(response).await.unwrap();
				}

				let Message::Text(request) = socket.next().await.unwrap().unwrap() else {
					panic!("text request");
				};
				let ClientMessage::Query(query) =
					serde_json::from_str::<ClientMessage>(&request).unwrap()
				else {
					panic!("query");
				};

				assert!(matches!(query.payload, QueryPayload::GetAgentRequest { event_id: 7 }));

				socket
					.send(typed(ServerMessage::QueryResult(QueryResultEnvelope {
						version: CURRENT_VERSION,
						server_id: ServerId::new(SERVER_ID).unwrap(),
						query_id: query.query_id,
						payload: QueryResultPayload::AgentRequest(AgentRequestResult::Available {
							event_id: returned,
							work_id: "agent".into(),
							method: method.into(),
							request_json: AgentRequestText::new(
								r#"{"mode":"form","requestedSchema":null,"message":"Allow this request?"}"#,
							)
							.unwrap(),
						}),
					})))
					.await
					.unwrap();

				drop(socket);

				listener.cleanup().unwrap();
			});
			let profile = ClientProfile::fixture(authority, ServerId::new(SERVER_ID).unwrap());
			let result = AgentClient::new(profile).request(7).await;

			task.await.unwrap();

			if accepted {
				assert!(
					matches!(result,Ok(AgentRequestResult::Available {method,..}) if method=="mcpServer/elicitation/request")
				);
			} else {
				assert_eq!(result.unwrap_err(), ClientFailure::ProtocolMalformed);
			}
		}
	}

	#[tokio::test]
	async fn mcp_login_transport_preserves_intent_and_rejects_another_session() {
		for returned_session in ["intent", "another-intent"] {
			let (temp, authority) = local_transport();
			let mut listener = authority.bind().await.unwrap();
			let task = tokio::spawn(async move {
				let _temp = temp;
				let stream = listener.accept().await.unwrap();
				let mut socket = tokio_tungstenite::accept_async(stream).await.unwrap();
				let _ = socket.next().await;

				for response in initial(SERVER_ID) {
					socket.send(response).await.unwrap();
				}

				let Message::Text(request) = socket.next().await.unwrap().unwrap() else {
					panic!("text query");
				};
				let ClientMessage::Query(query) =
					serde_json::from_str::<ClientMessage>(&request).unwrap()
				else {
					panic!("query");
				};

				assert!(
					matches!(query.payload, QueryPayload::ExchangeMcpLogin { request: McpLoginRequest::Start { session_id, work_id, server_name } } if session_id.as_str() == "intent" && work_id.as_str() == "work" && server_name.as_str() == "server")
				);

				socket
					.send(typed(ServerMessage::QueryResult(QueryResultEnvelope {
						version: CURRENT_VERSION,
						server_id: ServerId::new(SERVER_ID).unwrap(),
						query_id: query.query_id,
						payload: QueryResultPayload::McpLogin(McpLoginStatus {
							session_id: EntityId::new(returned_session).unwrap(),
							phase: McpLoginPhase::AwaitingUser,
							authorization_url: Some(
								McpAuthorizationUrl::new(
									"https://example.test/authorize?state=private-fixture".into(),
								)
								.unwrap(),
							),
							message: WireText::new("Continue in your browser").unwrap(),
						}),
					})))
					.await
					.unwrap();

				drop(socket);

				listener.cleanup().unwrap();
			});
			let profile = ClientProfile::fixture(authority, ServerId::new(SERVER_ID).unwrap());
			let result = AgentClient::new(profile)
				.mcp_login(McpLoginRequest::Start {
					session_id: EntityId::new("intent").unwrap(),
					work_id: EntityId::new("work").unwrap(),
					server_name: WireText::new("server").unwrap(),
				})
				.await;

			task.await.unwrap();

			if returned_session == "intent" {
				let status = result.unwrap();

				assert_eq!(status.phase, McpLoginPhase::AwaitingUser);
				assert!(status.authorization_url.is_some());
				assert!(!format!("{status:?}").contains("private-fixture"));
			} else {
				assert_eq!(result.unwrap_err(), ClientFailure::ProtocolMalformed);
			}
		}
	}

	#[tokio::test]
	async fn usage_estimate_transport_rejects_another_work_and_keeps_unknown_values() {
		for returned_work in ["work", "another-work"] {
			let (temp, authority) = local_transport();
			let mut listener = authority.bind().await.unwrap();
			let task = tokio::spawn(async move {
				let _temp = temp;
				let stream = listener.accept().await.unwrap();
				let mut socket = tokio_tungstenite::accept_async(stream).await.unwrap();
				let _ = socket.next().await;

				for response in initial(SERVER_ID) {
					socket.send(response).await.unwrap();
				}

				let Message::Text(request) = socket.next().await.unwrap().unwrap() else {
					panic!("text query");
				};
				let ClientMessage::Query(query) =
					serde_json::from_str::<ClientMessage>(&request).unwrap()
				else {
					panic!("query");
				};

				assert!(
					matches!(query.payload,QueryPayload::GetAgentUsageEstimate {work_id} if work_id.as_str()=="work")
				);

				let value = AgentUsageEstimateResult::Available {
					work_id: EntityId::new(returned_work).unwrap(),
					account_id: EntityId::new("account").unwrap(),
					observed_at_micros: 1,
					estimate: ThreadUsageEstimate {
						thread_id: "thread".into(),
						estimated_usage_credits_micros: 9_007_199_254_740_993,
						estimated_usage_usd_micros: None,
						native_usage_usd_micros: Some(1_234_567),
						groups: vec![],
					},
				};

				socket
					.send(typed(ServerMessage::QueryResult(QueryResultEnvelope {
						version: CURRENT_VERSION,
						server_id: ServerId::new(SERVER_ID).unwrap(),
						query_id: query.query_id,
						payload: QueryResultPayload::AgentUsageEstimate(value),
					})))
					.await
					.unwrap();

				drop(socket);

				listener.cleanup().unwrap();
			});
			let profile = ClientProfile::fixture(authority, ServerId::new(SERVER_ID).unwrap());
			let response =
				AgentClient::new(profile).usage_estimate(EntityId::new("work").unwrap()).await;

			task.await.unwrap();

			if returned_work == "work" {
				let AgentUsageEstimateResult::Available { estimate, .. } = response.unwrap() else {
					panic!("estimate");
				};

				assert_eq!(estimate.estimated_usage_credits_micros, 9_007_199_254_740_993);
				assert_eq!(estimate.estimated_usage_usd_micros, None);
				assert_eq!(estimate.native_usage_usd_micros, Some(1_234_567));
			} else {
				assert_eq!(response.unwrap_err(), ClientFailure::ProtocolMalformed);
			}
		}
	}

	#[tokio::test]
	async fn account_profile_client_rejects_identity_mismatch_and_default_email_leakage() {
		let mismatch = account_profile_query(
			profile_result(
				"40000000-0000-4000-8000-000000000002",
				AccountProfileEmailDto::Redacted,
			),
			false,
		)
		.await;

		assert_eq!(mismatch, Err(ClientFailure::ProtocolMalformed));

		let leaked = account_profile_query(
			profile_result(
				"40000000-0000-4000-8000-000000000001",
				AccountProfileEmailDto::Visible(
					WireText::new("iris@example.test").expect("fixture email is bounded"),
				),
			),
			false,
		)
		.await;

		assert_eq!(leaked, Err(ClientFailure::ProtocolMalformed));

		let unavailable_leak = account_profile_query(
			AccountProfileResult::Unavailable {
				error: AccountProfileErrorDto::ProviderUnavailable,
				email: AccountProfileEmailDto::Visible(
					WireText::new("iris@example.test").expect("fixture email is bounded"),
				),
				plan_type: Some(WireText::new("pro").expect("fixture plan is bounded")),
			},
			false,
		)
		.await;

		assert_eq!(unavailable_leak, Err(ClientFailure::ProtocolMalformed));
	}

	#[tokio::test]
	async fn reset_card_client_rejects_every_remote_profile_before_connect_or_send() {
		let profile = ClientProfile {
			profile_name: "remote".into(),
			kind: ProfileKind::Remote,
			local_transport: None,
			expected_server_id: ServerId::new(SERVER_ID).expect("test operation must succeed"),
		};
		let accounts = AccountClient::new(profile.clone());
		let client = ResetCardClient::new(profile);
		let account = EntityId::new("40000000-0000-4000-8000-000000000001")
			.expect("test operation must succeed");
		let key = IdempotencyKey::new("remote-reset-key").expect("test operation must succeed");
		let descriptor = ResetCardDescriptorDto::new(1, 2).expect("test operation must succeed");

		assert_eq!(accounts.list().await.unwrap_err(), ClientFailure::RemoteMutationUnsupported);
		assert_eq!(
			client.list(account.clone()).await.unwrap_err(),
			ClientFailure::RemoteMutationUnsupported
		);
		assert_eq!(
			client.status(key.clone()).await.unwrap_err(),
			ClientFailure::RemoteMutationUnsupported
		);
		assert_eq!(
			client.consume(account, descriptor, EntityRevision(1), key).await.unwrap_err(),
			ClientFailure::RemoteMutationUnsupported
		);
	}

	async fn fixture(
		initial: Vec<Message>,
		query: Vec<Message>,
	) -> (ClientProfile, JoinHandle<()>, TempDir) {
		let (temp, authority) = local_transport();
		let mut listener = authority.bind().await.expect("test operation must succeed");
		let task = tokio::spawn(async move {
			let stream = listener.accept().await.expect("test operation must succeed");
			let mut socket =
				tokio_tungstenite::accept_async(stream).await.expect("test operation must succeed");
			let hello = socket
				.next()
				.await
				.expect("test operation must succeed")
				.expect("test operation must succeed");
			let Message::Text(hello) = hello else { panic!("expected text hello") };
			let ClientMessage::Hello(hello) =
				serde_json::from_str(&hello).expect("test operation must succeed")
			else {
				panic!("expected typed hello")
			};

			assert_eq!(hello.version, CURRENT_VERSION);
			assert_eq!(
				hello.expected_server_id.expect("test operation must succeed").as_str(),
				SERVER_ID
			);

			for response in initial {
				// A fail-closed client can drop the stream while the server flushes
				// the response that caused the protocol failure.
				if socket.send(response).await.is_err() {
					break;
				}
			}

			if !query.is_empty() {
				let request = socket
					.next()
					.await
					.expect("test operation must succeed")
					.expect("test operation must succeed");
				let Message::Text(request) = request else { panic!("expected text query") };

				assert!(matches!(
					serde_json::from_str::<ClientMessage>(&request)
						.expect("test operation must succeed"),
					ClientMessage::Query(QueryEnvelope {
						version: CURRENT_VERSION,
						payload: QueryPayload::GetDoctorStatus,
						..
					})
				));

				for response in query {
					socket.send(response).await.expect("test operation must succeed");
				}
			}

			drop(socket);

			listener.cleanup().expect("test operation must succeed");
		});
		let profile = ClientProfile::fixture(
			authority,
			ServerId::new(SERVER_ID).expect("test operation must succeed"),
		);

		(profile, task, temp)
	}

	#[tokio::test]
	async fn one_shot_client_closes_after_a_complete_response() {
		let (temp, authority) = local_transport();
		let mut listener = authority.bind().await.expect("test operation must succeed");
		let expected = report();
		let response = expected.clone();
		let task = tokio::spawn(async move {
			let _temp = temp;
			let stream = listener.accept().await.expect("test operation must succeed");
			let mut socket =
				tokio_tungstenite::accept_async(stream).await.expect("test operation must succeed");

			socket.next().await.expect("hello must arrive").expect("hello must decode");

			for message in initial(SERVER_ID) {
				socket.send(message).await.expect("initial response must send");
			}

			socket.next().await.expect("query must arrive").expect("query must decode");
			socket.send(result(response)).await.expect("query response must send");

			let close = time::timeout(Duration::from_secs(1), socket.next())
				.await
				.expect("client close must be bounded")
				.expect("client close must arrive")
				.expect("client close must decode");

			assert!(matches!(close, Message::Close(_)));

			socket.flush().await.expect("close response must flush");
			listener.cleanup().expect("test operation must succeed");
		});
		let profile = ClientProfile::fixture(
			authority,
			ServerId::new(SERVER_ID).expect("test operation must succeed"),
		);

		assert_eq!(
			DoctorClient::new(profile).query().await.expect("test operation must succeed"),
			expected
		);

		task.await.expect("client lifecycle must settle before runtime shutdown");
	}

	#[tokio::test]
	async fn completed_command_survives_close_acknowledgement_past_operation_deadline() {
		let (temp, authority) = local_transport();
		let mut listener = authority.bind().await.expect("test operation must succeed");
		let account_id = EntityId::new("40000000-0000-4000-8000-000000000001")
			.expect("test operation must succeed");
		let descriptor = ResetCardDescriptorDto::new(1_700_000_000, 1_700_003_600)
			.expect("test operation must succeed");
		let expected_account_id = account_id.clone();
		let task = tokio::spawn(async move {
			let _temp = temp;
			let stream = listener.accept().await.expect("test operation must succeed");
			let mut socket =
				tokio_tungstenite::accept_async(stream).await.expect("test operation must succeed");

			socket.next().await.expect("hello must arrive").expect("hello must decode");

			for message in initial(SERVER_ID) {
				socket.send(message).await.expect("initial response must send");
			}

			let request =
				socket.next().await.expect("command must arrive").expect("command must decode");
			let Message::Text(request) = request else { panic!("expected text command") };
			let ClientMessage::Command(command) =
				serde_json::from_str::<ClientMessage>(&request).expect("command must be typed")
			else {
				panic!("expected typed command")
			};

			socket
				.send(typed(ServerMessage::CommandReceipt(CommandReceipt {
					version: CURRENT_VERSION,
					server_id: ServerId::new(SERVER_ID).expect("test operation must succeed"),
					client_command_id: command.client_command_id.clone(),
					idempotency_key: command.idempotency_key.clone(),
					disposition: ReceiptDisposition::Executed,
					original_client_command_id: command.client_command_id.clone(),
				})))
				.await
				.expect("command receipt must send");
			socket
				.send(typed(ServerMessage::CommandResult(CommandResultEnvelope {
					version: CURRENT_VERSION,
					server_id: ServerId::new(SERVER_ID).expect("test operation must succeed"),
					client_command_id: command.client_command_id,
					idempotency_key: command.idempotency_key,
					outcome: CommandOutcome::Succeeded,
					entity_revision: Some(EntityRevision(7)),
					payload: Some(ResultPayload::ResetCardOperationAccepted {
						account_id: expected_account_id,
						descriptor,
						state: ResetCardOperationResult::Prepared,
					}),
					error: None,
				})))
				.await
				.expect("command result must send");

			let close = socket.next().await.expect("close must arrive").expect("close must decode");

			assert!(matches!(close, Message::Close(_)));

			time::sleep(Duration::from_millis(300)).await;

			socket.flush().await.expect("delayed close acknowledgement must flush");
			listener.cleanup().expect("test operation must succeed");
		});
		let profile = ClientProfile::fixture(
			authority,
			ServerId::new(SERVER_ID).expect("test operation must succeed"),
		);
		let client = ResetCardClient { profile, timeout: Duration::from_millis(200) };

		assert_eq!(
			client
				.consume(
					account_id.clone(),
					descriptor,
					EntityRevision(7),
					IdempotencyKey::new("delayed-close-key").expect("test operation must succeed"),
				)
				.await
				.expect("completed response must remain authoritative"),
			ResetCardConsumeResponse::Accepted {
				account_id,
				descriptor,
				state: ResetCardOperationResult::Prepared,
				entity_revision: EntityRevision(7),
			}
		);

		task.await.expect("client lifecycle must settle before runtime shutdown");
	}

	#[tokio::test]
	async fn client_rejects_every_incomplete_current_report_but_accepts_arbitrary_order() {
		let complete = report();
		let incomplete = [
			DoctorReport::new(
				ServerId::new(SERVER_ID).expect("test operation must succeed"),
				CURRENT_VERSION,
				Vec::new(),
			)
			.expect("test operation must succeed"),
			DoctorReport::new(
				ServerId::new(SERVER_ID).expect("test operation must succeed"),
				CURRENT_VERSION,
				vec![DoctorCheck::new(DoctorComponent::Configuration, DoctorStatus::Ready)],
			)
			.expect("test operation must succeed"),
			DoctorReport::new(
				ServerId::new(SERVER_ID).expect("test operation must succeed"),
				CURRENT_VERSION,
				complete.checks()[..complete.checks().len() - 1].to_vec(),
			)
			.expect("test operation must succeed"),
		];

		for report in incomplete {
			let (profile, task, _temp) = fixture(initial(SERVER_ID), vec![result(report)]).await;

			assert_eq!(
				DoctorClient::new(profile).query().await.unwrap_err(),
				ClientFailure::ProtocolMalformed,
			);

			task.await.expect("test operation must succeed");
		}

		let mut reversed = complete.checks().to_vec();

		reversed.reverse();

		let reversed = DoctorReport::new(
			ServerId::new(SERVER_ID).expect("test operation must succeed"),
			CURRENT_VERSION,
			reversed,
		)
		.expect("test operation must succeed");
		let (profile, task, _temp) =
			fixture(initial(SERVER_ID), vec![result(reversed.clone())]).await;

		assert_eq!(
			DoctorClient::new(profile).query().await.expect("test operation must succeed"),
			reversed
		);

		task.await.expect("test operation must succeed");
	}

	#[tokio::test]
	async fn every_refusal_phase_verifies_envelope_identity_before_classification() {
		let wrong_version = refusal(
			"wrong-server",
			Refusal::ServiceVersionMismatch {
				requested: ProtocolVersion { major: 2, minor: 0 },
				supported: CURRENT_VERSION,
			},
		);
		let (profile, task, _temp) = fixture(vec![wrong_version], Vec::new()).await;

		assert_eq!(
			DoctorClient::new(profile).query().await.unwrap_err(),
			ClientFailure::ServerIdentityMismatch,
		);

		task.await.expect("test operation must succeed");

		let mut wrong_protocol = initial(SERVER_ID);

		wrong_protocol[1] = refusal(
			"wrong-server",
			Refusal::ProtocolViolation {
				message: WireText::new("untrusted-order").expect("test operation must succeed"),
			},
		);

		let (profile, task, _temp) = fixture(wrong_protocol, Vec::new()).await;

		assert_eq!(
			DoctorClient::new(profile).query().await.unwrap_err(),
			ClientFailure::ServerIdentityMismatch,
		);

		task.await.expect("test operation must succeed");

		let wrong_backpressure =
			refusal("wrong-server", Refusal::Backpressure { queue_capacity: 1 });
		let (profile, task, _temp) = fixture(initial(SERVER_ID), vec![wrong_backpressure]).await;

		assert_eq!(
			DoctorClient::new(profile).query().await.unwrap_err(),
			ClientFailure::ServerIdentityMismatch,
		);

		task.await.expect("test operation must succeed");
	}

	#[tokio::test]
	async fn snapshot_result_and_query_identity_fail_closed_before_report_acceptance() {
		let mut wrong_snapshot_version = initial(SERVER_ID);

		wrong_snapshot_version[1] = typed(ServerMessage::Snapshot(SnapshotEnvelope {
			version: ProtocolVersion { major: 2, minor: 0 },
			server_id: ServerId::new(SERVER_ID).expect("test operation must succeed"),
			cursor: Cursor(0),
			items: Vec::new(),
		}));

		let (profile, task, _temp) = fixture(wrong_snapshot_version, Vec::new()).await;

		assert_eq!(
			DoctorClient::new(profile).query().await.unwrap_err(),
			ClientFailure::ServiceVersionMismatch,
		);

		task.await.expect("test operation must succeed");

		let wrong_result_version = typed(ServerMessage::QueryResult(QueryResultEnvelope {
			version: ProtocolVersion { major: 2, minor: 0 },
			server_id: ServerId::new(SERVER_ID).expect("test operation must succeed"),
			query_id: QueryId::new("decodex-cli-doctor").expect("test operation must succeed"),
			payload: QueryResultPayload::DoctorStatus(report()),
		}));
		let (profile, task, _temp) = fixture(initial(SERVER_ID), vec![wrong_result_version]).await;

		assert_eq!(
			DoctorClient::new(profile).query().await.unwrap_err(),
			ClientFailure::ServiceVersionMismatch,
		);

		task.await.expect("test operation must succeed");

		let wrong_query_id = typed(ServerMessage::QueryResult(QueryResultEnvelope {
			version: CURRENT_VERSION,
			server_id: ServerId::new(SERVER_ID).expect("test operation must succeed"),
			query_id: QueryId::new("wrong-query").expect("test operation must succeed"),
			payload: QueryResultPayload::DoctorStatus(report()),
		}));
		let (profile, task, _temp) = fixture(initial(SERVER_ID), vec![wrong_query_id]).await;

		assert_eq!(
			DoctorClient::new(profile).query().await.unwrap_err(),
			ClientFailure::ProtocolMalformed,
		);

		task.await.expect("test operation must succeed");

		let mut wrong_order = initial(SERVER_ID);

		wrong_order[1] = result(report());

		let (profile, task, _temp) = fixture(wrong_order, Vec::new()).await;

		assert_eq!(
			DoctorClient::new(profile).query().await.unwrap_err(),
			ClientFailure::ProtocolMalformed,
		);

		task.await.expect("test operation must succeed");
	}

	#[tokio::test]
	async fn interleaved_events_verify_version_and_identity_and_preserve_valid_order() {
		for (event, expected) in [
			(
				event(ProtocolVersion { major: 2, minor: 0 }, SERVER_ID),
				ClientFailure::ServiceVersionMismatch,
			),
			(event(CURRENT_VERSION, "wrong-server"), ClientFailure::ServerIdentityMismatch),
		] {
			let (profile, task, _temp) = fixture(initial(SERVER_ID), vec![event]).await;

			assert_eq!(DoctorClient::new(profile).query().await.unwrap_err(), expected);

			task.await.expect("test operation must succeed");
		}

		let expected = report();
		let responses = vec![event(CURRENT_VERSION, SERVER_ID), result(expected.clone())];
		let (profile, task, _temp) = fixture(initial(SERVER_ID), responses).await;

		assert_eq!(
			DoctorClient::new(profile).query().await.expect("test operation must succeed"),
			expected
		);

		task.await.expect("test operation must succeed");
	}

	#[tokio::test]
	async fn reset_card_consume_sends_once_and_verifies_receipt_and_result() {
		let (temp, authority) = local_transport();
		let mut listener = authority.bind().await.expect("test operation must succeed");
		let descriptor = ResetCardDescriptorDto::new(1_700_000_000, 1_700_003_600)
			.expect("test operation must succeed");
		let expected_descriptor = descriptor;
		let task = tokio::spawn(async move {
			let _temp = temp;
			let stream = listener.accept().await.expect("test operation must succeed");
			let mut socket =
				tokio_tungstenite::accept_async(stream).await.expect("test operation must succeed");

			assert!(matches!(next_client_message(&mut socket).await, ClientMessage::Hello(_)));

			for response in initial(SERVER_ID) {
				socket.send(response).await.expect("test operation must succeed");
			}

			let ClientMessage::Command(command) = next_client_message(&mut socket).await else {
				panic!("expected typed command")
			};
			let client_command_id = ClientCommandId::new("reset-card-use:operator-key")
				.expect("test operation must succeed");
			let idempotency_key =
				IdempotencyKey::new("operator-key").expect("test operation must succeed");

			assert_eq!(command.client_command_id, client_command_id);
			assert_eq!(command.idempotency_key, idempotency_key);
			assert_eq!(command.expected_revision, Some(EntityRevision(7)));

			socket
				.send(typed(ServerMessage::CommandReceipt(CommandReceipt {
					version: CURRENT_VERSION,
					server_id: ServerId::new(SERVER_ID).expect("test operation must succeed"),
					client_command_id: client_command_id.clone(),
					idempotency_key: idempotency_key.clone(),
					disposition: ReceiptDisposition::Executed,
					original_client_command_id: client_command_id.clone(),
				})))
				.await
				.expect("test operation must succeed");
			socket
				.send(event(CURRENT_VERSION, SERVER_ID))
				.await
				.expect("test operation must succeed");
			socket
				.send(typed(ServerMessage::CommandResult(CommandResultEnvelope {
					version: CURRENT_VERSION,
					server_id: ServerId::new(SERVER_ID).expect("test operation must succeed"),
					client_command_id,
					idempotency_key,
					outcome: CommandOutcome::Succeeded,
					entity_revision: Some(EntityRevision(7)),
					payload: Some(ResultPayload::ResetCardOperationAccepted {
						account_id: EntityId::new("40000000-0000-4000-8000-000000000001")
							.expect("test operation must succeed"),
						descriptor: expected_descriptor,
						state: ResetCardOperationResult::Prepared,
					}),
					error: None,
				})))
				.await
				.expect("test operation must succeed");

			if let Ok(Some(Ok(Message::Text(message)))) =
				time::timeout(Duration::from_millis(50), socket.next()).await
			{
				assert!(
					!matches!(
						serde_json::from_str::<ClientMessage>(&message),
						Ok(ClientMessage::Command(_))
					),
					"consume was retried automatically",
				);
			}

			drop(socket);

			listener.cleanup().expect("test operation must succeed");
		});
		let profile = ClientProfile::fixture(
			authority,
			ServerId::new(SERVER_ID).expect("test operation must succeed"),
		);
		let response = ResetCardClient::new(profile)
			.consume(
				EntityId::new("40000000-0000-4000-8000-000000000001")
					.expect("test operation must succeed"),
				descriptor,
				EntityRevision(7),
				IdempotencyKey::new("operator-key").expect("test operation must succeed"),
			)
			.await
			.expect("test operation must succeed");

		assert_eq!(
			response,
			ResetCardConsumeResponse::Accepted {
				account_id: EntityId::new("40000000-0000-4000-8000-000000000001")
					.expect("test operation must succeed"),
				descriptor,
				state: ResetCardOperationResult::Prepared,
				entity_revision: EntityRevision(7),
			}
		);

		task.await.expect("test operation must succeed");
	}

	#[tokio::test]
	async fn reset_card_consume_preserves_key_when_application_acceptance_is_unknown() {
		let (temp, authority) = local_transport();
		let mut listener = authority.bind().await.expect("test operation must succeed");
		let task = tokio::spawn(async move {
			let _temp = temp;
			let stream = listener.accept().await.expect("test operation must succeed");
			let mut socket =
				tokio_tungstenite::accept_async(stream).await.expect("test operation must succeed");
			let _ = socket.next().await;

			for response in initial(SERVER_ID) {
				socket.send(response).await.expect("test operation must succeed");
			}

			let request = socket
				.next()
				.await
				.expect("test operation must succeed")
				.expect("test operation must succeed");
			let Message::Text(request) = request else { panic!("expected text command") };
			let ClientMessage::Command(command) = serde_json::from_str::<ClientMessage>(&request)
				.expect("test operation must succeed")
			else {
				panic!("expected typed command")
			};

			socket
				.send(typed(ServerMessage::CommandReceipt(CommandReceipt {
					version: CURRENT_VERSION,
					server_id: ServerId::new(SERVER_ID).expect("test operation must succeed"),
					client_command_id: command.client_command_id.clone(),
					idempotency_key: command.idempotency_key.clone(),
					disposition: ReceiptDisposition::Executed,
					original_client_command_id: command.client_command_id.clone(),
				})))
				.await
				.expect("test operation must succeed");
			socket
				.send(typed(ServerMessage::CommandResult(CommandResultEnvelope {
					version: CURRENT_VERSION,
					server_id: ServerId::new(SERVER_ID).expect("test operation must succeed"),
					client_command_id: command.client_command_id,
					idempotency_key: command.idempotency_key,
					outcome: CommandOutcome::AcceptanceUnknown,
					entity_revision: None,
					payload: None,
					error: Some(CommandError::AcceptanceUnknown),
				})))
				.await
				.expect("test operation must succeed");

			drop(socket);

			listener.cleanup().expect("test operation must succeed");
		});
		let profile = ClientProfile::fixture(
			authority,
			ServerId::new(SERVER_ID).expect("test operation must succeed"),
		);
		let response = ResetCardClient::new(profile)
			.consume(
				EntityId::new("40000000-0000-4000-8000-000000000001")
					.expect("test operation must succeed"),
				ResetCardDescriptorDto::new(1, 2).expect("test operation must succeed"),
				EntityRevision(7),
				IdempotencyKey::new("operator-key").expect("test operation must succeed"),
			)
			.await
			.expect("test operation must succeed");

		assert_eq!(
			response,
			ResetCardConsumeResponse::PotentiallyDispatched {
				failure: ClientFailure::ApplicationAcceptanceUnknown,
			},
		);

		task.await.expect("test operation must succeed");
	}

	#[tokio::test]
	async fn reset_card_consume_rejects_a_mismatched_receipt_key() {
		let (temp, authority) = local_transport();
		let mut listener = authority.bind().await.expect("test operation must succeed");
		let task = tokio::spawn(async move {
			let _temp = temp;
			let stream = listener.accept().await.expect("test operation must succeed");
			let mut socket =
				tokio_tungstenite::accept_async(stream).await.expect("test operation must succeed");
			let _ = socket.next().await;

			for response in initial(SERVER_ID) {
				socket.send(response).await.expect("test operation must succeed");
			}

			let _ = socket.next().await;
			let client_command_id = ClientCommandId::new("reset-card-use:operator-key")
				.expect("test operation must succeed");

			socket
				.send(typed(ServerMessage::CommandReceipt(CommandReceipt {
					version: CURRENT_VERSION,
					server_id: ServerId::new(SERVER_ID).expect("test operation must succeed"),
					client_command_id: client_command_id.clone(),
					idempotency_key: IdempotencyKey::new("wrong-key")
						.expect("test operation must succeed"),
					disposition: ReceiptDisposition::Executed,
					original_client_command_id: client_command_id,
				})))
				.await
				.expect("test operation must succeed");

			drop(socket);

			listener.cleanup().expect("test operation must succeed");
		});
		let profile = ClientProfile::fixture(
			authority,
			ServerId::new(SERVER_ID).expect("test operation must succeed"),
		);
		let response = ResetCardClient::new(profile)
			.consume(
				EntityId::new("40000000-0000-4000-8000-000000000001")
					.expect("test operation must succeed"),
				ResetCardDescriptorDto::new(1, 2).expect("test operation must succeed"),
				EntityRevision(7),
				IdempotencyKey::new("operator-key").expect("test operation must succeed"),
			)
			.await
			.expect("test operation must succeed");

		assert_eq!(
			response,
			ResetCardConsumeResponse::PotentiallyDispatched {
				failure: ClientFailure::ProtocolMalformed
			}
		);

		task.await.expect("test operation must succeed");
	}

	#[tokio::test]
	async fn reset_card_consume_rejects_success_after_a_refused_receipt() {
		let (temp, authority) = local_transport();
		let mut listener = authority.bind().await.expect("test operation must succeed");
		let descriptor = ResetCardDescriptorDto::new(1, 2).expect("test operation must succeed");
		let result_descriptor = descriptor;
		let task = tokio::spawn(async move {
			let _temp = temp;
			let stream = listener.accept().await.expect("test operation must succeed");
			let mut socket =
				tokio_tungstenite::accept_async(stream).await.expect("test operation must succeed");
			let _ = socket.next().await;

			for response in initial(SERVER_ID) {
				socket.send(response).await.expect("test operation must succeed");
			}

			let request = socket
				.next()
				.await
				.expect("test operation must succeed")
				.expect("test operation must succeed");
			let Message::Text(request) = request else { panic!("expected text command") };
			let ClientMessage::Command(command) = serde_json::from_str::<ClientMessage>(&request)
				.expect("test operation must succeed")
			else {
				panic!("expected typed command")
			};

			socket
				.send(typed(ServerMessage::CommandReceipt(CommandReceipt {
					version: CURRENT_VERSION,
					server_id: ServerId::new(SERVER_ID).expect("test operation must succeed"),
					client_command_id: command.client_command_id.clone(),
					idempotency_key: command.idempotency_key.clone(),
					disposition: ReceiptDisposition::Refused,
					original_client_command_id: command.client_command_id.clone(),
				})))
				.await
				.expect("test operation must succeed");
			socket
				.send(typed(ServerMessage::CommandResult(CommandResultEnvelope {
					version: CURRENT_VERSION,
					server_id: ServerId::new(SERVER_ID).expect("test operation must succeed"),
					client_command_id: command.client_command_id,
					idempotency_key: command.idempotency_key,
					outcome: CommandOutcome::Succeeded,
					entity_revision: Some(EntityRevision(7)),
					payload: Some(ResultPayload::ResetCardOperationAccepted {
						account_id: EntityId::new("40000000-0000-4000-8000-000000000001")
							.expect("test operation must succeed"),
						descriptor: result_descriptor,
						state: ResetCardOperationResult::Prepared,
					}),
					error: None,
				})))
				.await
				.expect("test operation must succeed");

			drop(socket);

			listener.cleanup().expect("test operation must succeed");
		});
		let profile = ClientProfile::fixture(
			authority,
			ServerId::new(SERVER_ID).expect("test operation must succeed"),
		);
		let response = ResetCardClient::new(profile)
			.consume(
				EntityId::new("40000000-0000-4000-8000-000000000001")
					.expect("test operation must succeed"),
				descriptor,
				EntityRevision(7),
				IdempotencyKey::new("operator-key").expect("test operation must succeed"),
			)
			.await
			.expect("test operation must succeed");

		assert_eq!(
			response,
			ResetCardConsumeResponse::PotentiallyDispatched {
				failure: ClientFailure::ProtocolMalformed
			}
		);

		task.await.expect("test operation must succeed");
	}

	#[tokio::test]
	async fn reset_card_consume_rejects_a_mismatched_returned_revision() {
		let (temp, authority) = local_transport();
		let mut listener = authority.bind().await.expect("test operation must succeed");
		let descriptor = ResetCardDescriptorDto::new(1, 2).expect("test operation must succeed");
		let result_descriptor = descriptor;
		let task = tokio::spawn(async move {
			let _temp = temp;
			let stream = listener.accept().await.expect("test operation must succeed");
			let mut socket =
				tokio_tungstenite::accept_async(stream).await.expect("test operation must succeed");
			let _ = socket.next().await;

			for response in initial(SERVER_ID) {
				socket.send(response).await.expect("test operation must succeed");
			}

			let request = socket
				.next()
				.await
				.expect("test operation must succeed")
				.expect("test operation must succeed");
			let Message::Text(request) = request else { panic!("expected text command") };
			let ClientMessage::Command(command) = serde_json::from_str::<ClientMessage>(&request)
				.expect("test operation must succeed")
			else {
				panic!("expected typed command")
			};

			socket
				.send(typed(ServerMessage::CommandReceipt(CommandReceipt {
					version: CURRENT_VERSION,
					server_id: ServerId::new(SERVER_ID).expect("test operation must succeed"),
					client_command_id: command.client_command_id.clone(),
					idempotency_key: command.idempotency_key.clone(),
					disposition: ReceiptDisposition::Executed,
					original_client_command_id: command.client_command_id.clone(),
				})))
				.await
				.expect("test operation must succeed");
			socket
				.send(typed(ServerMessage::CommandResult(CommandResultEnvelope {
					version: CURRENT_VERSION,
					server_id: ServerId::new(SERVER_ID).expect("test operation must succeed"),
					client_command_id: command.client_command_id,
					idempotency_key: command.idempotency_key,
					outcome: CommandOutcome::Succeeded,
					entity_revision: Some(EntityRevision(8)),
					payload: Some(ResultPayload::ResetCardOperationAccepted {
						account_id: EntityId::new("40000000-0000-4000-8000-000000000001")
							.expect("test operation must succeed"),
						descriptor: result_descriptor,
						state: ResetCardOperationResult::Prepared,
					}),
					error: None,
				})))
				.await
				.expect("test operation must succeed");

			drop(socket);

			listener.cleanup().expect("test operation must succeed");
		});
		let profile = ClientProfile::fixture(
			authority,
			ServerId::new(SERVER_ID).expect("test operation must succeed"),
		);
		let response = ResetCardClient::new(profile)
			.consume(
				EntityId::new("40000000-0000-4000-8000-000000000001")
					.expect("test operation must succeed"),
				descriptor,
				EntityRevision(7),
				IdempotencyKey::new("operator-key").expect("test operation must succeed"),
			)
			.await
			.expect("test operation must succeed");

		assert_eq!(
			response,
			ResetCardConsumeResponse::PotentiallyDispatched {
				failure: ClientFailure::ProtocolMalformed
			}
		);

		task.await.expect("test operation must succeed");
	}

	#[tokio::test]
	async fn reset_card_consume_error_before_send_guarantees_no_dispatch() {
		let (_temp, authority) = local_transport();
		let profile = ClientProfile::fixture(
			authority,
			ServerId::new(SERVER_ID).expect("test operation must succeed"),
		);
		let failure = ResetCardClient::new(profile)
			.consume(
				EntityId::new("40000000-0000-4000-8000-000000000001")
					.expect("test operation must succeed"),
				ResetCardDescriptorDto::new(1, 2).expect("test operation must succeed"),
				EntityRevision(7),
				IdempotencyKey::new("operator-key").expect("test operation must succeed"),
			)
			.await
			.unwrap_err();

		assert_eq!(failure, ClientFailure::ProtocolDisconnected);
	}

	#[tokio::test]
	async fn disconnected_malformed_oversized_and_timeout_fail_closed() {
		let (_temp, authority) = local_transport();
		let profile = ClientProfile::fixture(
			authority,
			ServerId::new(SERVER_ID).expect("test operation must succeed"),
		);

		assert_eq!(
			DoctorClient::new(profile).query().await.unwrap_err(),
			ClientFailure::ProtocolDisconnected,
		);

		let (profile, task, _temp) =
			fixture(vec![Message::Text("untrusted-parser-marker".into())], Vec::new()).await;
		let error = DoctorClient::new(profile).query().await.unwrap_err();

		assert_eq!(error, ClientFailure::ProtocolMalformed);
		assert!(!format!("{error:?} {error}").contains("untrusted-parser-marker"));

		task.await.expect("test operation must succeed");

		let oversized = Message::Text("x".repeat(super::MAX_CLIENT_MESSAGE_BYTES + 1).into());
		let (profile, task, _temp) = fixture(vec![oversized], Vec::new()).await;

		assert_eq!(
			DoctorClient::new(profile).query().await.unwrap_err(),
			ClientFailure::ProtocolBackpressure,
		);

		task.await.expect("test operation must succeed");

		let (temp, authority) = local_transport();
		let mut listener = authority.bind().await.expect("test operation must succeed");
		let task = tokio::spawn(async move {
			let stream = listener.accept().await.expect("test operation must succeed");
			let mut socket =
				tokio_tungstenite::accept_async(stream).await.expect("test operation must succeed");
			let _ = socket.next().await;

			time::sleep(Duration::from_secs(1)).await;
		});
		let profile = ClientProfile::fixture(
			authority,
			ServerId::new(SERVER_ID).expect("test operation must succeed"),
		);
		let client = DoctorClient {
			transport: ResetCardClient { profile, timeout: Duration::from_millis(20) },
		};

		assert_eq!(client.query().await.unwrap_err(), ClientFailure::ProtocolTimeout);

		task.abort();

		let _ = task.await;

		drop(temp);
	}
	#[tokio::test]
	async fn native_media_wire_rejects_cross_item_mixed_content_and_unbounded_chunks() {
		for change in
			["none", "item", "offset", "empty", "chunk", "total", "capacity", "fingerprint", "mime"]
		{
			let (temp, authority) = local_transport();
			let mut listener = authority.bind().await.unwrap();
			let request = AgentMediaRequest {
				work_id: EntityId::new("work").unwrap(),
				thread_id: EntityId::new("thread").unwrap(),
				turn_id: EntityId::new("turn").unwrap(),
				item_id: EntityId::new("item").unwrap(),
				index: 2,
				offset: 5,
				fingerprint: Some(EntityId::new("a".repeat(64)).unwrap()),
			};
			let expected = request.clone();
			let task = tokio::spawn(async move {
				let _temp = temp;
				let mut socket = tokio_tungstenite::accept_async(listener.accept().await.unwrap())
					.await
					.unwrap();
				let _ = socket.next().await;

				for response in initial(SERVER_ID) {
					socket.send(response).await.unwrap();
				}

				let Message::Text(text) = socket.next().await.unwrap().unwrap() else {
					panic!("text query")
				};
				let ClientMessage::Query(query) =
					serde_json::from_str::<ClientMessage>(&text).unwrap()
				else {
					panic!("query")
				};
				let QueryPayload::GetAgentMedia { request: actual } = query.payload else {
					panic!("media request")
				};

				assert_eq!(actual, expected);

				let mut returned = actual;

				if change == "item" {
					returned.item_id = EntityId::new("another-item").unwrap();
				}
				if change == "offset" {
					returned.offset += 1;
				}

				let bytes = match change {
					"empty" => vec![],
					"chunk" => vec![255; AGENT_MEDIA_CHUNK_BYTES + 1],
					_ => vec![255; AGENT_MEDIA_CHUNK_BYTES],
				};
				let total_bytes = match change {
					"total" => 4,
					"capacity" => MAX_AGENT_MEDIA_BYTES as u32 + 1,
					_ => 5 + bytes.len() as u32,
				};
				let result = AgentMediaResult::Available {
					request: Box::new(returned),
					account_id: EntityId::new("account").unwrap(),
					fingerprint: EntityId::new(
						if change == "fingerprint" { "b" } else { "a" }.repeat(64),
					)
					.unwrap(),
					mime_type: if change == "mime" { "x".repeat(129) } else { "image/png".into() },
					total_bytes,
					bytes,
				};

				socket
					.send(typed(ServerMessage::QueryResult(QueryResultEnvelope {
						version: CURRENT_VERSION,
						server_id: ServerId::new(SERVER_ID).unwrap(),
						query_id: query.query_id,
						payload: QueryResultPayload::AgentMedia(result),
					})))
					.await
					.unwrap();

				drop(socket);

				listener.cleanup().unwrap();
			});
			let profile = ClientProfile::fixture(authority, ServerId::new(SERVER_ID).unwrap());
			let result = AgentClient::new(profile).media(request).await;

			task.await.unwrap();

			if change == "none" {
				assert!(matches!(result, Ok(AgentMediaResult::Available { .. })));
			} else {
				assert_eq!(result.unwrap_err(), ClientFailure::ProtocolMalformed, "{change}");
			}
		}
	}
	#[tokio::test]
	async fn native_app_ui_wire_rejects_cross_item_mixed_content_and_unbounded_chunks() {
		for change in
			["none", "item", "offset", "empty", "chunk", "total", "capacity", "fingerprint"]
		{
			let (temp, authority) = local_transport();
			let mut listener = authority.bind().await.unwrap();
			let request = AgentAppUiRequest {
				work_id: EntityId::new("work").unwrap(),
				thread_id: EntityId::new("thread").unwrap(),
				turn_id: EntityId::new("turn").unwrap(),
				item_id: EntityId::new("item").unwrap(),
				offset: 5,
				fingerprint: Some(EntityId::new("a".repeat(64)).unwrap()),
			};
			let expected = request.clone();
			let task = tokio::spawn(async move {
				let _temp = temp;
				let mut socket = tokio_tungstenite::accept_async(listener.accept().await.unwrap())
					.await
					.unwrap();
				let _ = socket.next().await;

				for response in initial(SERVER_ID) {
					socket.send(response).await.unwrap();
				}

				let Message::Text(text) = socket.next().await.unwrap().unwrap() else {
					panic!("text query")
				};
				let ClientMessage::Query(query) =
					serde_json::from_str::<ClientMessage>(&text).unwrap()
				else {
					panic!("query")
				};
				let QueryPayload::GetAgentAppUi { request: actual } = query.payload else {
					panic!("media request")
				};

				assert_eq!(actual, expected);

				let mut returned = actual;

				if change == "item" {
					returned.item_id = EntityId::new("another-item").unwrap();
				}
				if change == "offset" {
					returned.offset += 1;
				}

				let bytes = match change {
					"empty" => vec![],
					"chunk" => vec![255; AGENT_APP_UI_CHUNK_BYTES + 1],
					_ => vec![255; AGENT_APP_UI_CHUNK_BYTES],
				};
				let total_bytes = match change {
					"total" => 4,
					"capacity" => MAX_AGENT_APP_UI_BYTES as u32 + 1,
					_ => 5 + bytes.len() as u32,
				};
				let result = AgentAppUiResult::Available {
					request: Box::new(returned),
					account_id: EntityId::new("account").unwrap(),
					source_fingerprint: EntityId::new("c".repeat(64)).unwrap(),
					fingerprint: EntityId::new(
						if change == "fingerprint" { "b" } else { "a" }.repeat(64),
					)
					.unwrap(),
					total_bytes,
					bytes,
				};

				socket
					.send(typed(ServerMessage::QueryResult(QueryResultEnvelope {
						version: CURRENT_VERSION,
						server_id: ServerId::new(SERVER_ID).unwrap(),
						query_id: query.query_id,
						payload: QueryResultPayload::AgentAppUi(result),
					})))
					.await
					.unwrap();

				drop(socket);

				listener.cleanup().unwrap();
			});
			let profile = ClientProfile::fixture(authority, ServerId::new(SERVER_ID).unwrap());
			let result = AgentClient::new(profile).app_ui(request).await;

			task.await.unwrap();

			if change == "none" {
				assert!(matches!(result, Ok(AgentAppUiResult::Available { .. })));
			} else {
				assert_eq!(result.unwrap_err(), ClientFailure::ProtocolMalformed, "{change}");
			}
		}
	}
	#[tokio::test]
	async fn native_app_ui_receipt_wire_rejects_cross_item_mixed_content_and_unbounded_chunks() {
		for change in
			["none", "item", "offset", "empty", "chunk", "total", "capacity", "fingerprint"]
		{
			let (temp, authority) = local_transport();
			let mut listener = authority.bind().await.unwrap();
			let request = AgentAppUiReceiptRequest {
				work_id: EntityId::new("work").unwrap(),
				operation_id: EntityId::new("item").unwrap(),
				offset: 5,
				fingerprint: Some(EntityId::new("a".repeat(64)).unwrap()),
			};
			let expected = request.clone();
			let task = tokio::spawn(async move {
				let _temp = temp;
				let mut socket = tokio_tungstenite::accept_async(listener.accept().await.unwrap())
					.await
					.unwrap();
				let _ = socket.next().await;

				for response in initial(SERVER_ID) {
					socket.send(response).await.unwrap();
				}

				let Message::Text(text) = socket.next().await.unwrap().unwrap() else {
					panic!("text query")
				};
				let ClientMessage::Query(query) =
					serde_json::from_str::<ClientMessage>(&text).unwrap()
				else {
					panic!("query")
				};
				let QueryPayload::GetAgentAppUiReceipt { request: actual } = query.payload else {
					panic!("media request")
				};

				assert_eq!(actual, expected);

				let mut returned = actual;

				if change == "item" {
					returned.operation_id = EntityId::new("another-item").unwrap();
				}
				if change == "offset" {
					returned.offset += 1;
				}

				let bytes = match change {
					"empty" => vec![],
					"chunk" => vec![255; AGENT_APP_UI_RECEIPT_CHUNK_BYTES + 1],
					_ => vec![255; AGENT_APP_UI_RECEIPT_CHUNK_BYTES],
				};
				let total_bytes = match change {
					"total" => 4,
					"capacity" => MAX_AGENT_APP_UI_RECEIPT_BYTES as u32 + 1,
					_ => 5 + bytes.len() as u32,
				};
				let result = AgentAppUiReceiptResult::Available {
					request: Box::new(returned),
					fingerprint: EntityId::new(
						if change == "fingerprint" { "b" } else { "a" }.repeat(64),
					)
					.unwrap(),
					total_bytes,
					bytes,
				};

				socket
					.send(typed(ServerMessage::QueryResult(QueryResultEnvelope {
						version: CURRENT_VERSION,
						server_id: ServerId::new(SERVER_ID).unwrap(),
						query_id: query.query_id,
						payload: QueryResultPayload::AgentAppUiReceipt(result),
					})))
					.await
					.unwrap();

				drop(socket);

				listener.cleanup().unwrap();
			});
			let profile = ClientProfile::fixture(authority, ServerId::new(SERVER_ID).unwrap());
			let result = AgentClient::new(profile).app_ui_receipt(request).await;

			task.await.unwrap();

			if change == "none" {
				assert!(matches!(result, Ok(AgentAppUiReceiptResult::Available { .. })));
			} else {
				assert_eq!(result.unwrap_err(), ClientFailure::ProtocolMalformed, "{change}");
			}
		}
	}
	#[tokio::test]
	async fn input_receipts_wire_rejects_stale_or_different_work_records() {
		for change in ["none", "work", "replay", "delivered", "disposed", "cursor"] {
			let (temp, authority) = local_transport();
			let mut listener = authority.bind().await.unwrap();
			let task = tokio::spawn(async move {
				let _temp = temp;
				let mut socket = tokio_tungstenite::accept_async(listener.accept().await.unwrap())
					.await
					.unwrap();
				let _ = socket.next().await;

				for response in initial(SERVER_ID) {
					socket.send(response).await.unwrap();
				}

				let Message::Text(text) = socket.next().await.unwrap().unwrap() else {
					panic!("query")
				};
				let ClientMessage::Query(query) =
					serde_json::from_str::<ClientMessage>(&text).unwrap()
				else {
					panic!("query")
				};

				assert!(
					matches!(&query.payload,QueryPayload::GetAgentInputReceipts {work_id,after:Some(40)} if work_id.as_str()=="work")
				);

				let entry = AgentHistoryEntryDto {
					native_source: None,
					turn_id: None,
					weather: Vec::new(),
					receipt: Some(AgentHistoryReceiptDto {
						voice: None,
						unsent_reason: None,
						voice_session_id: None,
						event_kind: "user_message".into(),
						delivered_turn_id: (change == "delivered").then(|| "turn".into()),
						disposed: change == "disposed",
					}),
					activity: None,
					usage: None,
					duration_ms: None,
					id: if change == "replay" { 40 } else { 41 },
					kind: "user".into(),
					text: "Pending input".into(),
					created_at_micros: 1,
				};
				let result = AgentInputReceiptsResult::Available {
					work_id: EntityId::new(if change == "work" { "other" } else { "work" })
						.unwrap(),
					next_after: Some(if change == "cursor" { 42 } else { entry.id }),
					entries: vec![entry],
					shortened: false,
				};

				socket
					.send(typed(ServerMessage::QueryResult(QueryResultEnvelope {
						version: CURRENT_VERSION,
						server_id: ServerId::new(SERVER_ID).unwrap(),
						query_id: query.query_id,
						payload: QueryResultPayload::AgentInputReceipts(result),
					})))
					.await
					.unwrap();

				drop(socket);

				listener.cleanup().unwrap();
			});
			let profile = ClientProfile::fixture(authority, ServerId::new(SERVER_ID).unwrap());
			let result = AgentClient::new(profile)
				.input_receipts(EntityId::new("work").unwrap(), Some(40))
				.await;

			task.await.unwrap();

			if change == "none" {
				assert!(matches!(result, Ok(AgentInputReceiptsResult::Available { .. })));
			} else {
				assert_eq!(result.unwrap_err(), ClientFailure::ProtocolMalformed, "{change}");
			}
		}
	}
	#[tokio::test]
	async fn steer_receipt_wire_requires_all_submission_identity_fields() {
		for change in ["none", "work", "thread", "turn", "submission"] {
			let (temp, authority) = local_transport();
			let mut listener = authority.bind().await.unwrap();
			let identity = AgentSteerIdentity {
				work_id: EntityId::new("work").unwrap(),
				thread_id: WireText::new("thread").unwrap(),
				turn_id: WireText::new("turn").unwrap(),
				submission_id: IdempotencyKey::new("submission").unwrap(),
			};
			let expected = identity.clone();
			let task = tokio::spawn(async move {
				let _temp = temp;
				let mut socket = tokio_tungstenite::accept_async(listener.accept().await.unwrap())
					.await
					.unwrap();
				let _ = socket.next().await;

				for response in initial(SERVER_ID) {
					socket.send(response).await.unwrap();
				}

				let Message::Text(text) = socket.next().await.unwrap().unwrap() else {
					panic!("query")
				};
				let ClientMessage::Query(query) =
					serde_json::from_str::<ClientMessage>(&text).unwrap()
				else {
					panic!("query")
				};

				assert!(
					matches!(&query.payload, QueryPayload::GetAgentSteerReceipt { identity } if identity == &expected)
				);

				let mut actual = expected;

				match change {
					"work" => actual.work_id = EntityId::new("other").unwrap(),
					"thread" => actual.thread_id = WireText::new("other").unwrap(),
					"turn" => actual.turn_id = WireText::new("other").unwrap(),
					"submission" => actual.submission_id = IdempotencyKey::new("other").unwrap(),
					_ => {},
				}

				socket
					.send(typed(ServerMessage::QueryResult(QueryResultEnvelope {
						version: CURRENT_VERSION,
						server_id: ServerId::new(SERVER_ID).unwrap(),
						query_id: query.query_id,
						payload: QueryResultPayload::AgentSteerReceipt(
							AgentSteerReceiptResult::Confirmed { identity: actual },
						),
					})))
					.await
					.unwrap();

				drop(socket);

				listener.cleanup().unwrap();
			});
			let profile = ClientProfile::fixture(authority, ServerId::new(SERVER_ID).unwrap());
			let result = AgentClient::new(profile).steer_receipt(identity.clone()).await;

			task.await.unwrap();

			if change == "none" {
				assert_eq!(result.unwrap(), AgentSteerReceiptResult::Confirmed { identity });
			} else {
				assert_eq!(result.unwrap_err(), ClientFailure::ProtocolMalformed, "{change}");
			}
		}
	}
}
