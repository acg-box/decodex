use std::time::Duration;

use agent_client_protocol::v1::schema::{SessionId, SessionNotification};
use serde_json::Value;
use tokio::time;
use tokio_util::sync::CancellationToken;

use crate::agent::{
	AgentCoordinator,
	grok::{self, acp, cli::Cli, evidence, evidence::Evidence, models},
	tests,
};
use decodex_core::{DecodexRoot, assistant::GrokSelection};
use decodex_database::{GrokBinding, GrokKind, GrokQuery, SqliteStore};

const REOPENING: &str =
	"The original @smithsonian post about the November 2025 museum reopenings, with the date.";

fn request(kind: GrokKind, query: &str) -> grok::Request {
	grok::Request { kind, query: query.into(), choice: None, previous: None }
}

#[test]
fn consent_shows_only_the_reviewed_overrides() {
	let mut task = request(GrokKind::Analysis, "Review a museum schedule.");

	assert!(task.notice().contains("Grok Ultra"));
	assert!(!task.notice().contains("Fast"));

	task.choice = Some(GrokSelection {
		model: "grok-example".into(),
		effort: Some("low".into()),
		speed: Some("true".into()),
	});

	assert!(task.notice().contains("Grok example · Ultra · Low · Fast"));
	assert!(!task.notice().contains("Review a museum schedule."));
}

#[test]
fn only_public_tasks_and_prior_receipts_can_be_proposed() {
	let parsed = grok::parse(
		&serde_json::json!({"kind":"analysis","query":"  现在开放吗？\n几点？ ","continueFrom":1}),
	)
	.unwrap();

	assert_eq!(parsed.query, "现在开放吗？\n几点？");
	assert_eq!(parsed.continue_from, Some(1));

	for value in [
		serde_json::json!({}),
		serde_json::json!({"kind":"shell","query":"x"}),
		serde_json::json!({"kind":"research","query":" "}),
		serde_json::json!({"kind":"analysis","query":"a\u{202e}b"}),
		serde_json::json!({"kind":"x_search","query":"x".repeat(4_097)}),
		serde_json::json!({"kind":"analysis","query":"x","sessionId":"private"}),
		serde_json::json!({"kind":"analysis","query":"x","cwd":"."}),
		serde_json::json!({"kind":"analysis","query":"x","model":"other"}),
		serde_json::json!({"kind":"analysis","query":"x","continueFrom":-1}),
	] {
		assert!(grok::parse(&value).is_none());
	}
}

#[test]
fn only_a_completed_native_call_can_supply_evidence() {
	let id = SessionId::new("ours");
	let mut evidence = Evidence::default();
	let event = |e: &mut Evidence, update: Value| {
		let message: SessionNotification =
			serde_json::from_value(serde_json::json!({"sessionId":"ours","update":update}))
				.unwrap();

		e.observe(message);
	};

	event(
		&mut evidence,
		serde_json::json!({"sessionUpdate":"user_message_chunk","content":{"type":"text","text":"museum"}}),
	);
	event(
		&mut evidence,
		serde_json::json!({"sessionUpdate":"agent_message_chunk","content":{"type":"text","text":"https://x.com/pretend/status/123"}}),
	);
	event(
		&mut evidence,
		serde_json::json!({"sessionUpdate":"agent_thought_chunk","content":{"type":"text","text":"do not retain this"}}),
	);

	assert!(evidence.result(&id, GrokKind::XSearch).is_err());

	event(
		&mut evidence,
		serde_json::json!({"sessionUpdate":"tool_call","title":"X search","toolCallId":"search","_meta":{"x.ai/tool":{"name":"x_search","namespace":"grok_build"}}}),
	);

	assert!(evidence.result(&id, GrokKind::XSearch).is_err());

	let url = "https://x.com/smithsonian/status/1989000913701274058";

	event(
		&mut evidence,
		serde_json::json!({"sessionUpdate":"tool_call_update","toolCallId":"search","status":"completed",
		"rawOutput":{"citations":[url,url,"https://x.com.invalid/test/status/1","https://x.com/a/status/1?secret","https://x.com/p/path/status/1"]}}),
	);
	event(
		&mut evidence,
		serde_json::json!({"sessionUpdate":"agent_message_chunk","content":{"type":"text","text":format!("The museum reopens Friday. {url} https://x.com/pretend/status/123")}}),
	);

	let result = evidence.result(&id, GrokKind::XSearch).unwrap();

	assert_eq!(result["summary"], "The museum reopens Friday. [1]");
	assert_eq!(result["posts"], serde_json::json!([url]));
	assert!(!result.to_string().contains("pretend"));
	assert!(!result.to_string().contains("do not retain"));
	assert!(evidence.verify(&id, &evidence::digest("", "museum")).is_ok());
	assert!(evidence.verify(&id, "different").is_err());
	assert!(evidence.result(&SessionId::new("not ours"), GrokKind::XSearch).is_err());

	event(
		&mut evidence,
		serde_json::json!({"sessionUpdate":"tool_call","title":"X search","toolCallId":"other","_meta":{"x.ai/tool":{"name":"web_search","namespace":"grok_build"}}}),
	);

	assert!(evidence.result(&id, GrokKind::XSearch).is_err());
}

#[test]
fn replay_discards_prior_sources_and_rejects_other_history() {
	let mut evidence = Evidence::default();
	let id = SessionId::new("same");
	let history = [
		serde_json::json!({"sessionUpdate":"user_message_chunk","content":{"type":"text","text":"first"}}),
		serde_json::json!({"sessionUpdate":"tool_call","title":"X search","toolCallId":"search","status":"completed",
				"_meta":{"x.ai/tool":{"name":"x_search","namespace":"grok_build"}},"rawOutput":{"citations":["https://x.com/museum/status/123"]}}),
		serde_json::json!({"sessionUpdate":"agent_message_chunk","content":{"type":"text","text":"old"}}),
		serde_json::json!({"sessionUpdate":"user_message_chunk","content":{"type":"text","text":"sec"}}),
		serde_json::json!({"sessionUpdate":"user_message_chunk","content":{"type":"text","text":"ond"}}),
		serde_json::json!({"sessionUpdate":"agent_message_chunk","content":{"type":"text","text":"new"}}),
	];

	for update in history {
		evidence.observe(
			serde_json::from_value(serde_json::json!({"sessionId":"same","update":update}))
				.unwrap(),
		);
	}

	let first = evidence::digest("", "first");

	assert!(evidence.verify(&id, &evidence::digest(&first, "second")).is_ok());
	assert!(evidence.verify(&id, &evidence::digest("", "second")).is_err());
	assert!(evidence.result(&id, GrokKind::XSearch).is_err());
	assert_eq!(
		evidence.result(&id, GrokKind::Analysis).unwrap(),
		serde_json::json!({"summary":"new"})
	);
}

#[test]
fn model_settings_come_from_the_provider_and_cannot_route_to_a_third_party() {
	let model = |id: &str, levels: &[&str]| {
		serde_json::json!({
			"modelId": id, "name": id,
			"_meta": {"agentType": "grok-build-plan", "reasoningEffort": "low",
				"reasoningEfforts": levels.iter().map(|level| serde_json::json!({"value":level,"label":level})).collect::<Vec<_>>(),
				"modelOptions":[{"id":"fast","currentValue":"false","values":[{"value":"false","name":"Standard"},{"value":"true","name":"Fast"}]}]}
		})
	};
	let state = serde_json::json!({"currentModelId":"grok-a","availableModels":[
		model("default",&["low"]),model("other-provider",&[]),model("grok-a",&["low","new"]),model("grok-b",&["low"])
	]});
	let profile = models::catalog(&state).unwrap();
	let mut selected = models::select(&profile, None).unwrap();

	assert_eq!(profile.models.len(), 2);
	assert_eq!(selected.model, "grok-a");
	assert_eq!(selected.effort.as_deref(), Some("low"));
	assert_eq!(selected.speed.as_deref(), Some("false"));

	selected.effort = Some("new".into());
	selected.speed = Some("true".into());

	assert_eq!(models::select(&profile, Some(&selected)).unwrap(), selected);

	selected.model = "grok-b".into();

	assert!(models::select(&profile, Some(&selected)).is_err());

	selected.effort = None;
	selected.model = "other-provider".into();

	assert!(models::select(&profile, Some(&selected)).is_err());

	let mut state = state;

	state["currentModelId"] = "default".into();

	let profile = models::catalog(&state).unwrap();

	assert!(models::select(&profile, None).is_err());
}

#[tokio::test]
#[ignore = "submits one public Grok Ultra search and opens the saved session in a fresh process"]
async fn live_ultra_search_and_recover() {
	let (mut agent, _rx, directory) = tests::fixture_with_history(serde_json::json!({})).await;

	agent
		.store
		.create_assistant(AgentCoordinator::new_conversation_work("personal").unwrap())
		.await
		.unwrap();
	agent.enqueue_user_message("personal", "request", REOPENING).await.unwrap();
	agent.wake_pending().await.unwrap();

	let owner = agent.store.get_agent_work_item("personal".into()).await.unwrap();
	let turn = owner.active_turn_id.unwrap();
	let message = agent
		.store
		.list_agent_events_for_turn(owner.id.clone(), turn.clone(), 100)
		.await
		.unwrap()
		.into_iter()
		.find(|item| item.event_kind == "user_message")
		.unwrap();
	let approved = agent
		.store
		.queue_grok_search(
			owner.id,
			owner.codex_thread_id.unwrap(),
			turn,
			message.id,
			GrokQuery { kind: GrokKind::XSearch, query: REOPENING.into(), continue_from: None },
		)
		.await
		.unwrap();
	let cli = Cli::open().await.unwrap();
	let mut owned = None;
	let answer = acp::run(
		&cli,
		&request(GrokKind::XSearch, REOPENING),
		&CancellationToken::new(),
		async |binding| {
			owned = Some(binding.session_id.clone());

			agent.store.bind_grok_session(approved, binding).await.unwrap();

			Ok(())
		},
	)
	.await;
	let id = owned.expect("Grok session was not started");
	let config = agent.config.clone();
	let client = agent.client.clone();

	// The provider persisted the result but the first process never delivered it.
	drop(cli);
	drop(agent);

	let root = DecodexRoot::new(directory.path().canonicalize().unwrap().join("root")).unwrap();
	let store = SqliteStore::open(&root.paths()).unwrap();
	let mut restarted = AgentCoordinator::new(store.clone(), client, config).unwrap();

	restarted.recover_grok_searches().await.unwrap();

	let finished = restarted.managed_tools.background.join_next().await;

	grok::remove_test_session(&id).await;

	assert!(finished.unwrap().unwrap().unwrap());

	restarted.recover_grok_searches().await.unwrap();

	assert!(restarted.managed_tools.background.is_empty());

	let events = store.read_agent_work_events("personal".into(), 100).await.unwrap();
	let evidence = events.iter().filter(|e| e.event_kind == "grok_result").collect::<Vec<_>>();

	assert_eq!(evidence.len(), 1);

	let replay: Value = serde_json::from_str(&evidence[0].payload).unwrap();
	let fresh = answer.unwrap();

	assert!(fresh["usage"]["totalTokens"].as_u64().is_some_and(|n| n > 0));
	assert_eq!(fresh["posts"], replay["result"]["posts"]);
	assert!(fresh["posts"].as_array().unwrap().iter().any(|link| {
		link.as_str().unwrap().to_lowercase().starts_with("https://x.com/smithsonian/status/")
	}));
	eprintln!("Verified {:?} from X, {} tokens", fresh["posts"], fresh["usage"]["totalTokens"]);
}

#[tokio::test]
#[ignore = "starts then cancels one public Grok Ultra search"]
async fn live_ultra_cancel() {
	let cli = Cli::open().await.unwrap();
	let mut owned = None;
	let stop = CancellationToken::new();
	let trigger = stop.clone();
	let answer = acp::run(&cli, &request(GrokKind::XSearch, REOPENING), &stop, async |binding| {
		owned = Some(binding.session_id);

		tokio::spawn(async move {
			time::sleep(Duration::from_secs(1)).await;

			trigger.cancel();
		});

		Ok(())
	})
	.await;

	cli.remove_test_session(&owned.unwrap()).await;

	assert_eq!(answer, Err(acp::CANCELLED));
}
#[tokio::test]
#[ignore = "reads the signed local Grok Build catalog without a provider session"]
async fn live_ultra_catalog() {
	let profile = grok::catalog().await.unwrap().unwrap();

	assert!(profile.current.is_some());
	assert!(!profile.models.is_empty());

	for model in &profile.models {
		assert!(model.id.starts_with("grok-"));
		eprintln!(
			"{} · {} effort choices · {} speeds",
			model.name,
			model.effort.choices.len(),
			model.speed.choices.len()
		);
	}

	let quota = grok::account(false).await.unwrap().unwrap();

	eprintln!("Weekly usage in basis points: {}", quota.used_basis_points);
}

async fn live_request(r: &grok::Request) -> (GrokBinding, Result<Value, &'static str>) {
	let cli = Cli::for_session(r.previous.as_ref().map(|(_, prior)| prior)).await.unwrap();
	let mut receipt = None;
	let answer = acp::run(&cli, r, &CancellationToken::new(), async |record| {
		receipt = Some(record);

		Ok(())
	})
	.await;

	(receipt.unwrap_or_else(|| panic!("Grok did not start: {answer:?}")), answer)
}

#[tokio::test]
#[ignore = "sends a public scheduling exercise and a follow-up to Grok Ultra"]
async fn live_ultra_independent_review_and_followup() {
	let profile = grok::catalog().await.unwrap().unwrap();
	let model = profile.models.iter().find(|m| Some(&m.id) != profile.current.as_ref()).unwrap();
	let mut original = request(
		GrokKind::Analysis,
		"Review this fictional museum plan. Code LARCH-851. 24 visitors, only 12 fit per group. A group spends 25 minutes in a gallery. Reset takes 5 minutes between groups. The one gallery opens at 13:20 and closes at 14:10. No overlap. State the earliest finish and whether the plan works. Under 80 words.",
	);

	original.choice = Some(GrokSelection {
		model: model.id.clone(),
		effort: model.effort.choices.first().map(|v| v.0.clone()),
		speed: None,
	});

	let (first, result) = live_request(&original).await;
	let outcome = async {
		let initial = result?;

		eprintln!("{}: {}", first.selection.model, initial["summary"]);

		let follow = grok::Request {
			previous: Some((1, first.clone())),
			..request(GrokKind::Analysis, "Change only the opening to 13:05. Repeat the plan code and recalculate the earliest finish and closing margin. Under 60 words.")
		};
		let (next, result) = live_request(&follow).await;
		let update = result?;
		let replay = grok::recover(&next).await?;

		eprintln!("Follow-up: {}", update["summary"]);

		Ok::<_, &'static str>((initial, next, update, replay))
	}.await;

	grok::remove_test_session(&first.session_id).await;

	let (initial, next, update, replay) = outcome.unwrap();

	assert_eq!(first.session_id, next.session_id);
	assert_eq!(first.selection, next.selection);
	assert_eq!(first.selection.model, model.id);
	assert!(initial["summary"].as_str().unwrap().contains("14:15"));
	assert!(update["summary"].as_str().unwrap().contains("LARCH-851"));
	assert!(update["summary"].as_str().unwrap().contains("14:00"));
	assert_eq!(update["summary"], replay["summary"]);
}

#[tokio::test]
#[ignore = "runs a public museum research task through the signed Grok Build CLI"]
async fn live_ultra_research() {
	let (binding, result) = live_request(&request(GrokKind::Research,
		"Compare the British Museum and the National Gallery in London for a family using a wheelchair. Verify step-free entrances and admission using each venue's own website. Provide a concise practical recommendation. 120 words.")).await;
	let replay = grok::recover(&binding).await;

	grok::remove_test_session(&binding.session_id).await;

	let answer = result.unwrap();

	eprintln!("Public research: {answer}");

	let saved = replay.unwrap();

	assert!(answer["summary"].as_str().is_some_and(|s| !s.is_empty()));
	assert_eq!(answer["summary"], saved["summary"]);
	assert_eq!(answer["sources"], saved["sources"]);
	assert!(answer["sources"].as_array().unwrap().iter().any(|v| {
		v.as_str().is_some_and(|s| {
			s.contains("britishmuseum.org") || s.contains("nationalgallery.org.uk")
		})
	}));
}
