use decodex_protocol::{
	AgentActionDto, AgentPendingEventDto, AgentRequestResult, AgentRequestText,
	AgentRequestedDecision, MAX_HISTORY_INLINE_BYTES, mcp_form_content, mcp_request_fields,
	requested_decision_response,
};
use serde_json::{Value, json};

use super::{COMMAND, FILE, MCP, PERMISSIONS, QUESTION, answer, approvals, forms, matches_event};

fn details(method: &str, params: &Value) -> AgentRequestResult {
	AgentRequestResult::Available {
		event_id: 71,
		work_id: "selected".into(),
		method: method.into(),
		request_json: AgentRequestText::new(params.to_string()).unwrap(),
	}
}

#[test]
fn exact_pending_event_and_conversation_own_the_request() {
	let mut event = AgentPendingEventDto {
		id: 71,
		work_item_id: "selected".into(),
		source_event_id: "native".into(),
		event_kind: "user_input_pending".into(),
		created_at_micros: 1,
		is_blocking: None,
		delivery_claimed: false,
	};
	let request = details(QUESTION, &json!({"questions":[{"id":"a","question":"Which day?"}]}));
	assert!(matches_event(&event, &request));
	assert!(!matches_event(&event, &details(COMMAND, &json!({}))));
	assert!(!matches_event(&event, &AgentRequestResult::Unavailable));
	event.id += 1;
	assert!(!matches_event(&event, &request));
	event.id -= 1;
	event.work_item_id = "another".into();
	assert!(!matches_event(&event, &request));
}

#[test]
fn command_decisions_respect_the_provider_list() {
	let params = json!({"availableDecisions":["decline","unknown",{"unknown":{}}]});
	assert_eq!(
		approvals::decisions(COMMAND, &params),
		vec![("Decline", json!({"decision":"decline"}))]
	);
	assert!(approvals::decisions(COMMAND, &json!({"availableDecisions":[]})).is_empty());
	assert!(approvals::decisions("unknown", &json!({})).is_empty());
	assert_eq!(
		approvals::decisions(COMMAND, &json!({"availableDecisions":null})),
		approvals::decisions(FILE, &json!({}))
	);
}

#[test]
fn large_access_and_policy_replies_refer_to_exact_proposals() {
	let permissions =
		json!({"permissions":{"fileSystem":{"write":["界".repeat(MAX_HISTORY_INLINE_BYTES)]}}});
	let command = json!({"availableDecisions":["decline",{"acceptWithExecpolicyAmendment":{"execpolicy_amendment":["test","X".repeat(MAX_HISTORY_INLINE_BYTES)]}}]});
	for (method, params, expected) in [
		(PERMISSIONS, permissions, AgentRequestedDecision::PermissionsForTurn),
		(COMMAND, command, AgentRequestedDecision::CommandPolicy { index: 1 }),
	] {
		let (_, response) = approvals::decisions(method, &params).pop().unwrap();
		assert!(response.to_string().len() > MAX_HISTORY_INLINE_BYTES);
		let action = answer(&details(method, &params), &params, response.clone()).unwrap();
		let AgentActionDto::RespondWithRequestedDecision { work_id, event_id, decision } = action
		else {
			panic!()
		};
		assert_eq!(work_id.as_str(), "selected");
		assert_eq!(event_id, 71);
		assert_eq!(decision, expected);
		assert_eq!(requested_decision_response(method, &params, &decision), Some(response));
	}
}

#[test]
fn request_sections_keep_all_characters_and_bound_each_page() {
	let text = "界🍋".repeat(8_196);
	let offsets = approvals::sections(&text);
	let copy = offsets
		.windows(2)
		.map(|pair| {
			assert!(pair[1] - pair[0] <= 8_192);
			&text[pair[0]..pair[1]]
		})
		.collect::<String>();
	assert_eq!(text, copy);
}

#[test]
fn mcp_form_preserves_false_and_cleared_choices_and_refuses_unsolicited_persistence() {
	let params = json!({"mode":"form", "requestedSchema":{"type":"object","required":["allow","colors"],
		"properties":{"allow":{"type":"boolean"},"colors":{"type":"array","items":{"type":"string","enum":["blue"]}}}}});
	let fields = mcp_request_fields(&params).unwrap();
	let mut boolean = None;
	let mut colors = None;
	forms::toggle(&mut boolean, &json!(false), false);
	forms::toggle(&mut colors, &json!("blue"), true);
	forms::toggle(&mut colors, &json!("blue"), true);
	let answers = [("allow".into(), boolean.unwrap()), ("colors".into(), colors.unwrap())]
		.into_iter()
		.collect();
	let content = mcp_form_content(&fields, &answers).unwrap();
	assert_eq!(content, json!({"allow":false,"colors":[]}));
	let request = details(MCP, &params);
	let mut value = json!({"action":"accept","content":content,"_meta":null});
	assert!(answer(&request, &params, value.clone()).is_ok());
	value["_meta"] = json!({"persist":"always"});
	assert!(answer(&request, &params, value).is_err());
}

#[test]
fn mcp_verification_opens_only_web_links_without_embedded_credentials() {
	assert!(forms::verification_url("https://example.test/verify").is_some());
	for text in ["file:///tmp/test", "https://someone@example.test", "mailto:test@example.test"] {
		assert!(forms::verification_url(text).is_none());
	}
}

#[test]
fn account_label_uses_only_an_official_connector_link() {
	let mut params = json!({"serverName":"codex_apps","_meta":{"link_id":"work"},"tool_params":{"link_id":"personal"}});
	assert_eq!(forms::account_link(&params), Some(&json!("work")));
	params["serverName"] = json!("other");
	assert!(forms::account_link(&params).is_none());
	params["serverName"] = json!("codex_apps");
	params["_meta"]["link_id"] = json!("work\nother");
	assert!(forms::account_link(&params).is_none());
}

#[test]
fn history_questions_validate_free_text_and_skip_only_the_exact_thread() {
	use decodex_protocol::{AgentAsyncQuestionDto, EntityId, WireText, agent_async_question_id};

	let work = EntityId::new("selected").unwrap();
	let thread = WireText::new("source-thread").unwrap();
	let prompt = AgentAsyncQuestionDto {
		arrived_live: true,
		id: agent_async_question_id("item", 1),
		title: "Which day?".into(),
		options: vec!["Monday".into()],
	};
	let reply = |answer| super::history::response(&work, &thread, &prompt, answer);
	assert!(reply(Some("  ")).is_err());
	assert!(
		matches!(reply(Some(" Tuesday ")).unwrap(), AgentActionDto::AnswerQuestion { work_id, question_id, answer }
		if work_id == work && question_id.as_str() == prompt.id && answer.as_str() == "Tuesday")
	);
	assert!(
		matches!(reply(None).unwrap(), AgentActionDto::SkipQuestion { work_id, thread_id, question_id }
		if work_id == work && thread_id == thread && question_id.as_str() == prompt.id)
	);
}

#[test]
fn confirmation_describes_only_the_sent_response() {
	for obj in [
		json!({"decision":"decline"}),
		json!({"action":"decline"}),
		json!({"permissions":{},"scope":"turn"}),
	] {
		assert_eq!(super::confirmation(&obj), "Request declined.");
	}
	for obj in [json!({"decision":"accept"}), json!({"decision":"cancel"}), json!({"answers":{}})] {
		assert_eq!(super::confirmation(&obj), "Response sent.");
	}
}
