//! Preserve complete stored items when the native mixed timeline is unavailable.
use serde_json::Value;

use crate::agent::timeline::{
	AgentTimelineContent, AgentTimelineResult, EntityId, MAX_TIMELINE_BYTES, ProjectionError,
	Source, SqliteStore, metrics, observed,
};

const PREFIX: &str = "saved:";

pub(super) fn is_cursor(cursor: &str) -> bool {
	cursor.starts_with(PREFIX)
}

pub(super) async fn read(
	store: Option<&SqliteStore>,
	source: &Source,
	cursor: Option<&str>,
) -> Option<AgentTimelineResult> {
	let cursor = match cursor {
		Some(cursor) => {
			let (thread, native): (String, String) =
				serde_json::from_str(cursor.strip_prefix(PREFIX)?).ok()?;

			if thread != source.key.thread {
				return None;
			}

			Some(native)
		},
		None => None,
	};

	for limit in [30, 15, 7, 3, 1] {
		let value = source
			.client
			.thread_saved_history_page(&source.key.thread, cursor.as_deref(), limit)
			.await
			.ok()?;
		let mut items = match project(&value) {
			Ok(items) => items,
			Err(ProjectionError::Capacity) => continue,
			Err(ProjectionError::Malformed) => return None,
		};

		if let Some(store) = store {
			metrics::enrich_contents(store, &source.key.work, &source.key.thread, items.iter_mut())
				.await
				.ok()?;
		}

		let mut observed_activities = if let Some(store) = store {
			match observed::read(store, &source.key.work, &source.key.thread, items.iter()).await {
				Ok(activities) => activities,
				Err(ProjectionError::Capacity) => continue,
				Err(ProjectionError::Malformed) => return None,
			}
		} else {
			vec![]
		};

		super::apply_mcp_progress(
			&source.client,
			&source.key.thread,
			items.iter_mut(),
			&mut observed_activities,
		);

		let next_cursor = value["nextCursor"]
			.as_str()
			.map(|cursor| format!("{PREFIX}{}", serde_json::json!([source.key.thread, cursor])));
		let scheduled_followup_turns = if let Some(store) = store {
			super::scheduled_followup_turns(store, source, items.iter()).await
		} else {
			Default::default()
		};
		let mut result = AgentTimelineResult::Saved {
			work_id: EntityId::new(&source.key.work).ok()?,
			account_id: EntityId::new(source.key.account.as_str()).ok()?,
			thread_id: source.key.thread.clone(),
			items,
			observed_activities,
			scheduled_followup_turns,
			next_cursor,
		};

		if serde_json::to_vec(&result).ok()?.len() <= MAX_TIMELINE_BYTES {
			return Some(result);
		}
		if limit == 1
			&& let AgentTimelineResult::Saved { scheduled_followup_turns, .. } = &mut result
			&& !scheduled_followup_turns.is_empty()
		{
			scheduled_followup_turns.clear();

			if serde_json::to_vec(&result).ok()?.len() <= MAX_TIMELINE_BYTES {
				return Some(result);
			}
		}
	}

	None
}

fn project(value: &Value) -> Result<Vec<AgentTimelineContent>, ProjectionError> {
	let rows = value["data"].as_array().ok_or(ProjectionError::Malformed)?;
	let mut items = Vec::new();

	for (index, row) in rows.iter().enumerate() {
		let mut row = row.clone();

		for field in ["startedAtMs", "completedAtMs"] {
			row["item"][field] = row[field].clone();
		}

		items.push(super::ordinary(&row).ok_or(ProjectionError::Malformed)?);

		if rows.get(index + 1).is_some_and(|next| next["turnId"] == row["turnId"]) {
			continue;
		}

		let turn = row["turnId"].as_str().ok_or(ProjectionError::Malformed)?;
		let header = &value["turns"][turn];
		let status = header["status"].as_str().ok_or(ProjectionError::Malformed)?;

		if status == "inProgress" {
			items.push(
				super::turn_boundary(&serde_json::json!({"type":"turnStarted", "turn_id":turn,
				"started_at":header["startedAt"]}))
				.ok_or(ProjectionError::Malformed)?,
			);

			continue;
		}

		let boundary =
			super::turn_boundary(&serde_json::json!({"type":"turnCompleted", "turn_id":turn,
			"started_at":header["startedAt"],"completed_at":header["completedAt"],
			"status":status,"duration_ms":header["durationMs"],"error":header["error"]}))
			.ok_or(ProjectionError::Malformed)?;

		items.push(boundary);
	}

	if serde_json::to_vec(&items).map_err(|_| ProjectionError::Malformed)?.len() > 58 * 1_024 {
		return Err(ProjectionError::Capacity);
	}

	Ok(items)
}

#[cfg(test)]
mod tests {
	use crate::agent::timeline::saved::{self, AgentTimelineContent};

	#[test]
	fn stored_process_keeps_turn_completion_and_duration_without_native_positions() {
		let items = saved::project(&serde_json::json!({"data":[
			{"turnId":"t","item":{"id":"process","type":"reasoning","summary":["Checking"]}},
			{"turnId":"t","item":{"id":"reply","type":"agentMessage","text":"Done","phase":"final_answer"}}
		],"turns":{"t":{"status":"completed","startedAt":1_800_000_000,"completedAt":1_800_000_002,"durationMs":1_250}}}))
		.unwrap();

		assert_eq!(items.len(), 3);
		assert!(
			matches!(&items[0], AgentTimelineContent::Item {kind,text,..} if kind=="reasoning" && text=="Checking")
		);
		assert!(matches!(
			&items[2],
			AgentTimelineContent::TurnBoundary {
				completed: true,
				started_at_micros: Some(1_800_000_000_000_000),
				completed_at_micros: Some(1_800_000_002_000_000),
				duration_ms: Some(1_250),
				..
			}
		));
	}
}
