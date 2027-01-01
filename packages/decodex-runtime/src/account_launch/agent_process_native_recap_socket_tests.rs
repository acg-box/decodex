//! Real local socket, Agent host and installed Codex; only the model provider is synthetic.
#[path = "agent_process_native_desktop_controls.rs"] pub(super) mod desktop_controls;
#[path = "agent_process_native_plan_socket_tests.rs"] pub(super) mod plans;

#[path = "agent_process_native_account_rotation_tests.rs"] mod account_rotation;
#[path = "agent_process_native_active_shutdown_tests.rs"] mod active_shutdown;
#[path = "agent_process_native_desktop_acceptance.rs"] mod desktop;
#[path = "agent_process_native_fork_tests.rs"] mod fork;
#[path = "agent_process_native_media_socket_tests.rs"] mod media;
#[path = "agent_process_native_recap_reply_proxy.rs"] mod reply_proxy;
#[path = "agent_process_native_sampling_socket_tests.rs"] mod sampling;

use std::{
	collections::BTreeSet,
	env,
	fs::{self, File, Permissions},
	net::SocketAddr,
	os::unix::fs::PermissionsExt as _,
	panic::AssertUnwindSafe,
	path::{Path, PathBuf},
	time::{SystemTime, UNIX_EPOCH},
};

use futures_util::FutureExt as _;
use tempfile::TempDir;
use tokio::{
	net::TcpListener,
	process::Command,
	task::{self, JoinHandle},
	time,
};

use crate::{
	AgentConfig, AgentCoordinator, ProtocolServer, ServerConfig,
	account_launch::{
		AttestedAppServerProfile,
		agent_process::native_tests::{
			NativeSession, cold_settings,
			cold_settings::{
				AccountId, AccountService, Arc, ConversationRuntime, DecodexRoot, Duration,
				NoRefresh, Ordering, QuotaFault, SqliteCredentialStore, SqliteStore, effort,
				submit,
			},
		},
		process::{native_control_tests, tests},
	},
};
use decodex_codex::app_server_client::{AppServerClient, ThreadArchiveState};
use decodex_core::{
	AccountQuotaWindow, LocalTrustPolicy,
	work::{
		FeedbackKind, InputEvidence, InputState, ResultSource, ThreadRegistration, Work,
		WorkAssessment, WorkCommand, WorkFeedback, WorkFilter, WorkMapQuery, WorkQuery,
		WorkRequirements, WorkResult, WorkScope, WorkState,
	},
};
use decodex_database::{AgentVoiceCall, EnqueueAgentEvent};
use decodex_protocol::{
	AgentAccountQuotaRecovery, AgentActionDto, AgentClient, AgentCommandResponse,
	AgentDispatchStateDto, AgentExecutionOverrides, AgentSnapshotResult, AgentStartDto,
	AgentTimelineContent, AgentTimelineResult, AppServerCapability, ClientProfile,
	CodexDiagnosticIssue, CommandError, ConversationModel, ConversationReasoningEffort,
	ConversationWorkingDirectory, DoctorClient, DoctorComponent, DoctorEvidence, DoctorStatus,
	EgmStatus, EntityId, HistoryText, IdempotencyKey, ItemContextRequest, ItemContextResult,
	LocalTransportAuthority, NativeProcessDiagnostics, PermissionMode, PromptDraft,
	PromptEditStatus, PromptInputSend, PromptInputSendIdentity, PromptInputUpload, ServerId,
	TaskRecapPhase, WireText,
};
use reply_proxy::Proxy;

#[derive(Clone, Copy, PartialEq)]
enum Scenario {
	Diagnostics,
	Recap,
	Rotation,
	Registration,
	CatalogManagement,
	Plans,
}

pub(super) fn fixture_working_directory() -> PathBuf {
	// Account/config fixtures stay temporary. Execution authority follows the OS account,
	// so every service mode uses the owned checkout instead of the overridden HOME.
	env::current_dir().expect("owned test checkout")
}

fn prepare_service_client(root: &DecodexRoot) -> AgentClient {
	let uid = unsafe { libc::geteuid() };
	let config = root.as_path().join("config.toml");

	fs::write(&config,format!("version = 1\nactive_profile = \"local\"\ncache = {{}}\n[profiles.local]\nkind = \"local\"\npolicy = \"same_uid\"\nservice_owner_uid = {uid}\nexpected_server_identity = \"20000000-0000-4000-8000-000000000001\"\n")).expect("local profile");
	fs::set_permissions(config, Permissions::from_mode(0o600)).expect("private profile");

	AgentClient::new(ClientProfile::load(root.as_path(), None).expect("local client"))
}

fn write_native_configuration(native_home: &Path, address: SocketAddr) {
	let catalog = native_home.join("models.json");

	fs::write(
		&catalog,
		serde_json::to_vec(
			&serde_json::json!({"models":[effort::fixture_model("cold-native-model", "provider-effort")]}),
		)
		.expect("catalog"),
	)
	.expect("catalog");
	fs::write(native_home.join("config.toml"), format!("model=\"cold-native-model\"\nmodel_reasoning_effort=\"provider-effort\"\nmodel_catalog_json={}\nmodel_provider=\"fixture\"\nchatgpt_base_url=\"http://{address}/backend-api\"\ncli_auth_credentials_store=\"file\"\n[features]\nenable_request_compression=false\napps=false\nremote_plugins=false\n[analytics]\nenabled=false\n[model_providers.fixture]\nname=\"Isolated fixture\"\nbase_url=\"http://{address}\"\nwire_api=\"responses\"\nrequires_openai_auth=true\nsupports_websockets=false\n", serde_json::json!(catalog))).expect("fixture config");
}

fn interaction_seconds(interactive: bool) -> u64 {
	if env::var_os("DECODEX_TEST_DESKTOP_BACKGROUND_RECAP").is_some() {
		2_460
	} else if interactive {
		1_200
	} else {
		50
	}
}

fn assert_preserved_native_settings(
	before: &crate::account_launch::agent_process::native_tests::cold_settings::Value,
	after: &crate::account_launch::agent_process::native_tests::cold_settings::Value,
) {
	assert_eq!(before["model"], "cold-native-model");
	assert_eq!(after["thread"]["id"], before["thread"]["id"]);

	for field in [
		"model",
		"modelProvider",
		"reasoningEffort",
		"cwd",
		"approvalPolicy",
		"approvalsReviewer",
		"sandbox",
		"disabledPluginIds",
		"activePermissionProfile",
	] {
		assert_eq!(after[field], before[field], "preserve {field}");
	}

	// Fixed upstream ModelInfo::service_tier_for_request omits both null and default.
	// Native restoration can materialize the current step's default tier in resume metadata.
	let request_tier = |value: &serde_json::Value| {
		value.as_str().filter(|tier| *tier != "default").map(str::to_owned)
	};

	assert_eq!(request_tier(&after["serviceTier"]), request_tier(&before["serviceTier"]));
}

fn start_recap_parent(work: &EntityId, directory: &Path, account: &AccountId) -> AgentActionDto {
	AgentActionDto::Start(AgentStartDto {
		root_id: work.clone(),
		prompt: HistoryText::new("Test the fix. Do not install it.").expect("prompt"),
		model: ConversationModel::new("cold-native-model").expect("model"),
		effort: Some(ConversationReasoningEffort::new("provider-effort").expect("effort")),
		cwd: ConversationWorkingDirectory::new(directory.to_str().expect("directory"))
			.expect("directory"),
		account_id: Some(EntityId::new(account.as_str()).expect("account")),
		permission_mode: PermissionMode::ReadOnly,
	})
}

fn isolated_home() -> PathBuf {
	let home = PathBuf::from(env::var_os("DECODEX_TEST_ACCOUNT_HOME").expect("isolated home"))
		.canonicalize()
		.expect("fixture home");

	assert_eq!(std::path::PathBuf::from(env::var_os("HOME").expect("HOME")), home);
	assert_eq!(
		fs::read_to_string(home.join(".decodex-recap-fixture")).expect("explicit fixture marker"),
		"isolated-recap\n"
	);
	assert!(!home.join(".codex").exists());

	home
}

fn prepare_native_configuration(native_home: &Path, address: SocketAddr) {
	write_native_configuration(native_home, address);

	if desktop_controls::enabled() {
		desktop_controls::configure(native_home);
	}
	if env::var_os("DECODEX_TEST_PROVIDER_RECOVERY").is_some()
		|| env::var_os("DECODEX_TEST_DESKTOP_LOCK").is_some()
	{
		let path = native_home.join("config.toml");
		let current = fs::read_to_string(&path).expect("isolated native configuration");

		fs::write(path, format!("thread_unload_delay_secs=0\n{current}"))
			.expect("immediate idle unload for desktop rehearsal");
	}
}

fn fixture_accounts(store: &SqliteStore) -> Arc<AccountService> {
	Arc::new(AccountService::new(
		store.clone(),
		Arc::new(SqliteCredentialStore::new(store.clone())),
		Arc::new(NoRefresh),
	))
}

fn local_authority(root: &DecodexRoot) -> LocalTransportAuthority {
	LocalTransportAuthority::new(
		root.paths(),
		LocalTrustPolicy::SameUid,
		Some(unsafe { libc::geteuid() }),
	)
	.expect("same-UID authority")
}

fn trip_work(agent: &EntityId, project_id: Option<String>, work_id: &str, title: &str) -> Work {
	Work {
		id: work_id.into(),
		project_id,
		owner_agent_id: agent.as_str().into(),
		title: title.into(),
		requirements: WorkRequirements {
			id: "r1".into(),
			goal: title.into(),
			criteria: "Check the source response".into(),
			source: "user".into(),
		},
		state: WorkState::Open,
		reason: None,
		resume_condition: None,
		user_hold: false,
		assessment: None,
	}
}

fn timetable_correction() -> WorkFeedback {
	WorkFeedback {
		id: "new-timetable".into(),
		work_id: "check-source".into(),
		requirements_id: "r1".into(),
		result_id: "check-source".into(),
		observed_on: "2024-07-10".into(),
		finding: "The last departure is at 18:00.".into(),
		source: Some("Revised timetable".into()),
		feedback: FeedbackKind::Correction,
	}
}

#[tokio::test]
async fn public_workspace_reports_unverified_quota_without_launching_agent() {
	let temp = tempfile::tempdir().expect("temporary workspace");
	let home = temp.path().canonicalize().expect("fixture home");
	let root = DecodexRoot::new(home.join("product")).expect("fixture product root");

	root.paths().ensure_layout().expect("private layout");

	let store = SqliteStore::open(&root.paths()).expect("workspace store");
	let accounts = Arc::new(AccountService::new(
		store.clone(),
		Arc::new(SqliteCredentialStore::new(store.clone())),
		Arc::new(NoRefresh),
	));
	let account = cold_settings::enroll(&store, &accounts, &home).await;
	let config = AgentConfig::new(
		"fixture-model".into(),
		"medium".into(),
		home.to_str().expect("fixture directory").into(),
	);
	let mut settings = serde_json::to_value(config).expect("saved Agent settings");

	settings["account_id"] = serde_json::json!(account.as_str());

	AgentCoordinator::reserve_root(&store, "agent", "Saved Agent").await.expect("reserve Agent");

	store.bind_agent_root_settings("agent", &settings.to_string()).await.expect("persist settings");
	store
		.bind_agent_thread("agent".into(), "unconfirmed-thread".into())
		.await
		.expect("bind thread");

	let profile = tests::ordinary_runtime_fixture_profile(&home);

	accounts
		.attest_callback_capability(profile.account_callback_attestation())
		.await
		.expect("fixture callback");

	let runtime = cold_settings::runtime(&root, &store, accounts, profile).await;
	let authority = LocalTransportAuthority::new(
		root.paths(),
		LocalTrustPolicy::SameUid,
		Some(unsafe { libc::geteuid() }),
	)
	.expect("same-UID authority");
	let client = prepare_service_client(&root);
	let server_id =
		ServerId::new("20000000-0000-4000-8000-000000000001").expect("fixture server ID");
	let app = submit::application_for_server(&runtime, &store, &home, server_id.clone());
	let mut server = ProtocolServer::new(server_id, app, ServerConfig::default())
		.bind(authority)
		.await
		.expect("public local server");
	let result = time::timeout(Duration::from_secs(3), async {
		loop {
			let result = client.query().await.expect("public workspace query");

			if !matches!(&result, AgentSnapshotResult::Available(snapshot) if snapshot.connection_initializing) {
				break result;
			}

			time::sleep(Duration::from_millis(10)).await;
		}
	})
	.await
	.expect("bounded workspace startup");

	assert_eq!(
		result,
		AgentSnapshotResult::AccountQuotaRecovery(AgentAccountQuotaRecovery::Unavailable)
	);
	assert!(runtime.agent_catalog_client().is_none());
	assert!(store.read_agent_process_binding("agent").await.expect("binding").is_none());
	assert!(server.shutdown().await.expect("service shutdown").is_success());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "run alone with isolated HOME, DECODEX_TEST_ACCOUNT_HOME and DECODEX_TEST_CODEX_BINARY"]
async fn installed_recap_public_socket_preserves_parent_and_exact_request_identity() {
	let home = isolated_home();
	let seconds = if env::var_os("DECODEX_TEST_DESKTOP_BACKGROUND_RECAP").is_some() {
		2_520
	} else if env::var_os("DECODEX_TEST_DESKTOP_APP").is_some() {
		1_260
	} else {
		90
	};

	time::timeout(Duration::from_secs(seconds), qualify(&home, Scenario::Recap))
		.await
		.expect("bounded real service fixture");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "requires isolated HOME and the pinned Codex runtime"]
async fn installed_diagnostics_with_saved_history_checks_read_only_capabilities() {
	time::timeout(Duration::from_secs(90), qualify(&isolated_home(), Scenario::Diagnostics))
		.await
		.expect("bounded live diagnostics fixture");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "requires isolated HOME and the pinned Codex runtime"]
async fn first_offline_registration_attaches_without_starting_a_turn() {
	time::timeout(Duration::from_secs(90), qualify(&isolated_home(), Scenario::Registration))
		.await
		.unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "requires isolated HOME and the pinned Codex runtime"]
async fn manage_unclaimed_catalog_threads_through_the_public_service() {
	time::timeout(Duration::from_secs(90), qualify(&isolated_home(), Scenario::CatalogManagement))
		.await
		.unwrap();
}

async fn observe_fixture_quota(accounts: &AccountService, account: &AccountId) {
	let observed =
		SystemTime::now().duration_since(UNIX_EPOCH).expect("fixture clock").as_micros() as i64;

	for minutes in [300, 10_080] {
		accounts
			.observe_quota(
				account,
				AccountQuotaWindow::new(minutes, 0, observed + 3_600_000_000)
					.expect("synthetic available quota"),
				observed,
			)
			.await
			.expect("fresh fixture quota");
	}
}

async fn fixture_profile(
	directory: PathBuf,
	interactive: bool,
	mode: Scenario,
) -> AttestedAppServerProfile {
	task::spawn_blocking(move || {
		if interactive || matches!(mode, Scenario::Registration | Scenario::CatalogManagement) {
			let binary = env::var_os("DECODEX_TEST_CODEX_BINARY")
				.expect("explicit desktop rehearsal executable");

			Ok(native_control_tests::attested_profile(&binary, &directory))
		} else {
			AttestedAppServerProfile::attest(directory, Duration::from_secs(15))
		}
	})
	.await
	.expect("profile task")
	.expect("installed profile")
}

async fn record_legacy_attention(store: &SqliteStore) {
	// A previous release recorded this diagnostic before the empty Assistant
	// received input. Reopen the same database with a fresh host and process.
	store
		.enqueue_agent_event(EnqueueAgentEvent {
			source_event_id: serde_json::json!([
				"agent_host",
				"idle-assistant",
				"configuration_needs_attention"
			])
			.to_string(),
			work_item_id: "idle-assistant".into(),
			event_kind: "configuration_needs_attention".into(),
			payload: "{}".into(),
		})
		.await
		.expect("insert legacy configuration notice");
}

async fn verify_registration_restart(
	home: &Path,
	root: &DecodexRoot,
	profile: AttestedAppServerProfile,
	server_id: ServerId,
	client: &AgentClient,
	thread: &str,
	requests: &std::sync::atomic::AtomicUsize,
) {
	let restarted_store = SqliteStore::open(&root.paths()).expect("reopen product database");
	let restarted_accounts = fixture_accounts(&restarted_store);

	restarted_accounts
		.attest_callback_capability(profile.account_callback_attestation())
		.await
		.expect("register the callback capability");

	let restarted =
		cold_settings::runtime(root, &restarted_store, restarted_accounts, profile).await;
	let app = submit::application_for_server(&restarted, &restarted_store, home, server_id.clone());
	let mut server = ProtocolServer::new(server_id, app, ServerConfig::default())
		.bind(local_authority(root))
		.await
		.expect("bind restarted agent server");

	check_registered_ready(client, thread).await;

	assert_eq!(requests.load(Ordering::Acquire), 1, "restart cannot dispatch a new turn");
	assert!(server.shutdown().await.expect("shut down restarted server").is_success());
}

async fn qualify(home: &Path, mode: Scenario) {
	let rotation = mode == Scenario::Rotation;
	let interactive = env::var_os("DECODEX_TEST_DESKTOP_APP").is_some();
	let diagnostics = mode == Scenario::Diagnostics;
	let native_home = home.join(".codex");

	fs::create_dir(&native_home).expect("fixture native home");

	let (requests, quota_fault, backend) =
		start_test_backend(rotation, interactive, diagnostics, native_home).await;
	let root = DecodexRoot::new(home.join(if interactive { ".decodex" } else { "product" }))
		.expect("fixture root");

	root.paths().ensure_layout().expect("private layout");

	let store = SqliteStore::open(&root.paths()).expect("product database");
	let accounts = fixture_accounts(&store);
	let account = cold_settings::enroll(&store, &accounts, home).await;

	observe_fixture_quota(&accounts, &account).await;

	// This mode prepares accounts only. It does not qualify recap behavior.
	if env::var_os("DECODEX_TEST_ACCOUNT_SEED_ONLY").is_some() {
		assert_eq!(requests.load(Ordering::Acquire), 0, "account seed cannot infer");

		fs::write(
			home.join("account-seed.json"),
			b"{\"prepared_only\":true,\"model_requests\":0}\n",
		)
		.expect("record account-only preparation, not recap acceptance");

		backend.abort();

		return;
	}

	let profile = fixture_profile(home.to_owned(), interactive, mode).await;

	accounts
		.attest_callback_capability(profile.account_callback_attestation())
		.await
		.expect("native callback attestation");

	let runtime = cold_settings::runtime(&root, &store, accounts.clone(), profile.clone()).await;
	let server_id = ServerId::new("20000000-0000-4000-8000-000000000001").expect("server id");
	let client = prepare_service_client(&root);
	let app = submit::application_for_server(&runtime, &store, home, server_id.clone())
		.with_native_preparation(Some(profile.clone().into()));
	let (mut server, outcome) = (
		ProtocolServer::new(server_id.clone(), app, ServerConfig::default())
			.bind(local_authority(&root))
			.await
			.expect("public local server"),
		AssertUnwindSafe(time::timeout(
			Duration::from_secs(if rotation { 75 } else { interaction_seconds(interactive) }),
			async {
				if mode == Scenario::Registration {
					return Some(check_first_registration(&client, home, &requests).await);
				} else if mode == Scenario::Plans {
					plans::check(&client, &store, &requests).await;
				} else if mode == Scenario::CatalogManagement {
					check_catalog_management(&client, home).await;
				} else if rotation {
					account_rotation::Scenario {
						client: &client,
						runtime: &runtime,
						store: &store,
						accounts: &accounts,
						home,
						first: &account,
						requests: &requests,
						fault: quota_fault.as_ref().expect("account rotation fault"),
					}
					.check()
					.await;
				} else if diagnostics {
					check_diagnostics(&client, &root, &account, &requests).await;
				} else if interactive {
					desktop::check(&client, &runtime, home, &account, &requests).await;
				} else if env::var("DECODEX_TEST_MEDIA").as_deref() == Ok("1") {
					media::check(&client, &runtime, home, &account, &requests).await;
				} else {
					check(&client, &runtime, &store, home, &account, &requests).await;
				}

				None
			},
		))
		.catch_unwind()
		.await,
	);

	assert!(server.shutdown().await.expect("service shutdown").is_success());

	if let Ok(Ok(Some((_project, thread)))) = &outcome {
		record_legacy_attention(&store).await;
		verify_registration_restart(home, &root, profile, server_id, &client, thread, &requests)
			.await;
	}

	if !diagnostics {
		active_shutdown::verify(home, &requests).await;
	}

	backend.abort();

	if let Err(error) = backend.await {
		assert!(error.is_cancelled(), "fixture provider failed: {error}");
	}

	outcome.expect("fixture assertions").expect("bounded command checks");
}

async fn start_test_backend(
	rotation: bool,
	interactive: bool,
	diagnostics: bool,
	native_home: PathBuf,
) -> (Arc<std::sync::atomic::AtomicUsize>, Option<Arc<QuotaFault>>, JoinHandle<()>) {
	let listener = TcpListener::bind("127.0.0.1:0").await.expect("loopback provider");
	let address = listener.local_addr().expect("loopback address");
	let requests = Arc::new(std::sync::atomic::AtomicUsize::new(0));
	let metadata = Arc::new(std::sync::atomic::AtomicUsize::new(0));
	let quota_fault = rotation.then(|| Arc::new(QuotaFault::default()));
	let backend = tokio::spawn(cold_settings::serve_with_quota_fault(
		listener,
		requests.clone(),
		metadata,
		(!rotation).then_some(if interactive || diagnostics {
			"Isolated desktop acceptance. Reply briefly."
		} else {
			"Spoken fixture correction"
		}),
		quota_fault.clone(),
	));

	prepare_native_configuration(&native_home, address);

	(requests, quota_fault, backend)
}

async fn check_diagnostics(
	client: &AgentClient,
	root: &DecodexRoot,
	account: &AccountId,
	requests: &std::sync::atomic::AtomicUsize,
) {
	let profile = ClientProfile::load(root.as_path(), None).expect("isolated diagnostics profile");
	let doctor = DoctorClient::new(profile);
	let idle = doctor.query().await.expect("idle real service report");

	assert_eq!(idle.native_process(), Some(&NativeProcessDiagnostics::Inactive));

	let plugins = idle.check(DoctorComponent::PluginReadiness).expect("idle plugin check");

	assert_eq!(plugins.codex_issue, Some(CodexDiagnosticIssue::NoActiveProcess));
	assert_eq!(plugins.evidence, None);

	let simulations = [
		AppServerCapability::ThreadSearch,
		AppServerCapability::ThreadArchive,
		AppServerCapability::NativeCollaboration,
	];

	for component in simulations
		.map(DoctorComponent::AppServerCapability)
		.into_iter()
		.chain([DoctorComponent::BlobIntegrity])
	{
		let check = idle.check(component).expect("idle simulation");

		assert_eq!(check.status, DoctorStatus::Ready, "{check:?}");
		assert_eq!(check.evidence, Some(DoctorEvidence::Simulation));
	}

	assert_eq!(requests.load(Ordering::Acquire), 0);

	desktop::seed_history(client, account).await;

	assert_eq!(requests.load(Ordering::Acquire), 1);

	// Use separate connections, as when the desktop and two CLI readers run checks together.
	let (report, second, third) = tokio::try_join!(doctor.query(), doctor.query(), doctor.query())
		.expect("concurrent real service reports");

	assert_eq!(second.checks(), report.checks());
	assert_eq!(third.checks(), report.checks());
	assert!(matches!(report.native_process(), Some(NativeProcessDiagnostics::Available { .. })));

	for capability in AppServerCapability::ALL {
		let check = report
			.check(DoctorComponent::AppServerCapability(capability))
			.expect("real service returns each capability");
		let simulated = simulations.contains(&capability);

		assert_eq!(check.status, DoctorStatus::Ready, "{check:?}");
		assert_eq!(check.codex_issue, None, "{check:?}");
		assert_eq!(check.evidence, simulated.then_some(DoctorEvidence::Simulation), "{check:?}");
		println!("{}", serde_json::to_string(check).expect("typed redacted diagnostic outcome"));
	}

	let storage = report.check(DoctorComponent::BlobIntegrity).expect("sample integrity test");

	assert_eq!(storage.status, DoctorStatus::Ready);
	assert_eq!(storage.evidence, Some(DoctorEvidence::Simulation));

	let plugins = report.check(DoctorComponent::PluginReadiness).expect("active plugin check");

	assert!(
		matches!(
			plugins.evidence,
			Some(DoctorEvidence::CodexPlugins { egm: EgmStatus::Missing, .. })
		),
		"{plugins:?}"
	);
	assert_eq!(
		requests.load(Ordering::Acquire),
		1,
		"the account provider received an extra request"
	);
}

async fn check_catalog_management(client: &AgentClient, home: &Path) {
	let native_home = home.join(".codex");
	let config = native_home.join("config.toml");
	let original = fs::read_to_string(&config).expect("read catalog configuration");

	fs::write(&config, original.replace("requires_openai_auth=true", "requires_openai_auth=false"))
		.expect("disable provider authentication for the fixture");

	let binary = env::var_os("DECODEX_TEST_CODEX_BINARY").expect("explicit native test executable");
	let directory = fixture_working_directory();
	let archive = cold_settings::seed_native_thread(&binary, &native_home, &directory).await;
	let delete = cold_settings::seed_native_thread(&binary, &native_home, &directory).await;

	fs::write(config, original).expect("restore catalog configuration");

	let observer = NativeSession::start(&binary, &native_home);
	let archive_id = EntityId::new(&archive).expect("archive thread ID");
	let delete_id = EntityId::new(&delete).expect("delete thread ID");

	accepted(
		client,
		AgentActionDto::ArchiveNativeThread { thread_id: archive_id.clone() },
		"catalog-archive",
	)
	.await;

	assert_eq!(
		observer.client.thread_archive_state(&archive).await.expect("check archive status"),
		ThreadArchiveState::Archived
	);

	accepted(client, AgentActionDto::DeleteNativeThread { thread_id: delete_id }, "catalog-delete")
		.await;

	assert!(
		observer.client.archived_thread_absent(&delete).await.expect("check removal from archive")
	);

	let page = client
		.native_threads(None, None)
		.await
		.expect("query native threads")
		.expect("native thread catalog");

	assert!(page.threads.iter().all(|t| t.thread_id != archive && t.thread_id != delete));

	let AgentSnapshotResult::Available(s) = client.query().await.expect("query agent workspace")
	else {
		panic!("snapshot unavailable")
	};

	assert!(s.work_items.is_empty(), "management must not adopt any conversation");

	observer.client.thread_unarchive(&archive).await.expect("restore archived thread");

	accepted(
		client,
		AgentActionDto::RegisterNativeThread {
			thread_id: archive_id.clone(),
			relation: ThreadRegistration::Promote {},
		},
		"catalog-adopt",
	)
	.await;

	assert!(matches!(
		client
			.execute(
				AgentActionDto::DeleteNativeThread { thread_id: archive_id },
				IdempotencyKey::new("catalog-stale-delete").expect("stale delete key")
			)
			.await
			.expect("attempt stale delete"),
		AgentCommandResponse::Rejected { .. }
	));
	assert_eq!(
		observer.client.thread_archive_state(&archive).await.expect("verify restored thread"),
		ThreadArchiveState::Active
	);
}

async fn check_first_registration(
	client: &AgentClient,
	home: &Path,
	requests: &std::sync::atomic::AtomicUsize,
) -> (TempDir, String) {
	let native_home = home.join(".codex");
	let path = native_home.join("config.toml");
	let config = fs::read_to_string(&path).expect("read registration configuration");

	fs::write(&path, config.replace("requires_openai_auth=true", "requires_openai_auth=false"))
		.expect("disable provider authentication for the fixture");

	let binary = env::var_os("DECODEX_TEST_CODEX_BINARY").expect("explicit native test executable");
	let project =
		tempfile::tempdir_in(fixture_working_directory()).expect("isolated test directory");
	let directory = project.path().join("working");
	let moved_directory = project.path().join("moved");

	fs::create_dir(&directory).expect("create working directory");

	let thread = cold_settings::seed_native_thread(&binary, &native_home, &directory).await;

	fs::write(path, config).expect("restore registration configuration");

	let AgentSnapshotResult::Available(empty) =
		client.query().await.expect("query agent workspace")
	else {
		panic!("initial workspace unavailable");
	};

	assert!(empty.work_items.is_empty());
	assert!(!empty.connection_initializing);

	verify_idle_assistant(client).await;

	let AgentSnapshotResult::Available(local) =
		client.query().await.expect("query agent workspace")
	else {
		panic!("an Assistant is usable before its first turn");
	};

	assert_eq!(local.work_items.len(), 1);
	assert!(!local.connection_initializing);
	assert!(local.runtime_source.is_none() && local.pending_events.is_empty());

	let pages = client
		.native_threads(None, None)
		.await
		.expect("list native threads")
		.expect("available native thread page");

	assert!(
		pages.threads.iter().any(|row| row.thread_id == thread),
		"existing session is visible before registration"
	);

	let register = AgentActionDto::RegisterNativeThread {
		thread_id: EntityId::new(&thread).expect("native thread ID"),
		relation: ThreadRegistration::Assign { agent_id: "idle-assistant".into() },
	};

	fs::rename(&directory, &moved_directory).expect("move the working directory");

	let rejection = client
		.execute(
			register.clone(),
			IdempotencyKey::new("directory-unavailable").expect("registration key"),
		)
		.await
		.expect("attempt registration without the directory");
	let AgentCommandResponse::Rejected { error: CommandError::ApplicationUnavailable { message } } =
		rejection
	else {
		panic!("expected a working-directory rejection: {rejection:?}");
	};

	assert!(message.as_str().contains("working directory"));

	let AgentSnapshotResult::Available(local) =
		client.query().await.expect("query agent workspace")
	else {
		panic!("workspace unavailable after rejection");
	};

	assert_eq!(local.work_items.len(), 1);
	assert!(local.work_items[0].codex_thread_id.is_none());

	fs::rename(&moved_directory, &directory).expect("restore the working directory");

	accepted(client, register, "first-registration").await;

	let AgentSnapshotResult::Available(registered) =
		client.query().await.expect("query agent workspace")
	else {
		panic!("workspace unavailable after registration");
	};

	assert!(
		registered.work_items.iter().any(|item| item.codex_thread_id.as_deref() == Some(&thread))
	);

	check_registered_ready(client, &thread).await;

	assert_eq!(
		requests.load(Ordering::Acquire),
		1,
		"only the external fixture's history can infer"
	);

	(project, thread)
}

async fn verify_idle_assistant(client: &AgentClient) {
	accepted(
		client,
		AgentActionDto::CreateAssistant {
			agent_id: EntityId::new("idle-assistant").expect("Assistant ID"),
		},
		"create-idle-assistant",
	)
	.await;

	let opened = accepted(
		client,
		AgentActionDto::CreateAssistant {
			agent_id: EntityId::new("second-proposal").expect("second proposed Assistant ID"),
		},
		"open-existing-assistant",
	)
	.await;

	assert_eq!(opened.as_str(), "idle-assistant");
}

async fn check_registered_ready(client: &AgentClient, thread: &str) {
	let task = time::timeout(Duration::from_secs(5), async {
		loop {
			let AgentSnapshotResult::Available(snapshot) =
				client.query().await.expect("query agent workspace")
			else {
				panic!("registered snapshot unavailable")
			};

			if snapshot.runtime_source.is_some() && !snapshot.connection_initializing {
				let task = snapshot
					.work_items
					.iter()
					.find(|work| work.codex_thread_id.as_deref() == Some(thread))
					.expect("registered work item");
				let owner = snapshot
					.agents
					.iter()
					.find(|agent| agent.id == "idle-assistant")
					.expect("idle Assistant");

				assert_eq!(owner.managed_conversation_ids, vec![task.id.clone()]);
				assert!(
					snapshot
						.pending_events
						.iter()
						.all(|event| event.event_kind != "configuration_needs_attention")
				);

				break EntityId::new(&task.id).expect("registered work ID");
			}

			time::sleep(Duration::from_millis(30)).await;
		}
	})
	.await
	.expect("shared process is ready without backoff");
	let result = client
		.timeline(task, EntityId::new(thread).expect("native thread ID"), None)
		.await
		.expect("read registered timeline");
	let AgentTimelineResult::Available { page, .. } = result else {
		panic!("registered history unavailable: {result:?}");
	};

	assert_eq!(page.thread_id, thread);
	assert!(page.entries.iter().any(|entry| matches!(
		entry.content,
		AgentTimelineContent::TurnBoundary { completed: true, .. }
	)));
}

async fn qualify_recap_cancellation(client: &AgentClient, work: &EntityId) {
	accepted(
		client,
		AgentActionDto::CancelRecap {
			work_id: work.clone(),
			request_id: WireText::new("recap-one").expect("old key"),
		},
		"recap-stale-cancel",
	)
	.await;

	assert_ne!(
		client.recap(work.clone()).await.expect("current request").phase,
		TaskRecapPhase::Cancelled
	);

	accepted(
		client,
		AgentActionDto::CancelRecap {
			work_id: work.clone(),
			request_id: WireText::new("recap-two").expect("current key"),
		},
		"recap-cancel",
	)
	.await;
	wait_phase(client, work, TaskRecapPhase::Cancelled).await;

	assert!(client.recap(work.clone()).await.expect("cancelled query").recap.is_none());
}

async fn check(
	client: &AgentClient,
	runtime: &ConversationRuntime,
	store: &SqliteStore,
	home: &Path,
	account: &AccountId,
	requests: &std::sync::atomic::AtomicUsize,
) {
	if env::var_os("DECODEX_TEST_ACTIVE_SERVICE_SHUTDOWN").is_some() {
		return active_shutdown::prepare(client, home, account).await;
	}

	let sampling = env::var_os("DECODEX_TEST_NATIVE_SAMPLE").is_some();
	let directory = fixture_working_directory();
	let work = EntityId::new("recap-root").expect("work");

	assert_eq!(client.recap(work.clone()).await.expect("cold query").phase, TaskRecapPhase::Idle);
	assert_eq!(requests.load(Ordering::Acquire), 0, "queries must not infer");

	accepted(client, start_recap_parent(&work, &directory, account), "recap-parent").await;

	let thread = if sampling {
		sampling::parent(client, store).await
	} else if env::var_os("DECODEX_TEST_NATIVE_FORK").is_some() {
		fork::settled_parent(client).await
	} else {
		settled(client).await
	};
	let native = runtime.agent_client().expect("active native client");

	if sampling {
		return sampling::check(client, &native, &work, &thread, requests).await;
	}

	qualify_completed_progress(client, &work, &thread, account, requests).await;

	if env::var_os("DECODEX_TEST_NATIVE_FORK").is_some() {
		return fork::check(client, &native, store, &work, &thread, requests, home).await;
	}

	qualify_summary_read(&native, &thread, requests).await;
	qualify_prompt_selection(&native, &thread, requests).await;

	let before = native.thread_latest_turn_id(&thread).await.expect("native parent turn");

	prepare_voice_call(client, runtime, store, &work, &thread, before.clone()).await;

	assert_eq!(requests.load(Ordering::Acquire), 9, "active voice must not infer a recap");

	let automatic = qualify_desktop_recap(client, store, home, &work).await;
	let generate = AgentActionDto::GenerateRecap {
		work_id: work.clone(),
		thread_id: WireText::new(&thread).expect("native thread"),
	};

	accepted(client, generate.clone(), "recap-one").await;
	wait_phase(client, &work, TaskRecapPhase::Ready).await;
	accepted(client, generate.clone(), "recap-one").await;

	let state = client.recap(work.clone()).await.expect("ready result");

	assert!(
		state.recap.expect("summary").summary.as_str().contains("installation is still pending")
	);
	assert_eq!(state.request_id.as_ref().map(WireText::as_str), Some("recap-one"));
	assert_eq!(
		requests.load(Ordering::Acquire),
		10 + automatic,
		"same-key socket retry must not infer again"
	);
	assert_eq!(native.thread_latest_turn_id(&thread).await.expect("parent history"), before);

	store
		.record_agent_voice_transcript(
			"recap-voice".into(),
			36,
			"user".into(),
			"Late spoken correction: do not publish.".into(),
			true,
		)
		.await
		.expect("late caption");

	assert_eq!(
		client.recap(work.clone()).await.expect("voice version read").phase,
		TaskRecapPhase::Cancelled
	);
	assert_eq!(
		requests.load(Ordering::Acquire),
		10 + automatic,
		"voice version query is read-only"
	);

	accepted(client, generate.clone(), "recap-voice-refresh").await;
	wait_phase(client, &work, TaskRecapPhase::Ready).await;
	accepted(
		client,
		AgentActionDto::Send {
			root_id: work.clone(),
			text: HistoryText::new("New correction: keep installation pending.")
				.expect("correction"),
		},
		"recap-new-input",
	)
	.await;
	wait_phase(client, &work, TaskRecapPhase::Cancelled).await;
	settled(client).await;
	accepted(client, generate, "recap-two").await;
	qualify_recap_cancellation(client, &work).await;

	if env::var("DECODEX_TEST_PROMPT_REVERT").as_deref() == Ok("1") {
		qualify_native_prompt_revert(
			store,
			&native,
			work.as_str(),
			&thread,
			requests,
			client,
			home,
		)
		.await;
	} else {
		qualify_native_input_evidence(client, &work, &thread, requests).await;
	}
}

async fn last_public_reply(
	client: &AgentClient,
	agent: &EntityId,
	thread_id: &EntityId,
) -> (String, String, String) {
	let AgentTimelineResult::Available { page, .. } =
		client.timeline(agent.clone(), thread_id.clone(), None).await.expect("read history")
	else {
		panic!("saved parent's history unavailable")
	};
	let (turn_id, item_id, excerpt) = page
		.entries
		.iter()
		.rev()
		.find_map(|entry| match &entry.content {
			AgentTimelineContent::Item { turn_id, item_id, text, kind, phase, .. }
				if kind == "agentMessage"
					&& phase.as_deref() != Some("commentary")
					&& !text.trim().is_empty() =>
				Some((turn_id.clone(), item_id.clone(), text.clone())),
			_ => None,
		})
		.expect("public completed response");

	(turn_id, item_id, excerpt)
}

async fn qualify_native_input_evidence(
	client: &AgentClient,
	agent: &EntityId,
	thread: &str,
	requests: &std::sync::atomic::AtomicUsize,
) {
	let count = requests.load(Ordering::Acquire);
	let AgentSnapshotResult::Available(snapshot) = client.query().await.expect("snapshot") else {
		panic!("workspace unavailable")
	};
	let project = snapshot
		.projects
		.iter()
		.find(|project| project.agent_ids.iter().any(|a| a == agent.as_str()))
		.map(|project| project.id.clone());
	let thread_id = EntityId::new(thread).expect("thread id");
	let (turn_id, item_id, excerpt) = last_public_reply(client, agent, &thread_id).await;
	let id = EntityId::new("review-trip").expect("outcome");
	let manage = |command| AgentActionDto::ManageWork { agent_id: agent.clone(), command };

	for (work_id, title) in
		[("review-trip", "Review trip options"), ("check-source", "Verify trip source")]
	{
		let work = trip_work(agent, project.clone(), work_id, title);

		accepted(client, manage(WorkCommand::Create { work }), &format!("create-{work_id}")).await;

		let result = WorkResult {
			id: work_id.into(),
			work_id: work_id.into(),
			requirements_id: "r1".into(),
			agent_id: agent.as_str().into(),
			instruction_id: None,
			native_contribution_id: None,
			summary: excerpt.clone(),
			limits: "Planning only".into(),
			source: ResultSource::NativeItem {
				thread_id: thread.into(),
				turn_id: turn_id.clone(),
				item_id: item_id.clone(),
			},
		};

		accepted(
			client,
			manage(WorkCommand::RecordResult { result }),
			&format!("result-{work_id}"),
		)
		.await;
	}

	let view = client
		.work_page(WorkQuery {
			search: "Review trip options".into(),
			filter: WorkFilter::Review,
			..Default::default()
		})
		.await
		.expect("read Work")
		.expect("authorized page");

	assert_eq!(view.works.len(), 1);
	assert_eq!(view.works[0].id, id.as_str());

	let map = client
		.work_map(WorkMapQuery { scope: WorkScope::Owner(agent.as_str().to_owned()), after: None })
		.await
		.expect("read the local Work map")
		.expect("available map");

	assert!(map.page.works.contains(&view.works[0]));

	let detail = client.work_detail(id).await.expect("selected Work");

	assert_eq!(detail.results.len(), 1);
	assert_eq!(detail.works[0].state, WorkState::Open);
	assert_eq!(detail.results[0].summary, excerpt);
	assert_eq!(
		detail.results[0].source,
		ResultSource::NativeItem {
			thread_id: thread.into(),
			turn_id: turn_id.clone(),
			item_id: item_id.clone()
		}
	);

	let source = ItemContextRequest {
		work_id: agent.clone(),
		thread_id,
		turn_id: WireText::new(&turn_id).expect("recorded turn"),
		item_id: WireText::new(&item_id).expect("recorded item"),
		cursor: None,
		before: false,
	};
	let ItemContextResult::Available { items, .. } =
		client.item_context(source).await.expect("open original response")
	else {
		panic!("original item window is unavailable")
	};

	assert!(items.iter().any(|i|matches!(i,AgentTimelineContent::Item{turn_id:t,item_id:id,text,..} if t==&turn_id && id==&item_id && text==&excerpt)));

	qualify_input_check(client, agent).await;

	assert_eq!(
		requests.load(Ordering::Acquire),
		count,
		"native reads, checks and acceptance must not prompt the model"
	);
}

async fn qualify_input_check(client: &AgentClient, agent: &EntityId) {
	let manage = |command| AgentActionDto::ManageWork { agent_id: agent.clone(), command };
	let finish = |work: &str, input_check_ids: Vec<String>| {
		manage(WorkCommand::Complete {
			work_id: work.into(),
			expected_requirements: "r1".into(),
			assessment: WorkAssessment {
				requirements_id: "r1".into(),
				result_ids: vec![work.into()],
				input_check_ids,
				summary: "Confirmed the exact source.".into(),
				limits: "Planning only".into(),
			},
		})
	};

	accepted(
		client,
		manage(WorkCommand::LinkInput {
			id: "needs-source".into(),
			work_id: "review-trip".into(),
			input_work_id: "check-source".into(),
			expected_requirements: "r1".into(),
			expected_input_requirements: "r1".into(),
			required: true,
		}),
		"require-source",
	)
	.await;
	accepted(client, finish("check-source", vec![]), "accept-source").await;

	let id = EntityId::new("review-trip").expect("consumer id");
	let detail = client.work_detail(id.clone()).await.expect("pending input");

	assert_eq!(detail.links[0].state, InputState::Review);
	assert!(detail.input_gates[0].check_id.is_none());

	let command = |feedback_id: Option<&str>| {
		manage(WorkCommand::CheckInput {
			work_id: "review-trip".into(),
			link_id: "needs-source".into(),
			expected_requirements: "r1".into(),
			expected_input_requirements: "r1".into(),
			evidence: InputEvidence::Result {
				id: "check-source".into(),
				feedback_id: feedback_id.map(str::to_owned),
			},
			assessment: "I checked the original trip source.".into(),
		})
	};

	accepted(client, command(None), "use-source").await;
	accepted(client, command(None), "use-source").await;

	let detail = client.work_detail(id.clone()).await.expect("checked input");

	assert_eq!(detail.input_checks.len(), 1);
	assert_eq!(detail.links[0].state, InputState::Checked);

	let check = detail.input_checks[0].id.clone();

	assert!(matches!(
		client
			.execute(
				finish("review-trip", vec![]),
				IdempotencyKey::new("missing-check").expect("test key")
			)
			.await
			.expect("stale form"),
		AgentCommandResponse::Rejected { .. }
	));

	accepted(client, finish("review-trip", vec![check.clone()]), "accept-trip").await;

	let detail = client.work_detail(id.clone()).await.expect("accepted outcome");

	assert_eq!(detail.works[0].state, WorkState::Completed);
	assert_eq!(detail.acceptances[0].assessment.input_check_ids, vec![check.clone()]);

	let correction = timetable_correction();

	accepted(
		client,
		manage(WorkCommand::RecordFeedback { entry: correction }),
		"correct-timetable",
	)
	.await;

	let pending = client.work_detail(id.clone()).await.expect("corrected input");

	assert_eq!(pending.links[0].state, InputState::Review);
	assert_eq!(pending.links[0].changed_feedback_id.as_deref(), Some("new-timetable"));
	assert_eq!(pending.acceptances, detail.acceptances);
	assert!(matches!(
		client
			.execute(command(None), IdempotencyKey::new("old-timetable").expect("test key"))
			.await
			.expect("unchecked correction"),
		AgentCommandResponse::Rejected { .. }
	));

	accepted(client, command(Some("new-timetable")), "recheck-source").await;

	let updated = client.work_detail(id).await.expect("confirmed correction");

	assert_eq!(updated.works[0].state, WorkState::Completed);
	assert_eq!(updated.acceptances, detail.acceptances);
	assert_eq!(updated.links[0].state, InputState::Checked);
	assert_eq!(updated.input_checks.len(), 2);
	assert_ne!(updated.input_checks[0].id, check);
	assert_eq!(updated.input_checks[1].id, check);
}

async fn qualify_prompt_selection(
	client: &AppServerClient,
	thread: &str,
	requests: &std::sync::atomic::AtomicUsize,
) {
	let headers = client.thread_turns_since(thread, None).await.expect("native turn headers");
	let latest = headers.last().expect("latest turn")["id"].as_str().expect("latest id");

	for header in [headers.first().expect("first turn"), headers.last().expect("last turn")] {
		let turn = header["id"].as_str().expect("turn id");
		let items = client.thread_read_turn_items(thread, turn).await.expect("native turn items");
		let input = items
			.as_array()
			.expect("items")
			.iter()
			.find(|item| item["type"] == "userMessage")
			.expect("first input");
		let item = input["id"].as_str().expect("input id");
		let selected = client
			.prompt_edit_candidate(thread, turn, item)
			.await
			.expect("native selection")
			.expect("editable first input");

		assert_eq!(selected.thread_id, thread);
		assert_eq!(selected.before_turn_id, turn);
		assert_eq!(selected.item_id, item);
		assert_eq!(selected.latest_turn_id, latest);
		assert_eq!(serde_json::Value::Array(selected.content), input["content"]);
		assert!(selected.guard.is_live());
	}

	assert_eq!(requests.load(Ordering::Acquire), 9, "prompt selection is read-only");
	assert_eq!(
		client.thread_latest_turn_id(thread).await.expect("unchanged native history").as_deref(),
		Some(latest)
	);
}

async fn qualify_desktop_recap(
	client: &AgentClient,
	_store: &SqliteStore,
	home: &Path,
	work: &EntityId,
) -> usize {
	let Some(binary) = env::var_os("DECODEX_TEST_RECAP_GUI_BINARY") else {
		return 0;
	};

	assert!(std::path::Path::new(&binary).is_absolute());

	let screenshot = home.join("automatic-recap.png");
	let log = home.join("automatic-recap-capture.log");
	let stdout = File::create(&log).expect("capture diagnostics");
	let stderr = stdout.try_clone().expect("shared capture log");
	let proxy = if env::var("DECODEX_TEST_RECAP_LOST_REPLY").as_deref() == Ok("1") {
		Some(Proxy::start(home).await)
	} else {
		None
	};
	let capture_root =
		proxy.as_ref().map_or_else(|| home.join("product"), |proxy| proxy.root.clone());
	let mut child = Command::new(binary)
		.env("DECODEX_VISUAL_AGENT_ROOT", capture_root)
		.env("DECODEX_VISUAL_AGENT_WORK", work.as_str())
		.env("DECODEX_VISUAL_AUTO_RECAP", "1")
		.env("DECODEX_VISUAL_OUTPUT", &screenshot)
		.stdout(stdout)
		.stderr(stderr)
		.kill_on_drop(true)
		.spawn()
		.expect("desktop capture process");

	fs::write(home.join("automatic-recap.pid"), child.id().expect("child PID").to_string())
		.expect("child identity");

	let status = time::timeout(Duration::from_secs(30), child.wait())
		.await
		.expect("bounded desktop capture")
		.expect("desktop capture exit");

	assert!(status.success(), "desktop capture failed; inspect {}", log.display());

	let evidence: serde_json::Value = serde_json::from_slice(
		&fs::read(screenshot.with_extension("recap.json")).expect("desktop evidence"),
	)
	.expect("desktop JSON");

	assert_eq!(evidence["automatic"], true);
	assert_eq!(evidence["state"]["phase"], "ready");
	assert_eq!(evidence["completed_turns"].as_array().expect("native progress").len(), 3);

	let ready = client.recap(work.clone()).await.expect("public automatic result");

	assert_eq!(serde_json::to_value(ready).expect("result JSON"), evidence["state"]);

	if let Some(proxy) = &proxy {
		proxy.verify(&evidence["state"]["request_id"], home);
	}

	assert!(screenshot.is_file());

	1
}

async fn qualify_completed_progress(
	client: &AgentClient,
	work: &EntityId,
	thread: &str,
	account: &AccountId,
	requests: &std::sync::atomic::AtomicUsize,
) {
	for index in 1..=8 {
		accepted(
			client,
			AgentActionDto::Send {
				root_id: work.clone(),
				text: HistoryText::new(format!("Validate step {index}; do not install."))
					.expect("input"),
			},
			&format!("progress-{index}"),
		)
		.await;

		assert_eq!(settled(client).await, thread);
	}

	assert_eq!(requests.load(Ordering::Acquire), 9, "only parent turns inferred");

	let mut cursor = None;
	let mut completed = BTreeSet::new();
	let mut seen = BTreeSet::new();
	let mut pages = 0;

	loop {
		let result = client
			.timeline(work.clone(), EntityId::new(thread).expect("thread"), cursor)
			.await
			.expect("native progress query");
		let AgentTimelineResult::Available { work_id, account_id, page } = result else {
			panic!("native progress unavailable: {result:?}")
		};

		assert_eq!(&work_id, work);
		assert_eq!(account_id.as_str(), account.as_str());
		assert_eq!(page.thread_id, thread);

		for entry in page.entries {
			if let AgentTimelineContent::TurnBoundary {
				turn_id,
				completed: true,
				status: Some(status),
				..
			} = entry.content
			{
				assert_eq!(status, "completed");

				completed.insert(turn_id);
			}
		}

		pages += 1;

		let Some(next) = page.next_cursor else { break };

		assert!(pages < 8 && seen.insert(next.clone()), "bounded distinct cursors");

		cursor = Some(WireText::new(next).expect("cursor"));
	}

	assert!(pages >= 2, "qualify native pagination");
	assert_eq!(completed.len(), 9, "exact successful turn identities");
	assert!(matches!(
		client
			.timeline(work.clone(), EntityId::new("other-thread").expect("other identity"), None)
			.await
			.expect("wrong binding read"),
		AgentTimelineResult::Unavailable
	));
	assert_eq!(requests.load(Ordering::Acquire), 9, "progress reads must not infer");
}

async fn accepted(client: &AgentClient, action: AgentActionDto, key: &str) -> EntityId {
	let response = client
		.execute(action, IdempotencyKey::new(key).expect("command key"))
		.await
		.expect("public command response");
	let AgentCommandResponse::Accepted { work_id } = response else {
		panic!("expected public command acceptance, received {response:?}");
	};

	work_id
}

async fn settled(client: &AgentClient) -> String {
	loop {
		if let AgentSnapshotResult::Available(snapshot) =
			client.query().await.expect("public snapshot")
			&& let Some(work) = snapshot.work_items.iter().find(|w| w.id == "recap-root")
			&& !snapshot
				.pending_events
				.iter()
				.any(|e| e.work_item_id == "recap-root" && e.event_kind == "user_message")
			&& work.dispatch_state == AgentDispatchStateDto::Idle
			&& let Some(thread) = &work.codex_thread_id
		{
			return thread.clone();
		}

		time::sleep(Duration::from_millis(20)).await;
	}
}

async fn wait_phase(client: &AgentClient, work: &EntityId, phase: TaskRecapPhase) {
	loop {
		let state = client.recap(work.clone()).await.expect("public recap status");

		if state.phase == phase {
			return;
		}

		assert_ne!(state.phase, TaskRecapPhase::Failed, "native recap failed: {state:?}");

		time::sleep(Duration::from_millis(20)).await;
	}
}

async fn prepare_voice_call(
	client: &AgentClient,
	runtime: &ConversationRuntime,
	store: &SqliteStore,
	work: &EntityId,
	thread: &str,
	baseline: Option<String>,
) {
	let (generation, _, _, _) = runtime.agent_usage_source().await.expect("voice source");

	store
		.begin_agent_voice_call(AgentVoiceCall {
			session_id: "recap-voice".into(),
			work_id: work.as_str().into(),
			thread_id: thread.into(),
			generation_id: generation.as_str().into(),
			baseline_turn_id: baseline.clone(),
		})
		.await
		.expect("authorized voice call");

	for sequence in 1..=35 {
		let text = if sequence == 35 {
			"Spoken fixture correction: keep deployment paused.".into()
		} else {
			format!("Earlier spoken sentence {sequence}")
		};

		store
			.record_agent_voice_transcript(
				"recap-voice".into(),
				sequence,
				"user".into(),
				text,
				true,
			)
			.await
			.expect("visible voice input");
	}

	let history = store
		.read_agent_voice_history(work.as_str().into(), thread.into())
		.await
		.expect("voice source read");

	assert_eq!(history.calls.len(), 1);
	assert_eq!(history.calls[0].entries.len(), 32);
	assert_eq!(history.calls[0].entries[0].sequence, 4);
	assert_eq!(history.calls[0].entries[31].sequence, 35);
	assert_eq!(history.calls[0].baseline_turn_id, baseline);
	assert!(history.truncated);
	assert_eq!(history.revision.open_calls, 1);
	assert!(
		store
			.read_agent_voice_history(work.as_str().into(), "another-thread".into())
			.await
			.expect("other source")
			.calls
			.is_empty()
	);

	let response = client
		.execute(
			AgentActionDto::GenerateRecap {
				work_id: work.clone(),
				thread_id: WireText::new(thread).expect("thread"),
			},
			IdempotencyKey::new("recap-during-voice").expect("key"),
		)
		.await
		.expect("voice overlap response");

	assert!(matches!(response, AgentCommandResponse::Rejected { .. }));

	store.close_agent_voice_call("recap-voice".into()).await.expect("voice call closed");
}

async fn qualify_prompt_media_directory(
	client: &AgentClient,
	work_id: &EntityId,
	thread_id: &WireText,
) {
	let relative = PromptDraft::new(vec![
		serde_json::json!({"type":"localImage","path":"images/photo.png","detail":"original"}),
	])
	.expect("native recap fixture");
	let resolved = client
		.resolve_prompt_media(work_id.clone(), thread_id.clone(), &relative)
		.await
		.expect("owned native directory");

	assert_eq!(
		resolved.parts()[0]["path"],
		fixture_working_directory()
			.join("images/photo.png")
			.to_str()
			.expect("native recap fixture")
	);
	assert!(
		client
			.resolve_prompt_media(
				work_id.clone(),
				WireText::new("foreign-thread").expect("native recap fixture"),
				&relative
			)
			.await
			.is_err()
	);
}

async fn qualify_native_prompt_revert(
	store: &SqliteStore,
	native: &AppServerClient,
	work: &str,
	thread: &str,
	requests: &std::sync::atomic::AtomicUsize,
	client: &AgentClient,
	home: &Path,
) {
	let before = inspect_prompt_permissions(native, thread).await;
	let headers = native.thread_turns_since(thread, None).await.expect("all native turns");
	let selected = headers.last().expect("last input")["id"].as_str().expect("turn id");
	let items = native.thread_read_turn_items(thread, selected).await.expect("native input");
	let input = items
		.as_array()
		.expect("items")
		.iter()
		.find(|i| i["type"] == "userMessage")
		.expect("input");
	let work_id = EntityId::new(work).expect("work");
	let thread_id = WireText::new(thread).expect("thread");

	accepted(
		client,
		AgentActionDto::PreparePromptEdit {
			work_id: work_id.clone(),
			thread_id: thread_id.clone(),
			turn_id: WireText::new(selected).expect("turn"),
			item_id: WireText::new(input["id"].as_str().expect("input id")).expect("item"),
		},
		"installed-edit-review",
	)
	.await;

	let (review, content) =
		client.prompt_edit(work_id.clone(), thread_id.clone()).await.expect("public review");

	assert_eq!(review.phase, decodex_protocol::PromptEditPhase::Review);

	let content = content.expect("canonical input");

	assert_eq!(content, input["content"].as_array().expect("canonical content").clone());

	let token = review.evidence.expect("review evidence").review_token;
	let count = requests.load(Ordering::Acquire);

	for key in ["installed-edit-confirm", "installed-edit-confirm-readback"] {
		accepted(
			client,
			AgentActionDto::ConfirmPromptEdit {
				work_id: work_id.clone(),
				thread_id: thread_id.clone(),
				review_token: token.clone(),
			},
			key,
		)
		.await;
	}

	let (status, restored) =
		client.prompt_edit(work_id.clone(), thread_id.clone()).await.expect("public receipt");

	assert_eq!(status.phase, decodex_protocol::PromptEditPhase::Applied);
	assert_eq!(restored.as_ref(), Some(&content));

	let retained = native.thread_turns_since(thread, None).await.expect("retained history");

	assert_eq!(
		retained.iter().map(|t| t["id"].clone()).collect::<Vec<_>>(),
		headers[..headers.len() - 1].iter().map(|t| t["id"].clone()).collect::<Vec<_>>()
	);

	let after = native
		.request("thread/resume", serde_json::json!({"threadId":thread,"excludeTurns":true}))
		.await
		.expect("retained settings");

	assert_preserved_native_settings(&before, &after);

	assert_eq!(
		requests.load(Ordering::Acquire),
		count,
		"revert must not infer or send the restored draft"
	);
	assert!(
		store.begin_agent_dispatch(work.into()).await.is_err(),
		"desktop draft handback remains required"
	);

	accepted(
		client,
		AgentActionDto::RecoverPromptEdit {
			work_id: work_id.clone(),
			thread_id: thread_id.clone(),
		},
		"installed-edit-recover",
	)
	.await;

	let receipt_id = status
		.evidence
		.as_ref()
		.expect("native recap fixture")
		.receipt_id
		.expect("native recap fixture");

	qualify_prompt_acknowledgement(client, status, &content, home).await;

	assert_eq!(requests.load(Ordering::Acquire), count, "acknowledgement must not send the draft");

	qualify_prompt_media_directory(client, &work_id, &thread_id).await;

	assert_eq!(requests.load(Ordering::Acquire), count, "media directory queries do not infer");

	qualify_canonical_prompt_send(client, native, work_id, thread_id, receipt_id, requests).await;
}

async fn inspect_prompt_permissions(native: &AppServerClient, thread: &str) -> serde_json::Value {
	native
		.request(
			"thread/settings/update",
			serde_json::json!({"threadId":thread,"approvalsReviewer":"auto_review"}),
		)
		.await
		.expect("select the native reviewer before revert");

	let before = native
		.request("thread/resume", serde_json::json!({"threadId":thread,"excludeTurns":true}))
		.await
		.expect("native settings");

	assert_eq!(before["approvalsReviewer"], "auto_review");

	before
}

async fn qualify_prompt_acknowledgement(
	client: &AgentClient,
	status: PromptEditStatus,
	content: &[serde_json::Value],
	home: &Path,
) {
	let evidence = status.evidence.expect("edit receipt");
	let draft = home.join("saved-canonical-prompt.json");

	fs::write(&draft, serde_json::to_vec(content).expect("canonical bytes"))
		.expect("save client draft");
	File::open(&draft).expect("saved draft").sync_all().expect("durable client draft");
	File::open(home).expect("fixture directory").sync_all().expect("durable draft entry");

	let saved: Vec<serde_json::Value> =
		serde_json::from_slice(&fs::read(&draft).expect("saved bytes"))
			.expect("saved canonical input");

	assert_eq!(saved, content);

	let receipt_id = evidence.receipt_id.expect("durable receipt");

	for (id, key) in [
		(receipt_id + 1, "wrong-draft-receipt"),
		(receipt_id, "draft-saved"),
		(receipt_id, "draft-saved-readback"),
	] {
		let result = client
			.execute(
				AgentActionDto::AcknowledgePromptEditDraft {
					work_id: status.work_id.clone(),
					thread_id: status.thread_id.clone(),
					receipt_id: id,
					review_token: evidence.review_token.clone(),
				},
				IdempotencyKey::new(key).expect("key"),
			)
			.await
			.expect("ack response");

		assert_eq!(matches!(result, AgentCommandResponse::Accepted { .. }), id == receipt_id);
	}

	let (restored, _) =
		client.prompt_edit(status.work_id, status.thread_id).await.expect("released receipt");

	assert_eq!(restored.phase, decodex_protocol::PromptEditPhase::Restored);
}

async fn qualify_canonical_prompt_send(
	client: &AgentClient,
	native: &AppServerClient,
	work_id: EntityId,
	thread_id: WireText,
	receipt_id: i64,
	requests: &std::sync::atomic::AtomicUsize,
) {
	let text = format!("Edited canonical input: {} END-OF-FULL-INPUT", "x".repeat(70_000));
	let input =
		PromptDraft::new(vec![serde_json::json!({"type":"text","text":text})]).expect("full input");
	let execution = AgentExecutionOverrides::default();
	let count = requests.load(Ordering::Acquire);

	client
		.preflight_prompt_input(work_id.clone(), thread_id.clone(), &input, &execution)
		.await
		.expect("native envelope preflight");

	let upload = PromptInputUpload {
		work_id: work_id.clone(),
		thread_id: thread_id.clone(),
		edit_receipt_id: receipt_id,
		upload_id: IdempotencyKey::new("installed-native-edited-input")
			.expect("native recap fixture"),
		sha256: input.fingerprint().expect("native recap fixture"),
		total_bytes: serde_json::to_vec(&input).expect("native recap fixture").len() as u64,
	};
	let input_id =
		client.stage_prompt_input(upload.clone(), &input).await.expect("durable multichunk input");

	assert_eq!(
		client.stage_prompt_input(upload.clone(), &input).await.expect("native recap fixture"),
		input_id
	);
	assert_eq!(requests.load(Ordering::Acquire), count, "staging must not submit input");

	let identity = PromptInputSendIdentity {
		work_id: work_id.clone(),
		thread_id: thread_id.clone(),
		edit_receipt_id: receipt_id,
		send: PromptInputSend {
			input_id,
			sha256: upload.sha256.clone(),
			command_key: IdempotencyKey::new("installed-edited-send")
				.expect("native recap fixture"),
			execution: execution.clone(),
		},
	};

	assert!(
		client
			.prompt_input_send_status(identity.clone())
			.await
			.expect("native recap fixture")
			.accepted_event_id
			.is_none()
	);

	accepted(
		client,
		AgentActionDto::SendPromptInput {
			work_id,
			thread_id: thread_id.clone(),
			input_id,
			edit_receipt_id: receipt_id,
			sha256: upload.sha256,
			execution,
		},
		"installed-edited-send",
	)
	.await;

	let accepted = client
		.prompt_input_send_status(identity.clone())
		.await
		.expect("native recap fixture")
		.accepted_event_id
		.expect("exact queue receipt");

	assert_eq!(settled(client).await, thread_id.as_str());
	assert_eq!(
		requests.load(Ordering::Acquire),
		count + 1,
		"one explicit send performs one native turn"
	);

	let turn = native
		.thread_latest_turn_id(thread_id.as_str())
		.await
		.expect("native recap fixture")
		.expect("native recap fixture");
	let items = native
		.thread_read_turn_items(thread_id.as_str(), &turn)
		.await
		.expect("native recap fixture");
	let user = items
		.as_array()
		.expect("native recap fixture")
		.iter()
		.find(|item| item["type"] == "userMessage")
		.expect("new native input");

	assert_eq!(
		user["content"][0]["text"], text,
		"full canonical input must reach native history without preview truncation"
	);
	assert_eq!(
		client
			.prompt_input_send_status(identity)
			.await
			.expect("native recap fixture")
			.accepted_event_id,
		Some(accepted)
	);
	assert_eq!(requests.load(Ordering::Acquire), count + 1, "receipt readback must not replay");
}

async fn qualify_summary_read(
	native: &AppServerClient,
	thread: &str,
	requests: &std::sync::atomic::AtomicUsize,
) {
	let count = requests.load(Ordering::Acquire);
	let before = native.thread_latest_turn_id(thread).await.expect("parent before summary");
	let summary =
		native.thread_history_summary(thread, 100).await.expect("installed native summary");

	assert_eq!(summary["threadId"], thread);
	assert!(summary.get("nextCursor").is_none());

	let turns = summary["turns"].as_array().expect("summary turns");

	assert!(!turns.is_empty());
	assert!(turns.iter().all(|turn| turn["itemsView"] == "summary"));
	assert!(
		turns
			.iter()
			.flat_map(|turn| turn["items"].as_array().expect("items"))
			.any(|item| item["type"] == "userMessage")
	);
	assert!(
		turns
			.iter()
			.flat_map(|turn| turn["items"].as_array().expect("items"))
			.any(|item| item["type"] == "agentMessage")
	);
	assert_eq!(native.thread_latest_turn_id(thread).await.expect("parent after summary"), before);
	assert_eq!(requests.load(Ordering::Acquire), count, "summary display must not infer");
}
