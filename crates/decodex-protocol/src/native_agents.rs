//! Read-only native agent observations and source-bound input capability.
use serde::{Deserialize, Serialize};

use crate::PermissionMode;

#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
/// One provider-observed spawned agent. No local execution authority is implied.
pub struct NativeAgentDto {
	/// Exact native thread identity.
	pub thread_id: String,
	/// Native spawning parent identity.
	pub parent_thread_id: String,
	/// Bounded display title.
	pub title: String,
	/// Bounded native preview or the public task name when the preview is empty.
	pub task: String,
	/// Provider-reported thread state.
	pub status: String,
	/// Native current configuration when loaded, otherwise its latest saved model.
	pub model: Option<String>,
	/// Native configured or latest saved effort; this is not per-turn telemetry.
	pub reasoning_effort: Option<String>,
}

impl NativeAgentDto {
	/// The service and all desktop views use the same owner-scoped display
	/// slot. The slot number is never a thread identifier.
	pub fn display_slot_key(&self, owner: &str) -> String {
		format!("native:{owner}:{}", self.thread_id)
	}
}

#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(tag = "outcome", rename_all = "snake_case", deny_unknown_fields)]
/// Native inspection result; missing observations are not an empty list.
pub enum NativeAgentsResult {
	/// A complete page of native descendants.
	Available {
		/// Native descendants on this page.
		agents: Vec<NativeAgentDto>,
		/// Exact cursor for the next page.
		next_cursor: Option<String>,
	},
	/// Conversation identity with explicit input capability.
	Conversation {
		/// Exact inspected thread.
		thread_id: String,
		/// Native configured or latest saved model; never inherited locally.
		model: Option<String>,
		/// Native configured or latest saved effort; absent stays unknown.
		reasoning_effort: Option<String>,
		/// Native capability. None means the stored thread has not exposed its capability.
		can_input: Option<bool>,
		/// Observed running turn for steering.
		active_turn: Option<String>,
		/// Observed child permissions, never inferred from its parent.
		permission_mode: Option<PermissionMode>,
		/// Observed child service tier, absent when not reported.
		service_tier: Option<String>,
	},
	/// Current native state could not be verified.
	Unavailable,
}

/// A native Board post for the conversation inspector.
#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
pub struct NativeBoardPost {
	/// Native identity of this message.
	pub message_id: String,
	/// Native identity of its opening post.
	pub thread_id: String,
	/// Channel within the agent tree.
	pub channel_name: String,
	/// Native agent path at publication.
	pub author: String,
	/// Native UTC timestamp.
	pub created_at: String,
	/// Bounded prefix of the original post.
	#[serde(default)]
	pub text: String,
	/// Whether the post has more text.
	#[serde(default)]
	pub truncated: bool,
	/// Native thread that performed the post, when known.
	#[serde(default)]
	pub posted_by_thread: Option<String>,
}

/// One append-ordered slice of the selected tree's native Board.
#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
pub struct NativeBoardPage {
	/// Exact native root that owns these posts.
	pub root: String,
	/// Last included native sequence, or the requested position on an empty page.
	pub after: i64,
	/// More posts are available after this page.
	pub more: bool,
	/// Posts in publication order.
	pub posts: Vec<NativeBoardPost>,
}
