//! Continuing personal assistance. Execution remains in native Codex conversations.
/// Assistant duties retain their existing serialized contract.
pub use crate::agent_schedule::AgentWake as AssistantWake;

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

/// User-selected settings for the personal Agent.
#[derive(Clone, Debug, Default, Eq, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct AssistantSettings {
	/// Current user mandate, rebuilt directly in each native context.
	pub mandate: String,
	/// Completed turns per native context. Zero disables periodic renewal.
	pub renew_after_turns: u32,
	/// Optional existing RAGFlow instance. No installation is implied.
	pub ragflow: Option<RagflowConnection>,
	/// Overrides for new, approved Grok contributions. Omit to follow Grok Build.
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub grok: Option<GrokSelection>,
}

/// Model and optional native settings for one Grok model.
#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct GrokSelection {
	/// First-party model ID from the installed provider.
	pub model: String,
	/// Native reasoning effort ID, or the provider default.
	pub effort: Option<String>,
	/// Native speed ID, or the provider default.
	pub speed: Option<String>,
}

/// Explicit scopes and a private component credential reference.
#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct RagflowConnection {
	/// Origin of an existing instance, for example https://ragflow.example.com.
	pub url: String,
	/// Private component credential, never included in the settings or conversation.
	pub credential_id: String,
	/// Exact user namespace. Required by the API-key Memory API.
	pub user_id: String,
	/// Explicit datasets. An empty list disables knowledge retrieval.
	pub dataset_ids: Vec<String>,
	/// One dedicated Memory, or None to keep native memory behavior.
	pub memory_id: Option<String>,
	/// Export completed public user/assistant exchanges after this opt-in.
	pub ingest_chats: bool,
}

/// A lightweight group of existing persistent Agents.
#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct AgentTeam {
	/// Stable identity within the Assistant.
	pub id: String,
	/// User-visible name.
	pub name: String,
	/// Optional continuing Project context.
	pub project_id: Option<String>,
	/// Responsibilities do not grant access to private chats or change Work ownership.
	pub members: Vec<TeamMember>,
}

/// Membership can be shared by several teams.
#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct TeamMember {
	/// Existing persistent Agent identity.
	pub agent_id: String,
	/// Concise responsibility in this team.
	pub responsibility: String,
}

/// A standing grant selected directly by the user.
#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct AssistantSpeedGrant {
	/// Which Agents can receive the managed speed.
	pub scope: AssistantSpeedScope,
	/// Highest permitted service tier.
	pub maximum: AssistantSpeedTier,
}

/// Current policy and its last managed speed change.
#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct AssistantSpeedPolicy {
	/// Direct user authorization for this scope and ceiling.
	pub grant: AssistantSpeedGrant,
	/// Exact active grant revision used to reject stale Assistant decisions.
	pub grant_revision: String,
	/// Selected tier, if management currently supplies one.
	pub tier: Option<AssistantSpeedTier>,
	/// Previous tier, including an unmanaged selection.
	pub previous_tier: Option<AssistantSpeedTier>,
}

/// Readable state. Original source records retain their execution authority.
#[derive(Clone, Debug, Default, Eq, PartialEq, Deserialize, Serialize)]
pub struct AssistantState {
	/// Stable personal Assistant identity after first setup.
	pub agent_id: Option<String>,
	/// Independent conversation roots in order of recent use. The identity can itself
	/// have a first conversation, including an archived one.
	#[serde(default, skip_serializing_if = "Vec::is_empty")]
	pub conversation_ids: Vec<String>,
	/// Context replacements within a conversation never join different chats.
	#[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
	pub conversation_history: BTreeMap<String, Vec<String>>,
	/// Threads with an approved Grok contribution awaiting delivery. No prompt or provider ID.
	#[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
	pub pending_grok_threads: BTreeSet<String>,
	/// Current user-selected settings.
	pub settings: AssistantSettings,
	/// Current lightweight teams.
	pub teams: Vec<AgentTeam>,
	/// Independent continuing duties.
	pub wakes: Vec<AssistantWake>,
	/// An unknown native creation must be reconciled instead of repeated.
	pub context_pending: bool,
	/// Last external import failure or asynchronous acceptance, without credential details.
	#[serde(default)]
	pub memory_status: Option<MemoryImportStatus>,
	/// Active speed grant and the current selection.
	#[serde(default)]
	pub speed_policy: Option<AssistantSpeedPolicy>,
	/// Persistent Agents whose speed remains under manual control.
	#[serde(default)]
	pub manual_speed_agents: Vec<String>,
	/// Temporary Side chat Agents excluded from the speed grant and manual lock pickers.
	#[serde(default, skip_serializing_if = "Vec::is_empty")]
	pub temporary_side_chat_ids: Vec<String>,
}
impl AssistantState {
	/// Whether a conversation belongs to the personal Assistant.
	pub fn is_conversation(&self, work: &str) -> bool {
		self.agent_id.as_deref() == Some(work) || self.conversation_ids.iter().any(|id| id == work)
	}

	/// Activity belongs to the bound chat, independently of its current Codex turn.
	pub fn awaiting_grok(&self, thread: Option<&str>) -> bool {
		thread.is_some_and(|id| self.pending_grok_threads.contains(id))
	}

	/// Prior native contexts of this conversation, newest first.
	pub fn previous_contexts(&self, work: &str) -> &[String] {
		self.conversation_history.get(work).map_or(&[], Vec::as_slice)
	}
}

/// Service tiers that the user can delegate to the Assistant, in increasing order.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum AssistantSpeedTier {
	/// The native default service tier.
	Standard,
	/// The native priority service tier.
	Fast,
	/// The native ultrafast service tier.
	Ultrafast,
}
impl AssistantSpeedTier {
	/// Native per-turn service tier identifier.
	pub fn service_tier(self) -> &'static str {
		match self {
			Self::Standard => "default",
			Self::Fast => "priority",
			Self::Ultrafast => "ultrafast",
		}
	}
}

/// Persistent Agents eligible to receive a managed speed on their next turn.
#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum AssistantSpeedScope {
	/// All persistent Agents, including future Agents.
	All,
	/// Agents assigned to one Project.
	Project {
		/// Exact local Project identity.
		project_id: String,
	},
	/// One persistent Agent.
	Agent {
		/// Exact local Agent identity.
		agent_id: String,
	},
}

/// Mutations use stable command identities in the existing Inbox journal.
#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(tag = "operation", rename_all = "snake_case", deny_unknown_fields)]
pub enum AssistantCommand {
	/// Direct user settings. External export and Memory require this explicit selection.
	Configure {
		/// User-selected connection and lifecycle policy.
		settings: AssistantSettings,
	},
	/// Set or withdraw the standing speed grant. Requires direct user input.
	ConfigureSpeedDelegation {
		/// None withdraws the current grant.
		grant: Option<AssistantSpeedGrant>,
	},
	/// Select a tier under an existing speed grant for later admitted turns.
	SetManagedSpeed {
		/// Exact active grant revision.
		grant_revision: String,
		/// New tier within the granted ceiling.
		tier: AssistantSpeedTier,
	},
	/// Restore the previous managed speed. Requires direct user input.
	UndoManagedSpeed {
		/// Exact active grant revision.
		grant_revision: String,
	},
	/// Keep one Agent's native speed under manual control. Requires direct user input.
	SetManualSpeed {
		/// Exact persistent Agent identity.
		agent_id: String,
		/// Whether management should leave this Agent's speed alone.
		enabled: bool,
	},
	/// Save the current mandate from an exact delivered user decision.
	SetMandate {
		/// Continuing user instructions.
		text: String,
		/// Exact instruction to correct. Assistant additions preserve other instructions.
		#[serde(default, skip_serializing_if = "Option::is_none")]
		replaces: Option<String>,
		/// Exact delivered user decision.
		authority_event_id: i64,
	},
	/// Create or replace a team. Reuse existing member Agents.
	PutTeam {
		/// Current membership and responsibilities.
		team: AgentTeam,
	},
	/// Remove membership only; Work and native conversations continue.
	RemoveTeam {
		/// Existing team identity.
		team_id: String,
	},
	/// Create an independent persistent Agent through the normal service admission path.
	CreateAgent {
		/// New stable persistent Agent identity.
		agent_id: String,
		/// Conversation name.
		name: String,
		/// Initial continuing responsibility.
		instructions: String,
		/// Existing Project, if selected.
		project_id: Option<String>,
		/// Exact delivered user delegation.
		authority_event_id: i64,
	},
	/// Register an independent wake, without replacing other duties.
	Schedule {
		/// One independent duty.
		wake: AssistantWake,
	},
	/// Cancel this wake only. Already delivered instructions keep their original authority.
	CancelWake {
		/// Existing duty identity.
		wake_id: String,
	},
	/// Request a fresh context at the next safe boundary.
	RefreshContext,
}

/// The last result of sending a completed exchange to external memory.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum MemoryImportStatus {
	/// RAGFlow accepted the exchange for processing.
	#[serde(
		alias = "Import queued for asynchronous extraction; searchable completion is not yet confirmed."
	)]
	Queued,
	/// The import could not be confirmed.
	#[serde(
		alias = "Import unavailable. Check the connection and credential; unknown imports are not repeated."
	)]
	Unavailable,
	/// A newer service supplied a status this client does not recognize.
	#[serde(other)]
	Unknown,
}
