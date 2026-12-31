//! Native permission catalog, observations and restart with one materialization turn.
use std::{env, ffi::OsStr, fs, path::Path, sync::atomic::AtomicUsize};

use tokio::{net::TcpListener, time};

use crate::account_launch::agent_process::native_tests::{
	self, Arc, ClientError, Duration, NativeSession, Ordering, ServerEvent, reviewer,
};
use decodex_codex::app_server_client::{NativeTaskPermissions, ThreadPermissionSelection};
use decodex_core::PermissionMode;

#[tokio::test]
#[ignore = "requires DECODEX_TEST_CODEX_BINARY; isolated permission presets without inference"]
async fn installed_permission_presets_change_only_the_selected_native_conversation() {
	let binary = env::var_os("DECODEX_TEST_CODEX_BINARY").expect("explicit binary");
	let home = tempfile::tempdir().unwrap();
	let root = home.path().canonicalize().unwrap();

	fs::write(root.join("config.toml"), "model=\"fixture-model\"\nmodel_provider=\"fixture\"\n[model_providers.fixture]\nname=\"Permission-only fixture\"\nbase_url=\"http://127.0.0.1:1\"\nwire_api=\"responses\"\nrequires_openai_auth=false\n").unwrap();

	let session = NativeSession::start(&binary, &root);
	let parameters = serde_json::json!({"cwd":root,"permissions":":workspace","approvalPolicy":"on-request","approvalsReviewer":"user"});
	let first = session.client.thread_start(parameters.clone()).await.unwrap();
	let second = session.client.thread_start(parameters).await.unwrap();
	let first = first["thread"]["id"].as_str().unwrap();
	let second = second["thread"]["id"].as_str().unwrap();
	let unchanged = session.client.configured_task_permissions(second).unwrap().0;

	for mode in PermissionMode::ALL {
		let (current, guard) = session.client.configured_task_permissions(first).unwrap();

		if current.mode() == Some(mode) {
			continue;
		}

		session
			.client
			.queue_thread_permission_selection(
				&ThreadPermissionSelection::for_mode(first, mode).unwrap(),
				guard,
			)
			.await
			.unwrap();

		time::timeout(Duration::from_secs(3), async {
			while session
				.client
				.configured_task_permissions(first)
				.is_none_or(|(facts, _)| facts.mode() != Some(mode))
			{
				time::sleep(Duration::from_millis(10)).await;
			}
		})
		.await
		.expect("native preset readback");

		assert_eq!(session.client.configured_task_permissions(second).unwrap().0, unchanged);
	}
}

#[tokio::test]
#[ignore = "requires DECODEX_TEST_CODEX_BINARY; isolated permission selection qualification"]
async fn installed_permission_selection_publishes_and_survives_native_restart() {
	time::timeout(Duration::from_secs(45), qualify(false))
		.await
		.expect("bounded permissions fixture");
}
#[tokio::test]
#[ignore = "requires DECODEX_TEST_CODEX_BINARY; isolated active permission qualification"]
async fn installed_named_permission_selection_during_active_turn_survives_restart() {
	time::timeout(Duration::from_secs(45), qualify(true))
		.await
		.expect("bounded active permissions fixture");
}
async fn qualify(running: bool) {
	let binary = env::var_os("DECODEX_TEST_CODEX_BINARY").expect("explicit binary");

	assert!(std::path::Path::new(&binary).is_absolute());

	let home = tempfile::tempdir().expect("fixture home");
	let root = home.path().canonicalize().expect("canonical home");
	let workspace = root.join("workspace");

	fs::create_dir_all(workspace.join("writable/private")).expect("fixture workspace");

	let listener = TcpListener::bind("127.0.0.1:0").await.expect("listener");
	let address = listener.local_addr().expect("address");
	let calls = Arc::new(AtomicUsize::new(0));
	let mut listener = Some(listener);
	let mut backend = None;

	if !running {
		backend = Some(tokio::spawn(native_tests::serve(
			listener.take().expect("listener"),
			calls.clone(),
		)));
	}

	fs::write(root.join("config.toml"),format!("model=\"gpt-5.6-sol\"\nmodel_provider=\"fixture\"\ndefault_permissions=\":read-only\"\ncli_auth_credentials_store=\"file\"\napprovals_reviewer=\"user\"\n[model_providers.fixture]\nname=\"Isolated permission fixture\"\nbase_url=\"http://{address}\"\nwire_api=\"responses\"\nrequires_openai_auth=false\nsupports_websockets=false\n[permissions.scoped.filesystem]\n\":root\"=\"read\"\n{}=\"write\"\n{}=\"deny\"\n",serde_json::json!(workspace.join("writable")),serde_json::json!(workspace.join("writable/private")))).expect("fixture config");

	let mut session = NativeSession::start(&binary, &root);
	let profiles = session
		.client
		.permission_profiles(workspace.to_str().expect("cwd"))
		.await
		.expect("native profiles");

	assert!(profiles.iter().any(|p| p.id == "scoped" && p.allowed));
	assert!(profiles.iter().any(|p| p.id == ":read-only" && p.allowed));

	let started=session.client.thread_start(serde_json::json!({"cwd":workspace,"permissions":":read-only","approvalPolicy":"on-request","approvalsReviewer":"user"})).await.expect("native thread");
	let thread = started["thread"]["id"].as_str().expect("thread").to_owned();
	let initial =
		NativeTaskPermissions::from_thread_response(&started).expect("initial permission facts");

	assert_eq!(initial.profile_id.as_deref(), Some(":read-only"));
	assert_eq!(
		session.client.observed_task_permissions(&thread).expect("start hydration").0,
		initial
	);

	observe_initial_permission_turn(&mut session, &thread, &initial, &calls, running).await;

	let guard = session.client.thread_settings_guard(&thread).expect("settings guard");

	if running {
		reviewer::select_permission(&session.client, &root, &thread).await;
	} else {
		session
			.client
			.queue_thread_permission_selection(
				&ThreadPermissionSelection::new(&thread, "scoped").expect("selection"),
				guard.clone(),
			)
			.await
			.expect("queue selection");
	}

	let observed = observe_scoped_permissions(&mut session, &thread).await;

	assert_eq!(
		session.client.configured_task_permissions(&thread).expect("wire observation").0,
		observed
	);
	assert!(!guard.is_live(), "wire publication invalidates the previous settings guard");
	assert_eq!(observed.cwd, workspace.to_str().expect("cwd"));
	assert_eq!(observed.approval_policy, initial.approval_policy);
	assert_eq!(observed.approvals_reviewer, initial.approvals_reviewer);
	assert_ne!(observed.sandbox_policy, initial.sandbox_policy);
	assert!(matches!(
		session
			.client
			.queue_thread_permission_selection(
				&ThreadPermissionSelection::new(&thread, ":read-only").expect("selection"),
				guard
			)
			.await,
		Err(ClientError::StaleHistory)
	));

	if running {
		assert!(session.client.observed_task_permissions(&thread).is_none());

		backend = Some(tokio::spawn(native_tests::serve(
			listener.take().expect("held listener"),
			calls.clone(),
		)));

		wait_turn(&mut session, &thread, "turn/completed").await;

		assert_eq!(
			session.client.observed_task_permissions(&thread).expect("idle configured facts").0,
			observed
		);
	}

	drop(session);
	verify_restart(&binary, &root, &thread, observed).await;

	assert_eq!(calls.load(Ordering::Acquire), 1, "settings must not start extra inference");

	backend.expect("started backend").abort();
}

async fn start_turn(session: &mut NativeSession, thread: &str) {
	session
		.client
		.turn_start(
			serde_json::json!({"threadId":thread,"input":[{"type":"text","text":"Return a fixture answer"}]}),
		)
		.await
		.expect("initial fixture turn");
}

async fn wait_turn(session: &mut NativeSession, thread: &str, expected: &str) {
	loop {
		if let ServerEvent::Notification { method, params } =
			session.events.recv().await.expect("fixture event")
			&& method == expected
			&& params["threadId"] == thread
		{
			if expected == "turn/completed" {
				assert_eq!(params["turn"]["status"], "completed");
			}

			break;
		}
	}
}

async fn verify_restart(
	binary: &OsStr,
	root: &Path,
	thread: &str,
	observed: NativeTaskPermissions,
) {
	let reopened = NativeSession::start(binary, root);
	let resumed = reopened
		.client
		.thread_resume(serde_json::json!({"threadId":thread,"excludeTurns":true}))
		.await
		.expect("resume exact thread without defaults");

	assert_eq!(NativeTaskPermissions::from_thread_response(&resumed), Some(observed.clone()));
	assert_eq!(
		reopened.client.observed_task_permissions(thread).expect("resume hydration").0,
		observed
	);

	drop(reopened);
}

async fn observe_initial_permission_turn(
	session: &mut NativeSession,
	thread: &str,
	initial: &NativeTaskPermissions,
	calls: &AtomicUsize,
	running: bool,
) {
	start_turn(session, thread).await;

	if !running {
		wait_turn(session, thread, "turn/completed").await;

		assert_eq!(
			session
				.client
				.observed_task_permissions(thread)
				.expect("idle after exact completion")
				.0,
			*initial
		);
		assert_eq!(calls.load(Ordering::Acquire), 1);
	} else {
		wait_turn(session, thread, "turn/started").await;

		assert!(session.client.observed_task_permissions(thread).is_none());
		assert_eq!(
			session.client.configured_task_permissions(thread).expect("running facts").0,
			*initial
		);
	}
}

async fn observe_scoped_permissions(
	session: &mut NativeSession,
	thread: &str,
) -> NativeTaskPermissions {
	loop {
		let event = session.events.recv().await.expect("native notification");

		if let ServerEvent::Notification { method, params } = event
			&& method == "thread/settings/updated"
			&& params["threadId"] == thread
		{
			let facts = NativeTaskPermissions::from_notification(&params["threadSettings"])
				.expect("native permission publication");

			if facts.profile_id.as_deref() == Some("scoped") {
				break facts;
			}
		}
	}
}
