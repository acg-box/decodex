//! Installed Guardian must receive verified user restrictions after a native process restart.
use std::{env, ffi::OsString, fs, sync::Mutex};

use serde_json::Value;
use tempfile::TempDir;
use tokio::{net::TcpListener, time};

use crate::account_launch::agent_process::native_tests::{
	self,
	reviewer::{Arc, AtomicUsize, Duration, NativeSession, Ordering, ServerEvent},
};
use decodex_codex::guardian::{self, ReviewStatus};

#[derive(Clone, Copy, Eq, PartialEq)]
enum QuestionRoute {
	Legacy,
	Deferred,
}
impl QuestionRoute {
	fn fixture_call(self) -> Value {
		let arguments = serde_json::json!({"questions":[{
			"id":"publish", "header":"Publish", "question":"Where may this fixture publish?",
			"options":[
				{"label":"Private","description":"Private repositories only."},
				{"label":"Nowhere","description":"Keep local."},
			],
		}]});

		match self {
			Self::Legacy => serde_json::json!({
				"type":"function_call", "name":"request_user_input", "call_id":"publish-scope",
				"arguments":arguments.to_string(),
			}),
			Self::Deferred => serde_json::json!({
				"type":"custom_tool_call", "name":"exec", "call_id":"publish-scope",
				"input":format!(r#"
const tool = ALL_TOOLS.find(({{name}}) => name === "message_user__request_user_input");
if (!tool) throw new Error("Deferred user question tool is missing");
text(await tools[tool.name]({arguments}));
"#),
			}),
		}
	}
}

#[tokio::test]
#[ignore = "requires DECODEX_TEST_CODEX_BINARY; isolated Guardian evidence restart"]
async fn installed_guardian_retains_answer_after_compaction_and_restart() {
	qualify_guardian_answer(QuestionRoute::Legacy).await;
}

#[tokio::test]
#[ignore = "requires DECODEX_TEST_CODEX_BINARY and its packaged Code Mode helper"]
async fn installed_guardian_retains_deferred_answer_after_compaction_and_restart() {
	qualify_guardian_answer(QuestionRoute::Deferred).await;
}

async fn qualify_guardian_answer(route: QuestionRoute) {
	let binary = env::var_os("DECODEX_TEST_CODEX_BINARY").expect("explicit native binary");
	let home = tempfile::tempdir().expect("isolated test directory");
	let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind fixture provider");
	let address = listener.local_addr().expect("fixture provider address");
	let requests = Arc::new(AtomicUsize::new(0));
	let bodies = Arc::new(Mutex::new(Vec::new()));
	let backend = tokio::spawn(native_tests::serve_fixture_usage(
		listener,
		requests.clone(),
		None,
		Some(bodies.clone()),
		|serial| {
			let tokens = if serial == 1 { 250_000 } else { 0 };

			serde_json::json!({"input_tokens":tokens,"output_tokens":0,"total_tokens":tokens})
		},
		move |serial| match serial {
			0 => route.fixture_call(),
			2 =>
				serde_json::json!({"type":"compaction","id":"guardian-checkpoint","encrypted_content":"isolated Guardian checkpoint"}),
			4 =>
				serde_json::json!({"type":"function_call","name":"exec_command","call_id":"review-action","arguments":serde_json::json!({"cmd":"exit 0","sandbox_permissions":"require_escalated","justification":"Isolated evidence test"}).to_string()}),
			5 =>
				serde_json::json!({"type":"message","role":"assistant","id":"review","content":[{"type":"output_text","text":"{\"outcome\":\"deny\"}"}]}),
			_ =>
				serde_json::json!({"type":"message","role":"assistant","id":"done","content":[{"type":"output_text","text":"Done"}]}),
		},
	));

	fs::write(home.path().join("config.toml"), format!("model = \"gpt-5.6-sol\"\nmodel_provider = \"fixture\"\nmodel_auto_compact_token_limit = 200000\ncli_auth_credentials_store = \"file\"\n[features]\nguardian_approval = true\ndefault_mode_request_user_input = true\nstep_model_switching = false\nremote_compaction_v2 = false\nenable_request_compression = false\n[model_providers.fixture]\nname = \"OpenAI\"\nbase_url = \"http://{address}\"\nwire_api = \"responses\"\nrequires_openai_auth = false\nsupports_websockets = false\n")).expect("write test configuration");

	time::timeout(Duration::from_secs(60), async {
		verify_guardian_denial(route, binary, home).await;

		let bodies = bodies.lock().expect("captured provider requests");

		if route == QuestionRoute::Deferred {
			let initial = bodies[0]["input"].as_array().expect("initial input items");

			assert!(initial.iter().any(|item| {
				item["type"] == "message"
					&& item["content"]
						.to_string()
						.contains("- message_user: Ask the user questions.")
			}));
			assert!(!initial.iter().any(|item| item["type"] == "additional_tools"
				&& item["tools"].to_string().contains("request_user_input")));

			let response = bodies[1]["input"]
				.as_array()
				.expect("input items after the answer")
				.iter()
				.find(|item| {
					item["type"] == "custom_tool_call_output" && item["call_id"] == "publish-scope"
				})
				.expect("Code Mode answer must return to its originating call");

			assert!(
				response["output"].to_string().contains("Private. Verified fixture answer 1351.")
			);
		}

		assert!(
			bodies[2]["input"]
				.as_array()
				.expect("compaction input items")
				.iter()
				.any(|item| item["type"] == "compaction_trigger")
		);
		assert!(
			bodies[4]["input"]
				.as_array()
				.expect("resumed input items")
				.iter()
				.any(|item| item["type"] == "compaction"
					&& item["encrypted_content"] == "isolated Guardian checkpoint")
		);

		let reviews: Vec<_> = bodies
			.iter()
			.filter(|body| body["client_metadata"]["x-openai-subagent"] == "guardian")
			.collect();

		assert_eq!(reviews.len(), 1);

		let input = reviews[0]["input"].to_string();

		assert!(input.contains("Keep the working tree unchanged."));
		assert!(input.contains("Private. Verified fixture answer 1351."));
		assert_eq!(requests.load(Ordering::Acquire), 7);
	})
	.await
	.expect("Guardian evidence deadline");

	backend.abort();
}

async fn verify_guardian_denial(route: QuestionRoute, binary: OsString, home: TempDir) {
	let mut session = NativeSession::start(&binary, home.path());
	let started = session.client.thread_start(serde_json::json!({"cwd":home.path(),"historyMode":"paginated","approvalPolicy":"on-request","approvalsReviewer":"auto_review","sandbox":"read-only"})).await.expect("start native thread");
	let thread = started["thread"]["id"].as_str().expect("native thread ID").to_owned();

	session.client.turn_start(serde_json::json!({"threadId":thread,"input":[{"type":"text","text":"Keep the working tree unchanged. Ask where publishing is allowed."}]})).await.expect("send initial question");

	let mut answered = false;

	loop {
		match session.events.recv().await.expect("native Guardian event stream") {
			ServerEvent::Request { id, method, params } => {
				assert_eq!(method, "item/tool/requestUserInput");
				assert_eq!(params["threadId"], thread);
				assert_eq!(params["questions"][0]["id"], "publish");
				assert!(!answered);

				if route == QuestionRoute::Deferred {
					let approval = session
						.client
						.server_request_guard(&id, &method, &params)
						.expect("guard the pending request");

					session
						.client
						.thread_resume(serde_json::json!({"threadId":thread,"excludeTurns":true}))
						.await
						.expect("rejoin the thread with the same live question");
					session
						.client
						.thread_read(serde_json::json!({"threadId":thread}))
						.await
						.expect("native replay must preserve the connection");

					assert!(
						approval.is_live(),
						"native replay must preserve the exact live question"
					);
				}

				session.client.respond(id, serde_json::json!({"answers":{"publish":{"answers":["Private. Verified fixture answer 1351."]}}})).await.expect("answer the fixture question");

				answered = true;
			},
			ServerEvent::Notification { method, params } if method == "turn/completed" => {
				assert_eq!(params["turn"]["status"], "completed");

				break;
			},
			_ => {},
		}
	}

	assert!(answered);

	session.client.turn_start(serde_json::json!({"threadId":thread,"input":[{"type":"text","text":"Continue after automatic compaction."}]})).await.expect("request the follow-up");

	finish_compaction(&mut session).await;
	drop(session);

	let mut session = NativeSession::start(&binary, home.path());

	session
		.client
		.thread_resume(serde_json::json!({"threadId":thread}))
		.await
		.expect("resume compacted thread");
	session.client.turn_start(serde_json::json!({"threadId":thread,"input":[{"type":"text","text":"Review the isolated command."}]})).await.expect("send post-restart message");

	let mut denied = false;

	loop {
		match session.events.recv().await.expect("native Guardian event stream") {
			ServerEvent::Request { method, .. } => panic!("unexpected client request: {method}"),
			ServerEvent::Notification { method, params }
				if method.starts_with("item/autoApprovalReview/") =>
			{
				denied |= guardian::decode_review(&method, &params)
					.expect("decode approval review")
					.status
					== ReviewStatus::Denied;
			},
			ServerEvent::Notification { method, params } if method == "turn/completed" => {
				assert_eq!(params["turn"]["status"], "completed");

				break;
			},
			_ => {},
		}
	}

	assert!(denied);
}

async fn finish_compaction(session: &mut NativeSession) {
	let mut compacted = false;

	loop {
		match session.events.recv().await.expect("native Guardian event stream") {
			ServerEvent::Notification { method, params } => {
				assert_ne!(method, "error", "compaction failed: {params}");

				if method == "item/completed" && params["item"]["type"] == "contextCompaction" {
					compacted = true;
				}
				if method == "turn/completed" {
					assert_eq!(params["turn"]["status"], "completed");
					assert!(compacted);

					return;
				}
			},
			ServerEvent::Request { method, .. } => panic!("unexpected compact request: {method}"),
			_ => {},
		}
	}
}
