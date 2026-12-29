use decodex_protocol::{
	AgentActionDto, AgentPendingEventDto, AgentRequestResult, AgentRequestText,
	AgentRequestedDecision, MAX_HISTORY_INLINE_BYTES, mcp_form_content, mcp_request_fields,
	requested_decision_response,
};
use serde_json::{Value, json};

use super::{COMMAND, FILE, MCP, PERMISSIONS, QUESTION, answer, approvals, forms, matches_event};

#[test]
fn a_long_command_keeps_the_action_pair_and_summary_inside_the_composer() {
	use decodex_core::{DecodexClientConfig, DecodexRoot};
	use decodex_protocol::ClientProfile;
	use nsh_core::{ApproxTextEngine, Core, MountItem, element::Root, prelude::*};

	struct Command;
	impl Component for Command {
		type Event = NoEvent;
		type Props = ();

		fn view(_: (), _: Scope<NoEvent>) -> impl IntoElement {
			let client = crate::Client::new();
			let home = tempfile::TempDir::new_in("/private/tmp").unwrap();
			let root = DecodexRoot::from_home(home.path()).unwrap();
			DecodexClientConfig::load_or_initialize_local(&root.paths()).unwrap();
			let profile = ClientProfile::load(root.as_path(), None).unwrap();
			cleanup(move || drop(home));
			let params = json!({"reason":"Create a separate label for the exhibit?",
				"command": "echo 'a long line from a document'\n".repeat(70),
				"availableDecisions":["accept","cancel",{"acceptWithExecpolicyAmendment":{"execpolicy_amendment":["echo"]}}]});
			client.request.set(Some((71, std::rc::Rc::new(details(COMMAND, &params)))));
			let event = AgentPendingEventDto {
				id: 71,
				work_item_id: "selected".into(),
				source_event_id: "native".into(),
				event_kind: "permission_pending".into(),
				created_at_micros: 1,
				is_blocking: None,
				delivery_claimed: false,
			};
			view().w_full().child(super::interaction(
				client,
				super::Pending { event, profile, source: None, thread: None, turn: None },
			))
		}
	}
	for width in [320., 390., 880.] {
		let mut core = Core::new(ApproxTextEngine, size(px(width), px(360.)));
		core.mount_root(&Root::new::<Command>(|| ()));
		let batch = core.commit().unwrap();
		let find = |name: &str| {
			batch
				.items
				.iter()
				.find_map(|item| match item {
					MountItem::ViewProps { id, props, .. }
						if props.accessibility.label.as_deref() == Some(name) =>
						Some(*id),
					_ => None,
				})
				.unwrap_or_else(|| panic!("missing {name}"))
		};
		let toggle = find("Command");
		let stop = find("Stop this turn");
		let allow = find("Allow once");
		for expanded in [false, true] {
			if expanded {
				assert!(core.component_event(toggle, EventKind::Press, &EventPayload::None));
				core.commit().unwrap();
			}
			let a = core.measure(stop).unwrap();
			let b = core.measure(allow).unwrap();
			assert_eq!(a.page.y, b.page.y);
			assert!(a.page.x >= px(0.) && a.page.x + a.frame.size.width + px(8.) <= b.page.x);
			assert!(
				b.page.x + b.frame.size.width <= px(width)
					&& b.page.y + b.frame.size.height <= px(350.),
				"{width} {b:?}"
			);
		}
	}
}

#[test]
fn long_requests_keep_decisions_in_the_visible_window() {
	use nsh_core::{ApproxTextEngine, Core, MountItem, element::Root, prelude::*};

	struct Panel;
	impl Component for Panel {
		type Event = NoEvent;
		type Props = ();

		fn view(_: (), _: Scope<NoEvent>) -> impl IntoElement {
			view().w_full().child(super::request_surface(
				view().h(px(1000.)),
				super::row()
					.justify_end()
					.child(super::control("Stop this turn", || ()))
					.child(super::styled_control("Allow once", true, || ())),
			))
		}
	}
	for width in [360., 920.] {
		let mut core = Core::new(ApproxTextEngine, size(px(width), px(320.)));
		core.mount_root(&Root::new::<Panel>(|| ()));
		let batch = core.commit().unwrap();
		for label in ["Allow once", "Stop this turn"] {
			let id = batch
				.items
				.iter()
				.find_map(|item| match item {
					MountItem::ViewProps { id, props, .. }
						if props.accessibility.label.as_deref() == Some(label) =>
						Some(*id),
					_ => None,
				})
				.unwrap();
			let button = core.measure(id).unwrap();
			assert!(
				button.page.y > px(0.) && button.page.y + button.frame.size.height <= px(280.),
				"{button:?}"
			);
			assert!(
				button.page.x >= px(0.) && button.page.x + button.frame.size.width <= px(width)
			);
		}
	}
}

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
	let reply = |s: &str| {
		super::history::response(&work, &thread, std::slice::from_ref(&prompt), &[Some(s.into())])
	};
	assert!(reply("  ").is_err());
	for (text, want) in [(" Tuesday ", Some("Tuesday")), ("", None)] {
		let AgentActionDto::AnswerQuestions { work_id, thread_id, answers } = reply(text).unwrap()
		else {
			panic!()
		};
		assert_eq!(work_id, work);
		assert_eq!(thread_id, thread);
		assert_eq!(answers[0].question_id.as_str(), prompt.id);
		assert_eq!(answers[0].answer.as_ref().map(|a| a.as_str()), want);
	}
}

#[test]
fn confirmation_describes_only_the_sent_response() {
	for obj in [
		json!({"decision":"decline"}),
		json!({"action":"decline"}),
		json!({"permissions":{},"scope":"turn"}),
	] {
		assert_eq!(super::confirmation(&obj), Some("Request declined."));
	}
	assert_eq!(super::confirmation(&json!({"decision":"cancel"})), None);
	assert_eq!(super::confirmation(&json!({"action":"cancel"})), Some("Request cancelled."));
	for obj in [json!({"decision":"accept"}), json!({"answers":{}})] {
		assert_eq!(super::confirmation(&obj), Some("Response sent."));
	}
}
