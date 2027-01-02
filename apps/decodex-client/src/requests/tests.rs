use std::{rc::Rc, slice};

use nsh_core::{
	ApproxTextEngine, Core, MountItem,
	element::Root,
	prelude::{
		self, Component, EventKind, EventPayload, IntoElement, NoEvent, ParentElement as _, Scope,
		Styled as _, view,
	},
};
use serde_json::Value;
use tempfile::TempDir;

use crate::{
	Client,
	requests::{
		self, COMMAND, FILE, MCP, PERMISSIONS, Pending, QUESTION, approvals, forms, history,
	},
};
use decodex_core::{DecodexClientConfig, DecodexRoot};
use decodex_protocol::{
	AgentActionDto, AgentAsyncQuestionDto, AgentPendingEventDto, AgentRequestResult,
	AgentRequestText, AgentRequestedDecision, ClientProfile, EntityId, MAX_HISTORY_INLINE_BYTES,
	WireText,
};

struct RequestFixture<const GROK: bool>;
impl<const GROK: bool> Component for RequestFixture<GROK> {
	type Event = NoEvent;
	type Props = ();

	fn view(_: (), _: Scope<NoEvent>) -> impl IntoElement {
		let client = Client::new();
		let home = TempDir::new_in("/private/tmp").unwrap();
		let root = DecodexRoot::from_home(home.path()).unwrap();

		DecodexClientConfig::load_or_initialize_local(&root.paths()).unwrap();

		let profile = ClientProfile::load(root.as_path(), None).unwrap();

		prelude::cleanup(move || drop(home));

		let params = serde_json::json!({"reason":"Create a separate label for the exhibit?",
				"command": "echo 'a long line from a document'\n".repeat(70),
				"availableDecisions":["accept","cancel",{"acceptWithExecpolicyAmendment":{"execpolicy_amendment":["echo"]}}]});
		let (method, kind, params) = if GROK {
			(MCP, "server_request_pending", grok_params())
		} else {
			(COMMAND, "permission_pending", params)
		};

		client.request.set(Some((71, Rc::new(details(method, &params)))));

		let event = AgentPendingEventDto {
			id: 71,
			work_item_id: "selected".into(),
			source_event_id: "native".into(),
			event_kind: kind.into(),
			created_at_micros: 1,
			is_blocking: None,
			delivery_claimed: false,
		};

		view().w_full().child(super::interaction(
			client,
			Pending { event, profile, source: None, thread: None, turn: None },
		))
	}
}

struct PanelFixture;
impl Component for PanelFixture {
	type Event = NoEvent;
	type Props = ();

	fn view(_: (), _: Scope<NoEvent>) -> impl IntoElement {
		view().w_full().child(super::request_surface(
			view().h(prelude::px(1_000.)),
			super::row()
				.justify_end()
				.child(super::control("Stop this turn", || ()))
				.child(super::styled_control("Allow once", true, || ())),
		))
	}
}

fn grok_params() -> Value {
	serde_json::json!({"mode":"form","serverName":"decodex","message":"Smithsonian museum reopenings",
		"requestedSchema":{"type":"object","properties":{"sendToGrok":{"type":"boolean",
			"title":"Send this X search to Grok Build?",
			"description":"X search uses Grok Ultra. Extra charges may apply."}},"required":["sendToGrok"]}})
}

#[test]
fn a_long_command_keeps_the_action_pair_and_summary_inside_the_composer() {
	for width in [320., 390., 880.] {
		let mut core =
			Core::new(ApproxTextEngine, prelude::size(prelude::px(width), prelude::px(360.)));

		core.mount_root(&Root::new::<RequestFixture<false>>(|| ()));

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
			assert!(
				a.page.x >= prelude::px(0.)
					&& a.page.x + a.frame.size.width + prelude::px(8.) <= b.page.x
			);
			assert!(
				b.page.x + b.frame.size.width <= prelude::px(width)
					&& b.page.y + b.frame.size.height <= prelude::px(350.),
				"{width} {b:?}"
			);
		}
	}
}

#[test]
fn long_requests_keep_decisions_in_the_visible_window() {
	for width in [360., 920.] {
		let mut core =
			Core::new(ApproxTextEngine, prelude::size(prelude::px(width), prelude::px(320.)));

		core.mount_root(&Root::new::<PanelFixture>(|| ()));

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
				button.page.y > prelude::px(0.)
					&& button.page.y + button.frame.size.height <= prelude::px(280.),
				"{button:?}"
			);
			assert!(
				button.page.x >= prelude::px(0.)
					&& button.page.x + button.frame.size.width <= prelude::px(width)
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
	let request =
		details(QUESTION, &serde_json::json!({"questions":[{"id":"a","question":"Which day?"}]}));

	assert!(requests::matches_event(&event, &request));
	assert!(!requests::matches_event(&event, &details(COMMAND, &serde_json::json!({}))));
	assert!(!requests::matches_event(&event, &AgentRequestResult::Unavailable));

	event.id += 1;

	assert!(!requests::matches_event(&event, &request));

	event.id -= 1;
	event.work_item_id = "another".into();

	assert!(!requests::matches_event(&event, &request));
}

#[test]
fn command_decisions_respect_the_provider_list() {
	let params = serde_json::json!({"availableDecisions":["decline","unknown",{"unknown":{}}]});

	assert_eq!(
		approvals::decisions(COMMAND, &params),
		vec![("Decline", serde_json::json!({"decision":"decline"}))]
	);
	assert!(
		approvals::decisions(COMMAND, &serde_json::json!({"availableDecisions":[]})).is_empty()
	);
	assert!(approvals::decisions("unknown", &serde_json::json!({})).is_empty());
	assert_eq!(
		approvals::decisions(COMMAND, &serde_json::json!({"availableDecisions":null})),
		approvals::decisions(FILE, &serde_json::json!({}))
	);
}

#[test]
fn large_access_and_policy_replies_refer_to_exact_proposals() {
	let permissions = serde_json::json!({"permissions":{"fileSystem":{"write":["界".repeat(MAX_HISTORY_INLINE_BYTES)]}}});
	let command = serde_json::json!({"availableDecisions":["decline",{"acceptWithExecpolicyAmendment":{"execpolicy_amendment":["test","X".repeat(MAX_HISTORY_INLINE_BYTES)]}}]});

	for (method, params, expected) in [
		(PERMISSIONS, permissions, AgentRequestedDecision::PermissionsForTurn),
		(COMMAND, command, AgentRequestedDecision::CommandPolicy { index: 1 }),
	] {
		let (_, response) = approvals::decisions(method, &params).pop().unwrap();

		assert!(response.to_string().len() > MAX_HISTORY_INLINE_BYTES);

		let action =
			requests::answer(&details(method, &params), &params, response.clone()).unwrap();
		let AgentActionDto::RespondWithRequestedDecision { work_id, event_id, decision } = action
		else {
			panic!()
		};

		assert_eq!(work_id.as_str(), "selected");
		assert_eq!(event_id, 71);
		assert_eq!(decision, expected);
		assert_eq!(
			decodex_protocol::requested_decision_response(method, &params, &decision),
			Some(response)
		);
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
	let params = serde_json::json!({"mode":"form", "requestedSchema":{"type":"object","required":["allow","colors"],
		"properties":{"allow":{"type":"boolean"},"colors":{"type":"array","items":{"type":"string","enum":["blue"]}}}}});
	let fields = decodex_protocol::mcp_request_fields(&params).unwrap();
	let mut boolean = None;
	let mut colors = None;

	forms::toggle(&mut boolean, &serde_json::json!(false), false);
	forms::toggle(&mut colors, &serde_json::json!("blue"), true);
	forms::toggle(&mut colors, &serde_json::json!("blue"), true);

	let answers = [("allow".into(), boolean.unwrap()), ("colors".into(), colors.unwrap())]
		.into_iter()
		.collect();
	let content = decodex_protocol::mcp_form_content(&fields, &answers).unwrap();

	assert_eq!(content, serde_json::json!({"allow":false,"colors":[]}));

	let request = details(MCP, &params);
	let mut value = serde_json::json!({"action":"accept","content":content,"_meta":null});

	assert!(requests::answer(&request, &params, value.clone()).is_ok());

	value["_meta"] = serde_json::json!({"persist":"always"});

	assert!(requests::answer(&request, &params, value).is_err());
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
	let mut params = serde_json::json!({"serverName":"codex_apps","_meta":{"link_id":"work"},"tool_params":{"link_id":"personal"}});

	assert_eq!(forms::account_link(&params), Some(&serde_json::json!("work")));

	params["serverName"] = serde_json::json!("other");

	assert!(forms::account_link(&params).is_none());

	params["serverName"] = serde_json::json!("codex_apps");
	params["_meta"]["link_id"] = serde_json::json!("work\nother");

	assert!(forms::account_link(&params).is_none());
}

#[test]
fn history_questions_validate_free_text_and_skip_only_the_exact_thread() {
	let work = EntityId::new("selected").unwrap();
	let thread = WireText::new("source-thread").unwrap();
	let prompt = AgentAsyncQuestionDto {
		arrived_live: true,
		id: decodex_protocol::agent_async_question_id("item", 1),
		title: "Which day?".into(),
		options: vec!["Monday".into()],
	};
	let reply =
		|s: &str| history::response(&work, &thread, slice::from_ref(&prompt), &[Some(s.into())]);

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
		serde_json::json!({"decision":"decline"}),
		serde_json::json!({"action":"decline"}),
		serde_json::json!({"permissions":{},"scope":"turn"}),
	] {
		assert_eq!(super::confirmation(&obj), Some("Request declined."));
	}

	assert_eq!(super::confirmation(&serde_json::json!({"decision":"cancel"})), None);
	assert_eq!(
		super::confirmation(&serde_json::json!({"action":"cancel"})),
		Some("Request cancelled.")
	);

	for obj in [serde_json::json!({"decision":"accept"}), serde_json::json!({"answers":{}})] {
		assert_eq!(super::confirmation(&obj), Some("Response sent."));
	}
}

#[test]
fn grok_search_has_one_explicit_action_and_one_way_out() {
	let params = grok_params();
	let fields = decodex_protocol::mcp_request_fields(&params).unwrap();

	assert!(forms::grok_notice(&params, &fields).unwrap().contains("Ultra"));

	let mut other = params.clone();

	other["serverName"] = serde_json::json!("other");

	assert!(forms::grok_notice(&other, &fields).is_none());

	let mut missing = fields.clone();

	missing[0].description = None;

	assert!(forms::grok_notice(&params, &missing).is_none());
	assert!(
		requests::answer(
			&details(MCP, &params),
			&params,
			serde_json::json!({"action":"accept","content":{"sendToGrok":true},"_meta":null})
		)
		.is_ok()
	);

	for width in [320., 880.] {
		let mut core =
			Core::new(ApproxTextEngine, prelude::size(prelude::px(width), prelude::px(360.)));

		core.mount_root(&Root::new::<RequestFixture<true>>(|| ()));

		let batch = core.commit().unwrap();
		let find = |name: &str| {
			batch.items.iter().find_map(|item| match item {
				MountItem::ViewProps { id, props, .. }
					if props.accessibility.label.as_deref() == Some(name) =>
					Some(*id),
				_ => None,
			})
		};
		let cancel = core.measure(find("Cancel").unwrap()).unwrap();
		let send = core.measure(find("Send to Grok").unwrap()).unwrap();

		assert_eq!(cancel.page.y, send.page.y);
		assert!(cancel.page.x + cancel.frame.size.width <= send.page.x);
		assert!(send.page.x + send.frame.size.width <= prelude::px(width));
		assert!(find("Submit response").is_none());
	}
}
