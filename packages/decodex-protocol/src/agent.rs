//! Read-only Agent work projection. This does not report runtime readiness.

use std::{
	collections::{BTreeMap, BTreeSet, HashSet},
	num::NonZeroU32,
	path::Path,
};

use serde::{Deserialize, Serialize};

use crate::{
	AgentAnswerPair, AgentAppUiCall, AgentAsyncQuestionDto, AgentContextFeature,
	AgentExecutionOverrides, AgentGoalEdit, AgentHookChange, AgentQuestionAnswer,
	AgentRequestedDecision, AgentToolExposureSurface, ConversationModel,
	ConversationReasoningEffort, ConversationWorkingDirectory, EntityId, HistoryText,
	PermissionMode, PromptForkBoundary, PromptInputUpload, Sha256Digest, WeatherForecast, WireText,
	conversation,
};
use decodex_core::{
	MAX_APPROVAL_ENVELOPE_BYTES, ServiceTier,
	agent_schedule::AgentWake,
	assistant::{AssistantCommand, AssistantState},
	guardian::GuardianState,
	work::{Agent, ThreadRegistration, WorkCommand, WorkStatus},
};

/// Maximum work records in one complete snapshot.
pub const MAX_AGENT_WORK_ITEMS: usize = 100;
/// Maximum undisposed inbox records in one complete snapshot.
pub const MAX_AGENT_PENDING_EVENTS: usize = 100;
/// Maximum encoded snapshot size, below the transport frame bound.
pub const MAX_AGENT_SNAPSHOT_BYTES: usize = 128 * 1_024;
/// Native preparation requires the parent agent to reconnect this conversation.
pub const NATIVE_PARENT_RECONNECT_MESSAGE: &str =
	"Open the parent agent to reconnect this conversation.";

/// Maximum context references in one complete snapshot.
const MAX_AGENT_CONTEXT_REFERENCES: usize = 500;

/// Complete selected request content assembled from bounded local protocol pages.
#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(try_from = "String", into = "String")]
pub struct AgentRequestText(String);
impl AgentRequestText {
	/// Accept complete content within the approval envelope bound.
	pub fn new(value: impl Into<String>) -> Result<Self, &'static str> {
		let value = value.into();

		if value.len() > MAX_APPROVAL_ENVELOPE_BYTES {
			return Err("request content exceeds the approval envelope bound");
		}

		Ok(Self(value))
	}

	/// Borrow the complete selected request JSON.
	pub fn as_str(&self) -> &str {
		&self.0
	}
}

impl TryFrom<String> for AgentRequestText {
	type Error = &'static str;

	fn try_from(value: String) -> Result<Self, Self::Error> {
		Self::new(value)
	}
}

/// A bounded public execution update. Never contains raw provider frames or tool arguments.
#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct AgentActivityDto {
	/// Selected native action, absent in older receipts and for ambiguous commands.
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub action: Option<AgentActivityAction>,
	/// Retained command output lines available behind its disclosure, not discarded output.
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub retained_output_lines: Option<u64>,
	/// Exact provider turn.
	pub turn_id: String,
	/// Exact provider item.
	pub item_id: String,
	/// Presentation category derived from the native item type.
	pub kind: String,
	/// Running, completed, exited, failed, or declined. Exited does not assert success.
	pub status: String,
	/// Short, human-readable action.
	pub label: String,
	/// Selected public facts such as file paths and exit codes.
	pub detail: String,
	/// Native plugin attribution; this does not grant tool permissions.
	#[serde(skip_serializing_if = "Option::is_none")]
	pub plugin_id: Option<String>,
	/// Live MCP status from the active connection. Never completion or history evidence.
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub mcp_progress: Option<String>,
	/// Advisory MCP annotation, not an enforced sandbox or permission guarantee.
	#[serde(skip_serializing_if = "Option::is_none")]
	pub read_only_hint: Option<bool>,
	/// Native Unix timestamp of this lifecycle event, in milliseconds.
	#[serde(skip_serializing_if = "Option::is_none")]
	pub native_timestamp_ms: Option<u64>,
	/// Provider-reported duration or elapsed native lifecycle time, when available.
	pub duration_ms: Option<u64>,
}

/// A source-bound readable entry. Raw tool or credential frames are never projected.
#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct AgentHistoryEntryDto {
	/// Complete question and answer pairs for this user message.
	#[serde(default, skip_serializing_if = "Vec::is_empty")]
	pub answers: Vec<AgentAnswerPair>,
	/// Exact native identity of a retained display fallback, when present.
	pub native_source: Option<AgentHistorySourceDto>,
	/// Native turn identity that binds the entry to its saved source.
	pub turn_id: Option<String>,
	/// Saved weather results associated with this entry.
	pub weather: Vec<WeatherForecast>,
	/// Local receipt facts, independent of native conversation ordering.
	pub receipt: Option<AgentHistoryReceiptDto>,
	/// Native execution activity; absent for conversation messages.
	pub activity: Option<AgentActivityDto>,
	/// Total model input and output consumed by this exact turn, when recorded.
	pub usage: Option<AgentTurnUsageDto>,
	/// Provider-reported execution duration; absent for older records.
	pub duration_ms: Option<u64>,
	/// Exact persistent event identity.
	pub id: i64,
	/// User, assistant, or system event category.
	pub kind: String,
	/// Bounded visible content.
	pub text: String,
	/// Observation time.
	pub created_at_micros: i64,
}

/// Exact native identity; text equality does not establish replacement.
#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct AgentHistorySourceDto {
	/// Native thread that produced the item.
	pub thread_id: String,
	/// Native turn that produced the item.
	pub turn_id: String,
	/// Native item identity.
	pub item_id: String,
}

/// Local delivery evidence retained beside canonical native history.
#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct AgentHistoryReceiptDto {
	/// Presentation for the exact completed voice call, independent of task turn totals.
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub voice: Option<AgentVoicePresentation>,
	/// A confirmed local refusal, separate from the original input text.
	#[serde(skip_serializing_if = "Option::is_none")]
	pub unsent_reason: Option<String>,
	/// Durable voice call identity; absent for non-voice and older receipts.
	#[serde(skip_serializing_if = "Option::is_none")]
	pub voice_session_id: Option<String>,
	/// Original local event category, not the displayed user/assistant role.
	pub event_kind: String,
	/// Acknowledged native turn. Absence means unconfirmed, not necessarily unsent.
	pub delivered_turn_id: Option<String>,
	/// Whether the coordinator recorded a disposition; this does not prove delivery.
	pub disposed: bool,
}

/// Observed timing and estimated spend for one complete Live session.
#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
pub struct AgentVoicePresentation {
	/// Estimated value of voice usage, separate from backend model work.
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub spend: Option<AgentSpendDto>,
	/// Elapsed time between local call authorization and native closure.
	pub duration_ms: Option<u64>,
}

/// Monetary value for one displayed record, with its scope and estimate status.
#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
pub struct AgentSpendDto {
	/// USD millionths; zero is a measured or calculated zero, not missing data.
	pub usd_micros: u64,
	/// True for a price equivalent or duration estimate instead of native USD.
	pub estimated: bool,
	/// Some usage could not be priced; the value covers only the priced portion.
	pub partial: bool,
	/// Short explanation of the source, scope and rate used.
	pub explanation: String,
}

/// Current-turn text observed before final history is available.
#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct AgentLiveMessageDto {
	/// Exact public native item category.
	pub kind: AgentLiveMessageKind,
	/// Provider turn identity.
	pub turn_id: String,
	/// Provider item identity.
	pub item_id: String,
	/// Bounded partial text.
	pub text: String,
	/// Some text was omitted by the projection bound.
	pub truncated: bool,
}

/// Provider counter delta across all model calls in one completed turn.
#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct AgentTurnUsageDto {
	/// Optional structured observations for the response details popover.
	#[serde(skip_serializing_if = "Option::is_none")]
	pub details: Option<AgentUsageDetailsDto>,
	/// Input tokens, including cached input.
	pub input_tokens: u64,
	/// Output tokens, including reasoning.
	pub output_tokens: u64,
}

/// Whole-turn measurements, last-response counters and thread totals have separate scopes.
#[derive(Clone, Debug, Default, Eq, PartialEq, Deserialize, Serialize)]
pub struct AgentUsageDetailsDto {
	/// Spend for the complete exact turn, independent of last-response counters.
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub spend: Option<AgentSpendDto>,
	/// Cached input included in the complete turn's input count.
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub turn_cached_input: Option<u64>,
	/// Reasoning tokens included in the complete turn's output count.
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub turn_reasoning_output: Option<u64>,
	/// Last response input, including cached input.
	pub last_input: Option<u64>,
	/// Cached input, a subset of last response input.
	pub cached_input: Option<u64>,
	/// Last response output, including reasoning.
	pub last_output: Option<u64>,
	/// Reasoning output, a subset of last response output.
	pub reasoning_output: Option<u64>,
	/// Lifetime tokens observed for this thread, not context occupancy.
	pub thread_total: Option<u64>,
	/// Provider-reported maximum context capacity.
	pub context_capacity: Option<u64>,
	/// Number of provider responses observed during this turn.
	pub responses: Option<u64>,
}

/// Latest provider-observed conversation usage. Counts are cumulative, not per message.
#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct AgentUsageDto {
	/// Cumulative input tokens, including cached input.
	pub input_tokens: u64,
	/// Cumulative output tokens, including reasoning.
	pub output_tokens: u64,
	/// Last reported context token count.
	pub context_tokens: u64,
	/// Provider-reported model capacity, when available.
	pub context_window: Option<u64>,
}

/// A saved Codex execution folder that no longer exists on the service host.
#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
pub struct MissingChatFolder {
	/// Exact native chat observed by the service.
	pub thread_id: EntityId,
	/// Original execution directory. Codex retains it until the user chooses another.
	pub cwd: ConversationWorkingDirectory,
}

/// Findings for one provider precaution. The digest binds an explicit acknowledgment.
#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct AgentMisalignmentDto {
	/// Exact findings digest; a live continuation also binds its source connection.
	pub review_id: String,
	/// Full provider explanation, at most 64 KiB; absent when not available.
	pub explanation: Option<String>,
	/// Exact continuation text, at most 1024 bytes; never automatically submitted.
	pub continuation: Option<String>,
}

/// Explicit host-selected Agent execution policy.
#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct AgentStartDto {
	/// Persistent Agent identity.
	pub root_id: EntityId,
	/// Initial user request.
	pub prompt: HistoryText,
	/// Exact selected provider model.
	pub model: ConversationModel,
	/// Explicit reasoning override; absent or null inherits native configuration.
	pub effort: Option<ConversationReasoningEffort>,
	/// Absolute execution directory.
	pub cwd: ConversationWorkingDirectory,
	/// Optional explicit account; otherwise the service selects it.
	pub account_id: Option<EntityId>,
	/// Runtime sandbox selected by the user.
	pub permission_mode: PermissionMode,
}

/// A user-selected local file, directory, or skill. Images use native vision input;
/// skills use exact native skill input; other paths are references.
#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct AgentAttachmentDto {
	/// Absolute local path selected by the user.
	pub path: ConversationWorkingDirectory,
	/// Send this file as a native image input.
	pub image: bool,
	/// Exact native skill name when this path is an explicit skill reference.
	#[serde(skip_serializing_if = "Option::is_none")]
	pub skill_name: Option<WireText>,
}
impl AgentAttachmentDto {
	/// The name shown in the composer and message history. Keep the original path for delivery.
	pub fn display_name(&self) -> String {
		self.skill_name.as_ref().map_or_else(
			|| Self::display_name_for_path(self.path.as_str()).unwrap_or("Attachment").to_owned(),
			|name| format!("Skill ({})", name.as_str()),
		)
	}

	/// Keep the source filename on native reads. Only Decodex copies have a storage prefix.
	pub fn display_name_for_path(path: &str) -> Option<&str> {
		if path.contains("://") || path.contains('\0') {
			return None;
		}

		let path = Path::new(path);
		let name = path.file_name()?.to_str()?;

		if path.parent()?.ends_with(".decodex/attachments")
			&& let Some((id, rest)) = name.split_at_checked(36)
			&& conversation::is_canonical_uuid_v4(id)
			&& let Some(original) = rest.strip_prefix('-').filter(|s| !s.is_empty())
		{
			return Some(original);
		}

		Some(name)
	}
}

/// A task explicitly selected by the user as readable evidence.
#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AgentTaskReferenceDto {
	/// Exact local work identity.
	pub work_id: EntityId,
	/// Native thread selected at composition time; never follows replacements.
	pub thread_id: WireText,
	/// Display label, treated as untrusted metadata.
	pub title: WireText,
}
impl AgentTaskReferenceDto {
	/// A plain text label for the selected task. The title cannot introduce another row.
	pub fn display_name(&self) -> String {
		format!("@{}", self.title.as_str().replace(char::is_control, " "))
	}
}

/// The native project identity and its catalog display name.
#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct NativeThreadProject {
	/// Project ID from the native catalog.
	pub id: String,
	/// Project name shown in the native catalog.
	pub name: String,
}

/// A user-accessible persistent conversation in the current native catalog.
#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct NativeThreadCandidate {
	/// Project membership, when supplied by the native catalog.
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub project: Option<NativeThreadProject>,
	/// Native update time, in microseconds since the Unix epoch.
	#[serde(default)]
	pub updated_at_micros: i64,
	/// Exact native identity, retained on registration.
	pub thread_id: String,
	/// Native name or first message preview.
	pub title: String,
	/// Native conversation preview when it adds context to the title.
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub preview: Option<String>,
}

/// One bounded page from the account-scoped native catalog.
#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct NativeThreadPage {
	/// Directly interactive native conversations.
	pub threads: Vec<NativeThreadCandidate>,
	/// Opaque cursor for the next native page.
	pub next_cursor: Option<String>,
}

/// Safe work metadata without task instructions or provider output.
#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct AgentWorkItemDto {
	/// Opaque work identity.
	pub id: String,
	/// Optional parent goal identity.
	pub parent_goal_id: Option<String>,
	/// Work category.
	pub kind: AgentWorkKindDto,
	/// User-facing title.
	pub title: String,
	/// Exact bound thread identity.
	pub codex_thread_id: Option<String>,
	/// Acknowledged turn identity, retained during uncertainty.
	pub active_turn_id: Option<String>,
	/// Durable execution evidence.
	pub dispatch_state: AgentDispatchStateDto,
	/// Explicit work judgment.
	pub status: AgentWorkStatusDto,
	/// Next requested check, in Unix microseconds.
	pub next_check_at_micros: Option<i64>,
	/// Creation time, in Unix microseconds.
	pub created_at_micros: i64,
	/// Last modification time, in Unix microseconds.
	pub updated_at_micros: i64,
}

/// Pending event metadata. Raw event payload and provider output are excluded.
#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct AgentPendingEventDto {
	/// Durable inbox sequence.
	pub id: i64,
	/// Stable event-source identity.
	pub source_event_id: String,
	/// Related work identity.
	pub work_item_id: String,
	/// Source event category.
	pub event_kind: String,
	/// Native requestUserInput flag. Absence never makes a request optional.
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub is_blocking: Option<bool>,
	/// Receipt time, in Unix microseconds.
	pub created_at_micros: i64,
	/// Whether delivery is claimed. This never means the event is disposed.
	pub delivery_claimed: bool,
}

/// A saved folder shared by independent conversations.
#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ProjectDto {
	/// Qualified native catalog identity; absent before source registration.
	pub native_project_id: Option<String>,
	/// Existing accountable Project Lead; no new Agent or conversation is created.
	pub lead_agent_id: Option<String>,
	/// Stable workspace identity.
	pub id: String,
	/// Explicit conversation membership, including delegated work.
	pub agent_ids: Vec<String>,
	/// User-facing folder name.
	pub name: String,
	/// Canonical existing execution directory inherited by descendants.
	pub directory: String,
}

/// An exact user-selected context reference and its delivery receipt.
#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct AgentContextReferenceDto {
	/// Local input event that carried the reference.
	pub event_id: i64,
	/// Work receiving the reference; this does not claim its current thread read it.
	pub recipient_work_id: String,
	/// Referenced work identity.
	pub source_work_id: String,
	/// Exact referenced thread, retained across subsequent work rebinding.
	pub source_thread_id: String,
	/// Confirmed receiving turn. None means queued, not delivered.
	pub delivery_turn_id: Option<String>,
}

/// Address of the first answerable asynchronous question in a visible conversation.
#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct AgentQuestionTargetDto {
	/// Original native question identity. The conversation owns the text and response.
	pub id: String,
	/// Reconstructed history can require attention without being a new arrival.
	pub arrived_live: bool,
}

/// One bounded work snapshot plus observed runtime identity, including a valid empty state.
#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct AgentSnapshotDto {
	/// Personal Assistant settings, teams, wakes and native context lineage.
	pub assistant: Box<AssistantState>,
	/// User-created persistent collaborators. Native Subagents have separate execution ownership.
	pub agents: Box<Vec<Agent>>,
	/// Global desired review preference and actual source readback.
	pub guardian: Box<GuardianState>,
	/// Work change counter and notification targets, with no private content.
	pub work_status: Box<WorkStatus>,
	/// Pending asynchronous questions by conversation, without text or options.
	#[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
	pub pending_questions: Box<BTreeMap<String, AgentQuestionTargetDto>>,
	/// Confirmed native archives included in an explicit archive catalog.
	#[serde(default, skip_serializing_if = "std::collections::BTreeSet::is_empty")]
	pub archived_work_ids: Box<BTreeSet<String>>,
	/// Attached conversations indexed by child Work ID, including pending native creation.
	#[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
	pub side_chat_sources: Box<BTreeMap<String, String>>,
	/// Runtime-owned reusable display slots. Never use these numbers for message routing.
	pub agent_slots: Box<BTreeMap<String, u32>>,
	/// Display titles keyed by native thread ID, separate from Agent identity.
	/// An untitled Side chat has a numbered fallback.
	pub conversation_titles: Box<BTreeMap<String, String>>,
	/// Latest confirmed assignment for a native thread. This text conveys no execution status.
	#[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
	pub assignment_previews: Box<BTreeMap<String, String>>,
	/// Receiving thread to the Assistant turn that started the current request.
	/// This display hint expires with the receiving native turn.
	#[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
	pub active_chat_requests: Box<BTreeMap<String, String>>,
	/// Native unread revisions by visible root thread, scoped to this runtime source.
	/// Absence can also mean unavailable. Only an explicit read-state review permits a mark.
	#[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
	pub unread_threads: Box<BTreeMap<String, String>>,
	/// Explicit selected context references, not inferred from prose.
	pub context_references: Box<[AgentContextReferenceDto]>,
	/// The service is still checking its persisted connection after startup.
	pub connection_initializing: bool,
	/// Opaque native source identity; absent until the initial archive view is confirmed.
	/// A present source permits reads during recovery, not command execution.
	pub runtime_source: Option<EntityId>,
	/// Invalidation hint for this runtime only. It does not change the send or draft identity.
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub model_catalog_revision: Option<NonZeroU32>,
	/// Saved folders with explicit conversation membership.
	pub projects: Vec<ProjectDto>,
	/// All work records.
	pub work_items: Vec<AgentWorkItemDto>,
	/// All undisposed result/event receipts.
	pub pending_events: Vec<AgentPendingEventDto>,
}
impl AgentSnapshotDto {
	/// Last used personal conversation that still appears in the active native catalog.
	pub fn active_assistant_chat(&self) -> Option<&str> {
		self.assistant
			.conversation_ids
			.iter()
			.chain(self.assistant.agent_id.iter())
			.find(|id| {
				!self.archived_work_ids.contains(*id)
					&& self.work_items.iter().any(|w| w.id == **id)
			})
			.map(String::as_str)
	}

	/// Visible root bindings that can carry a native read-state hint.
	pub fn read_state_threads(&self) -> impl Iterator<Item = &str> {
		self.work_items
			.iter()
			.filter(|work| {
				work.parent_goal_id.is_none()
					&& !self.side_chat_sources.contains_key(&work.id)
					&& !self.archived_work_ids.contains(&work.id)
			})
			.filter_map(|work| work.codex_thread_id.as_deref())
	}

	/// Discard labels for threads removed from the current view.
	pub fn retain_conversation_labels(&mut self) {
		let visible = |thread: &String, _: &mut String| {
			self.work_items.iter().any(|work| work.codex_thread_id.as_ref() == Some(thread))
		};

		self.pending_questions.retain(|id, _| {
			self.work_items.iter().any(|w| &w.id == id && w.codex_thread_id.is_some())
		});
		self.conversation_titles.retain(visible);
		self.assignment_previews.retain(visible);
		self.active_chat_requests.retain(visible);
		self.unread_threads.retain(visible);
	}

	/// Check count, text, relation, timestamp, and encoded-size bounds.
	pub fn is_valid(&self) -> bool {
		let text = |value: &str, limit| !value.is_empty() && value.len() <= limit;
		let optional =
			|value: &Option<String>| value.as_deref().is_none_or(|value| text(value, 512));
		let ids: HashSet<_> = self.work_items.iter().map(|item| item.id.as_str()).collect();

		self.work_status.is_valid()
			&& self.projects.len() <= MAX_AGENT_WORK_ITEMS
			&& self.agents.iter().all(|agent| {
				agent.scheduled_wakes.len() <= MAX_AGENT_WORK_ITEMS
					&& agent.scheduled_wakes.iter().all(|wake| {
						text(&wake.id, 128)
							&& text(&wake.instruction, 8_192)
							&& wake.due_at_micros.is_none_or(|due| due >= 0)
							&& wake.interval_seconds.is_none_or(|seconds| seconds >= 60)
							&& wake.watch_work_id.as_deref().is_none_or(|id| {
								wake.interval_seconds.is_some()
									&& !id.trim().is_empty()
									&& id.len() <= 512
							})
					})
			})
			&& self.archived_work_ids.iter().all(|id| ids.contains(id.as_str()))
			&& (self.unread_threads.is_empty()
				|| (self.runtime_source.is_some() && !self.connection_initializing))
			&& self.unread_threads.len() <= MAX_AGENT_WORK_ITEMS
			&& self.unread_threads.iter().all(|(thread, revision)| {
				text(revision, 512)
					&& !revision.chars().any(char::is_control)
					&& self.read_state_threads().any(|id| id == thread)
			})
			&& self.pending_questions.iter().all(|(work, q)| {
				self.work_items.iter().any(|w| &w.id == work && w.codex_thread_id.is_some())
					&& text(&q.id, 4_096)
			})
			&& self.conversation_titles.len() <= MAX_AGENT_WORK_ITEMS
			&& self.assignment_previews.len() <= MAX_AGENT_WORK_ITEMS
			&& self.active_chat_requests.len() <= MAX_AGENT_WORK_ITEMS
			&& self.active_chat_requests.iter().all(|(thread, turn)| {
				text(thread, 512)
					&& text(turn, 512)
					&& self.work_items.iter().any(|w| {
						w.codex_thread_id.as_ref() == Some(thread)
							&& w.dispatch_state == AgentDispatchStateDto::Running
					})
			})
			&& self.conversation_titles.iter().chain(self.assignment_previews.iter()).all(
				|(thread, title)| {
					text(thread, 512)
						&& text(title, 1_024)
						&& !title.chars().any(char::is_control)
						&& !decodex_core::contains_credential_material(title)
						&& self
							.work_items
							.iter()
							.any(|w| w.codex_thread_id.as_ref() == Some(thread))
				},
			)
			&& self.agent_slots.len() <= 1_024
			&& self.agent_slots.keys().all(|key| text(key, 1_536))
			&& self.agent_slots.values().collect::<HashSet<_>>().len() == self.agent_slots.len()
			&& self.projects.iter().all(|workspace| {
				text(&workspace.name, 256)
					&& text(&workspace.directory, 4_096)
					&& text(&workspace.id, 512)
					&& workspace.agent_ids.iter().all(|id| ids.contains(id.as_str()))
			})
			&& self.work_items.len() <= MAX_AGENT_WORK_ITEMS
			&& self.context_references.len() <= MAX_AGENT_CONTEXT_REFERENCES
			&& self.context_references.iter().all(|r| {
				r.event_id > 0
					&& text(&r.recipient_work_id, 512)
					&& text(&r.source_work_id, 512)
					&& text(&r.source_thread_id, 512)
					&& optional(&r.delivery_turn_id)
			})
			&& self.pending_events.len() <= MAX_AGENT_PENDING_EVENTS
			&& ids.len() == self.work_items.len()
			&& self.work_items.iter().all(|item| {
				text(&item.id, 512)
					&& text(&item.title, 1_024)
					&& optional(&item.codex_thread_id)
					&& optional(&item.active_turn_id)
					&& item.parent_goal_id.as_deref().is_none_or(|parent| ids.contains(parent))
					&& item.created_at_micros >= 0
					&& item.updated_at_micros >= item.created_at_micros
					&& item.next_check_at_micros.is_none_or(|time| time >= 0)
			})
			&& self.pending_events.iter().all(|event| {
				event.id > 0
					&& text(&event.source_event_id, 2_048)
					&& ids.contains(event.work_item_id.as_str())
					&& text(&event.event_kind, 128)
					&& event.created_at_micros >= 0
			})
			&& serde_json::to_vec(self).is_ok_and(|bytes| bytes.len() <= MAX_AGENT_SNAPSHOT_BYTES)
	}
}

/// Native model choices from the currently connected Codex process.
#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct AgentModelDto {
	/// Exact model identifier used in turn requests.
	pub model: ConversationModel,
	/// Provider display name.
	pub name: String,
	/// Reasoning levels understood by this client and advertised by Codex.
	pub efforts: Vec<ConversationReasoningEffort>,
	/// Provider default, when understood by this client.
	pub default_effort: Option<ConversationReasoningEffort>,
	/// The provider offers the priority service tier for this model.
	pub supports_fast: bool,
	/// Service tiers advertised for this model and current account.
	pub service_tiers: Vec<AgentServiceTierDto>,
	/// Informational catalog default. Never changes an explicit user selection.
	pub default_service_tier: Option<ServiceTier>,
	/// Known caller-specific catalog programs; None means metadata was not supplied.
	/// This observation never grants access or selects a program for inference.
	pub available_cyber_programs: Option<Vec<String>>,
	/// Provider-defined model specialty. Informational; does not change task permissions.
	pub specialty: Option<String>,
	/// The provider accepts image input for this model.
	pub supports_images: bool,
	/// Provider availability information for the current account, when supplied.
	pub availability: Option<String>,
	/// Native upgrade or retirement notice. An elapsed retirement deadline or removal from a
	/// complete catalog permits default replacement; an upgrade suggestion alone does not.
	pub upgrade: Option<AgentModelUpgradeDto>,
}

/// Provider-authored service-tier choice, distinct from model or account quota.
#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct AgentServiceTierDto {
	/// Exact native request value.
	pub id: ServiceTier,
	/// Provider display name.
	pub name: String,
	/// Provider description, including usage implications when supplied.
	pub description: String,
	/// Public ChatGPT pricing metadata. It never enables a tier or changes a request.
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub published: Option<PublishedTierRates>,
}

/// Published multipliers relative to Standard on the same model.
#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct PublishedTierRates {
	/// Included usage multiplier.
	pub included: String,
	/// Purchased credit multiplier before offers.
	pub credits: String,
	/// Published generation ceiling, not a guaranteed speed.
	pub max_speed: Option<String>,
}

/// Provider-advertised model replacement information.
#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct AgentModelUpgradeDto {
	/// Suggested replacement, never selected automatically.
	pub model: ConversationModel,
	/// Provider-authored explanation.
	pub notice: Option<String>,
	/// Informational retirement time as Unix seconds, when supplied.
	pub retirement_at: Option<i64>,
}

/// Continuation bound to one unchanged source and projected tool detail.
#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct AgentActivityDetailCursor {
	/// UTF-8 byte offset in the complete filtered text.
	pub offset: u32,
	/// Opaque digest of source identity and complete filtered text.
	pub fingerprint: WireText,
}

/// One native resource association; its payload is display data, not executable input.
#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct AgentResourceDto {
	/// Stable native association identity.
	pub id: String,
	/// Application-defined resource category.
	pub attachment_type: String,
	/// Exact identity within that category.
	pub identity_key: String,
	/// Bounded JSON metadata for inspection.
	pub payload_json: String,
	/// Payload text exceeded the display bound or contained private credential material.
	pub payload_omitted: bool,
	/// Native creation timestamp in seconds.
	pub created_at: i64,
}

impl From<AgentRequestText> for String {
	fn from(value: AgentRequestText) -> Self {
		value.0
	}
}

/// A bounded, selected view of one unresolved provider request.
#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(tag = "outcome", rename_all = "snake_case")]
pub enum AgentRequestResult {
	/// The exact unresolved source request.
	Available {
		/// Persistent inbox identity.
		event_id: i64,
		/// Related work identity.
		work_id: String,
		/// Supported provider method.
		method: String,
		/// Complete selected fields. Large values are assembled locally from pages.
		request_json: AgentRequestText,
	},
	/// A bounded part of a complete request. Clients must assemble every part.
	Page {
		/// Persistent inbox identity.
		event_id: i64,
		/// Related work identity.
		work_id: String,
		/// Supported provider method.
		method: String,
		/// Digest of the complete selected content.
		digest: String,
		/// UTF-8 byte offset of this page.
		offset: usize,
		/// Total UTF-8 byte length of the selected content.
		total_bytes: usize,
		/// Exact source text at this offset.
		text: HistoryText,
		/// Next byte offset, absent at the end.
		next_offset: Option<usize>,
	},
	/// The event is absent, resolved, unsupported, or cannot be safely projected.
	Unavailable,
}

/// Public action facts independent of the wording of an activity label.
#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(tag = "kind", content = "target", rename_all = "snake_case", deny_unknown_fields)]
pub enum AgentActivityAction {
	/// Read one file, with its public basename when available.
	Read(Option<String>),
	/// List files, with the public directory name when available.
	ListFiles(Option<String>),
	/// Search files, with the public target name and no query.
	Search(Option<String>),
	/// A public program or script name without arbitrary arguments.
	Command(String),
	/// Search the web.
	WebSearch,
	/// Open a web page.
	OpenPage,
	/// Find text on a web page.
	FindInPage,
	/// Invoke the native browser tool.
	Browser,
	/// Invoke an MCP tool without an authentication challenge.
	McpTool,
	/// A subagent started.
	SubagentStarted,
	/// The parent sent a message to a subagent.
	SubagentInteracted,
	/// A subagent was interrupted.
	SubagentInterrupted,
	/// A subagent finished a turn.
	SubagentCompleted,
}

/// Public streamed text category; this does not change execution authority.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum AgentLiveMessageKind {
	/// Assistant response text.
	#[default]
	AgentMessage,
	/// Proposed plan text.
	Plan,
	/// Public summary text, never raw reasoning content.
	ReasoningSummary,
}

/// Latest bounded readable history for one work identity.
#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(tag = "outcome", rename_all = "snake_case")]
pub enum AgentHistoryResult {
	/// Verified visible entries; older history or shortened content is explicitly indicated.
	Available {
		/// A missing execution folder in the currently bound native chat.
		#[serde(default, skip_serializing_if = "Option::is_none")]
		missing_folder: Option<Box<MissingChatFolder>>,
		/// Unanswered asynchronous questions for the current native thread, independent of history
		/// paging.
		questions: Vec<AgentAsyncQuestionDto>,
		/// Live questions whose exact native turn ended. Recover local draft text only.
		expired_question_ids: Vec<String>,
		/// Additional questions exist beyond this bounded page.
		questions_truncated: bool,
		/// Native history recovery is incomplete; historical question cards are withheld.
		questions_recovering: bool,
		/// Current provider precaution, independent of transcript pagination.
		misalignment: Option<Box<AgentMisalignmentDto>>,
		/// Latest observed usage for the current provider thread.
		usage: Option<AgentUsageDto>,
		/// Source-bound records.
		entries: Vec<AgentHistoryEntryDto>,
		/// At least one older or shortened entry is not represented here.
		has_more: bool,
		/// Cursor for an older saved page; independent of text truncation.
		next_before: Option<i64>,
		/// In-progress output; never completion evidence.
		live: Vec<AgentLiveMessageDto>,
	},
	/// The work or source store cannot be read.
	Unavailable,
}

/// Current unconfirmed local input, independent of the conversation history window.
#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(tag = "outcome", rename_all = "snake_case")]
pub enum AgentInputReceiptsResult {
	/// A bounded page in persistent event order. Reads never authorize another delivery.
	Available {
		/// Exact local task identity.
		work_id: EntityId,
		/// Current inputs with no acknowledged native turn or disposition.
		entries: Vec<AgentHistoryEntryDto>,
		/// Read entries strictly after this identity, when more unconfirmed inputs exist.
		next_after: Option<i64>,
		/// Some visible text was shortened to fit this page.
		shortened: bool,
	},
	/// The task or current receipts could not be read.
	Unavailable,
}

/// Explicit Agent operations. Graph judgments remain model-owned.
#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(tag = "action", content = "data", rename_all = "snake_case", deny_unknown_fields)]
pub enum AgentActionDto {
	/// Save a recurring or one-time duty for an existing independent Agent.
	ScheduleWake {
		/// Existing persistent Agent selected by the user.
		agent_id: EntityId,
		/// Explicit continuing duty. This does not change execution permissions.
		wake: AgentWake,
	},
	/// Cancel one duty without interrupting an already admitted turn.
	CancelWake {
		/// Existing persistent Agent.
		agent_id: EntityId,
		/// Exact duty identity.
		wake_id: EntityId,
	},
	/// Change the native sidebar section without registering or starting the conversation.
	SetThreadPinned {
		/// Exact native conversation.
		thread_id: EntityId,
		/// Requested membership in the built-in Pinned section.
		pinned: bool,
	},
	/// Archive a visible, unclaimed Codex conversation.
	ArchiveNativeThread {
		/// Exact native conversation.
		thread_id: EntityId,
	},
	/// Delete a visible, unclaimed Codex conversation after user confirmation.
	DeleteNativeThread {
		/// Exact native conversation.
		thread_id: EntityId,
	},
	/// Adopt an external native conversation with a permanent owner.
	RegisterNativeThread {
		/// Exact native conversation.
		thread_id: EntityId,
		/// Requested relationship and expected prior owner.
		relation: ThreadRegistration,
	},
	/// Create an idle personal Assistant. Native execution starts with user input.
	CreateAssistant {
		/// Stable identity for this setup attempt and its retries.
		agent_id: EntityId,
	},
	/// Open a separate empty conversation for the existing personal Assistant.
	NewAssistantChat {
		/// Proposed conversation ID. Concurrent requests can reuse an empty draft.
		work_id: EntityId,
	},
	/// Manage the personal Assistant, its teams and independent duties.
	ManageAssistant {
		/// Stable personal Agent identity.
		agent_id: EntityId,
		/// Explicit user command. External export is opt-in.
		command: AssistantCommand,
	},
	/// Assign a Project responsibility to an existing user-created Agent.
	SetProjectLead {
		/// Existing Project.
		project_id: EntityId,
		/// Existing independent Agent.
		agent_id: EntityId,
	},
	/// Set review-history observation without changing execution permissions.
	SetReviewDetails {
		/// Global settings identity, always guardian-global.
		settings_id: EntityId,
		/// Last displayed desired-state revision.
		expected_revision: u64,
		/// Optional native private reviewer observation.
		review_details: bool,
	},
	/// Apply a user-authorized Work or Collaboration change without creating a native executor.
	ManageWork {
		/// Accountable Agent selected by the user.
		agent_id: EntityId,
		/// Current-requirement-fenced business mutation.
		command: WorkCommand,
	},
	/// Discard an exact unused local draft. Bound threads and retained work are rejected.
	DiscardEmptyWork {
		/// Local draft selected for cleanup.
		work_id: EntityId,
	},
	/// Register a folder without starting a conversation or agent.
	AddProject {
		/// Stable folder identity supplied by the desktop.
		project_id: EntityId,
		/// Existing directory selected by the user.
		directory: WireText,
	},
	/// Replace a missing execution folder on the exact saved native chat.
	RestoreChatFolder {
		/// Local conversation selected by the user.
		work_id: EntityId,
		/// Source presented to the user before opening the folder picker.
		missing: MissingChatFolder,
		/// Existing local directory selected by the user.
		cwd: ConversationWorkingDirectory,
	},
	/// Remove a project while retaining its conversations, Work and local files.
	DeleteProject {
		/// Exact local project selected after confirmation.
		project_id: EntityId,
	},
	/// Create a user conversation with its first submitted message.
	NewConversation {
		/// Optional project membership.
		project_id: Option<EntityId>,
		/// Folder selected for this chat, independent of its project.
		#[serde(default, skip_serializing_if = "Option::is_none")]
		cwd: Option<ConversationWorkingDirectory>,
		/// Stable local identity supplied by the desktop.
		work_id: EntityId,
		/// First submitted input.
		text: HistoryText,
		/// Model settings captured at send time.
		execution: AgentExecutionOverrides,
		/// Explicit creation choice. Omission preserves already queued input.
		permission_mode: Option<PermissionMode>,
		/// Attached context.
		attachments: Vec<AgentAttachmentDto>,
		/// Referenced tasks.
		task_references: Vec<AgentTaskReferenceDto>,
	},
	/// Send retained canonical input through the existing user-message queue.
	SendPromptInput {
		/// Exact task owner.
		work_id: EntityId,
		/// Native thread retained by the history edit.
		thread_id: WireText,
		/// Immutable staged input record.
		input_id: i64,
		/// Applied history edit with acknowledged draft handback.
		edit_receipt_id: i64,
		/// Complete input digest.
		sha256: Sha256Digest,
		/// Settings captured at explicit send time.
		execution: AgentExecutionOverrides,
	},
	/// Store one bounded input fragment without queuing or sending it.
	UploadPromptInput {
		/// Exact transfer identity.
		upload: PromptInputUpload,
		/// UTF-8 byte offset into the compact canonical array.
		offset: u64,
		/// At most 64KiB of complete UTF-8 bytes; may split a JSON escape.
		fragment: String,
	},
	/// Materialize a complete immutable input without authorizing a model turn.
	CompletePromptInputUpload {
		/// Exact transfer identity.
		upload: PromptInputUpload,
	},
	/// Prepare a read-only review for one exact visible input.
	PreparePromptEdit {
		/// Local owner.
		work_id: EntityId,
		/// Exact native thread.
		thread_id: WireText,
		/// Selected native turn.
		turn_id: WireText,
		/// Selected first user item.
		item_id: WireText,
	},
	/// Confirm a service-held review once. A lost reply never permits another native write.
	ConfirmPromptEdit {
		/// Local owner.
		work_id: EntityId,
		/// Exact native thread.
		thread_id: WireText,
		/// Token returned by the complete review query.
		review_token: WireText,
	},
	/// Open a temporary side chat from the current native thread, including a running turn.
	OpenSideChat {
		/// Current local owner.
		work_id: EntityId,
		/// Expected native parent.
		thread_id: WireText,
		/// Stable identity for the new side chat.
		target_work_id: EntityId,
	},
	/// Release the selected temporary conversation and its local content.
	CloseSideChat {
		/// Exact local side conversation.
		work_id: EntityId,
		/// Exact native ephemeral thread.
		thread_id: WireText,
	},
	/// Create a source-preserving branch from one retained review. Never replay native creation.
	ForkPromptEdit {
		/// Source local owner.
		work_id: EntityId,
		/// Source native conversation.
		thread_id: WireText,
		/// Exact service-held review.
		review_token: WireText,
		/// New local owner, saved with the desktop intent before dispatch.
		target_work_id: EntityId,
		/// Explicit prefix choice.
		boundary: PromptForkBoundary,
		/// Explicit current-provider recovery; absent for ordinary source-preserving forks.
		#[serde(default, skip_serializing_if = "Option::is_none")]
		model_provider: Option<WireText>,
	},
	/// Recover a saved fork identity by reading only.
	RecoverPromptFork {
		/// Original local owner.
		work_id: EntityId,
		/// Exact original review.
		review_token: WireText,
	},
	/// Recover native history by reading only; do not release the desktop draft fence.
	RecoverPromptEdit {
		/// Local owner.
		work_id: EntityId,
		/// Exact native thread.
		thread_id: WireText,
	},
	/// Acknowledge that the exact canonical draft is durably saved and presentation is refreshed.
	/// This releases input only after the service rechecks native history and its projections.
	AcknowledgePromptEditDraft {
		/// Local owner.
		work_id: EntityId,
		/// Exact native thread.
		thread_id: WireText,
		/// Durable edit receipt returned with the saved canonical input.
		receipt_id: i64,
		/// Exact review token saved with that draft.
		review_token: WireText,
	},
	/// Request one native answer without tools or changes to the parent history.
	GenerateSample {
		/// Owning local root task.
		work_id: EntityId,
		/// Native parent reviewed by the caller.
		thread_id: WireText,
		/// Explicit question; at most 4000 UTF-8 bytes.
		prompt: WireText,
	},
	/// Cancel only the displayed separate-answer request; keep the source conversation intact.
	CancelSample {
		/// Owning local root task.
		work_id: EntityId,
		/// Original generation command key, not a native thread or turn identity.
		request_id: WireText,
	},
	/// Start an optional recap for the exact displayed native thread.
	GenerateRecap {
		/// Owning local task.
		work_id: EntityId,
		/// Native thread reviewed by the caller.
		thread_id: WireText,
	},
	/// Cancel one exact request, without cancelling a newer recap.
	CancelRecap {
		/// Owning local task.
		work_id: EntityId,
		/// Original recap command key.
		request_id: WireText,
	},

	/// Change the native receipt that the user actually reviewed.
	SetThreadReadState {
		/// Exact local task owner.
		work_id: EntityId,
		/// Exact native conversation.
		thread_id: EntityId,
		/// Native compare-and-set revision.
		revision: WireText,
		/// Source-bound local review token.
		review_token: WireText,
		/// True clears unread; false sets an explicit unread mark.
		read: bool,
	},
	/// Edit one exact, reviewed native goal.
	EditNativeGoal {
		/// Owning local task.
		work_id: EntityId,
		/// Exact native conversation.
		thread_id: EntityId,
		/// Source-bound goal review.
		review_token: WireText,
		/// Explicit goal fields to change.
		edit: AgentGoalEdit,
	},

	/// Save a reviewed voice preference for subsequent calls.
	SetVoicePreference {
		/// Owning task.
		work_id: EntityId,
		/// Current source and configuration identity.
		review_token: WireText,
		/// Explicit supported voice selection.
		voice: WireText,
	},

	/// Save a reviewed search preference for new conversations.
	SetSearchPreference {
		/// Owning task.
		work_id: EntityId,
		/// Current source and configuration identity.
		review_token: WireText,
		/// Explicit supported search selection.
		mode: WireText,
	},

	/// Save one reviewed context preference for new conversations.
	SetContextPreference {
		/// Owning task.
		work_id: EntityId,
		/// Current source and native configuration identity.
		review_token: WireText,
		/// Selected native feature.
		feature: AgentContextFeature,
		/// Explicit enabled or disabled selection.
		enabled: bool,
	},

	/// Acknowledge an unknown outcome without replaying or changing that outcome.
	AcknowledgeAppUiCall {
		/// Exact owning task.
		work_id: EntityId,
		/// Host operation identity from the saved receipt.
		operation_id: EntityId,
		/// Exact saved reservation, shown to the user with its unknown outcome.
		reservation_id: i64,
	},
	/// Execute exactly one widget callback after explicit user confirmation.
	ConfirmAppUiTool {
		/// Complete source-bound invocation.
		request: AgentAppUiCall,
		/// Token obtained from a fresh native tool review.
		review_token: EntityId,
	},
	/// Save a reviewed connector exposure preference in native user configuration.
	SetAppToolExposure {
		/// Owning task.
		work_id: EntityId,
		/// Connector selected from current native inventory.
		connector_id: WireText,
		/// Reviewed source and configuration identity.
		review_token: WireText,
		/// None restores inheritance; an empty list clears connector omissions.
		omit: Option<Vec<AgentToolExposureSurface>>,
	},
	/// Apply one explicitly reviewed shared hook change.
	SetHookSetting {
		/// Exact originating work.
		work_id: EntityId,
		/// Exact native thread.
		thread_id: EntityId,
		/// Reviewed source and hook metadata identity.
		review_token: WireText,
		/// Exact reviewed hook.
		hook_key: WireText,
		/// Explicit shared configuration change.
		change: AgentHookChange,
	},
	/// Select a model for subsequent turns without starting inference.
	SetTaskModel {
		/// Exact local work.
		work_id: EntityId,
		/// Exact native thread.
		thread_id: EntityId,
		/// Reviewed source, settings and catalog identity.
		review_token: WireText,
		/// Explicit native model.
		model: ConversationModel,
		/// Explicit advertised effort; omission preserves configured effort.
		effort: Option<ConversationReasoningEffort>,
	},
	/// Select a reviewed native permission profile for the exact task.
	SelectPermissions {
		/// Owning task.
		work_id: EntityId,
		/// Exact native thread.
		thread_id: EntityId,
		/// Current source and catalog identity.
		review_token: WireText,
		/// Explicit native profile ID.
		profile_id: WireText,
		/// Select a complete preset; None preserves custom native policy and reviewer.
		mode: Option<PermissionMode>,
	},
	/// Publish a model and effort for subsequent captures in one reviewed running turn.
	SetLiveModel {
		/// Exact owning task.
		work_id: EntityId,
		/// Exact active turn, never a successor.
		turn_id: EntityId,
		/// Source and shared settings receipt identity.
		review_token: WireText,
		/// Model from the current account-bound catalog.
		model: ConversationModel,
		/// Advertised effort for the selected model.
		effort: ConversationReasoningEffort,
	},

	/// Load an exact owned conversation without sending a message or changing its settings.
	PrepareNativeAgent {
		/// Local owner used to verify the native thread.
		work_id: EntityId,
		/// Exact conversation to resume.
		thread_id: WireText,
	},
	/// Send explicit user input to a verified native descendant that accepts direct input.
	NativeAgentInput {
		/// Exact local owner whose native descendants may be addressed.
		work_id: EntityId,
		/// Exact observed native descendant identity.
		thread_id: WireText,
		/// User-authored message; never generated from a status event.
		text: HistoryText,
		/// Expected running turn; None requires an idle native agent.
		expected_turn: Option<WireText>,
	},
	/// Archive the exact idle native conversation selected by the user.
	ArchiveConversation {
		/// Local owner of the conversation selected in the sidebar.
		work_id: EntityId,
		/// Exact native conversation; a changed binding rejects the operation.
		thread_id: WireText,
	},
	/// Permanently delete an exact conversation after explicit user confirmation.
	DeleteConversation {
		/// Local owner of the selected conversation.
		work_id: EntityId,
		/// Exact native conversation to archive and delete through native APIs.
		thread_id: WireText,
	},
	/// Explicitly restore the exact archived native thread selected by the user.
	RestoreArchivedThread {
		/// Current local work identity.
		work_id: EntityId,
		/// Native thread identity shown by archive inspection.
		thread_id: WireText,
	},
	/// Permanently delete the exact archived native conversation after explicit confirmation.
	DeleteArchivedThread {
		/// Current local work identity.
		work_id: EntityId,
		/// Native thread shown in the archive.
		thread_id: WireText,
	},
	/// Associate a user-selected HTTP(S) link with the current native task thread.
	AddResourceLink {
		/// Exact local task identity.
		work_id: EntityId,
		/// User-visible link title.
		title: WireText,
		/// HTTP(S) resource address; this does not fetch its contents.
		url: WireText,
	},
	/// Remove the current native association; never delete the referenced resource.
	RemoveResource {
		/// Exact local task identity.
		work_id: EntityId,
		/// Application-defined native attachment category.
		attachment_type: WireText,
		/// Native identity within the category.
		identity_key: WireText,
	},
	/// Start with explicit per-message execution settings and attachments.
	StartConfigured {
		/// Initial Agent context.
		start: AgentStartDto,
		/// Settings captured when the user sends.
		execution: AgentExecutionOverrides,
		/// User-selected files, bounded by the service.
		attachments: Vec<AgentAttachmentDto>,
		/// Tasks explicitly selected as readable evidence.
		task_references: Vec<AgentTaskReferenceDto>,
	},
	/// Continue the same Agent with settings and attachments captured at send time.
	SendConfigured {
		/// Existing manager identity.
		root_id: EntityId,
		/// User-authored message.
		text: HistoryText,
		/// Explicit next-message changes; omitted fields inherit native task settings.
		execution: AgentExecutionOverrides,
		/// User-selected files, bounded by the service.
		attachments: Vec<AgentAttachmentDto>,
		/// Tasks explicitly selected as readable evidence.
		task_references: Vec<AgentTaskReferenceDto>,
	},
	/// Supplement one exact running turn through native Codex steering.
	Steer {
		/// Target manager identity.
		work_id: EntityId,
		/// Running turn observed at send time.
		turn_id: WireText,
		/// Automatic Assistant input only. If this turn has already ended without
		/// accepting the input, send it as a new message on this exact thread.
		#[serde(default, skip_serializing_if = "Option::is_none")]
		next_turn_thread: Option<WireText>,
		/// User-authored supplementary input.
		text: HistoryText,
		/// Files captured at send time.
		attachments: Vec<AgentAttachmentDto>,
		/// Tasks explicitly selected as readable evidence.
		task_references: Vec<AgentTaskReferenceDto>,
	},
	/// Acknowledge the exact findings displayed by the client and request continuation.
	ContinueMisalignment {
		/// Work owning the paused thread.
		work_id: EntityId,
		/// Digest of the displayed thread, turn and findings.
		review_id: WireText,
	},
	/// Submit explicit user approval context for an exact observed Guardian denial.
	/// This does not execute the action or start another turn.
	ApproveGuardianDenial {
		/// Work that owns the reviewed thread.
		work_id: EntityId,
		/// Durable review row shown to the user.
		review_row: i64,
		/// Digest of the displayed observation, including the exact action.
		review_digest: WireText,
	},

	/// Respond once to a native asynchronous question group.
	AnswerQuestions {
		/// Work that owns the displayed questions.
		work_id: EntityId,
		/// Exact native thread displayed with the questions.
		thread_id: WireText,
		/// Ordered explicit answers and local skips from a single request.
		answers: Vec<AgentQuestionAnswer>,
	},
	/// Cancel one exact pending model-capacity retry.
	CancelCapacityRetry {
		/// Work that owns the pending retry.
		work_id: EntityId,
		/// Persistent capacity failure event identity.
		event_id: i64,
	},
	/// Respond to one exact pending request after an explicit user decision.
	Respond {
		/// Related work identity.
		work_id: EntityId,
		/// Exact inbox event identity.
		event_id: i64,
		/// Explicit provider response object.
		response_json: HistoryText,
	},
	/// Select an exact provider-proposed decision without copying its large payload.
	RespondWithRequestedDecision {
		/// Related work identity.
		work_id: EntityId,
		/// Immutable pending inbox event identity.
		event_id: i64,
		/// Explicit decision selected from the displayed request.
		decision: AgentRequestedDecision,
	},
	/// Start or reconnect an Agent and enqueue user input.
	Start(AgentStartDto),
	/// Enqueue subsequent input to the existing Agent.
	Send {
		/// Persistent Agent identity.
		root_id: EntityId,
		/// User input, preserved until processed.
		text: HistoryText,
	},
	/// Retry one exact input positively recorded as not sent, through its existing queue.
	RetryInput {
		/// Conversation that owns the saved input.
		work_id: EntityId,
		/// Exact native conversation at Retry, or none if creation never returned a thread.
		thread_id: Option<WireText>,
		/// Exact saved input; its full content and attachments remain service-owned.
		event_id: i64,
	},
	/// Stop the exact currently acknowledged work turn.
	Interrupt {
		/// Work identity, not a process ID.
		work_id: EntityId,
		/// Exact turn observed by the caller; never interrupt a later turn silently.
		turn_id: WireText,
	},
	/// Receive an explicitly submitted automation result.
	AutomationResult {
		/// Goal or work the source monitors.
		work_id: EntityId,
		/// Source-owned event identity for deduplication.
		source_event_id: WireText,
		/// Result content, treated as untrusted source data.
		payload: HistoryText,
	},
}

/// Durable work category, independent of a host project.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum AgentWorkKindDto {
	/// An executable subordinate Agent.
	Manager,
	/// A requested outcome.
	Goal,
	/// Work that supports an outcome.
	Task,
}

/// Explicit work judgment, separate from execution facts.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum AgentWorkStatusDto {
	/// No disposition yet.
	Open,
	/// Work is resolved.
	Resolved,
	/// Follow-up work is required.
	FollowUp,
	/// Waiting for a later check.
	Wait,
	/// A user decision is required.
	UserDecision,
}

/// Durable execution evidence. Idle does not mean the provider is ready.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum AgentDispatchStateDto {
	/// No dispatch is claimed.
	Idle,
	/// A dispatch was claimed but has no acknowledgment.
	Dispatching,
	/// One exact turn was acknowledged.
	Running,
	/// Execution outcome is uncertain and requires reconciliation.
	Unknown,
}

/// Account quota blocked connection to the shared Agent runtime.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum AgentAccountQuotaRecovery {
	/// The current account quota could not be verified.
	Unavailable,
	/// The current account reached its usage limit.
	Exhausted,
}

/// A complete snapshot or explicit failure; partial graphs are never presented as complete.
#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(tag = "outcome", content = "data", rename_all = "snake_case", deny_unknown_fields)]
pub enum AgentSnapshotResult {
	/// Complete data, including an empty work store.
	Available(Box<AgentSnapshotDto>),
	/// The owner store or current native visibility cannot be verified.
	Unavailable,
	/// Review the account before the workspace can connect to Codex.
	AccountQuotaRecovery(AgentAccountQuotaRecovery),
	/// Count or encoded-size bounds prevent a complete response. No records were omitted silently.
	CapacityExceeded {
		/// Total work records in the store.
		work_items: u64,
		/// Total undisposed inbox events in the store.
		pending_events: u64,
	},
}

/// Read-only capability evidence. Absence never means a disabled feature.
#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(tag = "outcome", content = "data", rename_all = "snake_case", deny_unknown_fields)]
pub enum AgentCapabilitiesResult {
	/// Observed on the currently owned connection; no model turn was started.
	Available {
		/// Complete bounded visible model catalog.
		models: Vec<AgentModelDto>,
		/// Effective Memory feature flag from experimentalFeature/list, when available.
		memory_enabled: Option<bool>,
	},
	/// The connection or complete catalog could not be read.
	Unavailable,
}

/// Selected readable tool evidence for one exact native item.
#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(tag = "outcome", content = "data", rename_all = "snake_case", deny_unknown_fields)]
pub enum AgentActivityDetailResult {
	/// Public tool output or file changes, bounded and credential-filtered.
	Available {
		/// Plain text evidence; never executable markup.
		text: String,
		/// Some output was omitted by the byte bound.
		truncated: bool,
		/// UTF-8 byte offset of this portion.
		offset: u32,
		/// Next portion, only valid while the complete source remains unchanged.
		next: Option<AgentActivityDetailCursor>,
	},
	/// The source cannot be confirmed or this item has no supported public detail.
	Unavailable,
}
impl AgentActivityDetailResult {
	pub(crate) fn matches_cursor(&self, cursor: Option<&AgentActivityDetailCursor>) -> bool {
		let Self::Available { text, truncated, offset, next } = self else {
			return true;
		};

		!text.is_empty()
			&& text.len() <= 8 * 1_024
			&& *offset == cursor.map_or(0, |value| value.offset)
			&& *truncated == next.is_some()
			&& next.as_ref().is_none_or(|next| {
				next.offset as usize == *offset as usize + text.len()
					&& next.fingerprint.as_str().len() == 64
					&& next.fingerprint.as_str().bytes().all(|byte| byte.is_ascii_hexdigit())
					&& cursor.is_none_or(|prior| prior.fingerprint == next.fingerprint)
			})
	}
}

/// Native association reads distinguish a confirmed empty list from unavailable storage.
#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(tag = "outcome", rename_all = "snake_case")]
pub enum AgentResourcesResult {
	/// Complete native list under the public response bound.
	Available {
		/// Resource associations for the exact requested work.
		resources: Vec<AgentResourceDto>,
	},
	/// This native provider does not implement resource associations.
	Unsupported,
	/// The complete list exceeds the display bound.
	CapacityExceeded,
	/// No authoritative result is available for the current thread and connection.
	Unavailable,
}

/// Coalescible current-turn output, observed without replay or execution authority.
#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(tag = "outcome", rename_all = "snake_case")]
pub enum AgentOutputResult {
	/// Bounded output for the exact requested work item.
	Available {
		/// Service-lifetime wakeup revision. Reset on reconnect.
		revision: u64,
		/// Exact query owner.
		work_id: EntityId,
		/// Current source-bound message snapshots; never unfinished deltas.
		messages: Vec<AgentLiveMessageDto>,
	},
	/// Observation cannot be served; use saved history for recovery.
	Unavailable,
}

#[cfg(test)]
mod tests {
	use crate::{
		AgentAccountQuotaRecovery, AgentActionDto, AgentHistoryReceiptDto, AgentSnapshotDto,
		AgentSnapshotResult,
	};

	#[test]
	fn attachment_labels_remove_only_the_storage_prefix_of_a_decodex_copy() {
		let id = "12345678-1234-4321-8123-123456789abc";
		let copy = |dir: &str, name: &str| crate::AgentAttachmentDto {
			path: crate::ConversationWorkingDirectory::new(format!("/home/{dir}/{name}"))
				.expect("absolute attachment path"),
			image: name.ends_with(".png"),
			skill_name: None,
		};

		for name in ["image.png", "Old town map (夜景).pdf", "路".repeat(19).as_str()] {
			let stored = format!("{id}-{name}");
			let file = copy(".decodex/attachments", &stored);

			assert_eq!(file.display_name(), name);
			assert!(file.path.as_str().ends_with(&stored));
			assert_eq!(copy("Pictures", &stored).display_name(), stored);
		}

		assert_eq!(
			copy(".decodex/attachments", "backup-notes.txt").display_name(),
			"backup-notes.txt"
		);
		assert_eq!(
			crate::AgentAttachmentDto::display_name_for_path("https://host/image?private"),
			None
		);
	}

	#[test]
	fn voice_receipt_identity_preserves_legacy_wire_and_roundtrips() {
		let legacy =
			serde_json::json!({"event_kind":"voice_user","delivered_turn_id":null,"disposed":true});
		let mut receipt: AgentHistoryReceiptDto = serde_json::from_value(legacy.clone()).unwrap();

		assert!(receipt.voice_session_id.is_none());
		assert!(receipt.unsent_reason.is_none());
		assert_eq!(serde_json::to_value(&receipt).unwrap(), legacy);

		receipt.voice_session_id = Some("opaque call/1".into());

		let encoded = serde_json::to_value(&receipt).unwrap();

		assert_eq!(encoded["voice_session_id"], "opaque call/1");
		assert_eq!(serde_json::from_value::<AgentHistoryReceiptDto>(encoded).unwrap(), receipt);

		let mut previous = serde_json::to_value(&receipt).unwrap();

		previous["voice"] = serde_json::json!({
			"duration_ms":9_000,
			"overview":"The call contains only a brief acknowledgement."
		});

		let current: AgentHistoryReceiptDto = serde_json::from_value(previous).unwrap();

		assert_eq!(current.voice.as_ref().unwrap().duration_ms, Some(9_000));
		assert!(serde_json::to_value(current).unwrap()["voice"].get("overview").is_none());
	}

	#[test]
	fn local_refusal_reason_roundtrips_without_becoming_message_text() {
		let value = serde_json::json!({
			"event_kind":"user_message", "delivered_turn_id":null, "disposed":true,
			"unsent_reason":"Conversation is in use elsewhere."
		});
		let receipt: AgentHistoryReceiptDto = serde_json::from_value(value.clone()).unwrap();

		assert_eq!(receipt.unsent_reason.as_deref(), Some("Conversation is in use elsewhere."));
		assert_eq!(serde_json::to_value(receipt).unwrap(), value);
	}

	#[test]
	fn guardian_approval_command_carries_only_saved_review_identity() {
		let mut value = serde_json::json!({"action":"approve_guardian_denial","data":{
			"work_id":"agent","review_row":7,"review_digest":"a".repeat(64)}});
		let command: AgentActionDto = serde_json::from_value(value.clone()).unwrap();

		assert_eq!(serde_json::to_value(command).unwrap(), value);

		value["data"]["event"] =
			serde_json::json!({"action":{"type":"command","command":"injected"}});

		assert!(serde_json::from_value::<AgentActionDto>(value).is_err());
	}

	#[test]
	fn agent_snapshot_roundtrip_retains_empty_available_and_explicit_capacity_failure() {
		for value in [
			AgentSnapshotResult::Available(Box::new(AgentSnapshotDto {
				agents: Default::default(),
				assistant: Default::default(),
				guardian: Default::default(),
				work_status: Default::default(),
				pending_questions: Default::default(),
				archived_work_ids: Default::default(),
				agent_slots: Default::default(),
				conversation_titles: Default::default(),
				assignment_previews: Default::default(),
				active_chat_requests: Default::default(),
				unread_threads: Default::default(),
				side_chat_sources: Default::default(),
				context_references: Default::default(),
				connection_initializing: false,
				runtime_source: None,
				model_catalog_revision: None,
				projects: vec![],
				work_items: vec![],
				pending_events: vec![],
			})),
			AgentSnapshotResult::Unavailable,
			AgentSnapshotResult::AccountQuotaRecovery(AgentAccountQuotaRecovery::Unavailable),
			AgentSnapshotResult::AccountQuotaRecovery(AgentAccountQuotaRecovery::Exhausted),
			AgentSnapshotResult::CapacityExceeded { work_items: 101, pending_events: 0 },
		] {
			let encoded = serde_json::to_string(&value).unwrap();

			assert_eq!(serde_json::from_str::<AgentSnapshotResult>(&encoded).unwrap(), value);
		}

		assert!(
			AgentSnapshotDto {
				agents: Default::default(),
				assistant: Default::default(),
				guardian: Default::default(),
				work_status: Default::default(),
				pending_questions: Default::default(),
				archived_work_ids: Default::default(),
				agent_slots: Default::default(),
				conversation_titles: Default::default(),
				assignment_previews: Default::default(),
				active_chat_requests: Default::default(),
				unread_threads: Default::default(),
				side_chat_sources: Default::default(),
				context_references: Default::default(),
				connection_initializing: false,
				runtime_source: None,
				model_catalog_revision: None,
				projects: vec![],
				work_items: vec![],
				pending_events: vec![]
			}
			.is_valid()
		);
	}
}
