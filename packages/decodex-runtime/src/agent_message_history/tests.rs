use std::slice;

use tokio::{sync::mpsc, task::JoinHandle};

use crate::{
	agent::{self, timeline},
	agent_message_history::{
		self, AppServerClient, Exchange, MAX_FRAME_BYTES, Purpose, Recent, Value, excerpts,
	},
};

fn render(exchanges: &[Exchange]) -> String {
	excerpts::render_budget(exchanges, 24 * 1_024)
}

#[test]
fn native_answer_display_applies_to_history_and_recap() {
	for display in [
		serde_json::json!(null),
		serde_json::json!({"version":1,"mode":"hide","replacement":{"kind":"wellbeingPromptHelpline"}}),
		serde_json::json!({"version":1,"mode":"block","reason":{"kind":"protection","protectionType":"omnimod"}}),
		serde_json::json!({"version":2,"mode":"show","trustedContacts":"skip"}),
		serde_json::json!({"version":1,"mode":"unknown"}),
	] {
		let item = serde_json::json!({"type":"agentMessage","id":"answer","text":"RESTRICTED_ANSWER",
			"moderation":{"moderated":true,"display":display}});

		assert!(
			agent_message_history::visible(slice::from_ref(&item), Purpose::History)
				.unwrap()
				.is_empty()
		);

		let projected =
			timeline::ordinary(&serde_json::json!({"turnId":"turn","item":item})).unwrap();

		assert!(!serde_json::to_string(&projected).unwrap().contains("RESTRICTED_ANSWER"));
	}
	for moderation in [
		serde_json::json!(null),
		serde_json::json!({"moderated":false,"display":null}),
		serde_json::json!({"moderated":true,"display":{"version":1,"mode":"show","trustedContacts":"skip"}}),
	] {
		let item = serde_json::json!({"type":"agentMessage","text":"Allowed answer","moderation":moderation});

		assert_eq!(
			agent_message_history::visible(&[item], Purpose::History).unwrap()[0].text,
			"Allowed answer"
		);
	}
}

#[test]
fn latest_eight_answered_exchanges_and_pending_correction_exclude_tool_and_reasoning_text() {
	let mut items = Vec::new();

	for n in 0..10 {
		items.push(
			serde_json::json!({"type":"userMessage","content":[{"type":"text","text":format!("question-{n}")}]}),
		);
		items.push(serde_json::json!({"type":"functionCallOutput","text":"PRIVATE_TOOL"}));
		items.push(serde_json::json!({"type":"reasoning","text":"PRIVATE_REASONING"}));
		items.push(serde_json::json!({"type":"agentMessage","text":format!("answer-{n}")}));
	}

	items.push(
		serde_json::json!({"type":"userMessage","content":[{"type":"text","text":"latest correction"}]}),
	);
	items.push(
		serde_json::json!({"type":"userMessage","content":[{"type":"text","text":"steer detail"}]}),
	);

	let mut messages =
		agent_message_history::visible(&items, Purpose::History).expect("visible fixture");

	messages.reverse();

	let result = agent_message_history::finish(
		agent_message_history::select(&messages),
		Some("latest".into()),
	)
	.expect("bounded history");

	assert!(!render(&result.exchanges).contains("question-1"));
	assert!(render(&result.exchanges).contains("question-2"));
	assert!(
		render(&result.exchanges)
			.contains("Pending user request: latest correction\n\nsteer detail")
	);
	assert!(!render(&result.exchanges).contains("PRIVATE_"));
}

#[test]
fn media_is_described_without_payloads_and_internal_voice_handoff_is_not_summarized() {
	let image = serde_json::json!({"type":"userMessage","content":[{"type":"image","url":"data:PRIVATE_IMAGE"}]});
	let projected = agent_message_history::visible(&[image], Purpose::History)
		.expect("visible media placeholder");

	assert_eq!(projected[0].text, "[Image attachment]");

	let handoff = serde_json::json!({"type":"userMessage","content":[{"type":"text","text":"<realtime_delegation><input>PRIVATE_INTERNAL_HANDOFF</input></realtime_delegation>","textElements":[]}]});

	assert!(agent_message_history::visible(&[handoff], Purpose::History).is_err());
}

#[test]
fn titles_exclude_only_verified_context_and_keep_the_original_question() {
	let mut question = serde_json::json!({"input":[{"type":"text","text":"Compare the hotels."}]});
	let payload = serde_json::json!({"options":{"attachments":[],"taskReferences":[
		{"workId":"parent","threadId":"thread","title":"A different trip"}
	]}});

	agent::apply_message_options(&mut question, &payload.to_string()).expect("valid reference");

	let mut question = serde_json::json!({"type":"userMessage","content":question["input"]});
	let context = question["content"][1]["text"].as_str().expect("reference text").to_owned();
	let read = |q: &Value, purpose| {
		agent_message_history::visible([q], purpose).expect("valid user message").remove(0).text
	};

	assert_eq!(read(&question, Purpose::Title), "Compare the hotels.\n[Attachment]");

	for purpose in [Purpose::History, Purpose::Voice, Purpose::Assistant] {
		assert_eq!(read(&question, purpose), format!("Compare the hotels.\n{context}"));
	}

	question["content"][1]["text"] =
		serde_json::json!("User-selected task references: my own note");

	assert!(read(&question, Purpose::Title).ends_with("my own note"));

	question["content"] = serde_json::json!([{"type":"text","text":context}]);

	assert_eq!(read(&question, Purpose::Title), context);
}

#[test]
fn voice_history_skips_internal_handoff_but_keeps_native_task_output_and_anchor() {
	let items = serde_json::json!([
	 {"type":"userMessage","content":[{"type":"text","text":"<realtime_delegation><input>PRIVATE_INTERNAL_HANDOFF</input></realtime_delegation>"}]},
	 {"type":"agentMessage","text":"The task was tested, not installed."}
	]);
	let mut recent = Recent { purpose: Purpose::Voice, ..Default::default() };

	recent.push(&serde_json::json!({"id":"native-output","status":"completed"}), &items).unwrap();

	let history = recent.finish().unwrap();
	let rendered = render(&history.exchanges);

	assert!(rendered.contains("The task was tested, not installed."));
	assert!(rendered.contains("native-output"));
	assert!(!rendered.contains("PRIVATE_INTERNAL_HANDOFF"));
	assert!(!rendered.contains("User:"));
}

fn serve(replies: Vec<(&'static str, Value)>) -> (AppServerClient, JoinHandle<Vec<Value>>) {
	let (incoming, frames) = mpsc::channel(8);
	let (outgoing, mut writes) = mpsc::channel(8);
	let (client, _events) = AppServerClient::from_framed(1, frames, outgoing).unwrap();
	let server = tokio::spawn(async move {
		let mut requests = Vec::new();

		for (method, result) in replies {
			let request = writes.recv().await.expect("history request");

			assert_eq!(request["method"], method);
			assert_eq!(request["params"]["threadId"], "source");

			if method == "thread/items/list" {
				assert!(request["params"].get("turnId").is_none());
				assert_eq!(request["params"]["sortDirection"], "desc");
				assert_eq!(request["params"]["deferImages"], true);
			}

			incoming
				.send(Ok(serde_json::json!({"id":request["id"],"result":result})))
				.await
				.unwrap();
			requests.push(request);
		}

		requests
	});

	(client, server)
}

#[test]
fn recent_message_budget_excludes_discarded_tool_output_and_bounds_kept_text() {
	let mut recent = Recent { bytes: MAX_FRAME_BYTES - 4, ..Default::default() };
	let messages = serde_json::json!([
		{"id":"tool","type":"commandExecution","aggregatedOutput":"Ignored tool output"},
		{"id":"answer","type":"agentMessage","text":"Done"}
	]);

	recent.push(&serde_json::json!({"id":"turn","status":"completed"}), &messages).unwrap();

	assert_eq!(recent.bytes, super::MAX_FRAME_BYTES);
	assert!(matches!(
		recent.push(&serde_json::json!({"id":"more","status":"completed"}), &messages),
		Err(super::ClientError::CapacityExceeded)
	));
}

#[tokio::test]
async fn recent_messages_keep_steering_and_turn_status_across_pages_and_migration() {
	let (client, server) = serve(vec![
		("thread/read", serde_json::json!({"thread":{"id":"source","historyMode":"legacy"}})),
		(
			"thread/read",
			serde_json::json!({"thread":{"id":"source","historyMode":"paginated","turns":[]}}),
		),
		(
			"thread/turns/list",
			serde_json::json!({"data":[
			{"id":"empty","status":"completed","itemsView":"notLoaded","items":[]},
			{"id":"latest","status":"failed","itemsView":"notLoaded","items":[]}
		],"nextCursor":"older"}),
		),
		(
			"thread/items/list",
			serde_json::json!({"data":[
			{"turnId":"latest","item":{"id":"steer","type":"userMessage","clientId":"client-1","content":[{"type":"text","text":"Keep the same date."}]}}
		],"nextCursor":"more"}),
		),
		(
			"thread/items/list",
			serde_json::json!({"data":[
			{"turnId":"latest","item":{"id":"user","type":"userMessage","content":[{"type":"text","text":"Use this venue."},{"type":"image","imageRef":{"turnId":"latest","itemId":"user","index":1}}]}},
			{"turnId":"prior","item":{"id":"answer","type":"agentMessage","text":"Sent the list."}},
			{"turnId":"prior","item":{"id":"user","type":"userMessage","content":[{"type":"text","text":"Find venues."}]}}
		],"nextCursor":null}),
		),
		(
			"thread/turns/list",
			serde_json::json!({"data":[{"id":"prior","status":"completed"}],"nextCursor":null}),
		),
	]);
	let prepared = super::read(&client, "source", false).await.expect("complete native pages");
	let requests = server.await.unwrap();

	assert_eq!(requests[1]["params"]["includeTurns"], true);
	assert_eq!(requests[4]["params"]["cursor"], "more");
	assert_eq!(requests[5]["params"]["cursor"], "older");
	assert_eq!(prepared.latest_turn.as_deref(), Some("empty"));
	assert_eq!(
		render(&prepared.exchanges),
		"User: Find venues.\n\nAssistant: Sent the list.\n\nPending user request: Use this venue.\n[Image attachment]\n[Native turn failed]\n\nKeep the same date."
	);
}

#[tokio::test]
async fn title_reads_eight_complete_exchanges_without_fetching_older_pages() {
	let mut turns = Vec::new();
	let mut data = Vec::new();

	for n in (1..=8).rev() {
		let id = format!("turn-{n}");

		turns.push(
			serde_json::json!({"id":id,"status":"completed","items":[],"itemsView":"notLoaded"}),
		);
		data.push(serde_json::json!({"turnId":id,"item":{"id":"answer","type":"agentMessage","text":format!("Answer {n}"),"phase":"final_answer"}}));

		if n == 1 {
			data.push(serde_json::json!({"turnId":id,"item":{"id":"intermediate","type":"agentMessage","text":"PRIVATE_INTERMEDIATE_TEXT","phase":"commentary"}}));
			data.push(serde_json::json!({"turnId":id,"item":{"id":"steer","type":"userMessage","content":[{"type":"text","text":"Include the map."}]}}));
		}

		data.push(serde_json::json!({"turnId":id,"item":{"id":"prompt","type":"userMessage","content":[{"type":"text","text":format!("Request {n}")}]}}));
	}

	data.push(serde_json::json!({"turnId":"older","item":{"id":"answer","type":"agentMessage","text":"PRIVATE_OLDER_ANSWER"}}));

	let tail = data.split_off(16);
	let (client, server) = serve(vec![
		("thread/read", serde_json::json!({"thread":{"id":"source","historyMode":"paginated"}})),
		("thread/turns/list", serde_json::json!({"data":turns,"nextCursor":"older-turns"})),
		("thread/items/list", serde_json::json!({"data":data,"nextCursor":"continue"})),
		("thread/items/list", serde_json::json!({"data":tail,"nextCursor":"older-items"})),
	]);
	let history = super::read_for_title(&client, "source").await.unwrap();
	let requests = server.await.unwrap();

	assert_eq!(requests[1]["params"]["itemsView"], "notLoaded");
	assert_eq!(history.exchanges.len(), 8);
	assert_eq!(history.exchanges[0].user, "Request 1\n\nInclude the map.");
	assert_eq!(history.exchanges[7].assistant, "Answer 8");
	assert!(!render(&history.exchanges).contains("PRIVATE_"));
}

#[tokio::test]
async fn assistant_history_after_voice_keeps_public_exchange_without_internal_delegation() {
	let (client, server) = serve(vec![
		("thread/read", serde_json::json!({"thread":{"id":"source","historyMode":"legacy"}})),
		(
			"thread/read",
			serde_json::json!({"thread":{"id":"source","turns":[{"id":"voice-task","status":"completed","items":[
				{"type":"userMessage","content":[{"type":"text","text":"Keep the current instructions"}]},
				{"type":"userMessage","content":[{"type":"text","text":"<realtime_delegation><input>PRIVATE_INTERNAL_HANDOFF</input></realtime_delegation>"}]},
				{"type":"agentMessage","phase":"commentary","text":"PRIVATE_INTERMEDIATE_TEXT"},
				{"type":"agentMessage","phase":"final_answer","text":"Verified public result"}
			]}]}}),
		),
	]);
	let prepared = agent_message_history::read_for_assistant(&client, "source").await.unwrap();
	let text = render(&prepared.exchanges);

	assert!(text.contains("Keep the current instructions"));
	assert!(text.contains("Verified public result"));
	assert!(text.contains("voice-task"));
	assert!(!text.contains("PRIVATE_"));

	server.await.unwrap();
}
