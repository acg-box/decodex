//! Verify both read modes and the post-read user check with the installed binary.

use std::{env, ffi::OsStr, fs, path::Path, time::Duration};

use tokio::{
	io::{AsyncBufReadExt as _, AsyncWriteExt as _, BufReader},
	net::TcpListener,
	time,
};

use crate::account_launch::agent_process::native_tests::{NativeSession, cold_settings};
use decodex_codex::AccountApiUsage;

const ACCOUNT: &str = "workspace-fixture";
const USER: &str = "user-fixture";

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "requires DECODEX_TEST_CODEX_BINARY and macOS sandbox-exec"]
async fn installed_native_quota_checks_identity_and_reset_summary() {
	let binary = env::var("DECODEX_TEST_CODEX_BINARY").expect("explicit installed binary");

	assert!(Path::new(&binary).is_absolute());

	let directory = tempfile::tempdir().expect("isolated home");
	let home = directory.path().canonicalize().expect("absolute fixture path");
	let listener = TcpListener::bind("127.0.0.1:0").await.expect("loopback provider");
	let address = listener.local_addr().expect("provider address");
	let policy = format!(
		r#"(version 1) (allow default) (deny network*) (allow network-outbound (remote tcp "localhost:{}"))"#,
		address.port()
	);

	cold_settings::write_fixture_credentials(&home.join("auth.json"), ACCOUNT);
	fs::write(
		home.join("config.toml"),
		format!(
			r#"
chatgpt_base_url = "http://{address}/backend-api"
cli_auth_credentials_store = "file"
[features]
apps = false
remote_plugins = false
# Keep the startup evaluation POST out of this GET-only quota fixture.
statsig_gates = false
[analytics]
enabled = false
"#
		),
	)
	.expect("isolated configuration");

	let backend = tokio::spawn(serve(listener));
	let session = NativeSession::with_arguments(
		OsStr::new("/usr/bin/sandbox-exec"),
		&home,
		Default::default(),
		&[
			"-p",
			&policy,
			"/usr/bin/env",
			&format!("CFFIXED_USER_HOME={}", home.display()),
			&format!("TMPDIR={}", home.display()),
			&binary,
			"app-server",
			"--stdio",
		],
	);

	time::timeout(Duration::from_secs(15), async {
		let result = session.client.account_rate_limits(true).await.expect("summary read");
		let summary = AccountApiUsage::from_rate_limits(&result, ACCOUNT, USER).expect("summary");

		assert_eq!(summary.ordinary_usage_allowed_for(ACCOUNT, USER), Some(false));
		assert_eq!(summary.reported_available_count, Some(2));
		assert_eq!(summary.quota_windows[0].result.unwrap().unwrap().used_percent, 90);
		assert_eq!(summary.quota_windows[1].result, Ok(None));
		assert!(!summary.reset_credits.expect("summary").details_complete);

		// The full read replaces the independent usage count with the detail total.
		let result = session.client.account_rate_limits(false).await.expect("full read");
		let full = AccountApiUsage::from_rate_limits(&result, ACCOUNT, USER).expect("full");
		let rows = full.reset_credits.expect("detail rows");

		assert_eq!(full.reported_available_count, Some(1));
		assert!(rows.details_complete);
		assert_eq!(rows.credits[0].exact_id().as_str(), "fixture-card");

		let foreign = session.client.account_rate_limits(true).await.expect("other user");

		assert_eq!(foreign["accountId"], ACCOUNT);
		assert!(foreign["ordinaryUsageAllowed"].is_null());
		assert!(foreign["rateLimitUpsell"].is_null());
		assert!(AccountApiUsage::from_rate_limits(&foreign, ACCOUNT, USER).is_err());
		assert_eq!(backend.await.expect("three usage requests"), 1, "one detail request");
	})
	.await
	.expect("bounded native reads");
}

async fn serve(listener: TcpListener) -> usize {
	let mut usage = 0;
	let mut details = 0;

	while usage < 3 {
		let (socket, _) = listener.accept().await.expect("loopback request");
		let mut socket = BufReader::new(socket);
		let mut first = String::new();

		if socket.read_line(&mut first).await.expect("request") == 0 {
			continue;
		}

		assert!(first.starts_with("GET "), "quota reads must not submit a POST");

		let mut account = false;
		let mut auth = false;

		loop {
			let mut line = String::new();

			assert!(socket.read_line(&mut line).await.expect("request header") > 0);

			if line == "\r\n" {
				break;
			}

			if let Some((name, value)) = line.trim().split_once(": ") {
				account |= name.eq_ignore_ascii_case("chatgpt-account-id") && value == ACCOUNT;
				auth |= name.eq_ignore_ascii_case("authorization")
					&& value.starts_with("Bearer ")
					&& value.ends_with(".fixture-signature");
			}
		}

		let (status, body) = match first.split_whitespace().nth(1) {
			Some("/backend-api/wham/usage") => {
				assert!(account && auth);

				usage += 1;

				(
					"200 OK",
					serde_json::json!({
						"account_id": ACCOUNT, "user_id": if usage == 3 { "other" } else { USER },
						"plan_type":"team","rate_limit_upsell":{"title":"Synthetic banner"},
						"rate_limit":{"allowed":false,"limit_reached":true,"primary_window":{
							"used_percent":90,"limit_window_seconds":18_000,
							"reset_after_seconds":130,"reset_at":2_000_000_000
						}},
						"rate_limit_reset_credits":{"available_count":2}
					}),
				)
			},
			Some("/backend-api/wham/rate-limit-reset-credits") => {
				assert!(account && auth);

				details += 1;

				(
					"200 OK",
					serde_json::json!({"available_count":1,"total_earned_count":4,"credits":[{
						"id":"fixture-card","reset_type":"codex_rate_limits","status":"available",
						"granted_at":"2026-01-01T00:00:00Z","expires_at":null
					}]}),
				)
			},
			_ => ("404 Not Found", serde_json::json!({})),
		};
		let body = body.to_string();
		let response = format!(
			"HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
			body.len()
		);

		socket.get_mut().write_all(response.as_bytes()).await.expect("fixture response");
	}

	details
}
