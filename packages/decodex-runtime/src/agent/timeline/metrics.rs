//! Exact saved usage supplements native timeline boundaries; it is not native timeline data.
use serde_json::Value;

use crate::agent::observations;
use decodex_codex::ThreadTokenUsage;
use decodex_database::{AgentResponseUsageSummary, AgentTurnMetrics, SqliteStore, StoreError};
use decodex_protocol::{
	AgentLiveMessageDto, AgentLiveMessageKind, AgentThreadTokenBreakdown, AgentTimelineContent,
	AgentTimelinePage, AgentTurnTimingDto, AgentTurnUsageDto, AgentUsageDetailsDto,
};

pub(crate) fn add_observation(details: &mut AgentUsageDetailsDto, usage: &ThreadTokenUsage) {
	details.last_input.get_or_insert(usage.last.input_tokens);
	details.cached_input.get_or_insert(usage.last.cached_input_tokens);
	details.last_output.get_or_insert(usage.last.output_tokens);
	details.reasoning_output.get_or_insert(usage.last.reasoning_output_tokens);
	details.thread_total.get_or_insert(usage.total.total_tokens);

	details.context_capacity = details.context_capacity.or(usage.model_context_window);
}

pub(crate) async fn enrich(
	store: &SqliteStore,
	work: &str,
	page: &mut AgentTimelinePage,
) -> Result<(), StoreError> {
	let usage = store
		.read_agent_thread_usage_observation(work.into(), page.thread_id.clone())
		.await?
		.and_then(|event| serde_json::from_str::<Value>(&event.payload).ok())
		.and_then(|value| {
			serde_json::from_value::<ThreadTokenUsage>(value["tokenUsage"].clone()).ok()
		})
		.filter(ThreadTokenUsage::is_valid);

	page.thread_token_total = usage.as_ref().map(|usage| usage.total.total_tokens);
	page.thread_token_breakdown = usage.map(|usage| AgentThreadTokenBreakdown {
		input_tokens: usage.total.input_tokens,
		cached_input_tokens: usage.total.cached_input_tokens,
		output_tokens: usage.total.output_tokens,
		reasoning_output_tokens: usage.total.reasoning_output_tokens,
	});

	enrich_contents(
		store,
		work,
		&page.thread_id,
		page.entries.iter_mut().map(|entry| &mut entry.content),
	)
	.await
}

pub(crate) async fn enrich_contents<'a>(
	store: &SqliteStore,
	work: &str,
	thread: &str,
	contents: impl Iterator<Item = &'a mut AgentTimelineContent>,
) -> Result<(), StoreError> {
	let mut contents = contents.collect::<Vec<_>>();

	work_labels(store, work, thread, &mut contents).await?;

	let items = contents
		.iter()
		.filter_map(|entry| match &**entry {
			AgentTimelineContent::Item { turn_id, item_id, activity: Some(activity), .. }
				if activity.duration_ms.is_none() && activity.status != "running" =>
				Some((turn_id.clone(), item_id.clone())),
			_ => None,
		})
		.collect::<Vec<_>>();

	if !items.is_empty() {
		let durations =
			store.read_agent_activity_durations(work.into(), thread.into(), items).await?;

		for entry in &mut contents {
			if let AgentTimelineContent::Item { turn_id, item_id, activity: Some(activity), .. } =
				&mut **entry
				&& activity.duration_ms.is_none()
				&& activity.status != "running"
				&& let Some((_, _, duration)) =
					durations.iter().find(|(turn, item, _)| turn == turn_id && item == item_id)
			{
				activity.duration_ms = Some(*duration);
			}
		}
	}

	let turns = contents
		.iter()
		.filter_map(|entry| match &**entry {
			AgentTimelineContent::TurnBoundary { turn_id, completed: true, .. } =>
				Some(turn_id.clone()),
			_ => None,
		})
		.collect::<Vec<_>>();

	if turns.is_empty() {
		return Ok(());
	}

	let responses =
		store.read_agent_response_usage(work.into(), thread.into(), turns.clone()).await?;
	let saved = store.read_agent_turn_metrics(work.into(), thread.into(), turns).await?;

	for entry in &mut contents {
		if let AgentTimelineContent::TurnBoundary {
			turn_id,
			completed: true,
			usage_summary,
			work_links,
			unfinished,
			status,
			usage,
			timing,
			..
		} = &mut **entry
		{
			let receipt = saved.iter().find(|saved| &saved.turn_id == turn_id);

			if matches!(status.as_deref(), Some("failed" | "interrupted"))
				&& let Some(saved) = receipt
			{
				*unfinished = saved_fragments(saved);
			}

			*work_links = receipt
				.and_then(|r| serde_json::from_str(&r.work_links_json).ok())
				.unwrap_or_default();
			*timing = receipt
				.and_then(|saved| saved.timing_json.as_deref())
				.and_then(|value| serde_json::from_str::<AgentTurnTimingDto>(value).ok());
			*usage = receipt
				.and_then(|saved| saved.usage_json.as_deref())
				.and_then(|value| serde_json::from_str::<AgentTurnUsageDto>(value).ok())
				.filter(|u| {
					u.input_tokens <= i64::MAX as u64 && u.output_tokens <= i64::MAX as u64
				});

			if let Some(usage) = usage {
				enrich_usage_details(
					usage.details.get_or_insert_default(),
					receipt.and_then(|saved| saved.observation_json.as_deref()),
					responses
						.iter()
						.find(|row| &row.turn_id == turn_id)
						.map(|row| row.observed_count as u64),
				);
			}

			let tokens = receipt.and_then(summary);
			let response = response_summary(&responses, turn_id);
			let parts = [tokens, response].into_iter().flatten().collect::<Vec<_>>();

			*usage_summary = (!parts.is_empty()).then(|| parts.join("\n"));
		}
	}

	Ok(())
}

// Read only the fragments for this exact receipt. Local history has a separate
// cursor and can be many pages ahead of the turn that the user reopened.
fn saved_fragments(saved: &AgentTurnMetrics) -> Vec<AgentLiveMessageDto> {
	let Some(rows) =
		saved.unfinished_json.as_deref().and_then(|s| serde_json::from_str::<Vec<Value>>(s).ok())
	else {
		return vec![];
	};
	let mut budget = 8_192_usize;

	rows.into_iter()
		.filter_map(|row| {
			let kind = match row["kind"].as_str()? {
				"agentMessage" => AgentLiveMessageKind::AgentMessage,
				"plan" => AgentLiveMessageKind::Plan,
				_ => return None,
			};
			let (mut text, shortened) = super::visible_text(row["text"].as_str()?);
			let end = text.floor_char_boundary(budget.min(text.len()));

			if end == 0 {
				return None;
			}

			let truncated = shortened || row["truncated"] == true || end < text.len();

			text.truncate(end);

			budget -= end;

			Some(AgentLiveMessageDto {
				turn_id: saved.turn_id.clone(),
				item_id: super::id(&row["itemId"])?,
				kind,
				text,
				truncated,
			})
		})
		.collect()
}

fn enrich_usage_details(
	details: &mut AgentUsageDetailsDto,
	observation: Option<&str>,
	responses: Option<u64>,
) {
	details.responses = details.responses.or(responses);

	if let Some(usage) = observation
		.and_then(|json| serde_json::from_str::<ThreadTokenUsage>(json).ok())
		.filter(|usage| usage.is_valid())
	{
		add_observation(details, &usage);
	}
}

fn response_summary(rows: &[AgentResponseUsageSummary], turn: &str) -> Option<String> {
	let rows = rows.iter().filter(|row| row.turn_id == turn).collect::<Vec<_>>();
	let first = rows.first()?;
	let mut lines = vec![format!(
		"Observed responses: {}. Showing {} recorded amounts; units are provider-defined.",
		first.observed_count,
		rows.len()
	)];

	for row in rows {
		let amount = row
			.amount
			.as_deref()
			.filter(|amount| {
				!amount.is_empty()
					&& amount.len() <= 256
					&& amount.bytes().all(|byte| {
						byte.is_ascii_digit() || matches!(byte, b'.' | b'-' | b'+' | b'e' | b'E')
					})
			})
			.unwrap_or("unknown");
		let identity = super::visible_text(&row.response_id).0;

		lines.push(format!(
			"Response {identity:?}: {amount}.{}",
			if row.metadata_omitted { " Extended metadata omitted due to size." } else { "" }
		));
	}

	Some(lines.join("\n"))
}

fn summary(saved: &AgentTurnMetrics) -> Option<String> {
	let mut parts = Vec::new();

	if let Some(usage) = saved
		.usage_json
		.as_deref()
		.and_then(|value| serde_json::from_str::<AgentTurnUsageDto>(value).ok())
		&& usage.input_tokens <= i64::MAX as u64
		&& usage.output_tokens <= i64::MAX as u64
	{
		parts.push(format!(
			"Turn tokens: input {}, output {}.",
			usage.input_tokens, usage.output_tokens
		));
	}
	if let Some(observation) = saved
		.observation_json
		.as_deref()
		.and_then(|value| serde_json::from_str(value).ok())
		.and_then(|value| observations::usage_text(&value))
	{
		parts.push(observation);
	}

	(!parts.is_empty()).then(|| parts.join("\n"))
}

async fn work_labels(
	store: &SqliteStore,
	work: &str,
	thread: &str,
	contents: &mut [&mut AgentTimelineContent],
) -> Result<(), StoreError> {
	// A native activity has a path but no task text. Match only our own recorded
	// name on this owner's exact thread and turn. Keep the original path and
	// collaboration receipt intact, including when no assignment matches.
	let mut agents = contents
		.iter_mut()
		.filter_map(|entry| {
			let AgentTimelineContent::Item {
				turn_id,
				activity: Some(a),
				collaboration: Some(call),
				text,
				..
			} = &mut **entry
			else {
				return None;
			};

			if a.kind != "subAgentActivity" || !text.is_empty() || call.sender_thread_id != thread {
				return None;
			}

			let name = a.detail.rsplit('/').next()?.strip_prefix("work_")?;

			(name.len() == 32).then_some((turn_id.clone(), a.detail.as_str(), text))
		})
		.collect::<Vec<_>>();

	if !agents.is_empty() {
		let hints = store
			.native_assignment_previews(
				work.into(),
				thread.into(),
				agents.iter().map(|v| v.0.clone()).collect(),
			)
			.await?;

		for (turn, path, text) in agents.drain(..) {
			if let Some((_, _, instruction)) = hints
				.iter()
				.find(|(t, n, _)| *t == turn && path.rsplit('/').next() == Some(n.as_str()))
				&& !decodex_core::contains_credential_material(instruction)
			{
				*text = instruction.lines().next().unwrap_or_default().trim().to_owned();
			}
		}
	}

	// A Work assignment uses native tool output with the same name as other wakes.
	// Preserve its authority and recover the visible goal only from a delivery receipt.
	let mut assignments = contents
		.iter_mut()
		.filter_map(|item| match &mut **item {
			AgentTimelineContent::Item { turn_id, kind, text, truncated, .. }
				if kind == "functionCallOutput" && text.starts_with("decodex/work_wake\n") =>
				Some((turn_id.clone(), kind, text, truncated)),
			_ => None,
		})
		.collect::<Vec<_>>();

	if !assignments.is_empty() {
		let delivered = store
			.assigned_work_goals(
				work.into(),
				thread.into(),
				assignments.iter().map(|v| v.0.clone()).collect(),
			)
			.await?;

		for (turn, kind, text, truncated) in assignments.drain(..) {
			let goals = delivered
				.iter()
				.filter(|(id, _)| id == &turn)
				.map(|(_, s)| s.as_str())
				.collect::<Vec<_>>();

			if !goals.is_empty() {
				*kind = "workAssignment".into();
				(*text, *truncated) = super::visible_text(&goals.join("\n"));
			}
		}
	}

	Ok(())
}

#[cfg(test)]
mod tests {
	use std::{
		fs, future,
		sync::atomic::{AtomicUsize, Ordering},
	};

	use tokio::io::{self, AsyncBufReadExt as _, AsyncWriteExt as _, BufReader};

	use crate::{
		agent::timeline::metrics::{self, AgentTimelineContent},
		agent_usage_estimate::{Source, SourceKey},
	};
	use decodex_codex::app_server_client::AppServerClient;
	use decodex_core::{AccountId, DecodexRoot, ProcessGenerationId};
	use decodex_database::{
		AgentDispatchState, AgentWorkItem, AgentWorkKind, AgentWorkStatus, EnqueueAgentEvent,
		SqliteStore,
	};

	#[test]
	fn structured_details_keep_response_totals_separate_and_missing_values_unknown() {
		let mut missing = Default::default();

		metrics::enrich_usage_details(&mut missing, None, Some(2));

		assert_eq!(missing.responses, Some(2));
		assert_eq!(missing.last_input, None);

		let counts = serde_json::json!({"totalTokens":63_197,"inputTokens":63_045,"cachedInputTokens":62_592,"outputTokens":152,"reasoningOutputTokens":85});
		let value = serde_json::json!({"last":counts,"total":{"totalTokens":2_759_729,"inputTokens":2_700_000,"cachedInputTokens":2_000_000,"outputTokens":59_729,"reasoningOutputTokens":0},"modelContextWindow":380_000}).to_string();
		let mut details = Default::default();

		metrics::enrich_usage_details(&mut details, Some(&value), Some(2));

		assert_eq!(details.last_input, Some(63_045));
		assert_eq!(details.cached_input, Some(62_592));
		assert_eq!(details.last_output, Some(152));
		assert_eq!(details.reasoning_output, Some(85));
		assert_eq!(details.thread_total, Some(2_759_729));
		assert_eq!(details.context_capacity, Some(380_000));

		metrics::enrich_usage_details(&mut missing, Some("{}"), None);

		assert_eq!(missing.last_output, None);
	}

	#[test]
	fn response_amounts_preserve_precision_and_missing_values_without_currency_assumptions() {
		let rows = vec![
			decodex_database::AgentResponseUsageSummary {
				turn_id: "turn".into(),
				response_id: "a".into(),
				amount: Some("0.12345678901234567890".into()),
				metadata_omitted: false,
				observed_count: 3,
			},
			decodex_database::AgentResponseUsageSummary {
				turn_id: "turn".into(),
				response_id: "b".into(),
				amount: Some("0".into()),
				metadata_omitted: false,
				observed_count: 3,
			},
			decodex_database::AgentResponseUsageSummary {
				turn_id: "turn".into(),
				response_id: "c".into(),
				amount: None,
				metadata_omitted: true,
				observed_count: 3,
			},
		];
		let text = metrics::response_summary(&rows, "turn").unwrap();

		assert!(text.contains("0.12345678901234567890"));
		assert!(text.contains("Response \"b\": 0."));
		assert!(text.contains("Response \"c\": unknown."));
		assert!(text.contains("Extended metadata omitted due to size."));
		assert!(!text.contains('$'));
		assert!(metrics::response_summary(&rows, "other-turn").is_none());
	}
	#[test]
	fn whole_turn_delta_and_last_response_observation_keep_distinct_labels() {
		let counts = serde_json::json!({"totalTokens":150,"inputTokens":120,"cachedInputTokens":50,"cacheWriteInputTokens":10,"outputTokens":30,"reasoningOutputTokens":8});
		let mut saved = decodex_database::AgentTurnMetrics {
			turn_id: "turn".into(),
			timing_json: None,
            work_links_json: "[]".into(),
			unfinished_json:None,
			usage_json: Some(serde_json::json!({"input_tokens":240,"output_tokens":60}).to_string()),
			observation_json: Some(
				serde_json::json!({"last":counts,"total":{"totalTokens":900,"inputTokens":700,"cachedInputTokens":200,"cacheWriteInputTokens":20,"outputTokens":200,"reasoningOutputTokens":100},"modelContextWindow":128_000}).to_string(),
			),
		};
		let text = metrics::summary(&saved).unwrap();

		assert!(text.contains("Turn tokens: input 240, output 60."));
		assert!(text.contains(
			"Last response tokens: input 120, cached input 50, output 30, reasoning output 8."
		));
		assert!(text.contains("Cache write input tokens: 10."));
		assert!(text.contains("Thread total tokens: 900."));

		saved.usage_json = None;

		assert!(!metrics::summary(&saved).unwrap().contains("Turn tokens:"));

		saved.observation_json = None;

		assert_eq!(metrics::summary(&saved), None);

		saved.usage_json =
			Some(serde_json::json!({"input_tokens":0,"output_tokens":0}).to_string());

		assert_eq!(metrics::summary(&saved).as_deref(), Some("Turn tokens: input 0, output 0."));

		saved.usage_json =
			Some(serde_json::json!({"input_tokens":u64::MAX,"output_tokens":0}).to_string());

		assert_eq!(metrics::summary(&saved), None);
	}
	#[tokio::test]
	async fn native_page_reads_enrich_exact_turns_and_recheck_source_after_saved_usage() {
		let directory = tempfile::tempdir().unwrap();

		fs::set_permissions(
			directory.path(),
			<std::fs::Permissions as std::os::unix::fs::PermissionsExt>::from_mode(0o700),
		)
		.unwrap();

		let root = DecodexRoot::new(directory.path().canonicalize().unwrap()).unwrap();
		let store = SqliteStore::open(&root.paths()).unwrap();

		store
			.create_agent_work_item(AgentWorkItem {
				id: "work".into(),
				parent_goal_id: None,
				kind: AgentWorkKind::Goal,
				title: "Work".into(),
				instructions: "Task".into(),
				codex_thread_id: None,
				dispatch_state: AgentDispatchState::Idle,
				active_turn_id: None,
				status: AgentWorkStatus::Open,
				next_check_at_micros: None,
				created_at_micros: 1,
				updated_at_micros: 1,
			})
			.await
			.unwrap();
		store.enqueue_agent_event(EnqueueAgentEvent {source_event_id:serde_json::json!(["turn/completed","thread","turn"]).to_string(),work_item_id:"work".into(),event_kind:"agent_turn_completed".into(),payload:serde_json::json!({"terminal":{"threadId":"thread","turn":{"id":"turn"}},"usage":{"input_tokens":11,"output_tokens":2},"observedTiming":{"model_output_ms":1_500,"tool_activity_ms":2_500}}).to_string()}).await.unwrap();

		for change in [false, true] {
			let (local, remote) = io::duplex(8_192);
			let (reader, writer) = io::split(local);
			let (client, _events) = AppServerClient::from_io(reader, writer);
			let server = tokio::spawn(async move {
				let (reader, mut writer) = io::split(remote);
				let mut lines = BufReader::new(reader).lines();

				for (method, result) in [
					("thread/read", serde_json::json!({"thread":{"id":"thread"}})),
					(
						"thread/timeline/list",
						serde_json::json!({"data":[{"type":"turnCompleted","position":1,"turn_id":"turn","status":"completed","error":null},{"type":"turnCompleted","position":2,"turn_id":"unreported","status":"completed","error":null}],"nextCursor":null,"activeRealtimeSessionAtPageStart":null}),
					),
				] {
					let request: serde_json::Value =
						serde_json::from_str(&lines.next_line().await.unwrap().unwrap()).unwrap();

					assert_eq!(request["method"], method);

					writer
						.write_all(
							format!(
								"{}\n",
								serde_json::json!({"id":request["id"],"result":result})
							)
							.as_bytes(),
						)
						.await
						.unwrap();
				}
			});
			let calls = AtomicUsize::new(0);
			let result = super::super::read(
				Some(&store),
				|| {
					let after = calls.fetch_add(1, Ordering::SeqCst) >= 3;

					future::ready(Some(Source {
						client: client.clone(),
						key: SourceKey {
							history_revision: 0,
							generation: ProcessGenerationId::new(
								"10000000-0000-4000-8000-000000000001",
							)
							.unwrap(),
							account: AccountId::new("30000000-0000-4000-8000-000000000003")
								.unwrap(),
							revision: if change && after { 2 } else { 1 },
							thread: "thread".into(),
							work: "work".into(),
						},
					}))
				},
				None,
			)
			.await;

			server.await.unwrap();

			if change {
				assert_eq!(result, decodex_protocol::AgentTimelineResult::Unavailable);
			} else {
				let decodex_protocol::AgentTimelineResult::Available { page, .. } = result else {
					panic!("available native page")
				};

				assert!(
					matches!(&page.entries[0].content,AgentTimelineContent::TurnBoundary {usage_summary:Some(text),..} if text=="Turn tokens: input 11, output 2.")
				);
				assert!(
					matches!(&page.entries[0].content, AgentTimelineContent::TurnBoundary { timing: Some(timing), .. } if timing.model_output_ms == Some(1_500) && timing.tool_activity_ms == Some(2_500) && timing.auto_review_ms.is_none())
				);
				assert!(matches!(
					&page.entries[1].content,
					AgentTimelineContent::TurnBoundary { usage_summary: None, timing: None, .. }
				));
			}
		}
	}
}
