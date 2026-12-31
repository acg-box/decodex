//! Native realtime history crosses the retained bridge and Agent without replay.
use std::{env, fs, sync::atomic::AtomicUsize};

use futures_util::{SinkExt as _, StreamExt as _};
use tokio::{sync::oneshot, time};
use tokio_tungstenite::tungstenite::{Error, Message, error::ProtocolError};

use crate::{
	account_launch::agent_process::native_tests::{
		self, AppServerClient, Arc, Duration, NativeSession, Ordering, ServerEvent, Value, mpsc,
	},
	agent::{AgentConfig, AgentCoordinator, timeline},
	agent_usage_estimate::{Source, SourceKey},
};
use decodex_core::{AccountId, DecodexRoot, ProcessGenerationId};
use decodex_database::SqliteStore;
use decodex_protocol::{AgentTimelineContent, AgentTimelineResult};

fn assert_projection(thread: &str, page: &Value) {
	let page = timeline::project(thread, page).expect("native realtime projection");
	let speech: Vec<_> = page
		.entries
		.iter()
		.filter_map(|entry| match &entry.content {
			AgentTimelineContent::Speech { role, text, .. } =>
				Some((entry.position, role.as_str(), text.as_str())),
			_ => None,
		})
		.collect();

	assert_eq!(
		speech.iter().map(|(_, role, text)| (*role, *text)).collect::<Vec<_>>(),
		vec![("assistant", "Speech before typed input"), ("user", "User speech")]
	);

	let typed = page.entries.iter().find(|entry| matches!(&entry.content, AgentTimelineContent::Item{ kind, text, .. } if kind == "userMessage" && text == "Typed input during speech")).expect("typed input");

	assert!(speech.iter().all(|(position, _, _)| *position < typed.position));
	assert_eq!(page.entries.iter().filter(|entry| matches!(&entry.content, AgentTimelineContent::Promotion{ presentation, .. } if presentation == "inlineMarkdown")).count(), 1);
	assert_eq!(page.entries.iter().filter(|entry| matches!(&entry.content, AgentTimelineContent::VoiceBoundary{ outcome: Some(outcome), .. } if outcome == "ended")).count(), 1);
}

#[tokio::test]
#[ignore = "requires DECODEX_TEST_CODEX_BINARY; isolated native realtime qualification"]
async fn installed_native_realtime_history_survives_agent_and_cold_bridge() {
	let binary = env::var_os("DECODEX_TEST_CODEX_BINARY").expect("explicit native binary");

	assert!(std::path::Path::new(&binary).is_absolute());

	let home = tempfile::tempdir().unwrap();
	let responses = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
	let address = responses.local_addr().unwrap();
	let websocket = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
	let realtime_address = websocket.local_addr().unwrap();
	let requests = Arc::new(AtomicUsize::new(0));
	let backend = tokio::spawn(native_tests::serve_fixture(
		responses,
		requests.clone(),
		None,
		None,
		Some(serde_json::json!({"input_tokens":10,"output_tokens":2,"total_tokens":12})),
		|serial| serde_json::json!({"type":"message","role":"assistant","id":format!("answer-{serial}"),"content":[{"type":"output_text","text":if serial == 0 { "Seed" } else { "::codex-realtime-inline{}\nShared artifact" }}]}),
	));
	let (speech_tx, speech_rx) = oneshot::channel();
	let (done_tx, done_rx) = oneshot::channel();
	let realtime = tokio::spawn(serve_realtime(websocket, speech_rx, done_rx));

	fs::write(home.path().join("config.toml"), format!("model = \"gpt-5.6-sol\"\nmodel_provider = \"fixture\"\ncli_auth_credentials_store = \"file\"\nexperimental_realtime_ws_base_url = \"ws://{realtime_address}\"\nexperimental_realtime_ws_startup_context = \"\"\n[features]\nrealtime_conversation = false\n[realtime]\nversion = \"v2\"\n[model_providers.fixture]\nname = \"Isolated realtime fixture\"\nbase_url = \"http://{address}\"\nexperimental_bearer_token = \"fixture-only-not-a-credential\"\nwire_api = \"responses\"\nrequires_openai_auth = false\nsupports_websockets = false\n")).unwrap();

	let root = DecodexRoot::new(home.path().canonicalize().unwrap().join("state")).unwrap();

	root.paths().ensure_layout().unwrap();

	let store = SqliteStore::open(&root.paths()).unwrap();
	let mut config =
		AgentConfig::new("gpt-5.6-sol".into(), "medium".into(), home.path().display().to_string());

	config.sandbox = "read-only".into();
	config.approval_policy = serde_json::json!("never");

	let mut session = NativeSession::start(&binary, home.path());
	let mut agent =
		AgentCoordinator::new(store.clone(), session.client.clone(), config.clone()).unwrap();
	let mut completed = Vec::new();
	let (thread, before) = time::timeout(Duration::from_secs(30), async {
		agent.start_agent("agent", "Seed native timeline").await.unwrap();

		drain(&mut agent, &mut session.events, "turn/completed", 1, &mut completed).await;

		let thread = store.get_agent_work_item("agent".into()).await.unwrap().codex_thread_id.unwrap();

		session.client.request("thread/realtime/start",serde_json::json!({"threadId":thread,"prompt":"fixture","version":"v2","outputModality":"text","transport":{"type":"websocket"}})).await.unwrap();
		speech_tx.send(()).unwrap();

		drain(&mut agent, &mut session.events, "thread/realtime/transcript/delta", 2, &mut completed).await;

		agent.send_fixture_input("agent", "Typed input during speech").await.unwrap();

		drain(&mut agent, &mut session.events, "turn/completed", 1, &mut completed).await;

		done_tx.send(()).unwrap();

		drain(&mut agent, &mut session.events, "thread/realtime/closed", 1, &mut completed).await;

		let page = session.client.thread_timeline_page(&thread, None, 30).await.unwrap();
		let stored: Vec<_> = page["data"].as_array().unwrap().iter().filter(|row| row["type"] == "realtime").map(|row| row["item"].clone()).collect();

		assert_eq!(completed, stored);

		assert_projection(&thread, &page);
		assert_enriched(&session.client, &store, &thread).await;

		(thread, page)
	}).await.unwrap();

	drop(agent);
	drop(session);
	drop(store);

	let store = SqliteStore::open(&root.paths()).unwrap();
	let session = NativeSession::start(&binary, home.path());
	let mut agent = AgentCoordinator::new(store.clone(), session.client.clone(), config).unwrap();

	time::timeout(Duration::from_secs(30), async {
		agent.recover_persisted().await.unwrap();

		let after = session.client.thread_timeline_page(&thread, None, 30).await.unwrap();

		assert_eq!(before, after);

		assert_projection(&thread, &after);
		assert_enriched(&session.client, &store, &thread).await;
	})
	.await
	.unwrap();

	assert_eq!(requests.load(Ordering::Acquire), 2, "recovery must not infer or replay input");

	realtime.await.unwrap();

	drop(agent);
	drop(session);

	backend.abort();
}

async fn assert_enriched(client: &AppServerClient, store: &SqliteStore, thread: &str) {
	let result = timeline::read(
		Some(store),
		|| {
			let client = client.clone();

			async move {
				Some(Source {
					key: SourceKey {
						generation: ProcessGenerationId::new(
							"10000000-0000-4000-8000-000000000002",
						)
						.expect("fixture generation"),
						account: AccountId::new("10000000-0000-4000-8000-000000000001")
							.expect("fixture account"),
						revision: 1,
						history_revision: client.history_revision(),
						thread: thread.into(),
						work: "agent".into(),
					},
					client,
				})
			}
		},
		None,
	)
	.await;
	let AgentTimelineResult::Available { page, .. } = result else {
		panic!("native timeline enrichment failed: {result:?}");
	};

	assert!(page.entries.iter().any(|entry| matches!(&entry.content,
		AgentTimelineContent::Promotion{ resolved: Some(content), .. } if content.text.contains("Shared artifact"))));
}

async fn drain(
	agent: &mut AgentCoordinator,
	events: &mut mpsc::Receiver<ServerEvent>,
	method: &str,
	mut count: usize,
	completed: &mut Vec<Value>,
) {
	while count > 0 {
		let event = events.recv().await.expect("native realtime event");

		if let ServerEvent::Notification { method: observed, params } = &event {
			assert_ne!(observed, "thread/realtime/error", "{params}");

			if observed == "thread/realtime/item/completed" {
				completed.push(params["item"].clone());
			}
			if observed == method {
				count -= 1;
			}
		}

		agent.handle_event(event).await.expect("Agent realtime event");
	}
}

async fn serve_realtime(
	listener: tokio::net::TcpListener,
	speech: tokio::sync::oneshot::Receiver<()>,
	done: tokio::sync::oneshot::Receiver<()>,
) {
	let (socket, _) = listener.accept().await.expect("realtime fixture connection");
	let mut socket =
		tokio_tungstenite::accept_async(socket).await.expect("realtime fixture handshake");

	socket
		.send(Message::Text(
			serde_json::json!({"type":"session.updated","session":{"id":"voice-fixture"}})
				.to_string()
				.into(),
		))
		.await
		.expect("session update");
	speech.await.expect("speech gate");

	for event in [
		serde_json::json!({"type":"response.output_text.delta","delta":"Speech before typed input"}),
		serde_json::json!({"type":"conversation.item.input_audio_transcription.delta","delta":"User speech"}),
	] {
		socket.send(Message::Text(event.to_string().into())).await.expect("speech delta");
	}

	done.await.expect("speech completion gate");

	for event in [
		serde_json::json!({"type":"response.output_text.done","text":"Speech before typed input"}),
		serde_json::json!({"type":"conversation.item.input_audio_transcription.completed","transcript":"User speech"}),
	] {
		socket.send(Message::Text(event.to_string().into())).await.expect("speech done");
	}

	socket.close(None).await.expect("normal realtime close");

	// Drain the peer close handshake and queued client frames before dropping TCP.
	// Otherwise unread session updates can turn a normal close into a connection reset.
	// Native Codex may drop its transport after receiving our Close without replying.
	// The main fixture still rejects every thread/realtime/error notification.
	time::timeout(Duration::from_secs(5), async {
		while let Some(frame) = socket.next().await {
			match frame {
				Ok(Message::Close(_))
				| Err(Error::ConnectionClosed)
				| Err(Error::Protocol(ProtocolError::ResetWithoutClosingHandshake)) => break,
				Ok(_) => {},
				Err(error) => panic!("realtime peer close: {error}"),
			}
		}
	})
	.await
	.expect("realtime close handshake deadline");
}
