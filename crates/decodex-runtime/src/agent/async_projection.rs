//! Build a complete question projection off-store before replacing durable state.
use std::collections::BTreeSet;

use crate::agent::{AgentError, Value, observations};
use decodex_codex::app_server_client::MAX_FRAME_BYTES;
use decodex_database::AgentAsyncQuestion;

pub(super) const MAX_RECOVERY_ROWS: usize = 8_192;

#[derive(Default)]
pub(super) struct Projection {
	pub questions: Vec<AgentAsyncQuestion>,
	pub answers: BTreeSet<String>,
	seen: BTreeSet<String>,
	bytes: usize,
	retired: usize,
}
impl Projection {
	pub fn observe(&mut self, thread: &str, turn: &str, item: &Value) -> Result<(), AgentError> {
		if item["type"] == "agentMessage" && item["delivery"] == "async" {
			let questions = decodex_protocol::project_agent_async_questions(item)
				.map_err(|error| AgentError::Invalid(error.into()))?;
			let id = item["id"]
				.as_str()
				.ok_or_else(|| AgentError::Invalid("missing native question item".into()))?;

			for question in questions {
				if !self.seen.insert(question.id.clone()) {
					return Err(AgentError::Invalid("duplicate native question identity".into()));
				}

				let question_json =
					serde_json::to_string(&question).expect("serializable question");

				self.bytes += turn.len() + id.len() + question.id.len() + question_json.len();

				self.questions.push(AgentAsyncQuestion {
					arrived_live: false,
					thread_id: thread.into(),
					turn_id: turn.into(),
					item_id: id.into(),
					question_id: question.id,
					question_json,
				});
			}
		} else if observations::retires_async_questions(item) {
			for index in self.retired..self.questions.len() {
				self.answer(self.questions[index].question_id.clone());
			}

			self.retired = self.questions.len();
		} else if item["type"] == "userMessage" {
			let mut content = item["content"]
				.as_array()
				.into_iter()
				.flatten()
				.filter(|part| part["type"] != "skill" && part["type"] != "mention");

			if let Some(part) = content.next()
				&& content.next().is_none()
				&& part["type"] == "text"
				&& let Some(replies) = part["text"]
					.as_str()
					.and_then(decodex_protocol::parse_agent_async_question_replies)
			{
				for reply in replies {
					self.answer(reply.question_item_id);
				}
			}
		}
		// Match the store's projection limits. Discarded tool output consumes no space here.
		if self.bytes > MAX_FRAME_BYTES
			|| self.questions.len() > MAX_RECOVERY_ROWS
			|| self.answers.len() > MAX_RECOVERY_ROWS
		{
			return Err(AgentError::Invalid("native question history exceeds read bounds".into()));
		}

		Ok(())
	}

	fn answer(&mut self, id: String) {
		let bytes = id.len();

		if self.answers.insert(id) {
			self.bytes += bytes;
		}
	}
}
