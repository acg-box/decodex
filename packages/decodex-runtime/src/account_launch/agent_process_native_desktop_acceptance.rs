//! Opt-in interactive signed desktop acceptance against the isolated real service.
use std::{
	env,
	ffi::OsStr,
	fs::{self, OpenOptions},
	path::Path,
	sync::atomic::AtomicUsize,
};

use tokio::{
	process::{Child, Command},
	time,
};

use crate::{
	account_launch::agent_process::native_tests::cold_settings::recap_socket::{
		self, AccountId, AgentActionDto, AgentClient, AgentStartDto, ConversationModel,
		ConversationReasoningEffort, ConversationWorkingDirectory, Duration, EntityId, HistoryText,
		Ordering, PermissionMode,
		desktop_controls::{self, MODEL},
	},
	conversation::ConversationRuntime,
};
use decodex_codex::app_server_client::NativeProviderRefusal;
use decodex_protocol::AgentModelSettingsResult;

pub(super) fn launch_desktop(binary: &OsStr, home: &Path) -> Child {
	let log = OpenOptions::new()
		.create(true)
		.append(true)
		.open(home.join("desktop.log"))
		.expect("open desktop log");
	let error = log.try_clone().expect("clone desktop log");

	Command::new(binary)
		.current_dir(home)
		.stdout(log)
		.stderr(error)
		.kill_on_drop(true)
		.spawn()
		.expect("launch explicit desktop executable")
}

pub(super) async fn check(
	client: &AgentClient,
	runtime: &ConversationRuntime,
	home: &Path,
	account: &AccountId,
	requests: &AtomicUsize,
) {
	let binary = env::var_os("DECODEX_TEST_DESKTOP_APP").expect("explicit desktop executable");

	assert!(std::path::Path::new(&binary).is_absolute());

	let provider_recovery = env::var_os("DECODEX_TEST_PROVIDER_RECOVERY").is_some();
	let thread = seed_history(client, account).await;
	let mut external_writer = if env::var_os("DECODEX_TEST_DESKTOP_LOCK").is_some() {
		Some(prepare_external_writer(runtime, home, &thread).await)
	} else {
		None
	};

	if provider_recovery {
		prepare_provider_recovery(client, runtime, home, &thread).await;
	}

	let background_recap = env::var_os("DECODEX_TEST_DESKTOP_BACKGROUND_RECAP").is_some();

	if background_recap {
		for index in 1..=2 {
			recap_socket::accepted(
				client,
				AgentActionDto::Send {
					root_id: EntityId::new("recap-root").expect("fixture root"),
					text: HistoryText::new(format!("Complete background recap step {index}."))
						.expect("fixture input"),
				},
				&format!("desktop-background-{index}"),
			)
			.await;

			assert_eq!(recap_socket::settled(client).await, thread);
		}

		assert_eq!(requests.load(Ordering::Acquire), 3);
	}

	let launch = || launch_desktop(&binary, home);
	let mut child = launch();
	let mut launches = 1;
	let mut exits = 0;
	let mut exited = false;
	let write = |pid, launches, exits| {
		fs::write(home.join("desktop-ready.json"), serde_json::to_vec_pretty(&serde_json::json!({"pid":pid,"launches":launches,"exits":exits,"thread":thread,"root":home.join(".decodex"),"model_requests":requests.load(Ordering::Acquire)})).expect("serialize desktop process evidence")).expect("write desktop process evidence");
	};

	write(child.id(), launches, exits);

	let mut observed_requests = requests.load(Ordering::Acquire);

	loop {
		if home.join("desktop-unlock").exists() {
			drop(external_writer.take());

			fs::remove_file(home.join("desktop-unlock")).expect("consume isolated writer release");
			fs::write(home.join("desktop-unlocked"), b"released\n")
				.expect("record isolated writer release");
		}

		let current_requests = requests.load(Ordering::Acquire);

		if current_requests != observed_requests {
			observed_requests = current_requests;

			write(child.id(), launches, exits);
		}
		if !exited && let Some(status) = child.try_wait().expect("read desktop exit status") {
			assert!(status.success(), "signed desktop failed; inspect desktop.log");

			if provider_recovery {
				break;
			}

			exited = true;
			exits += 1;

			write(None, launches, exits);
		}
		if home.join("desktop-relaunch").exists() {
			assert!(exited, "quit the exact desktop before relaunch");

			fs::remove_file(home.join("desktop-relaunch"))
				.expect("consume desktop relaunch marker");

			child = launch();
			launches += 1;
			exited = false;

			write(child.id(), launches, exits);
		}
		if home.join("desktop-finish").exists() {
			assert!(exited, "quit the desktop before completing acceptance");
			assert_eq!(launches, exits);

			if background_recap {
				assert_eq!(requests.load(Ordering::Acquire), 4, "three turns and one recap");

				let recap = client
					.recap(EntityId::new("recap-root").expect("fixture root"))
					.await
					.expect("read final recap");

				assert_eq!(recap.phase, decodex_protocol::TaskRecapPhase::Ready);
			}

			break;
		}

		time::sleep(Duration::from_millis(100)).await;
	}
}

pub(super) async fn seed_history(client: &AgentClient, account: &AccountId) -> String {
	// Native directory admission follows the OS account, not the temporary HOME.
	// Keep account data isolated and reuse this test's already-owned checkout.
	let workspace = recap_socket::fixture_working_directory();
	let (model, effort, permissions) = if desktop_controls::enabled() {
		(MODEL, "medium", PermissionMode::AskForApproval)
	} else {
		("cold-native-model", "provider-effort", PermissionMode::ReadOnly)
	};

	recap_socket::accepted(
		client,
		AgentActionDto::Start(AgentStartDto {
			root_id: EntityId::new("recap-root").expect("valid fixture root"),
			prompt: HistoryText::new("Isolated desktop acceptance. Reply briefly.")
				.expect("valid fixture prompt"),
			model: ConversationModel::new(model).expect("valid fixture model"),
			effort: Some(ConversationReasoningEffort::new(effort).expect("valid fixture effort")),
			cwd: ConversationWorkingDirectory::new(
				workspace.to_str().expect("fixture workspace uses UTF-8"),
			)
			.expect("valid fixture directory"),
			account_id: Some(EntityId::new(account.as_str()).expect("valid fixture account")),
			permission_mode: permissions,
		}),
		"desktop-start",
	)
	.await;

	recap_socket::settled(client).await
}

async fn prepare_external_writer(
	runtime: &ConversationRuntime,
	home: &Path,
	thread: &str,
) -> crate::account_launch::agent_process::native_tests::NativeSession {
	let (_, native) = runtime.agent_catalog_client().expect("fixture native client");

	native
		.request("thread/unsubscribe", serde_json::json!({"threadId":thread}))
		.await
		.expect("release the idle fixture writer");

	time::timeout(Duration::from_secs(5), async {
		loop {
			let read = native
				.thread_read(serde_json::json!({"threadId":thread}))
				.await
				.expect("read isolated writer state");

			if read["thread"]["status"]["type"] == "notLoaded" {
				break;
			}

			time::sleep(Duration::from_millis(25)).await;
		}
	})
	.await
	.expect("isolated writer unloads");

	let binary = env::var_os("DECODEX_TEST_CODEX_BINARY").expect("isolated native executable");
	let writer = crate::account_launch::agent_process::native_tests::NativeSession::start(
		&binary,
		&home.join(".codex"),
	);

	writer
		.client
		.thread_resume(serde_json::json!({"threadId":thread,"excludeTurns":true}))
		.await
		.expect("second native process owns only the fixture thread");

	fs::write(
		home.join("desktop-writer-lock.json"),
		serde_json::to_vec(&serde_json::json!({
			"thread":thread,"native_pid":writer.child.0.id(),"synthetic":true
		}))
		.expect("native writer fixture receipt"),
	)
	.expect("record isolated writer identity");

	writer
}

async fn prepare_provider_recovery(
	client: &AgentClient,
	runtime: &ConversationRuntime,
	home: &Path,
	thread: &str,
) {
	let path = home.join(".codex/config.toml");
	let original = fs::read_to_string(&path).expect("isolated native config");
	let definition = original.split_once("[model_providers.fixture]").expect("fixture provider").1;
	let changed = format!(
		"{}\n[model_providers.current]\n{}",
		original.replacen("model_provider=\"fixture\"", "model_provider=\"current\"", 1),
		definition
	);
	let (_, native) = runtime.agent_catalog_client().expect("fixture native client");
	let missing = changed.replace(&format!("[model_providers.fixture]{definition}"), "");

	assert!(!missing.contains("[model_providers.fixture]"));

	for (config, available) in [(changed, true), (missing, false)] {
		fs::write(&path, config).expect("change only the isolated provider");

		native
			.request("thread/unsubscribe", serde_json::json!({"threadId":thread}))
			.await
			.expect("unsubscribe idle fixture chat");

		time::timeout(Duration::from_secs(5), async {
			loop {
				let read = native
					.thread_read(serde_json::json!({"threadId":thread}))
					.await
					.expect("fixture chat status");

				if read["thread"]["status"]["type"] == "notLoaded" {
					break;
				}

				time::sleep(Duration::from_millis(25)).await;
			}
		})
		.await
		.expect("fixture chat unloads before cold resume");

		let resumed =
			native.thread_resume(serde_json::json!({"threadId":thread,"excludeTurns":true})).await;

		if available {
			assert_eq!(
				resumed.expect("a changed default preserves the saved provider")["modelProvider"],
				"fixture"
			);
			assert!(native.provider_refusal(thread).is_none());
		} else {
			assert!(resumed.is_err());
			assert!(matches!(native.provider_refusal(thread),
                Some(NativeProviderRefusal::NotConfigured{model_provider})
                    if model_provider == "fixture"));
		}
	}

	time::timeout(Duration::from_secs(10), async {
		loop {
			if matches!(
				client
					.model_settings(
						EntityId::new("recap-root").expect("provider rehearsal fixture")
					)
					.await
					.expect("provider rehearsal fixture"),
				AgentModelSettingsResult::ProviderMismatch { .. }
			) {
				break;
			}

			time::sleep(Duration::from_millis(50)).await;
		}
	})
	.await
	.expect("provider mismatch visible before desktop launch");
	fs::write(home.join("provider-recovery-ready.json"), serde_json::to_vec_pretty(&serde_json::json!({"source_provider":"fixture","current_provider":"current","thread":thread,"synthetic":true})).expect("provider rehearsal fixture")).expect("provider rehearsal fixture");
}
