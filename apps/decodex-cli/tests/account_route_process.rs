//! Process-level Codex account switching over the production service composition root.

#![cfg(all(target_os = "macos", feature = "process-acceptance-fixture", debug_assertions))]
#![allow(unused_crate_dependencies)]

use std::{
	collections::VecDeque,
	env,
	fs::{self, Permissions},
	io::{BufRead as _, BufReader, ErrorKind, Read as _, Write as _},
	net::{TcpListener, TcpStream},
	os::unix::fs::{MetadataExt as _, PermissionsExt as _},
	path::{Path, PathBuf},
	process::{Child, Command, Stdio},
	sync::{
		Arc, Mutex,
		atomic::{AtomicBool, Ordering},
		mpsc,
	},
	thread::{self, JoinHandle},
	time::{Duration, SystemTime, UNIX_EPOCH},
};

use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use rusqlite::Connection;
use serde_json::Value;
use tempfile::TempDir;
use tokio::time;

use decodex_core::{AccountId, AccountRoutingControl, AccountSelectionMode, DecodexRoot};
use decodex_database::SqliteStore;
use decodex_protocol::{
	AccountClient, AccountCommandRejectionDto, AccountCommandResponse, AccountDto,
	AccountInspectResult, ClientProfile, CodexAuthProjectionResult, CommandError, CommandPayload,
	DeferredCodexAccountSwitchDto, DeferredCodexAccountSwitchState, EntityId, EntityRevision,
	IdempotencyKey, ResultPayload, WireText,
};
use decodex_runtime::{HostCredentialStore as _, SqliteCredentialStore};

const READY_LINE: &str = "decodex serving WebSocket /v1/ws over same-UID local transport";
const ACCOUNT_A: &str = "21000000-0000-4000-8000-0000000000a1";
const ACCOUNT_B: &str = "21000000-0000-4000-8000-0000000000b1";
const PROVIDER_A: &str = "process-fixture-provider-a";
const PROVIDER_B: &str = "process-fixture-provider-b";

struct Fixture {
	_home: TempDir,
	home: PathBuf,
	root: DecodexRoot,
	expires_at_seconds: i64,
}
impl Fixture {
	fn new() -> Self {
		let temporary = tempfile::tempdir().expect("create owner-private process fixture");
		let home = temporary.path().canonicalize().expect("canonicalize process fixture");
		let root = DecodexRoot::from_home(&home).expect("type process fixture root");
		let paths = root.paths();

		fs::create_dir(paths.root().as_path()).expect("create process fixture root");
		fs::create_dir(paths.server_dir()).expect("create process fixture server directory");
		fs::create_dir(home.join(".codex")).expect("create process fixture Codex directory");

		for directory in
			[paths.root().as_path(), paths.server_dir().as_path(), &home.join(".codex")]
		{
			fs::set_permissions(directory, Permissions::from_mode(0o700))
				.expect("scope process fixture directory");
		}

		fs::write(
			paths.config_file(),
			format!(
				r#"version = 1
active_profile = "local"

[profiles.local]
kind = "local"
policy = "same_uid"
service_owner_uid = {}

[cache]
max_entries = 16
max_bytes = 1048576
max_entry_bytes = 65536
"#,
				fs::metadata(paths.root().as_path()).expect("read fixture root metadata").uid(),
			),
		)
		.expect("write process fixture config");
		fs::set_permissions(paths.config_file(), Permissions::from_mode(0o600))
			.expect("scope process fixture config");

		let expires_at_seconds = SystemTime::now()
			.duration_since(UNIX_EPOCH)
			.expect("fixture clock after epoch")
			.as_secs()
			.saturating_add(86_400)
			.try_into()
			.expect("fixture expiry fits i64");

		Self { _home: temporary, home, root, expires_at_seconds }
	}

	fn home(&self) -> &Path {
		&self.home
	}

	fn client(&self) -> AccountClient {
		let profile = ClientProfile::load(self.root.as_path(), None)
			.expect("load isolated daemon client profile");

		AccountClient::new(profile)
	}

	fn codex_running_marker(&self) -> PathBuf {
		self.home.join("codex-running.marker")
	}

	fn set_codex_running(&self, running: bool) {
		let marker = self.codex_running_marker();

		if running {
			fs::write(marker, b"running").expect("create Codex-running fixture marker");
		} else {
			fs::remove_file(marker).expect("remove Codex-running fixture marker");
		}
	}

	fn tokens(&self, provider: &str, suffix: &str) -> TokenFixture {
		TokenFixture {
			provider: provider.to_owned(),
			email: format!("{suffix}@example.test"),
			expires_at_micros: self
				.expires_at_seconds
				.checked_mul(1_000_000)
				.expect("fixture expiry micros fit i64"),
			access_token: jwt(
				serde_json::json!({"exp": self.expires_at_seconds, "fixture": suffix}),
			),
			refresh_token: format!("process-fixture-refresh-{suffix}"),
			id_token: jwt(serde_json::json!({
				"email": format!("{suffix}@example.test"),
				"https://api.openai.com/auth": {
					"chatgpt_account_id": provider,
					"chatgpt_plan_type": "pro"
				}
			})),
		}
	}

	fn write_shared_auth(&self, tokens: &TokenFixture) {
		let path = self.home.join(".codex/auth.json");

		write_private_json(&path, &tokens.shared_auth());
	}

	fn auth_bytes(&self) -> Vec<u8> {
		fs::read(self.home.join(".codex/auth.json")).expect("read isolated shared auth bytes")
	}

	fn write_import(&self, name: &str, tokens: &TokenFixture) -> PathBuf {
		let path = self.home.join(name);

		write_private_json(&path, &tokens.versioned_import());

		path
	}

	async fn assert_exact_readback(
		&self,
		account: &str,
		provider: &str,
		tokens: &TokenFixture,
		expected_account_revision: EntityRevision,
	) {
		let store = SqliteStore::open(&self.root.paths()).expect("open exact readback store");
		let account_id = AccountId::new(account).expect("type fixture account ID");
		let rows = store
			.read_account_registry(Some(&account_id), 1)
			.await
			.expect("read exact account row");

		assert!(rows.len() == 1, "exact account row must exist");

		let row = &rows[0];

		assert!(
			row.revision == i64::try_from(expected_account_revision.0).expect("revision fits i64"),
			"SQLite account revision must match the terminal switch result"
		);

		let binding = row.credential.as_ref().expect("account must retain a binding");

		assert!(
			binding.provider.account_id() == provider,
			"SQLite provider identity must be exact"
		);

		let stored = SqliteCredentialStore::new(store.clone())
			.read_exact(&account_id, binding)
			.expect("read exact SQLite credential binding");

		assert!(
			stored.bundle().access_token() == tokens.access_token,
			"SQLite access credential must match the scripted successor"
		);
		assert!(
			stored.bundle().refresh_token() == Some(tokens.refresh_token.as_str()),
			"SQLite refresh credential must match the scripted successor"
		);
		assert!(
			stored.bundle().id_token() == Some(tokens.id_token.as_str()),
			"SQLite identity credential must match the scripted successor"
		);

		let routing =
			store.read_account_routing_control().await.expect("read exact SQLite routing control");

		assert_eq!(routing.mode, AccountSelectionMode::Balanced);

		let auth: Value = serde_json::from_slice(
			&fs::read(self.home.join(".codex/auth.json")).expect("read isolated shared auth"),
		)
		.expect("decode isolated shared auth");

		assert!(
			auth.pointer("/tokens/account_id").and_then(Value::as_str) == Some(provider),
			"shared-auth provider identity must be exact"
		);
		assert!(
			auth.pointer("/tokens/access_token").and_then(Value::as_str)
				== Some(tokens.access_token.as_str()),
			"shared-auth access credential must match SQLite"
		);
		assert!(
			auth.pointer("/tokens/refresh_token").and_then(Value::as_str)
				== Some(tokens.refresh_token.as_str()),
			"shared-auth refresh credential must match SQLite"
		);
		assert!(
			auth.pointer("/tokens/id_token").and_then(Value::as_str)
				== Some(tokens.id_token.as_str()),
			"shared-auth identity credential must match SQLite"
		);
	}

	async fn auth_and_routing_snapshot(&self) -> (Vec<u8>, AccountRoutingControl) {
		let auth = self.auth_bytes();
		let routing = self.routing_control().await;

		(auth, routing)
	}

	async fn routing_control(&self) -> AccountRoutingControl {
		let store = SqliteStore::open(&self.root.paths()).expect("open routing snapshot store");

		store.read_account_routing_control().await.expect("read routing snapshot")
	}

	fn seed_legacy_fixed_account(&self, account: &str) {
		let db = Connection::open(self.root.paths().product_database_file())
			.expect("open isolated routing database");

		assert_eq!(
			db.execute(
				"UPDATE account_routing_control
				 SET mode = 'fixed', fixed_account_id = ?1, revision = revision + 1
				 WHERE singleton = 1",
				[account],
			)
			.expect("seed the fixed routing control"),
			1,
		);
	}

	fn credential_bytes(&self, account: &str) -> Vec<u8> {
		let connection = Connection::open(self.root.paths().product_database_file())
			.expect("open isolated credential database");

		connection
			.query_row(
				"SELECT payload FROM account_credentials WHERE account_id = ?1",
				[account],
				|row| row.get(0),
			)
			.expect("read exact credential payload bytes")
	}
}

#[derive(Clone)]
struct TokenFixture {
	provider: String,
	email: String,
	expires_at_micros: i64,
	access_token: String,
	refresh_token: String,
	id_token: String,
}
impl TokenFixture {
	fn shared_auth(&self) -> Value {
		serde_json::json!({
			"auth_mode": "chatgpt",
			"OPENAI_API_KEY": null,
			"tokens": {
				"id_token": self.id_token,
				"access_token": self.access_token,
				"refresh_token": self.refresh_token,
				"account_id": self.provider,
			},
			"last_refresh": "2026-01-01T00:00:00Z",
		})
	}

	fn versioned_import(&self) -> Value {
		serde_json::json!({
			"schema": "decodex/account-credential-import/1",
			"provider": "chatgpt",
			"provider_account_id": self.provider,
			"provider_email": self.email,
			"access_token": self.access_token,
			"refresh_token": self.refresh_token,
			"id_token": self.id_token,
			"plan_type": "pro",
			"token_type": "bearer",
			"access_token_expires_at_unix_micros": self.expires_at_micros,
		})
	}

	fn refresh_response(&self) -> Value {
		serde_json::json!({
			"id_token": self.id_token,
			"access_token": self.access_token,
			"refresh_token": self.refresh_token,
			"token_type": "bearer",
			"expires_in": 86_400,
		})
	}

	fn secret_values(self) -> [String; 3] {
		[self.access_token, self.refresh_token, self.id_token]
	}
}

struct RefreshServer {
	endpoint: String,
	stop: Arc<AtomicBool>,
	thread: JoinHandle<()>,
}
impl RefreshServer {
	fn start(script: Vec<(String, TokenFixture)>) -> Self {
		let listener = TcpListener::bind("127.0.0.1:0").expect("bind loopback refresh fixture");

		listener.set_nonblocking(true).expect("make refresh fixture nonblocking");

		let endpoint = format!(
			"http://127.0.0.1:{}/oauth/token",
			listener.local_addr().expect("read refresh fixture address").port()
		);
		let stop = Arc::new(AtomicBool::new(false));
		let thread_stop = Arc::clone(&stop);
		let thread = thread::spawn(move || {
			let mut script = VecDeque::from(script);

			while !thread_stop.load(Ordering::Acquire) {
				match listener.accept() {
					Ok((stream, _)) => serve_refresh(stream, &mut script),
					Err(error) if error.kind() == ErrorKind::WouldBlock => {
						thread::sleep(Duration::from_millis(10));
					},
					Err(_) => panic!("loopback refresh fixture failed"),
				}
			}

			assert!(script.is_empty(), "all scripted refreshes must be consumed");
		});

		Self { endpoint, stop, thread }
	}

	fn endpoint(&self) -> &str {
		&self.endpoint
	}

	fn finish(self) {
		self.stop.store(true, Ordering::Release);
		self.thread.join().expect("join loopback refresh fixture");
	}
}

struct RunningDaemon {
	child: Child,
	stdout: Arc<Mutex<Vec<u8>>>,
	stderr: Arc<Mutex<Vec<u8>>>,
	readers: Vec<JoinHandle<()>>,
}
impl RunningDaemon {
	fn start(home: &Path, refresh_endpoint: &str, codex_running_marker: PathBuf) -> Self {
		let mut child = Command::new(env!("CARGO_BIN_EXE_decodex"))
			.arg("serve")
			.env("HOME", home)
			.env("DECODEX_PROCESS_TEST_REFRESH_ENDPOINT", refresh_endpoint)
			.env("DECODEX_PROCESS_TEST_CODEX_RUNNING_MARKER", codex_running_marker)
			.stdout(Stdio::piped())
			.stderr(Stdio::piped())
			.spawn()
			.expect("start actual daemon process");
		let stdout = Arc::new(Mutex::new(Vec::new()));
		let stderr = Arc::new(Mutex::new(Vec::new()));
		let (ready_sender, ready_receiver) = mpsc::sync_channel(1);
		let stdout_pipe = child.stdout.take().expect("capture daemon stdout");
		let stdout_bytes = Arc::clone(&stdout);
		let stdout_reader = thread::spawn(move || {
			for line in BufReader::new(stdout_pipe).lines() {
				let line = line.expect("read daemon stdout");

				stdout_bytes.lock().expect("lock daemon stdout").extend_from_slice(line.as_bytes());
				stdout_bytes.lock().expect("lock daemon stdout").push(b'\n');

				if line == READY_LINE {
					let _ = ready_sender.send(());
				}
			}
		});
		let stderr_pipe = child.stderr.take().expect("capture daemon stderr");
		let stderr_bytes = Arc::clone(&stderr);
		let stderr_reader = thread::spawn(move || {
			let mut reader = BufReader::new(stderr_pipe);

			reader
				.read_to_end(&mut stderr_bytes.lock().expect("lock daemon stderr"))
				.expect("read daemon stderr");
		});

		if ready_receiver.recv_timeout(Duration::from_secs(30)).is_err() {
			let _ = child.kill();
			let _ = child.wait();

			panic!("actual daemon did not become ready");
		}

		Self { child, stdout, stderr, readers: vec![stdout_reader, stderr_reader] }
	}

	fn stop(mut self) -> Vec<u8> {
		assert!(
			unsafe { libc::kill(self.child.id() as libc::pid_t, libc::SIGTERM) } == 0,
			"signal actual daemon"
		);

		let deadline = std::time::Instant::now() + Duration::from_secs(20);
		let status = loop {
			if let Some(status) = self.child.try_wait().expect("poll daemon exit") {
				break status;
			}

			assert!(
				std::time::Instant::now() < deadline,
				"actual daemon did not stop before deadline"
			);

			thread::sleep(Duration::from_millis(20));
		};

		assert!(status.success(), "actual daemon must stop cleanly");

		for reader in self.readers.drain(..) {
			reader.join().expect("join daemon output reader");
		}

		let mut output = self.stdout.lock().expect("lock final daemon stdout").clone();

		output.extend_from_slice(&self.stderr.lock().expect("lock final daemon stderr"));

		output
	}
}

impl Drop for RunningDaemon {
	fn drop(&mut self) {
		if self.child.try_wait().ok().flatten().is_none() {
			let _ = self.child.kill();
			let _ = self.child.wait();
		}
	}
}

fn serve_refresh(mut stream: TcpStream, script: &mut VecDeque<(String, TokenFixture)>) {
	// macOS can inherit the listener's nonblocking flag on the accepted socket.
	stream.set_nonblocking(false).expect("read complete refresh requests");

	let clone = stream.try_clone().expect("clone refresh fixture stream");
	let mut reader = BufReader::new(clone);
	let mut content_length = None;
	let mut first = true;

	loop {
		let mut line = String::new();

		reader.read_line(&mut line).expect("read refresh request header");

		assert!(!line.is_empty(), "refresh request headers must be complete");

		if first {
			assert!(line.starts_with("POST /oauth/token "), "refresh request path must be exact");

			first = false;
		}
		if line == "\r\n" {
			break;
		}

		if let Some(value) = line.to_ascii_lowercase().strip_prefix("content-length:") {
			content_length = value.trim().parse::<usize>().ok();
		}
	}

	let mut body = vec![0_u8; content_length.expect("refresh request content length")];

	reader.read_exact(&mut body).expect("read refresh request body");

	let request: Value = serde_json::from_slice(&body).expect("decode refresh request");
	let (expected_refresh, response) = script.pop_front().expect("unexpected refresh request");

	assert!(
		request.get("refresh_token").and_then(Value::as_str) == Some(expected_refresh.as_str()),
		"refresh request must use the exact expected credential"
	);

	let body = serde_json::to_vec(&response.refresh_response()).expect("encode refresh response");

	write!(
		stream,
		"HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
		body.len()
	)
	.expect("write refresh response headers");

	stream.write_all(&body).expect("write refresh response body");
}

fn assert_no_credentials(output: &[u8], secrets: &[String]) {
	assert!(
		secrets.iter().all(|secret| !contains_bytes(output, secret.as_bytes())),
		"daemon output must remain credential-negative"
	);
}

fn contains_bytes(haystack: &[u8], needle: &[u8]) -> bool {
	!needle.is_empty() && haystack.windows(needle.len()).any(|window| window == needle)
}

fn write_private_json(path: &Path, value: &Value) {
	fs::write(path, serde_json::to_vec(value).expect("encode private fixture"))
		.expect("write private fixture");
	fs::set_permissions(path, Permissions::from_mode(0o600)).expect("scope private fixture");
}

fn jwt(payload: Value) -> String {
	let header = URL_SAFE_NO_PAD.encode(br#"{"alg":"none","typ":"JWT"}"#);
	let payload = URL_SAFE_NO_PAD.encode(serde_json::to_vec(&payload).expect("encode JWT fixture"));

	format!("{header}.{payload}.fixture")
}

fn entity(value: &str) -> EntityId {
	EntityId::new(value).expect("canonical fixture entity ID")
}

fn idempotency(value: &str) -> IdempotencyKey {
	IdempotencyKey::new(value).expect("bounded fixture idempotency key")
}

fn assert_outputs_have_no_credentials(outputs: [&[u8]; 3], tokens: [TokenFixture; 3]) {
	let secrets = tokens.into_iter().flat_map(TokenFixture::secret_values).collect::<Vec<_>>();

	for output in outputs {
		assert_no_credentials(output, &secrets);
	}
}

fn assert_switch_rejection(response: AccountCommandResponse, expected: AccountCommandRejectionDto) {
	let AccountCommandResponse::Rejected {
		error: CommandError::AccountCommandRejected { rejection, .. },
	} = response
	else {
		panic!("expected the account switch to be rejected");
	};

	assert_eq!(rejection, expected);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn actual_service_switches_codex_sign_in_without_changing_automatic_routing() {
	let fixture = Fixture::new();
	let initial_a = fixture.tokens(PROVIDER_A, "a-initial");
	let mut initial_b = fixture.tokens(PROVIDER_B, "b-initial");

	initial_b.expires_at_micros = 1;
	initial_b.access_token = jwt(serde_json::json!({"exp": 1, "fixture": "b-initial"}));

	let routed_b = fixture.tokens(PROVIDER_B, "b-routed");

	fixture.write_shared_auth(&initial_a);

	let import_a = fixture.write_import("account-a.json", &initial_a);
	let import_b = fixture.write_import("account-b.json", &initial_b);
	let refresh = RefreshServer::start(vec![(initial_b.refresh_token.clone(), routed_b.clone())]);

	fixture.set_codex_running(true);

	let first =
		RunningDaemon::start(fixture.home(), refresh.endpoint(), fixture.codex_running_marker());
	let client = fixture.client();

	import_switch_accounts(import_a, import_b, &client).await;

	let routing = fixture.routing_control().await;

	assert_eq!(routing.mode, AccountSelectionMode::Balanced);

	let routed = route_account(&client, ACCOUNT_A, "process-route-initial-a")
		.await
		.expect("already selected login is idempotent");

	fixture.assert_exact_readback(ACCOUNT_A, PROVIDER_A, &initial_a, routed).await;

	assert_route_blocked_while_codex_runs(&fixture, &client).await;

	fixture.set_codex_running(false);

	let routed = route_account(&client, ACCOUNT_B, "process-route-b")
		.await
		.expect("one retry succeeds after Codex exits");

	fixture.assert_exact_readback(ACCOUNT_B, PROVIDER_B, &routed_b, routed).await;

	assert_eq!(fixture.routing_control().await, routing);

	let after_switch = fixture.auth_bytes();

	route_account(&client, ACCOUNT_A, "process-route-initial-a")
		.await
		.expect("a retry can still read the original receipt");

	assert_eq!(fixture.auth_bytes(), after_switch, "replaying a receipt does not switch back");

	let routed = route_account(&client, ACCOUNT_A, "process-route-a")
		.await
		.expect("switching back succeeds without a running Codex process");

	fixture.assert_exact_readback(ACCOUNT_A, PROVIDER_A, &initial_a, routed).await;

	assert_eq!(fixture.routing_control().await, routing, "switching does not change routing");

	let first_output = first.stop();

	fixture.write_shared_auth(&routed_b);

	let interrupted_auth = fixture.auth_bytes();
	let interrupted_credential = fixture.credential_bytes(ACCOUNT_B);
	let restarted =
		RunningDaemon::start(fixture.home(), refresh.endpoint(), fixture.codex_running_marker());

	assert_eq!(fixture.routing_control().await, routing, "startup preserves automatic routing");
	assert_eq!(fixture.auth_bytes(), interrupted_auth, "startup must not rewrite exact auth bytes");
	assert!(
		fixture.credential_bytes(ACCOUNT_B) == interrupted_credential,
		"startup must not rotate or rewrite exact credential bytes"
	);

	let restarted_client = fixture.client();
	let routed = route_account(&restarted_client, ACCOUNT_B, "process-route-b-after-restart")
		.await
		.expect("selecting the same Codex sign-in after restart succeeds");

	fixture.assert_exact_readback(ACCOUNT_B, PROVIDER_B, &routed_b, routed).await;

	let restarted_output = restarted.stop();

	fixture.seed_legacy_fixed_account(ACCOUNT_A);

	let balanced_auth = fixture.auth_bytes();
	let balanced_credential = fixture.credential_bytes(ACCOUNT_B);
	let balanced =
		RunningDaemon::start(fixture.home(), refresh.endpoint(), fixture.codex_running_marker());

	assert_eq!(
		fixture.routing_control().await,
		AccountRoutingControl { revision: routing.revision + 2, ..routing },
		"startup restores automatic selection and keeps the account order",
	);
	assert_eq!(fixture.auth_bytes(), balanced_auth, "balanced startup must not rewrite auth");
	assert!(
		fixture.credential_bytes(ACCOUNT_B) == balanced_credential,
		"balanced startup must not rewrite credentials"
	);

	let balanced_output = balanced.stop();

	refresh.finish();

	assert_outputs_have_no_credentials(
		[&first_output, &restarted_output, &balanced_output],
		[initial_a, initial_b, routed_b],
	);
}

async fn import_switch_accounts(import_a: PathBuf, import_b: PathBuf, client: &AccountClient) {
	import_account(
		client,
		ACCOUNT_A,
		"22000000-0000-4000-8000-0000000000a1",
		"process-import-a",
		&import_a,
	)
	.await;
	import_account(
		client,
		ACCOUNT_B,
		"22000000-0000-4000-8000-0000000000b1",
		"process-import-b",
		&import_b,
	)
	.await;
	wait_for_projection(client, ACCOUNT_A).await;

	let AccountInspectResult::Available(second_account) =
		client.inspect(entity(ACCOUNT_B)).await.expect("inspect the second account")
	else {
		panic!("second account is enrolled");
	};
	let disabled = client
		.execute(
			CommandPayload::SetAccountEnabled { account_id: entity(ACCOUNT_B), enabled: false },
			Some(second_account.account_revision),
			idempotency("disable-b-for-decodex"),
		)
		.await
		.expect("disable the second account");

	assert!(matches!(
		disabled,
		AccountCommandResponse::Applied { result, .. }
			if matches!(result.as_ref(), ResultPayload::AccountChanged { account } if !account.enabled)
	));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn deferred_sign_in_survives_restart_and_respects_exact_cancel() {
	let fixture = Fixture::new();
	let source = fixture.tokens(PROVIDER_A, "queued-source");
	let target = fixture.tokens(PROVIDER_B, "queued-target");

	fixture.write_shared_auth(&source);
	fixture.set_codex_running(true);

	let refresh = RefreshServer::start(vec![]);
	let daemon =
		RunningDaemon::start(fixture.home(), refresh.endpoint(), fixture.codex_running_marker());
	let client = fixture.client();

	for (account, operation, request, tokens) in [
		(ACCOUNT_A, "22000000-0000-4000-8000-0000000000a1", "queued-import-a", &source),
		(ACCOUNT_B, "22000000-0000-4000-8000-0000000000b1", "queued-import-b", &target),
	] {
		import_account(
			&client,
			account,
			operation,
			request,
			&fixture.write_import(request, tokens),
		)
		.await;
	}

	wait_for_projection(&client, ACCOUNT_A).await;

	let auth_and_routing = fixture.auth_and_routing_snapshot().await;

	verify_deferred_sign_in(&client).await;

	let expected = Some(DeferredCodexAccountSwitchDto {
		account_id: entity(ACCOUNT_B),
		request_id: idempotency("queued-latest"),
		state: DeferredCodexAccountSwitchState::Waiting,
	});

	assert_eq!(client.deferred_codex_account_switch().await.unwrap(), expected);
	assert_eq!(fixture.auth_and_routing_snapshot().await, auth_and_routing);

	let first_output = daemon.stop();
	let restarted =
		RunningDaemon::start(fixture.home(), refresh.endpoint(), fixture.codex_running_marker());

	assert_eq!(client.deferred_codex_account_switch().await.unwrap(), expected);
	assert_eq!(fixture.auth_and_routing_snapshot().await, auth_and_routing);

	fixture.set_codex_running(false);

	let deadline = time::Instant::now() + Duration::from_secs(5);

	while client.deferred_codex_account_switch().await.unwrap().is_some() {
		assert!(time::Instant::now() < deadline, "completed sign-in request was not cleared");

		time::sleep(Duration::from_millis(50)).await;
	}

	// An open menu reads once when the request disappears. No other poll should be necessary.
	let CodexAuthProjectionResult::Current { account_id, account_revision, .. } =
		client.codex_auth_projection().await.unwrap()
	else {
		panic!("shared auth readback must have a confirmed account");
	};

	assert_eq!(account_id, entity(ACCOUNT_B));

	fixture.assert_exact_readback(ACCOUNT_B, PROVIDER_B, &target, account_revision).await;

	assert_eq!(fixture.routing_control().await, auth_and_routing.1);

	let restarted_output = restarted.stop();

	refresh.finish();

	let secrets =
		source.secret_values().into_iter().chain(target.secret_values()).collect::<Vec<_>>();

	assert_no_credentials(&first_output, &secrets);
	assert_no_credentials(&restarted_output, &secrets);
}

async fn verify_deferred_sign_in(client: &AccountClient) {
	let defer = |account, key| {
		client.execute(
			CommandPayload::DeferCodexAccountSwitch { account_id: entity(account) },
			None,
			idempotency(key),
		)
	};
	let cancel = |key, request| {
		client.execute(
			CommandPayload::CancelDeferredCodexAccountSwitch {
				account_id: entity(ACCOUNT_B),
				request_id: idempotency(request),
			},
			None,
			idempotency(key),
		)
	};
	let first = defer(ACCOUNT_B, "queued-first").await.expect("defer the first switch");

	assert!(matches!(
		first,
		AccountCommandResponse::Applied { result, .. }
			if matches!(*result, ResultPayload::DeferredCodexAccountSwitchChanged {
				pending: Some(DeferredCodexAccountSwitchDto {
					state: DeferredCodexAccountSwitchState::Waiting,
					..
				}),
			})
	));
	assert!(matches!(
		cancel("queued-cancel", "queued-first").await.expect("cancel the pending switch"),
		AccountCommandResponse::Applied { .. }
	));
	assert_eq!(
		client.deferred_codex_account_switch().await.expect("read the pending switch"),
		None
	);

	for (account, key) in [(ACCOUNT_A, "queued-second"), (ACCOUNT_B, "queued-latest")] {
		assert!(matches!(
			defer(account, key).await.expect("queue the replacement switch"),
			AccountCommandResponse::Applied { .. }
		));
	}

	assert!(matches!(
		cancel("queued-stale-cancel", "queued-first").await.expect("send a stale cancellation"),
		AccountCommandResponse::Applied { .. }
	));
	assert!(matches!(
		defer(ACCOUNT_B, "queued-first").await.expect("retry the first switch"),
		AccountCommandResponse::Applied { .. }
	));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn route_away_from_a_downgraded_then_removed_shared_login() {
	let fixture = Fixture::new();
	let old = fixture.tokens(PROVIDER_A, "old");
	let target = fixture.tokens(PROVIDER_B, "target");

	fixture.write_shared_auth(&old);

	let refresh = RefreshServer::start(vec![]);
	let daemon =
		RunningDaemon::start(fixture.home(), refresh.endpoint(), fixture.codex_running_marker());
	let client = fixture.client();
	let other_id = "21000000-0000-4000-8000-0000000000c1";
	let other = fixture.tokens("fixture-other", "other");

	for (id, operation, key, file, tokens) in [
		(ACCOUNT_A, "22000000-0000-4000-8000-0000000000a1", "import-old", "a.json", &old),
		(ACCOUNT_B, "22000000-0000-4000-8000-0000000000b1", "import-target", "b.json", &target),
		(other_id, "22000000-0000-4000-8000-0000000000c1", "import-other", "c.json", &other),
	] {
		import_account(&client, id, operation, key, &fixture.write_import(file, tokens)).await;
	}

	let stored_other = fixture.credential_bytes(other_id);
	let (revision, removed) = downgrade_and_remove_account(&fixture, &target, &client).await;
	let stored_target = fixture.credential_bytes(ACCOUNT_B);
	let before = fixture.auth_and_routing_snapshot().await;
	let request = |key| client.switch_codex_account(entity(ACCOUNT_B), idempotency(key));
	let confirm = |digest, key| {
		client.switch_codex_account_with_confirmation(
			entity(ACCOUNT_B),
			Some(digest),
			idempotency(key),
		)
	};
	let prompt = |response| match response {
		AccountCommandResponse::Rejected {
			error: CommandError::SharedLoginReplacementRequired { source_label, confirmation },
		} => {
			assert_eq!(source_label, removed.alias);

			confirmation
		},
		_ => panic!("expected a replacement prompt naming the removed account"),
	};
	let first = prompt(request("switch").await.unwrap());

	assert_eq!(
		first,
		prompt(request("switch").await.unwrap()),
		"a replay must return the original prompt"
	);
	assert!(fixture.auth_and_routing_snapshot().await == before);

	let different_target = client
		.switch_codex_account_with_confirmation(
			entity(other_id),
			Some(first.clone()),
			idempotency("different-target"),
		)
		.await
		.unwrap();

	assert_switch_rejection(different_target, AccountCommandRejectionDto::AuthFileChanged);

	fixture.set_codex_running(true);

	assert_switch_rejection(
		confirm(first.clone(), "busy").await.unwrap(),
		AccountCommandRejectionDto::CodexIsRunning,
	);

	fixture.set_codex_running(false);

	assert!(fixture.auth_and_routing_snapshot().await == before);

	fixture.write_shared_auth(&fixture.tokens(PROVIDER_A, "another-native-login"));

	let changed = fixture.auth_and_routing_snapshot().await;

	assert_switch_rejection(
		confirm(first, "stale-confirmation").await.unwrap(),
		AccountCommandRejectionDto::AuthFileChanged,
	);

	assert!(fixture.auth_and_routing_snapshot().await == changed);

	let current = prompt(request("switch-again").await.unwrap());
	let result = confirm(current.clone(), "confirm").await.unwrap();

	assert!(matches!(result, AccountCommandResponse::Applied { .. }));
	assert_eq!(result, confirm(current, "confirm").await.unwrap());

	fixture.assert_exact_readback(ACCOUNT_B, PROVIDER_B, &target, revision).await;

	assert!(fixture.credential_bytes(ACCOUNT_B) == stored_target);
	assert!(fixture.credential_bytes(other_id) == stored_other);
	assert!(matches!(
		client.inspect(entity(ACCOUNT_A)).await.unwrap(),
		decodex_protocol::AccountInspectResult::NotFound
	));

	daemon.stop();
	refresh.finish();
}

async fn downgrade_and_remove_account(
	fixture: &Fixture,
	target: &TokenFixture,
	client: &AccountClient,
) -> (EntityRevision, Box<AccountDto>) {
	let mut downgraded = fixture.tokens(PROVIDER_A, "downgraded");

	downgraded.id_token = jwt(serde_json::json!({
		"email": downgraded.email,
		"https://api.openai.com/auth": {"chatgpt_account_id": PROVIDER_A, "chatgpt_plan_type": "free"},
	}));

	let mut legacy_login = downgraded.shared_auth();

	legacy_login.as_object_mut().expect("legacy login record").remove("auth_mode");

	write_private_json(&fixture.home.join(".codex/auth.json"), &legacy_login);

	let revision = route_account(client, ACCOUNT_B, "leave-free")
		.await
		.expect("leave the downgraded source on the first attempt");

	fixture.assert_exact_readback(ACCOUNT_B, PROVIDER_B, target, revision).await;

	let source_revision = route_account(client, ACCOUNT_A, "select-free")
		.await
		.expect("select the same account after its plan changed");

	fixture.assert_exact_readback(ACCOUNT_A, PROVIDER_A, &downgraded, source_revision).await;

	let AccountInspectResult::Available(removed) =
		client.inspect(entity(ACCOUNT_A)).await.expect("inspect the downgraded account")
	else {
		panic!("source account is visible")
	};

	assert_eq!(removed.account_revision, source_revision);

	let logout = client
		.execute(
			CommandPayload::LogoutAccount {
				operation_id: entity("22000000-0000-4000-8000-0000000000a2"),
				account_id: entity(ACCOUNT_A),
			},
			Some(removed.account_revision),
			idempotency("remove-old"),
		)
		.await
		.expect("log out the removed account");

	assert!(matches!(logout, AccountCommandResponse::Applied { .. }));

	(revision, removed)
}

async fn import_account(
	client: &AccountClient,
	account: &str,
	operation: &str,
	key: &str,
	source: &Path,
) {
	let response = client
		.execute(
			CommandPayload::ImportAccountCredentialFile {
				operation_id: entity(operation),
				account_id: entity(account),
				enabled: true,
				source_descriptor: WireText::new(source.to_string_lossy().into_owned())
					.expect("bound fixture source path"),
			},
			None,
			idempotency(key),
		)
		.await
		.expect("dispatch account import");

	assert!(
		matches!(response, AccountCommandResponse::Applied { result, .. } if matches!(*result, ResultPayload::AccountChanged { .. })),
		"account import must commit"
	);
}

async fn route_account(
	client: &AccountClient,
	account: &str,
	key: &str,
) -> Result<EntityRevision, AccountCommandRejectionDto> {
	let response = client
		.switch_codex_account(entity(account), idempotency(key))
		.await
		.expect("dispatch Codex account switch");

	match response {
		AccountCommandResponse::Applied { result, .. } => match *result {
			ResultPayload::CodexAccountSwitched { account: routed, .. } => {
				assert_eq!(routed.account_id.as_str(), account, "switch result account must match");

				Ok(routed.account_revision)
			},
			_ => panic!("Codex switch returned an unrelated result"),
		},
		AccountCommandResponse::Rejected {
			error: CommandError::AccountCommandRejected { rejection, .. },
		} => Err(rejection),
		AccountCommandResponse::Rejected { error } =>
			panic!("Codex switch was rejected: {error:?}"),
		AccountCommandResponse::PotentiallyDispatched { failure } => {
			panic!("Codex switch outcome was uncertain: {failure:?}")
		},
	}
}

async fn wait_for_projection(client: &AccountClient, account: &str) {
	let deadline = time::Instant::now() + Duration::from_secs(5);

	loop {
		if matches!(
			client.codex_auth_projection().await.expect("read shared-auth projection"),
			CodexAuthProjectionResult::Current { account_id, .. } if account_id.as_str() == account
		) {
			return;
		}

		assert!(time::Instant::now() < deadline, "shared auth did not become stable");

		time::sleep(Duration::from_millis(100)).await;
	}
}

async fn assert_route_blocked_while_codex_runs(fixture: &Fixture, client: &AccountClient) {
	let before_blocked_route = fixture.auth_and_routing_snapshot().await;
	let started = std::time::Instant::now();
	let blocked = route_account(client, ACCOUNT_B, "process-route-b-blocked").await;

	assert_eq!(blocked, Err(AccountCommandRejectionDto::CodexIsRunning));
	assert!(started.elapsed() < Duration::from_secs(2), "codex_is_running must fail fast");
	assert_eq!(
		fixture.auth_and_routing_snapshot().await,
		before_blocked_route,
		"codex_is_running must not modify auth or routing"
	);
}
