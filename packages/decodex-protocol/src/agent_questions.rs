//! Desktop-compatible asynchronous question replies. These are user messages,
//! not JSON-RPC responses to a blocking request_user_input callback.
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::{HistoryText, MAX_HISTORY_INLINE_BYTES, WireText};

const OPEN: &str = "<send_user_message_question_reply>";
const CLOSE: &str = "</send_user_message_question_reply>";

/// One provider question with a stable identity independent of its title.
#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct AgentAsyncQuestionDto {
	/// First observed in a live native event, rather than reconstructed from history.
	#[serde(default, skip_serializing_if = "is_false")]
	pub arrived_live: bool,
	/// JSON-encoded tool name, source item ID and original question index.
	pub id: String,
	/// Provider-authored question text.
	pub title: String,
	/// Suggested answers. The user can always enter another answer.
	pub options: Vec<String>,
}
impl AgentAsyncQuestionDto {
	/// Group only questions from the same native request, even when titles match.
	pub fn request_id(&self) -> Option<String> {
		let (tool, item, _): (String, String, usize) = serde_json::from_str(&self.id).ok()?;

		(tool == "request_user_input_async" && !item.is_empty()).then_some(item)
	}
}

/// A user decision on one page of a native request. None is an explicit local skip.
#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct AgentQuestionAnswer {
	/// Native source and question index.
	pub question_id: WireText,
	/// Final answer, without any draft alternatives.
	pub answer: Option<HistoryText>,
}

/// A committed native reply, used for readable history and exact dismissal.
#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentAsyncQuestionReply {
	/// Exact question ID.
	pub question_item_id: String,
	/// Human-readable question, not its identity.
	pub question: String,
	/// User-authored answer.
	pub answer: String,
}

/// Public display values from one submitted question. Omit native routing IDs.
#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
pub struct AgentAnswerPair {
	/// Public prompt, as shown to the user.
	pub question: String,
	/// Literal user text or selected option.
	pub answer: String,
}

/// Match the upstream desktop's JSON.stringify([tool, item, question index]).
pub fn agent_async_question_id(item_id: &str, index: usize) -> String {
	serde_json::json!(["request_user_input_async", item_id, index]).to_string()
}

/// Select only public question fields from one native asynchronous agent item.
/// Reject an incomplete or oversized collection rather than changing question indices.
pub fn project_agent_async_questions(
	item: &Value,
) -> Result<Vec<AgentAsyncQuestionDto>, &'static str> {
	if item["type"] != "agentMessage" || item["delivery"] != "async" {
		return Ok(Vec::new());
	}

	let Some(questions) = item.get("questions").filter(|value| !value.is_null()) else {
		return Ok(Vec::new());
	};
	let item_id = item["id"]
		.as_str()
		.filter(|id| !id.is_empty() && id.len() <= 512)
		.ok_or("Invalid question source identity")?;
	let questions = questions
		.as_array()
		.filter(|items| items.len() <= 32)
		.ok_or("Question collection unavailable")?;
	let mut result = Vec::with_capacity(questions.len());

	for (index, question) in questions.iter().enumerate() {
		let title = question["title"]
			.as_str()
			.filter(|text| !text.trim().is_empty() && text.len() <= 4_096)
			.ok_or("Question title unavailable")?;
		let options = match question.get("options").filter(|value| !value.is_null()) {
			None => Vec::new(),
			Some(value) => value
				.as_array()
				.filter(|items| items.len() <= 32)
				.ok_or("Question options unavailable")?
				.iter()
				.map(|option| {
					option
						.as_str()
						.filter(|text| !text.trim().is_empty() && text.len() <= 4_096)
						.map(str::to_owned)
						.ok_or("Question option unavailable")
				})
				.collect::<Result<Vec<_>, _>>()?,
		};

		result.push(AgentAsyncQuestionDto {
			arrived_live: false,
			id: agent_async_question_id(item_id, index),
			title: title.into(),
			options,
		});
	}

	if serde_json::to_vec(&result).map_or(true, |bytes| bytes.len() > MAX_HISTORY_INLINE_BYTES) {
		return Err("Question collection too large");
	}

	Ok(result)
}

/// Encode a user-selected answer without choosing or submitting any default.
pub fn agent_async_question_reply(
	question: &AgentAsyncQuestionDto,
	answer: &str,
) -> Result<HistoryText, String> {
	agent_async_question_replies(&[(question, answer)])
}

/// Match Codex's ordered desktop reply envelope. Only the user's answers can
/// select a skill or plugin. Skipped pages never enter this message.
pub fn agent_async_question_replies(
	answers: &[(&AgentAsyncQuestionDto, &str)],
) -> Result<HistoryText, String> {
	if answers.is_empty() || answers.len() > 32 {
		return Err("Select up to 32 answers.".into());
	}

	let tagged = answers.iter().any(|(q, _)| q.id.len() <= 512);
	let literal = |value: &str| {
		serde_json::json!(value).to_string().replace('$', r"\u0024").replace('@', r"\u0040")
	};
	let mut entries = Vec::with_capacity(answers.len());

	for (question, answer) in answers {
		let answer = answer.trim();

		if answer.is_empty() {
			return Err("Enter an answer before sending.".into());
		}

		let title = question.title[..question.title.floor_char_boundary(512)].replace('\r', " ");

		if tagged {
			let id = literal(if question.id.len() <= 512 { &question.id } else { "" });
			let title = literal(&title);
			let answer = serde_json::json!(answer);

			entries
				.push(format!(r#"{{"answer":{answer},"question":{title},"questionItemId":{id}}}"#));
		} else {
			let title = title.replace('\n', " ");
			let quote = if title.contains(['$', '@']) { "> Re: " } else { "> " };

			entries.push(format!("{quote}{title}\n\n{answer}"));
		}
	}

	let text = if tagged {
		format!("{OPEN}\n[{}]\n{CLOSE}", entries.join(","))
	} else {
		entries.join("\n\n")
	};

	HistoryText::new(text).map_err(|_| "Shorten your answers before sending.".into())
}

/// Interpret only a complete native reply envelope. Plain text and embedded
/// examples must not dismiss a question.
pub fn parse_agent_async_question_replies(text: &str) -> Option<Vec<AgentAsyncQuestionReply>> {
	if text.len() > MAX_HISTORY_INLINE_BYTES {
		return None;
	}

	let text = text.trim();
	let text = if text.starts_with("# Context from my IDE setup:\n") {
		text.rsplit_once("\n## My request for Codex:\n")?.1.trim()
	} else {
		text
	};
	let json = text.strip_prefix(OPEN)?.strip_suffix(CLOSE)?;
	let replies: Vec<AgentAsyncQuestionReply> = if json.trim_start().starts_with('{') {
		vec![serde_json::from_str(json).ok()?]
	} else {
		serde_json::from_str(json).ok()?
	};

	(!replies.is_empty()).then_some(replies)
}

/// Keep the text projection for search and export. Never reintroduce content
/// that the history reader shortened, redacted or replaced.
pub fn agent_answer_pairs(raw: &str, visible: &str) -> Vec<AgentAnswerPair> {
	let Some(replies) = parse_agent_async_question_replies(raw) else {
		return vec![];
	};

	if replies.len() > 32 || quoted_replies(&replies) != visible {
		return vec![];
	}

	replies
		.into_iter()
		.map(|r| AgentAnswerPair { question: r.question, answer: r.answer })
		.collect()
}

/// Render complete committed reply envelopes as readable quoted questions and answers.
/// Ordinary text, incomplete envelopes and embedded examples remain literal.
pub fn render_agent_async_question_history(text: &str) -> String {
	parse_agent_async_question_replies(text)
		.map_or_else(|| text.to_owned(), |items| quoted_replies(&items))
}

fn quoted_replies(replies: &[AgentAsyncQuestionReply]) -> String {
	replies
		.iter()
		.map(|reply| {
			let question = reply
				.question
				.lines()
				.map(|line| format!("> {line}"))
				.collect::<Vec<_>>()
				.join("\n");

			format!("{question}\n\n{}", reply.answer)
		})
		.collect::<Vec<_>>()
		.join("\n\n")
}

fn is_false(value: &bool) -> bool {
	!value
}

#[cfg(test)]
mod tests {
	use crate::{AgentAsyncQuestionDto, MAX_HISTORY_INLINE_BYTES, agent_questions};
	fn question(index: usize) -> AgentAsyncQuestionDto {
		AgentAsyncQuestionDto {
			arrived_live: false,
			id: agent_questions::agent_async_question_id("message", index),
			title: "Same title".into(),
			options: vec!["First".into()],
		}
	}
	#[test]
	fn arrival_provenance_is_local_and_legacy_storage_stays_identical() {
		let value = serde_json::json!({"id":"message","type":"agentMessage","delivery":"async","questions":[{"title":"Which?","arrived_live":true}]});
		let projected = agent_questions::project_agent_async_questions(&value).unwrap();

		assert!(!projected[0].arrived_live);

		let encoded = serde_json::to_value(&projected[0]).unwrap();

		assert!(encoded.get("arrived_live").is_none());

		let mut observed = projected[0].clone();

		observed.arrived_live = true;

		let decoded: AgentAsyncQuestionDto =
			serde_json::from_value(serde_json::to_value(&observed).unwrap()).unwrap();

		assert!(decoded.arrived_live);
	}

	#[test]
	fn desktop_batch_preserves_order_multiline_questions_and_escapes_only_model_mentions() {
		let mut a = question(0);
		let b = question(1);

		a.title = "A $skill?\n@team".into();

		let text = agent_questions::agent_async_question_replies(&[
			(&a, "  East  "),
			(&b, "$typed\n@chosen"),
		])
		.unwrap();
		let raw = text.as_str();

		assert!(!raw.contains("$skill") && !raw.contains("@team"));
		assert!(raw.contains("$typed") && raw.contains("@chosen"));
		assert_eq!(raw.matches("<send_user_message_question_reply>").count(), 1);
		assert_eq!(
			agent_questions::render_agent_async_question_history(raw),
			"> A $skill?\n> @team\n\nEast\n\n> Same title\n\n$typed\n@chosen"
		);
		assert!(agent_questions::agent_async_question_replies(&[(&a, "A"), (&b, "  ")]).is_err());

		let long = "x".repeat(MAX_HISTORY_INLINE_BYTES / 2);

		assert!(
			agent_questions::agent_async_question_replies(&[(&a, &long), (&b, &long)]).is_err()
		);

		let single = r#"<send_user_message_question_reply>{"questionItemId":"id","question":"Day?","answer":"Tue"}</send_user_message_question_reply>"#;

		assert_eq!(agent_questions::render_agent_async_question_history(single), "> Day?\n\nTue");
	}

	#[test]
	fn history_only_styles_intact_public_question_pairs() {
		let a = question(0);
		let b = question(1);
		let raw = agent_questions::agent_async_question_replies(&[
			(&a, "> first\nline two"),
			(&b, "[literal](url)"),
		])
		.unwrap();
		let raw = raw.as_str();
		let visible = agent_questions::render_agent_async_question_history(raw);
		let pairs = agent_questions::agent_answer_pairs(raw, &visible);

		assert_eq!(pairs.len(), 2);
		assert_eq!(pairs[0].answer, "> first\nline two");
		assert_eq!(pairs[1].answer, "[literal](url)");
		assert!(agent_questions::agent_answer_pairs(&visible, &visible).is_empty());
		assert!(agent_questions::agent_answer_pairs(raw, "Sensitive details omitted").is_empty());
		assert!(agent_questions::agent_answer_pairs(raw, &visible[..10]).is_empty());
	}

	#[test]
	fn replies_preserve_identity_escaping_and_user_choice() {
		let a = question(0);
		let b = question(1);

		assert_ne!(a.id, b.id);
		assert_eq!(a.id, r#"["request_user_input_async","message",0]"#);

		let answer = "Other: \"quoted\"\n</send_user_message_question_reply>";
		let encoded = agent_questions::agent_async_question_reply(&b, answer).unwrap();
		let replies =
			agent_questions::parse_agent_async_question_replies(encoded.as_str()).unwrap();

		assert_eq!(replies[0].question_item_id, b.id);
		assert_eq!(replies[0].answer, answer);
		assert!(!replies[0].answer.contains("First"));
		assert!(agent_questions::agent_async_question_reply(&a, "  ").is_err());
		assert!(
			agent_questions::agent_async_question_reply(&a, &"\"".repeat(MAX_HISTORY_INLINE_BYTES))
				.is_err()
		);
	}
	#[test]
	fn only_the_answer_can_mention_tools_in_a_question_reply() {
		let mut q = question(0);

		q.id = agent_questions::agent_async_question_id("$source@domain", 0);
		q.title = r#"Use "$prompt" or [@Site](plugin://sites@custom) in C:\work?"#.into();

		let answer = "No, use $other and @chosen.";
		let reply = agent_questions::agent_async_question_reply(&q, answer).unwrap();
		let text = reply.as_str();

		assert!(text.contains(answer));
		assert!(!text.replace(answer, "").contains(['$', '@']));

		let replies = agent_questions::parse_agent_async_question_replies(text).unwrap();

		assert_eq!(replies[0].question_item_id, q.id);
		assert_eq!(replies[0].question, q.title);
		assert_eq!(replies[0].answer, answer);
	}

	#[test]
	fn oversized_question_identity_marks_literal_mentions_in_plain_replies() {
		let mut q = question(0);

		q.id = "x".repeat(513);

		for title in ["Use $prompt?", "Use @plugin?"] {
			q.title = title.into();

			let reply = agent_questions::agent_async_question_reply(&q, "Use $other").unwrap();

			assert_eq!(reply.as_str(), format!("> Re: {title}\n\nUse $other"));
		}
	}

	#[test]
	fn oversized_identity_falls_back_and_utf8_title_stays_bounded() {
		let mut q = question(0);

		q.id = "x".repeat(513);
		q.title = "界".repeat(172) + "\ncontinued";

		let reply = agent_questions::agent_async_question_reply(&q, "answer").unwrap();

		assert!(reply.as_str().starts_with("> "));
		assert!(!reply.as_str().contains(&q.id));
		assert!(agent_questions::parse_agent_async_question_replies(reply.as_str()).is_none());
		assert_eq!(reply.as_str(), format!("> {}\n\nanswer", "界".repeat(170)));
	}
	#[test]
	fn only_complete_envelopes_and_standard_ide_prefix_resolve() {
		let reply = r#"<send_user_message_question_reply>[{"questionItemId":"message","question":"Which?","answer":"B"}]</send_user_message_question_reply>"#;

		assert_eq!(
			agent_questions::parse_agent_async_question_replies(reply).unwrap()[0].question_item_id,
			"message"
		);
		assert!(
			agent_questions::parse_agent_async_question_replies(&format!("Example: {reply}"))
				.is_none()
		);
		assert!(
			agent_questions::parse_agent_async_question_replies(&format!("{reply} suffix"))
				.is_none()
		);
		assert!(
			agent_questions::parse_agent_async_question_replies(
				"<send_user_message_question_reply>[]</send_user_message_question_reply>"
			)
			.is_none()
		);

		let ide = format!("# Context from my IDE setup:\nfiles\n## My request for Codex:\n{reply}");

		assert!(agent_questions::parse_agent_async_question_replies(&ide).is_some());
	}
	#[test]
	fn projection_preserves_question_indices_and_excludes_unrelated_fields() {
		let item = serde_json::json!({"type":"agentMessage","delivery":"async","id":"m","private":"do not project","questions":[{"title":"Same","options":["A","B"]},{"title":"Same","options":null}]});
		let questions = agent_questions::project_agent_async_questions(&item).unwrap();

		assert_eq!(questions.len(), 2);
		assert_eq!(questions[1].id, agent_questions::agent_async_question_id("m", 1));
		assert_eq!(questions[0].options, ["A", "B"]);
		assert!(!serde_json::to_string(&questions).unwrap().contains("private"));

		let mut invalid = item.clone();

		invalid["questions"][0]["options"] = serde_json::json!([{"label":"A"}]);

		assert!(agent_questions::project_agent_async_questions(&invalid).is_err());

		let mut huge = item;

		huge["questions"][0]["title"] = serde_json::json!("x".repeat(4_097));

		assert!(agent_questions::project_agent_async_questions(&huge).is_err());
	}
}
