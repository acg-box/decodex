//! Isolated examples for the three distinct input outcomes. No service data is persisted.
use decodex_protocol::{
	AgentActionDto, AgentHistoryEntryDto, AgentHistoryReceiptDto, AgentMisalignmentDto, EntityId,
};

#[derive(Default)]
pub(super) struct Recovery {
	pub(super) saved: Vec<AgentHistoryEntryDto>,
	pub(super) paused: Option<Box<AgentMisalignmentDto>>,
	pub(super) pending: Vec<AgentHistoryEntryDto>,
}
impl Recovery {
	pub(super) fn sample() -> Self {
		Self {
			saved: vec![
				entry(51, "unsent_input", "Which reading should I use for the walk?", true),
				entry(
					52,
					"capacity_retry_pending",
					"The service will retry when the model is available.",
					false,
				),
			],
			paused: Some(Box::new(AgentMisalignmentDto {
				review_id: "e".repeat(64),
				explanation: Some(
					"The station has two time zones. Check the selected station.".into(),
				),
				continuation: Some("Continue with the local station time.".into()),
			})),
			pending: vec![
				entry(53, "user", "Mark the latest station on the chart.", false),
				entry(54, "user", "Add the forecast for next Wednesday.", false),
			],
		}
	}

	pub(super) fn accept(&mut self, action: AgentActionDto) -> Option<EntityId> {
		let (work, id) = match action {
			AgentActionDto::ContinueMisalignment { work_id, review_id }
				if work_id.as_str() == "tides"
					&& self.paused.as_ref()?.review_id == review_id.as_str() =>
			{
				self.paused = None;

				return Some(work_id);
			},
			AgentActionDto::RetryInput { work_id, thread_id: Some(thread_id), event_id: 51 }
				if thread_id.as_str() == "tides-thread" =>
				(work_id, 51),
			AgentActionDto::CancelCapacityRetry { work_id, event_id: 52 } => (work_id, 52),
			_ => return None,
		};

		if work.as_str() != "tides" || self.paused.is_some() {
			return None;
		}

		let index = self.saved.iter().position(|entry| entry.id == id)?;

		self.saved.remove(index);

		Some(work)
	}
}

fn entry(id: i64, kind: &str, text: &str, refused: bool) -> AgentHistoryEntryDto {
	AgentHistoryEntryDto {
		answers: vec![],
		id,
		text: text.into(),
		kind: kind.into(),
		created_at_micros: super::now(),
		native_source: None,
		turn_id: None,
		weather: vec![],
		activity: None,
		usage: None,
		duration_ms: None,
		receipt: Some(AgentHistoryReceiptDto {
			voice: None,
			voice_session_id: None,
			event_kind: "user_message".into(),
			unsent_reason: refused.then(|| "The conversation was in use elsewhere.".into()),
			delivered_turn_id: None,
			disposed: refused,
		}),
	}
}
