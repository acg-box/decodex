//! Exercise the public branch commands against an explicitly prepared native app-server.
use std::{
	collections::HashSet,
	ffi::{OsStr, OsString},
	path::Path,
	sync::{Mutex, atomic::AtomicUsize},
};

use serde_json::Value;
use tempfile::TempDir;
use tokio::net::TcpListener;

use crate::account_launch::agent_process::native_tests::{
	self, Arc, Duration, NativeSession, ServerEvent,
	cold_settings::recap_socket::{
		self, AgentActionDto, AgentClient, EntityId, Ordering, SqliteStore, WireText,
	},
	env, fs, time,
};
use decodex_codex::app_server_client::{AppServerClient, ClientError, ThreadForkBoundary};
use decodex_protocol::{
	AgentDispatchStateDto, AgentSnapshotResult, AttachedBranchesResult, HistoryText,
	PromptForkBoundary, PromptForkPhase, PromptForkResult,
};

pub(super) async fn settled_parent(client: &AgentClient) -> String {
	if let Ok(thread) = time::timeout(Duration::from_secs(20), recap_socket::settled(client)).await
	{
		return thread;
	}

	let snapshot = client.query().await;
	let history = client.history(EntityId::new("recap-root").expect("fixture source")).await;

	panic!("Native fork source did not settle: {snapshot:?}; history: {history:?}");
}

pub(super) async fn check(
	client: &AgentClient,
	native: &AppServerClient,
	store: &SqliteStore,
	work: &EntityId,
	thread: &str,
	requests: &AtomicUsize,
	home: &Path,
) {
	let source = native.thread_turns_since(thread, None).await.expect("read source turns");
	let count = requests.load(Ordering::Acquire);
	let mut targets = Vec::new();

	for (index, boundary) in [
		PromptForkBoundary::BeforeInput,
		PromptForkBoundary::AfterTurn,
		PromptForkBoundary::AttachedAfterTurn,
	]
	.into_iter()
	.enumerate()
	{
		let selected = source[0]["id"].as_str().expect("source turn identity");
		let items =
			native.thread_read_turn_items(thread, selected).await.expect("read source input items");
		let input = items
			.as_array()
			.expect("source item array")
			.iter()
			.find(|item| item["type"] == "userMessage")
			.expect("selected user input");
		let target = EntityId::new(format!("fork-{index}")).expect("target work identity");

		prepare_review(
			client,
			work,
			thread,
			selected,
			input["id"].as_str().expect("source input identity"),
			index,
		)
		.await;

		let (review, content) = client
			.prompt_edit(work.clone(), WireText::new(thread).expect("source thread identity"))
			.await
			.expect("read prepared review");
		let token = review.evidence.expect("prepared review evidence").review_token;
		let action = AgentActionDto::ForkPromptEdit {
			model_provider: None,
			work_id: work.clone(),
			thread_id: WireText::new(thread).expect("source thread identity"),
			review_token: token.clone(),
			target_work_id: target.clone(),
			boundary,
		};

		for retry in 0..2 {
			recap_socket::accepted(
				client,
				action.clone(),
				&format!("fork-confirm-{index}-{retry}"),
			)
			.await;
		}

		let PromptForkResult::Available(Some(receipt)) = client
			.prompt_fork(work.clone(), token.clone())
			.await
			.expect("read durable fork receipt")
		else {
			panic!("durable branch receipt")
		};

		assert_eq!(receipt.phase, PromptForkPhase::Forked, "{receipt:?}");

		let fork = receipt.target_thread_id.expect("acknowledged fork thread");

		assert_ne!(fork.as_str(), thread);
		assert!(!targets.contains(&fork));

		targets.push(fork.clone());

		assert_fork_lineage(native, thread, &fork, boundary, &source).await;

		if boundary == PromptForkBoundary::BeforeInput {
			let (status, restored) = client
				.prompt_edit(target.clone(), fork.clone())
				.await
				.expect("read branch input receipt");

			assert_eq!(restored, content);
			assert_eq!(status.phase, decodex_protocol::PromptEditPhase::Applied);

			recap_socket::qualify_prompt_acknowledgement(
				client,
				status,
				&content.expect("canonical reviewed input"),
				home,
			)
			.await;
		}

		recap_socket::accepted(
			client,
			AgentActionDto::RecoverPromptFork { work_id: work.clone(), review_token: token },
			&format!("fork-recover-{index}"),
		)
		.await;

		assert_eq!(
			requests.load(Ordering::Acquire),
			count,
			"branch/recovery/handback must not infer"
		);
	}

	assert_attachment_index(client, store, work, targets.last()).await;
	continue_attached_branch(
		client,
		native,
		thread,
		targets.last().expect("native fork fixture").as_str(),
		&source,
		requests,
	)
	.await;
}

async fn continue_attached_branch(
	client: &AgentClient,
	native: &AppServerClient,
	source_thread: &str,
	branch_thread: &str,
	source: &[Value],
	requests: &AtomicUsize,
) {
	let before = requests.load(Ordering::Acquire);
	let target = EntityId::new("fork-2").expect("attached branch work");

	recap_socket::accepted(
		client,
		AgentActionDto::Send {
			root_id: target.clone(),
			text: HistoryText::new(
				"Explicitly continue the attached branch through its existing input owner.",
			)
			.expect("branch input"),
		},
		"attached-branch-explicit-input",
	)
	.await;

	time::timeout(Duration::from_secs(25), async {
		loop {
			if let AgentSnapshotResult::Available(snapshot) =
				client.query().await.expect("public branch snapshot")
				&& let Some(work) =
					snapshot.work_items.iter().find(|work| work.id == target.as_str())
				&& work.codex_thread_id.as_deref() == Some(branch_thread)
				&& work.dispatch_state == AgentDispatchStateDto::Idle
				&& !snapshot.pending_events.iter().any(|event| {
					event.work_item_id == target.as_str() && event.event_kind == "user_message"
				})
				&& requests.load(Ordering::Acquire) == before + 1
			{
				break;
			}

			time::sleep(Duration::from_millis(20)).await;
		}
	})
	.await
	.expect("explicit branch input must settle in its existing owner");

	assert_eq!(
		native
			.thread_turns_since(branch_thread, None)
			.await
			.expect("continued branch history")
			.len(),
		1
	);
	assert_eq!(
		native.thread_turns_since(source_thread, None).await.expect("unchanged source history"),
		source
	);
}

async fn assert_attachment_index(
	client: &AgentClient,
	store: &SqliteStore,
	work: &EntityId,
	target: Option<&WireText>,
) {
	assert_eq!(
		store.list_agent_work_items().await.expect("read reserved work items").len(),
		4,
		"retries must not reserve extra work"
	);

	let AttachedBranchesResult::Available { branches, truncated } =
		client.attached_branches(work.clone()).await.expect("read attachment index")
	else {
		panic!("attachment index unavailable")
	};

	assert!(!truncated);
	assert_eq!(branches.len(), 1);
	assert_eq!(branches[0].boundary, PromptForkBoundary::AttachedAfterTurn);
	assert_eq!(branches[0].target_thread_id.as_ref(), target);
	assert_eq!(branches[0].phase, PromptForkPhase::Forked);
}

#[tokio::test]
#[ignore = "requires DECODEX_TEST_CODEX_BINARY; isolated native provider fork"]
async fn installed_fork_preserves_source_provider_after_default_changes() {
	let binary = env::var_os("DECODEX_TEST_CODEX_BINARY").expect("explicit native binary");

	for history_mode in ["legacy", "paginated"] {
		qualify_native_fork(&binary, history_mode).await;
	}
}

#[tokio::test]
#[ignore = "requires DECODEX_TEST_CODEX_BINARY with saved-provider continuation"]
async fn installed_saved_provider_continuation_and_fork_survive_default_changes() {
	let binary = env::var_os("DECODEX_TEST_CODEX_BINARY").expect("explicit native binary");
	let home = tempfile::tempdir().expect("provider recovery fixture");
	let mut backends = Vec::new();
	let mut counts = Vec::new();
	let mut inputs = Vec::new();
	let mut addresses = Vec::new();

	for _ in 0..2 {
		let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();

		addresses.push(listener.local_addr().unwrap());

		let count = Arc::new(AtomicUsize::new(0));
		let bodies = Arc::new(Mutex::new(Vec::new()));

		backends.push(tokio::spawn(native_tests::serve_fixture(listener, count.clone(), None, Some(bodies.clone()), None, |_| serde_json::json!({"type":"message","role":"assistant","id":"answer","content":[{"type":"output_text","text":"Done"}]}))));
		counts.push(count);
		inputs.push(bodies);
	}

	let config = format!(
		"model=\"gpt-5.6-sol\"\nmodel_provider=\"original\"\n[model_providers.original]\nname=\"Original\"\nbase_url=\"http://{}\"\nwire_api=\"responses\"\nrequires_openai_auth=false\nsupports_websockets=false\n[model_providers.current]\nname=\"Current\"\nbase_url=\"http://{}\"\nwire_api=\"responses\"\nrequires_openai_auth=false\nsupports_websockets=false\n",
		addresses[0], addresses[1]
	);

	fs::write(home.path().join("config.toml"), &config).unwrap();

	let mut session = NativeSession::start(&binary, home.path());
	let started = session.client.thread_start(serde_json::json!({"cwd":home.path(),"historyMode":"paginated","approvalPolicy":"never","sandbox":"read-only"})).await.unwrap();
	let source = started["thread"]["id"].as_str().unwrap().to_owned();
	let turn = session.client.request("turn/start",serde_json::json!({"threadId":source,"input":[{"type":"text","text":"Remember the original context: orchid."}]})).await.unwrap()["turn"]["id"].as_str().unwrap().to_owned();

	wait_provider_turn(&mut session, &source).await;
	drop(session);

	fs::write(
		home.path().join("config.toml"),
		config.replacen("model_provider=\"original\"", "model_provider=\"current\"", 1),
	)
	.unwrap();

	let session = NativeSession::start(&binary, home.path());
	let history =
		verify_restarted_provider(&binary, &home, counts, inputs, &source, turn, session).await;
	let restored = NativeSession::start(&binary, home.path());
	let final_resume = restored
		.client
		.thread_resume(serde_json::json!({"threadId":source,"excludeTurns":true}))
		.await
		.unwrap();

	assert_eq!(final_resume["modelProvider"], "original");
	assert_eq!(restored.client.thread_turns_since(&source, None).await.unwrap(), history);

	drop(restored);

	for backend in backends {
		backend.abort();
	}
}

async fn verify_restarted_provider(
	binary: &OsString,
	home: &TempDir,
	counts: Vec<Arc<AtomicUsize>>,
	inputs: Vec<Arc<Mutex<Vec<Value>>>>,
	source: &String,
	turn: String,
	mut session: NativeSession,
) -> Vec<Value> {
	let resumed = session
		.client
		.thread_resume(serde_json::json!({"threadId":*source,"excludeTurns":true}))
		.await
		.expect("resume on the saved provider after changing the default");

	assert_eq!(resumed["modelProvider"], "original");
	assert!(session.client.provider_refusal(source).is_none());
	assert_eq!(counts[0].load(Ordering::Acquire), 1, "resume must not infer");
	assert_eq!(counts[1].load(Ordering::Acquire), 0);

	verify_saved_provider(&mut session, &counts, source, &turn).await;

	let input =
		inputs[0].lock().expect("lock provider inputs").last().expect("captured provider request")
			["input"]
			.to_string();

	assert!(input.contains("orchid"));
	assert!(input.contains("Continue the original conversation"));

	let history =
		session.client.thread_turns_since(source, None).await.expect("read the source turn");
	let fork = session
		.client
		.fork_thread_with_provider(
			source,
			ThreadForkBoundary::AfterTurn(&turn),
			session.client.thread_settings_guard(source).expect("read fork settings"),
			None,
		)
		.await
		.expect("fork the provider thread");
	let target = fork["thread"]["id"].as_str().expect("fork thread ID").to_owned();

	assert_eq!(fork["modelProvider"], "original");
	assert_eq!(fork["thread"]["forkedFromId"], *source);
	assert_eq!(counts[0].load(Ordering::Acquire), 2);
	assert_eq!(counts[1].load(Ordering::Acquire), 0, "creating a branch must not infer");
	assert_eq!(
		session
			.client
			.thread_turns_since(source, None)
			.await
			.expect("read the source after the fork"),
		history
	);
	assert!(
		session
			.client
			.provider_recovery(source)
			.await
			.expect("refresh the provider mismatch")
			.is_none()
	);

	drop(session);

	let mut restarted = NativeSession::start(binary, home.path());
	let resumed = restarted
		.client
		.thread_resume(serde_json::json!({"threadId":target,"excludeTurns":true}))
		.await
		.expect("resume the source thread");

	assert_eq!(resumed["modelProvider"], "original");

	restarted.client.request("turn/start",serde_json::json!({"threadId":target,"input":[{"type":"text","text":"Continue the branch on its saved provider."}]})).await.expect("start the resumed turn");

	wait_provider_turn(&mut restarted, &target).await;

	assert_eq!(counts[0].load(Ordering::Acquire), 3);
	assert_eq!(counts[1].load(Ordering::Acquire), 0);

	let input = inputs[0]
		.lock()
		.expect("lock resumed inputs")
		.last()
		.expect("captured resumed request")["input"]
		.to_string();

	assert!(input.contains("orchid"));
	assert!(input.contains("Continue the branch on its saved provider."));
	assert!(
		!input.contains("Continue the original conversation"),
		"fork must retain only the selected prefix"
	);
	assert_eq!(
		restarted
			.client
			.thread_turns_since(source, None)
			.await
			.expect("read turns after the restart"),
		history
	);

	let fresh = restarted.client.thread_start(serde_json::json!({"cwd":home.path(),"historyMode":"paginated","approvalPolicy":"never","sandbox":"read-only"})).await.expect("start a new thread");

	assert_eq!(fresh["modelProvider"], "current", "new conversations use the new default");
	assert_eq!(counts[0].load(Ordering::Acquire), 3);
	assert_eq!(counts[1].load(Ordering::Acquire), 0, "creating a new conversation must not infer");

	drop(restarted);

	history
}

async fn verify_saved_provider(
	session: &mut NativeSession,
	counts: &[Arc<AtomicUsize>],
	source: &str,
	turn: &str,
) {
	// A changed default is not native authority for an explicit recovery fork.
	let recovery = session
		.client
		.fork_thread_with_provider(
			source,
			ThreadForkBoundary::AfterTurn(turn),
			session.client.thread_settings_guard(source).expect("read source settings"),
			Some("current"),
		)
		.await;

	assert!(matches!(recovery, Err(decodex_codex::app_server_client::ClientError::StaleHistory)));
	assert_eq!(counts[0].load(Ordering::Acquire), 1);
	assert_eq!(counts[1].load(Ordering::Acquire), 0);

	session.client.turn_start(serde_json::json!({"threadId":source,"input":[{"type":"text","text":"Continue the original conversation on its saved provider."}]})).await.expect("start the source turn");

	wait_provider_turn(session, source).await;

	assert_eq!(counts[0].load(Ordering::Acquire), 2);
	assert_eq!(
		counts[1].load(Ordering::Acquire),
		0,
		"saved continuation must not switch providers"
	);
}

async fn wait_provider_turn(session: &mut NativeSession, thread: &str) {
	time::timeout(Duration::from_secs(30), async {
		while let Some(event) = session.events.recv().await {
			if matches!(event, ServerEvent::Notification {ref method,ref params} if method=="turn/completed" && params["threadId"]==thread) {
				break;
			}
		}
	})
	.await
	.expect("provider turn must complete before the fixture deadline");
}

async fn qualify_native_fork(binary: &OsStr, history_mode: &str) {
	let home = tempfile::tempdir().expect("native fork fixture");
	let extra = tempfile::tempdir().expect("additional workspace");
	let roots = serde_json::json!([
		home.path().canonicalize().expect("resolve test home"),
		extra.path().canonicalize().expect("resolve extra working directory")
	]);
	let listener = TcpListener::bind("127.0.0.1:0").await.expect("native fork fixture");
	let address = listener.local_addr().expect("native fork fixture");
	let requests = Arc::new(AtomicUsize::new(0));
	let bodies = Arc::new(Mutex::new(Vec::new()));
	let backend = tokio::spawn(native_tests::serve_fixture(
		listener,
		requests.clone(),
		None,
		Some(Arc::clone(&bodies)),
		None,
		|_| serde_json::json!({"type":"message","role":"assistant","id":"answer","content":[{"type":"output_text","text":"Done"}]}),
	));
	let config = format!(
		"model=\"gpt-5.6-sol\"\nmodel_provider=\"fixture\"\ncli_auth_credentials_store=\"file\"\n[features]\ngoals=true\n[model_providers.fixture]\nname=\"Fixture\"\nbase_url=\"http://{address}\"\nwire_api=\"responses\"\nrequires_openai_auth=false\nsupports_websockets=false\n[model_providers.other]\nname=\"Other\"\nbase_url=\"http://127.0.0.1:9\"\nwire_api=\"responses\"\nrequires_openai_auth=false\n"
	);

	fs::write(home.path().join("config.toml"), &config).expect("native fork fixture");

	let mut session = NativeSession::start(binary, home.path());
	let mut attached = None;

	time::timeout(Duration::from_secs(30), async {
		let client = &session.client;
		// Keep the native cwd and workspace roots in the same spelling. On macOS
		// /var and /private/var refer to the same folder but yield different sandbox projections.
		let started = client.thread_start(serde_json::json!({
			"cwd":roots[0],"historyMode":history_mode,"approvalPolicy":"on-request",
			"permissions":":workspace","runtimeWorkspaceRoots":roots
		})).await.expect("native fork fixture");

		assert_eq!(started["runtimeWorkspaceRoots"], roots);

		let thread = started["thread"]["id"].as_str().expect("native fork fixture");
		let turn = client.request("turn/start", serde_json::json!({"threadId":thread,"input":[{"type":"text","text":"Reply Done"}]})).await.expect("native fork fixture");

		while let Some(event) = session.events.recv().await {
			if matches!(event, ServerEvent::Notification {ref method, ref params} if method == "turn/completed" && params["threadId"] == thread) { break; }
		}

		client.request("thread/goal/set", serde_json::json!({"threadId":thread,"objective":"Keep the source goal","status":"paused","tokenBudget":12_345})).await.expect("native fork fixture");

		let source_goal = client.thread_goal(thread).await.expect("native fork fixture");

		fs::write(home.path().join("config.toml"), config.replacen("model_provider=\"fixture\"", "model_provider=\"other\"", 1)).expect("native fork fixture");

		let count = requests.load(Ordering::Acquire);

		for mode in 0..3 {
			let turn = turn["turn"]["id"].as_str().expect("native fork fixture");
			let boundary = match mode { 0 => ThreadForkBoundary::BeforeInput(turn), 1 => ThreadForkBoundary::AfterTurn(turn), _ => ThreadForkBoundary::AttachedAfterTurn(turn) };
			let result = client.fork_thread_at_boundary(thread, boundary, client.thread_settings_guard(thread).expect("native fork fixture")).await;

			if history_mode == "legacy" && mode == 2 {
				assert!(matches!(result, Err(decodex_codex::app_server_client::ClientError::Remote(error)) if error.code == -32_600), "native attachment requires a paginated source");

				continue;
			}

			let fork = result.expect("native fork fixture");

			assert_eq!(fork["modelProvider"], "fixture");
			assert_eq!(fork["runtimeWorkspaceRoots"], roots);
			assert_eq!(fork["activePermissionProfile"], started["activePermissionProfile"]);
			assert_eq!(fork["approvalPolicy"], started["approvalPolicy"]);
			assert_eq!(fork["approvalsReviewer"], started["approvalsReviewer"]);
			assert_eq!(fork["sandbox"], started["sandbox"], "source {history_mode}, boundary {mode}");

			let read = client.thread_read(serde_json::json!({"threadId":fork["thread"]["id"],"includeTurns":false})).await.expect("native fork fixture");

			assert_eq!(read["thread"]["modelProvider"], "fixture");

			if mode == 2 {
				assert!(client.thread_goal(fork["thread"]["id"].as_str().expect("native fork fixture")).await.expect("native fork fixture").is_none(), "attached branches start without a copied goal");
				assert_eq!(client.thread_goal(thread).await.expect("native fork fixture"), source_goal);
			}
			if mode == 2 || (history_mode == "legacy" && mode == 1) {
				attached = Some((thread.to_owned(), fork["thread"]["id"].as_str().expect("native fork fixture").to_owned(), mode == 2));
			}
		}

		assert_eq!(requests.load(Ordering::Acquire), count, "fork must not infer");
	}).await.expect("native fork fixture");

	drop(session);

	let fork_identity = attached.expect("native fork fixture");

	// Fork identity survives changing defaults. Cold resume follows native provider admission.
	fs::write(home.path().join("config.toml"), &config).expect("restore original provider");

	let mut restarted = NativeSession::start(binary, home.path());

	verify_restarted_fork(&mut restarted, fork_identity, roots, &requests, &bodies).await;
	drop(restarted);

	backend.abort();
}

async fn verify_restarted_fork(
	restarted: &mut NativeSession,
	(parent, fork, is_attached): (String, String, bool),
	roots: Value,
	requests: &AtomicUsize,
	bodies: &Mutex<Vec<Value>>,
) {
	time::timeout(Duration::from_secs(30), async {
		let client = &restarted.client;
		let count = requests.load(Ordering::Acquire);
		let resumed = client.thread_resume(serde_json::json!({"threadId":fork,"excludeTurns":true})).await.unwrap_or_else(|error| match error {
			ClientError::Remote(error) => panic!("isolated native fork resume: {}", error.message),
			error => panic!("isolated native fork resume: {error:?}"),
		});

		assert_eq!(resumed["modelProvider"], "fixture");
		assert_eq!(resumed["runtimeWorkspaceRoots"], roots);
		assert_eq!(client.thread_archive_state(&fork).await.expect("native fork fixture"), decodex_codex::app_server_client::ThreadArchiveState::Active);

		if is_attached {
			assert!(client.request("thread/delete",serde_json::json!({"threadId":parent})).await.is_err(), "native parent deletion must retain attached children");
		}

		client.request("thread/archive",serde_json::json!({"threadId":fork})).await.expect("native fork fixture");

		let observed = client.observe_thread_archives(&HashSet::from([fork.clone()])).await;

		assert_eq!(observed.get(&fork),Some(&decodex_codex::app_server_client::ThreadArchiveState::Archived));

		client.thread_unarchive(&fork).await.expect("native fork fixture");

		if is_attached {
			assert_eq!(client.attached_thread_archive_state(&fork,&parent).await.expect("native fork fixture"),decodex_codex::app_server_client::ThreadArchiveState::Active);
		}

		let resumed = client.thread_resume(serde_json::json!({"threadId":fork,"excludeTurns":true})).await.expect("native fork fixture");

		assert_eq!(resumed["modelProvider"], "fixture");
		assert_eq!(requests.load(Ordering::Acquire),count,"fork discovery, restart and archive controls must not infer");

		client.request("turn/start",serde_json::json!({"threadId":fork,"input":[{"type":"text","text":"Explicitly continue this attached branch"}]})).await.expect("native fork fixture");

		while let Some(event)=restarted.events.recv().await {
			if matches!(event, ServerEvent::Notification {ref method, ref params} if method=="turn/completed" && params["threadId"]==fork) {break;}
		}

		assert_eq!(requests.load(Ordering::Acquire),count+1);

		let input = bodies.lock().expect("native fork request bodies").last().expect("continued fork request")["input"].to_string();

		assert!(input.contains("Reply Done"), "the model must retain the source context");
		assert!(input.contains("Explicitly continue this attached branch"));
		assert_eq!(client.thread_turns_since(&parent,None).await.expect("native fork fixture").len(),1,"branch input must preserve the original history");
	}).await.expect("native fork fixture");
}

async fn assert_fork_lineage(
	native: &AppServerClient,
	thread: &str,
	fork: &WireText,
	boundary: PromptForkBoundary,
	source: &[Value],
) {
	let turns = native.thread_turns_since(fork.as_str(), None).await.expect("read fork prefix");

	assert_eq!(
		turns.len(),
		usize::from(boundary == decodex_protocol::PromptForkBoundary::AfterTurn)
	);
	assert_eq!(
		native.thread_turns_since(thread, None).await.expect("reread unchanged source"),
		source
	);

	let metadata = native
		.thread_read(serde_json::json!({"threadId":fork.as_str()}))
		.await
		.expect("read fork lineage");

	assert_eq!(metadata["thread"]["forkedFromId"], thread);
}

async fn prepare_review(
	client: &AgentClient,
	work: &EntityId,
	thread: &str,
	selected: &str,
	input_id: &str,
	index: usize,
) {
	recap_socket::accepted(
		client,
		AgentActionDto::PreparePromptEdit {
			work_id: work.clone(),
			thread_id: WireText::new(thread).expect("source thread identity"),
			turn_id: WireText::new(selected).expect("selected turn identity"),
			item_id: WireText::new(input_id).expect("bounded source input identity"),
		},
		&format!("fork-review-{index}"),
	)
	.await;
}
