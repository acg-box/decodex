//! Public native timeline projection. History does not authorize new agent work.
use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Deserializer, Serialize, de::Error};

use crate::{
	AgentActivityDto, AgentAnswerPair, AgentLiveMessageDto, AgentTurnUsageDto, EntityId,
	WeatherForecast, WireText,
};
use decodex_core::work::WorkTurnLink;

/// Maximum occurrences returned in one scheduled follow-up detail page.
pub const MAX_SCHEDULED_FOLLOWUP_OCCURRENCES: usize = 12;
/// Maximum recorded runs returned in one automation history page.
pub const MAX_AUTOMATION_HISTORY_RUNS: usize = 12;

/// The owner and journal that scheduled this exact occurrence.
#[derive(Clone, Debug, Eq, Hash, PartialEq, Deserialize, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum AgentScheduledFollowupOrigin {
	/// A continuing duty scheduled directly for an Agent.
	Agent {
		/// Original Agent that owned the duty.
		owner_id: EntityId,
	},
	/// A continuing duty scheduled by the personal Assistant.
	Assistant {
		/// Original Assistant that owned the duty.
		owner_id: EntityId,
	},
	/// A one-time check requested for Work.
	WorkCheck {
		/// Work that requested the check.
		owner_id: EntityId,
	},
}
impl AgentScheduledFollowupOrigin {
	/// The original owner, which can differ from the Work that received the delivery.
	pub fn owner_id(&self) -> &EntityId {
		match self {
			Self::Agent { owner_id }
			| Self::Assistant { owner_id }
			| Self::WorkCheck { owner_id } => owner_id,
		}
	}
}

/// Historical scheduled deliveries for one exact native turn.
#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(tag = "outcome", rename_all = "snake_case", deny_unknown_fields)]
pub enum AgentScheduledFollowupResult {
	/// One bounded page of the matched turn's deliveries.
	Available {
		/// Work that received the scheduled delivery.
		work_id: EntityId,
		/// Native thread that owns the turn, including retired history contexts.
		thread_id: EntityId,
		/// Exact native turn associated with the delivery.
		turn_id: EntityId,
		/// Occurrences in receipt order.
		occurrences: Vec<AgentScheduledFollowupOccurrence>,
		/// Last receipt to pass back when more occurrences exist.
		next_after: Option<i64>,
	},
	/// The exact source cannot be read.
	Unavailable,
}

/// The observed native outcome of an automation delivery.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum AgentAutomationRunStatus {
	/// A native turn accepted the delivery. No terminal outcome was confirmed.
	Delivered,
	/// The native turn completed.
	Completed,
	/// The native turn failed.
	Failed,
	/// The native turn was interrupted.
	Interrupted,
}

/// A page of Decodex's recorded automation deliveries.
#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(tag = "outcome", rename_all = "snake_case", deny_unknown_fields)]
pub enum AgentAutomationHistoryResult {
	/// Recorded runs from newest receipt to oldest.
	Available {
		/// Deliveries with an exact native association.
		runs: Vec<AgentAutomationRun>,
		/// Last receipt in this page, when more records exist.
		next_before: Option<i64>,
	},
	/// The local delivery history could not be read.
	Unavailable,
}

/// Native attachment storage categories. These do not authorize a content read.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum AgentTimelineAttachmentSource {
	/// A path on the app-server host, which may differ from the UI host.
	Local,
	/// A remote URI retained by the native item.
	Remote,
	/// Embedded native media bytes.
	Inline,
	/// A provider-owned file identity.
	Stored,
	/// A structured skill or mention target.
	Reference,
	/// The native content variant or source is not supported.
	Unknown,
}

/// Timeline content safe for presentation without raw tool arguments or credentials.
#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum AgentTimelineContent {
	/// An ordinary conversation or tool item.
	Item {
		/// Complete user replies with presentation-safe question and answer text.
		#[serde(default, skip_serializing_if = "Vec::is_empty")]
		answers: Vec<AgentAnswerPair>,
		/// Structured native collaboration evidence; absent for ordinary items.
		#[serde(default, skip_serializing_if = "Option::is_none")]
		collaboration: Option<AgentCollaborationDto>,
		/// Native turn containing the item.
		turn_id: String,
		/// Native item identity for exact detail reads.
		item_id: String,
		/// Native item kind; unknown kinds remain visible as unsupported items.
		kind: String,
		/// Native assistant message phase. Missing phases remain unknown.
		phase: Option<String>,
		/// Public message text, if present.
		text: String,
		/// Some message content was omitted by the display bound.
		truncated: bool,
		/// Existing public activity projection, if applicable.
		activity: Option<AgentActivityDto>,
		/// Non-text content descriptors in original source order.
		attachments: Vec<AgentTimelineAttachment>,
	},
	/// A native voice session began or closed.
	VoiceBoundary {
		/// Stable boundary item identity, distinct even for reused session IDs.
		item_id: String,
		/// Native realtime session identity.
		session_id: String,
		/// Native boundary type.
		kind: String,
		/// Native closing outcome, absent for a session start.
		outcome: Option<String>,
	},
	/// A committed speech segment. Streaming drafts are not durable history.
	Speech {
		/// Stable segment identity.
		item_id: String,
		/// Native realtime session identity.
		session_id: String,
		/// User or assistant speaker.
		role: String,
		/// Canonical committed text, bounded for display.
		text: String,
		/// The display bound omitted part of the segment.
		truncated: bool,
	},
	/// An existing agent item promoted into the voice conversation.
	Promotion {
		/// Stable promotion identity; do not use the referenced item as this row's ID.
		item_id: String,
		/// Native realtime session identity.
		session_id: String,
		/// Referenced native turn.
		turn_id: String,
		/// Referenced agent item, which can appear elsewhere in the timeline.
		agent_item_id: String,
		/// Native presentation kind.
		presentation: String,
		/// Exact referenced content, including when it is outside this page.
		resolved: Option<AgentTimelinePromotedContent>,
		/// Visualization index when presentation selects one inline visualization.
		index: Option<u32>,
	},
	/// Native turn start or terminal boundary.
	TurnBoundary {
		/// Exact native turn.
		turn_id: String,
		/// Whether this is a terminal boundary.
		completed: bool,
		/// Native terminal status, absent at turn start.
		status: Option<String>,
		/// Native turn start as Unix microseconds, absent in older history.
		#[serde(default, skip_serializing_if = "Option::is_none")]
		started_at_micros: Option<i64>,
		/// Native completion time in Unix microseconds, if Codex reported it.
		#[serde(default, skip_serializing_if = "Option::is_none")]
		completed_at_micros: Option<i64>,
		/// Provider duration, never reconstructed from page order.
		duration_ms: Option<u64>,
		/// Saved provider usage for this exact completed turn. Native timeline has no usage field.
		usage_summary: Option<String>,
		/// Compact token counts for this exact turn.
		usage: Option<AgentTurnUsageDto>,
		/// Local Work receipts attached to this exact native turn.
		#[serde(default, skip_serializing_if = "Vec::is_empty")]
		work_links: Vec<WorkTurnLink>,
		/// Display-only fragments for a failed turn. A native item with the same ID takes
		/// precedence.
		#[serde(default, skip_serializing_if = "Vec::is_empty")]
		unfinished: Vec<AgentLiveMessageDto>,
		/// Local observations, absent for unobserved or recovered turns.
		#[serde(default, skip_serializing_if = "Option::is_none")]
		timing: Option<AgentTurnTimingDto>,
		/// Public provider failure message, when present.
		error: Option<AgentTimelineError>,
	},
}

/// Account-bound native timeline observation; failures never imply empty history.
#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(tag = "outcome", rename_all = "snake_case")]
pub enum AgentTimelineResult {
	/// Complete bounded page from the current account and task binding.
	Available {
		/// Exact requested local task.
		work_id: EntityId,
		/// Account that authenticated this read.
		account_id: EntityId,
		/// Native timeline page.
		page: AgentTimelinePage,
	},
	/// A native item page without mixed-timeline ordinals, such as archived history.
	/// Items retain their exact turn and item identities. Clients may assign local
	/// layout positions, but must not send those positions to native history APIs.
	Saved {
		/// Exact requested local task.
		work_id: EntityId,
		/// Account that owns the native history.
		account_id: EntityId,
		/// Native source thread for every returned item.
		thread_id: String,
		/// Stored native items in reading order, without invented native ordinals.
		items: Vec<AgentTimelineContent>,
		/// Observed tool lifecycles missing from the stored item page.
		#[serde(default, skip_serializing_if = "Vec::is_empty")]
		observed_activities: Vec<AgentActivityDto>,
		/// Native turns on the page with a confirmed scheduled follow-up delivery.
		#[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
		scheduled_followup_turns: BTreeSet<String>,
		/// Opaque continuation owned by the service, bound to this exact thread.
		next_cursor: Option<String>,
	},
	/// Incomplete recent display content; never execution or pagination evidence.
	Summary {
		/// Exact requested local task.
		work_id: EntityId,
		/// Account that authenticated the read.
		account_id: EntityId,
		/// Exact native conversation.
		thread_id: String,
		/// Recent prompts and final replies without canonical timeline positions.
		items: Vec<AgentTimelineContent>,
	},
	/// This thread or server cannot serve a native timeline. Local history remains available.
	Unsupported,
	/// The page exceeds the public wire bound.
	CapacityExceeded,
	/// The read failed or the account/task binding changed.
	Unavailable,
}

/// Exact schedule identity, independent of the Work and native turn that received a run.
#[derive(Clone, Debug, Eq, Hash, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct AgentAutomationSchedule {
	/// Original schedule kind and owner.
	pub origin: AgentScheduledFollowupOrigin,
	/// Stable duty identity for Agent and Assistant schedules. Work checks have no task ID.
	pub task_id: Option<WireText>,
}
impl AgentAutomationSchedule {
	/// Check the schedule kind and identity bounds before querying its history.
	pub fn is_valid(&self) -> bool {
		!self.origin.owner_id().as_str().is_empty()
			&& match (&self.origin, &self.task_id) {
				(AgentScheduledFollowupOrigin::WorkCheck { .. }, None) => true,
				(
					AgentScheduledFollowupOrigin::Agent { .. }
					| AgentScheduledFollowupOrigin::Assistant { .. },
					Some(id),
				) => (1..=128).contains(&id.as_str().len()),
				_ => false,
			}
	}
}

/// A recorded delivery from a scheduled task or a single scheduled Work check.
#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct AgentScheduledFollowupOccurrence {
	/// Stable delivery receipt identity, also used to order detail pages.
	pub occurrence_id: i64,
	/// Original schedule scope, independent of its receiving turn.
	pub origin: AgentScheduledFollowupOrigin,
	/// The scheduled task ID, when the occurrence came from a named record.
	pub task_id: Option<WireText>,
	/// The original scheduled time in Unix microseconds.
	pub due_at_micros: i64,
	/// Cadence recorded with this occurrence, when available.
	pub interval_seconds: Option<u32>,
	/// Display-safe instructions saved with the occurrence.
	pub instruction: Option<WireText>,
	/// Whether the display bound omitted part of the original instructions.
	pub instruction_truncated: bool,
}

/// A scheduled occurrence associated with one exact native turn.
#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct AgentAutomationRun {
	/// Work that received the delivery.
	pub work_id: EntityId,
	/// Exact native source, including a retained history context.
	pub thread_id: EntityId,
	/// Exact turn that received the occurrence.
	pub turn_id: EntityId,
	/// The original schedule and delivery information.
	pub occurrence: AgentScheduledFollowupOccurrence,
	/// The observed status of the receiving turn.
	pub status: AgentAutomationRunStatus,
}

/// One exact native page, oldest entry first. The continuation reads older entries.
#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
pub struct AgentTimelinePage {
	/// Exact observed tool lifecycles missing from the native page. These have no native position.
	#[serde(default, skip_serializing_if = "Vec::is_empty")]
	pub observed_activities: Vec<AgentActivityDto>,
	/// Exact native thread for entries at each logical position across Assistant contexts.
	#[serde(
		default,
		deserialize_with = "deserialize_source_threads",
		skip_serializing_if = "BTreeMap::is_empty"
	)]
	pub source_threads: BTreeMap<u64, String>,
	/// Latest observed native cumulative total for this exact thread, including live turns.
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub thread_token_total: Option<u64>,
	/// Cumulative native token categories for this exact thread, when observed.
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub thread_token_breakdown: Option<AgentThreadTokenBreakdown>,
	/// Complete native turn durations and the latest measured output rate for this thread.
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub thread_metrics: Option<Box<AgentThreadMetrics>>,
	/// Live turn whose provider explicitly requests a safety buffering indicator.
	/// This is connection state, not saved history or an approval request.
	#[serde(skip_serializing_if = "Option::is_none")]
	pub safety_buffering_turn_id: Option<String>,
	/// Thread whose native cursor and entries this page contains.
	pub thread_id: String,
	/// Stable native entries in canonical order, including equal-position boundaries.
	pub entries: Vec<AgentTimelineEntry>,
	/// Native terminal outcomes for turns on the page whose boundary is outside the page.
	#[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
	pub terminal_turns: BTreeMap<String, AgentTimelineTurnOutcome>,
	/// Native turns on the page with a confirmed scheduled follow-up delivery.
	#[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
	pub scheduled_followup_turns: BTreeSet<String>,
	/// Opaque cursor for the next older page, bound to this thread.
	pub next_cursor: Option<String>,
	/// Weather cards keyed by the exact native turn.
	pub weather: BTreeMap<String, Vec<WeatherForecast>>,
	/// Voice session active immediately before the first entry, if any.
	pub active_realtime_session_at_page_start: Option<String>,
}
impl AgentTimelinePage {
	/// Identify the source of turn-level metadata on a page that can span Assistant contexts.
	/// The wire keys contain only a turn ID. Ignore missing or ambiguous owners on a joined page.
	pub fn turn_source(&self, id: &str) -> Option<&str> {
		if self.source_threads.is_empty() {
			return Some(&self.thread_id);
		}

		let mut matches = self.entries.iter().filter_map(|entry| match &entry.content {
			AgentTimelineContent::Item { turn_id, .. }
			| AgentTimelineContent::TurnBoundary { turn_id, .. }
				if turn_id == id =>
				Some(self.source_threads.get(&entry.position).unwrap_or(&self.thread_id).as_str()),
			_ => None,
		});
		let source = matches.next()?;

		matches.all(|other| other == source).then_some(source)
	}

	/// Wrap an opaque native cursor in the current Assistant history binding.
	pub fn assistant_cursor(root: &str, thread: &str, cursor: Option<&str>) -> String {
		format!("assistant:{}", serde_json::json!([root, thread, cursor]))
	}

	/// Resolve the owning source of an older-page cursor. The service checks membership separately.
	pub fn cursor_source(root: &str, cursor: Option<&str>) -> Option<(String, Option<String>)> {
		let Some(encoded) = cursor.and_then(|c| c.strip_prefix("assistant:")) else {
			return Some((root.to_owned(), cursor.map(str::to_owned)));
		};
		let (bound, source, token): (String, String, Option<String>) =
			serde_json::from_str(encoded).ok()?;

		(bound == root).then_some((source, token))
	}
}

/// A native turn outcome without an invented timeline position.
#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct AgentTimelineTurnOutcome {
	/// The native completed, interrupted, or failed status.
	pub status: String,
	/// The provider's display-safe failure, when recorded.
	pub error: Option<AgentTimelineError>,
}

/// Provider-reported cumulative categories. Cached input and reasoning are subsets.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Deserialize, Serialize)]
pub struct AgentThreadTokenBreakdown {
	/// Input tokens, including cached input.
	pub input_tokens: u64,
	/// Cached tokens included in input.
	pub cached_input_tokens: u64,
	/// Output tokens, including reasoning.
	pub output_tokens: u64,
	/// Reasoning tokens included in output.
	pub reasoning_output_tokens: u64,
}

/// Statistics from native turn headers and exact usage observations, independent of pagination.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Deserialize, Serialize)]
pub struct AgentThreadMetrics {
	/// Sum of all terminal turn durations. Unknown if a native duration is missing.
	pub completed_ms: Option<u64>,
	/// Elapsed duration of the current native turn at this read, if running.
	pub active_ms: Option<u64>,
	/// A native model item is streaming. Tool and user waits do not count as generation.
	pub generating: bool,
	/// Latest locally observed generation rate, or a labelled historical turn average.
	pub rate: Option<AgentOutputRate>,
}

/// Exact native output counters over a locally observed generation interval or whole turn.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Deserialize, Serialize)]
pub struct AgentOutputRate {
	/// True for local generation timing. False for a whole-turn average, including tools.
	pub estimated: bool,
	/// The measurement belongs to the current turn while a model item is streaming.
	/// Last measurements stay visible during tool and user waits.
	pub active: bool,
	/// Native output tokens used for this measurement.
	pub output_tokens: u64,
	/// Interval in milliseconds; a historical turn average includes tool time.
	pub duration_ms: u64,
	/// Interval start as Unix time in milliseconds.
	pub started_at_ms: u64,
	/// Interval end as Unix time in milliseconds, when available.
	pub completed_at_ms: Option<u64>,
}

/// Durations of locally observed activity for one completed native turn.
/// Each value is a union within its category; categories can overlap.
#[derive(Clone, Debug, Default, Eq, PartialEq, Deserialize, Serialize)]
pub struct AgentTurnTimingDto {
	/// Visible output or reasoning item lifetimes, not the complete model request.
	pub model_output_ms: Option<u64>,
	/// Observed context-compaction item lifetimes.
	pub compaction_ms: Option<u64>,
	/// Observed tool item lifetimes, which can include approval or other waits.
	pub tool_activity_ms: Option<u64>,
	/// Observed automatic-review lifetimes.
	pub auto_review_ms: Option<u64>,
	/// Observed blocking approval or input request lifetimes.
	pub user_request_ms: Option<u64>,
}

/// A canonical position with its own typed identity; position alone is not unique.
#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
pub struct AgentTimelineEntry {
	/// Native rollout position plus a stable Assistant context offset, never a receipt timestamp.
	pub position: u64,
	/// Public content and exact native identities.
	pub content: AgentTimelineContent,
}

/// Public content of the exact item referenced by a native voice promotion.
#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
pub struct AgentTimelinePromotedContent {
	/// Bounded message text; raw tool output is not included.
	pub text: String,
	/// Some content was omitted by the display bound.
	pub truncated: bool,
	/// Selected public activity facts, if applicable.
	pub activity: Option<AgentActivityDto>,
	/// Original attachment indices for exact native preview requests.
	pub attachments: Vec<AgentTimelineAttachment>,
}

/// Bounded public failure message from a native terminal boundary.
#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
pub struct AgentTimelineError {
	/// Readable message; credential material is omitted by the service.
	pub message: String,
	/// The message was shortened or sensitive content was omitted.
	pub truncated: bool,
}

/// A bounded description of non-text content, without embedded bytes or signed URLs.
#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
pub struct AgentTimelineAttachment {
	/// Index in native user content, dynamic contentItems, or MCP result.content.
	/// Zero for a standalone image result/view item.
	pub index: u32,
	/// Native content kind, or `unknown` for an unsupported content variant.
	pub kind: String,
	/// Readable name or media label. This is not a filesystem authority.
	pub label: String,
	/// Where the native item keeps its content. Resolve through the owning thread.
	pub source: AgentTimelineAttachmentSource,
}

/// Timeline content safe for presentation without raw tool arguments or credentials.
/// A target state observed in a native collaboration response.
#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct AgentCollaborationResultDto {
	/// Native thread whose state was observed.
	pub thread_id: String,
	/// Native status recorded with this observation.
	pub status: String,
	/// Provider-returned message excerpt.
	pub message: String,
}

/// One native collaboration call, projected without guessing its recipients.
#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct AgentCollaborationDto {
	/// Native model metadata: resolved creation settings for subAgentActivity,
	/// requested settings for native collaboration calls. Unreported values stay unknown.
	pub model: Option<String>,
	/// Native effort with the same provenance as model. Never inferred from the parent.
	pub reasoning_effort: Option<String>,
	/// Target states returned by the native call.
	pub results: Vec<AgentCollaborationResultDto>,
	/// Calling thread, or the parent that recorded a child completion.
	pub sender_thread_id: String,
	/// Target threads, or the child whose turn ended for a completion event.
	pub receiver_thread_ids: Vec<String>,
	/// Native collaboration tool name.
	pub tool: String,
	/// Native status recorded with this observation.
	pub status: String,
	/// Provider-recorded input excerpt.
	pub prompt: String,
}

fn deserialize_source_threads<'de, D>(deserializer: D) -> Result<BTreeMap<u64, String>, D::Error>
where
	D: Deserializer<'de>,
{
	// Tagged response enums buffer JSON object keys as strings before reading the page.
	BTreeMap::<String, String>::deserialize(deserializer)?
		.into_iter()
		.map(|(position, thread)| {
			position.parse().map(|position| (position, thread)).map_err(Error::custom)
		})
		.collect()
}

#[cfg(test)]
mod tests {
	use crate::{
		QueryPayload, QueryResultPayload,
		agent_timeline::{
			AgentAutomationHistoryResult, AgentAutomationRun, AgentAutomationRunStatus,
			AgentAutomationSchedule, AgentScheduledFollowupOccurrence,
			AgentScheduledFollowupOrigin, AgentScheduledFollowupResult, AgentTimelineError,
			AgentTimelinePage, AgentTimelineResult, AgentTimelineTurnOutcome, EntityId, WireText,
		},
	};

	#[test]
	fn assistant_cursor_keeps_the_original_token_and_rejects_the_wrong_root() {
		let token = r#"opaque:☺["1",null]"#;
		let from = AgentTimelinePage::cursor_source;

		assert_eq!(from("current", Some(token)), Some(("current".into(), Some(token.into()))));

		let cursor = AgentTimelinePage::assistant_cursor("fresh", "current", Some(token));

		assert_eq!(from("fresh", Some(&cursor)), Some(("current".into(), Some(token.into()))));
		assert_eq!(from("current", Some(&cursor)), None);
		assert_eq!(from("fresh", Some("assistant:broken")), None);

		let boundary = AgentTimelinePage::assistant_cursor("fresh", "current", None);

		assert_eq!(from("fresh", Some(&boundary)), Some(("current".into(), None)));
	}

	#[test]
	fn assistant_source_threads_survive_the_tagged_timeline_wire_result() {
		let mut page: AgentTimelinePage = serde_json::from_value(serde_json::json!({
			"thread_id": "current", "entries": [], "next_cursor": null, "weather": {},
			"active_realtime_session_at_page_start": null
		}))
		.unwrap();

		page.source_threads.insert(2, "previous".into());
		page.source_threads.insert(24, "current".into());
		page.scheduled_followup_turns.insert("earlier-turn".into());
		page.terminal_turns.insert(
			"earlier-turn".into(),
			AgentTimelineTurnOutcome {
				status: "failed".into(),
				error: Some(AgentTimelineError {
					message: "Usage limit reached".into(),
					truncated: false,
				}),
			},
		);

		let result = AgentTimelineResult::Available {
			work_id: EntityId::new("assistant").unwrap(),
			account_id: EntityId::new("account").unwrap(),
			page,
		};
		let wire = serde_json::to_string(&result).unwrap();
		let decoded: AgentTimelineResult = serde_json::from_str(&wire).unwrap();

		assert_eq!(decoded, result);
		assert_eq!(
			serde_json::from_value::<AgentTimelineResult>(serde_json::to_value(&result).unwrap())
				.unwrap(),
			result
		);
	}

	#[test]
	fn scheduled_followup_source_survives_saved_timeline_wire_encoding() {
		let result = AgentTimelineResult::Saved {
			work_id: EntityId::new("assistant").unwrap(),
			account_id: EntityId::new("account").unwrap(),
			thread_id: "current".into(),
			items: vec![],
			observed_activities: vec![],
			scheduled_followup_turns: ["earlier-turn".into()].into(),
			next_cursor: None,
		};
		let wire = serde_json::to_value(&result).unwrap();

		assert_eq!(wire["scheduled_followup_turns"], serde_json::json!(["earlier-turn"]));
		assert_eq!(serde_json::from_value::<AgentTimelineResult>(wire).unwrap(), result);
	}

	#[test]
	fn scheduled_followup_detail_preserves_source_and_occurrence_cursor() {
		let work_id = EntityId::new("maintainer").unwrap();
		let thread_id = EntityId::new("history").unwrap();
		let turn_id = EntityId::new("turn").unwrap();
		let request = QueryPayload::GetAgentScheduledFollowup {
			work_id: work_id.clone(),
			thread_id: thread_id.clone(),
			turn_id: turn_id.clone(),
			after: Some(20),
		};
		let wire = serde_json::to_value(&request).unwrap();

		assert_eq!(wire["name"], "get_agent_scheduled_followup");
		assert_eq!(wire["arguments"]["after"], 20);
		assert_eq!(serde_json::from_value::<QueryPayload>(wire).unwrap(), request);

		let result =
			QueryResultPayload::AgentScheduledFollowup(AgentScheduledFollowupResult::Available {
				work_id,
				thread_id,
				turn_id,
				occurrences: vec![AgentScheduledFollowupOccurrence {
					occurrence_id: 21,
					origin: AgentScheduledFollowupOrigin::Agent {
						owner_id: EntityId::new("original-agent").unwrap(),
					},
					task_id: Some(WireText::new("daily-review").unwrap()),
					due_at_micros: 1_800_000_000_000_000,
					interval_seconds: Some(86_400),
					instruction: Some(WireText::new("Review pending releases.").unwrap()),
					instruction_truncated: false,
				}],
				next_after: Some(21),
			});

		assert_eq!(
			serde_json::from_value::<QueryResultPayload>(serde_json::to_value(&result).unwrap())
				.unwrap(),
			result
		);

		let owner_id = EntityId::new("same-owner").unwrap();

		for (kind, origin) in [
			("agent", AgentScheduledFollowupOrigin::Agent { owner_id: owner_id.clone() }),
			("assistant", AgentScheduledFollowupOrigin::Assistant { owner_id: owner_id.clone() }),
			("work_check", AgentScheduledFollowupOrigin::WorkCheck { owner_id: owner_id.clone() }),
		] {
			let wire = serde_json::json!({"kind":kind,"owner_id":owner_id});

			assert_eq!(serde_json::to_value(&origin).unwrap(), wire);
			assert_eq!(
				serde_json::from_value::<AgentScheduledFollowupOrigin>(wire).unwrap(),
				origin
			);
		}
	}

	#[test]
	fn automation_history_preserves_retired_thread_status_and_cursor() {
		let request = QueryPayload::GetAgentAutomationHistory { before: Some(25) };
		let wire = serde_json::to_value(&request).unwrap();

		assert_eq!(wire["name"], "get_agent_automation_history");
		assert_eq!(wire["arguments"]["before"], 25);
		assert_eq!(serde_json::from_value::<QueryPayload>(wire).unwrap(), request);

		let result =
			QueryResultPayload::AgentAutomationHistory(AgentAutomationHistoryResult::Available {
				runs: vec![AgentAutomationRun {
					work_id: EntityId::new("receiver").unwrap(),
					thread_id: EntityId::new("retired").unwrap(),
					turn_id: EntityId::new("turn").unwrap(),
					occurrence: AgentScheduledFollowupOccurrence {
						occurrence_id: 24,
						origin: AgentScheduledFollowupOrigin::WorkCheck {
							owner_id: EntityId::new("original-work").unwrap(),
						},
						task_id: None,
						due_at_micros: 1_800_000_000_000_000,
						interval_seconds: None,
						instruction: None,
						instruction_truncated: false,
					},
					status: AgentAutomationRunStatus::Failed,
				}],
				next_before: Some(24),
			});

		assert_eq!(
			serde_json::from_value::<QueryResultPayload>(serde_json::to_value(&result).unwrap())
				.unwrap(),
			result
		);
	}

	#[test]
	fn automation_schedule_history_keeps_exact_scope_and_cursor() {
		let owner_id = EntityId::new("same-owner").unwrap();
		let work = AgentAutomationSchedule {
			origin: AgentScheduledFollowupOrigin::WorkCheck { owner_id: owner_id.clone() },
			task_id: None,
		};
		let mut assistant = AgentAutomationSchedule {
			origin: AgentScheduledFollowupOrigin::Assistant { owner_id },
			task_id: Some(WireText::new("same-task").unwrap()),
		};

		assert!(work.is_valid());
		assert!(assistant.is_valid());

		let request = QueryPayload::GetAgentAutomationScheduleHistory {
			schedule: assistant.clone(),
			before: Some(15),
		};
		let wire = serde_json::to_value(&request).unwrap();

		assert_eq!(wire["name"], "get_agent_automation_schedule_history");
		assert_eq!(wire["arguments"]["schedule"]["origin"]["kind"], "assistant");
		assert_eq!(wire["arguments"]["schedule"]["origin"]["owner_id"], "same-owner");
		assert_eq!(wire["arguments"]["schedule"]["task_id"], "same-task");
		assert_eq!(wire["arguments"]["before"], 15);
		assert_eq!(serde_json::from_value::<QueryPayload>(wire).unwrap(), request);

		assistant.task_id = None;

		assert!(!assistant.is_valid());

		assistant.task_id = Some(WireText::new("x".repeat(129)).unwrap());

		assert!(!assistant.is_valid());

		assistant.origin = work.origin;
		assistant.task_id = Some(WireText::new("wrong-task").unwrap());

		assert!(!assistant.is_valid());
	}
}
