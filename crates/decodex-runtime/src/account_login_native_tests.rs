//! Synthetic frames and one opt-in local handshake. Never initiate a real sign-in.

use std::path::Path;

use serde_json::Value;
use tokio::{
	sync::mpsc::{self, Receiver, Sender},
	task, time,
};

use crate::account_login::native::{self, Authorization, LOGIN_TIMEOUT, Shared};
use decodex_codex::app_server_client::{AppServerClient, ClientError, ServerEvent};
use decodex_protocol::{
	AccountLoginFailure::{
		DeviceAuthorizationRejected, LoginFailed, LoginTimedOut, ServiceUnavailable,
	},
	AccountLoginMethod::{self, BrowserRedirect, DeviceCode},
	AccountLoginState, EntityId,
};

const LOGIN_ID: &str = "49bf2f23-02d7-4044-bef0-2269cb9091b9";
const BROWSER_URL: &str = "https://auth.openai.com/oauth/authorize?state=fixture";
const CODE_URL: &str = "https://auth.openai.com/codex/device";
const PRIVATE_HOME: &str = "/isolated/fixture/.codex";

struct Fixture {
	requests: Receiver<Value>,
	replies: Sender<Result<Value, ClientError>>,
}
impl Fixture {
	fn new() -> (AppServerClient, Receiver<ServerEvent>, Self) {
		let (replies, incoming) = mpsc::channel(8);
		let (outgoing, requests) = mpsc::channel(8);
		let (client, events) = AppServerClient::from_framed(1, incoming, outgoing).unwrap();

		(client, events, Self { requests, replies })
	}

	async fn send(&self, frame: Value) {
		self.replies.send(Ok(frame)).await.unwrap();
	}

	async fn request(&mut self, method: &str) -> Value {
		let request = time::timeout(
			LOGIN_TIMEOUT + crate::account_login::native::START_TIMEOUT,
			self.requests.recv(),
		)
		.await
		.expect("expected native request")
		.unwrap();

		assert_eq!(request["method"], method);

		request
	}

	async fn start(&mut self, method: AccountLoginMethod) -> Value {
		let request = self.request("account/login/start").await;
		let result = match method {
			BrowserRedirect =>
				serde_json::json!({"type":"chatgpt","loginId":LOGIN_ID,"authUrl":BROWSER_URL}),
			DeviceCode =>
				serde_json::json!({"type":"chatgptDeviceCode","loginId":LOGIN_ID,"verificationUrl":CODE_URL,"userCode":"CODE-12345"}),
		};

		assert_eq!(request["params"], serde_json::json!({"type":result["type"]}));

		serde_json::json!({"id":request["id"],"result":result})
	}

	async fn complete(&self, id: &str, success: bool, error: Option<&str>) {
		self.send(serde_json::json!({"method":"account/login/completed","params":{"loginId":id,"success":success,"error":error}})).await;
	}
}

fn session() -> EntityId {
	EntityId::new("018f0f9e-7b6e-4a31-8f4c-1d2e3f405162").unwrap()
}

#[test]
fn only_the_native_https_prompt_and_bounded_code_can_reach_the_client() {
	for (method, invalid) in [
		(
			BrowserRedirect,
			serde_json::json!({"authUrl":"https://auth.openai.com.example.org/oauth/authorize?state=fake"}),
		),
		(BrowserRedirect, serde_json::json!({"authUrl":"file:///tmp/fixture"})),
		(
			BrowserRedirect,
			serde_json::json!({"authUrl":format!("{BROWSER_URL}{}","a".repeat(8_192))}),
		),
		(
			DeviceCode,
			serde_json::json!({"verificationUrl":"http://auth.openai.com/codex/device","userCode":"CODE-12345"}),
		),
		(DeviceCode, serde_json::json!({"verificationUrl":CODE_URL,"userCode":"CODE-123\n"})),
		(DeviceCode, serde_json::json!({"verificationUrl":CODE_URL,"userCode":""})),
	] {
		assert!(matches!(native::waiting_status(&session(), method, &invalid), Err(LoginFailed)));
	}
}

#[tokio::test(start_paused = true)]
async fn initialization_requires_the_owned_home_and_private_file_storage() {
	for (reported_home, policy, expected) in [
		("/wrong/home", Value::Null, Err(ServiceUnavailable)),
		(
			PRIVATE_HOME,
			serde_json::json!({"cli_auth_credentials_store":"keyring"}),
			Err(ServiceUnavailable),
		),
		(
			PRIVATE_HOME,
			serde_json::json!({"cli_auth_credentials_store":"auto"}),
			Err(ServiceUnavailable),
		),
		(
			PRIVATE_HOME,
			serde_json::json!({"cli_auth_credentials_store":"ephemeral"}),
			Err(ServiceUnavailable),
		),
		(PRIVATE_HOME, serde_json::json!({"cli_auth_credentials_store":"file"}), Ok(())),
		(PRIVATE_HOME, Value::Null, Err(ServiceUnavailable)),
	] {
		let (client, _events, mut server) = Fixture::new();
		let simulate = async {
			let request = server.request("initialize").await;

			server
				.send(serde_json::json!({"id": request["id"],"result":{"codexHome":reported_home}}))
				.await;
			server.request("initialized").await;

			if reported_home == PRIVATE_HOME {
				let request = server.request("config/read").await;

				assert_eq!(
					request["params"],
					serde_json::json!({"includeLayers":false,"excludeOrigins":true})
				);

				server
					.send(serde_json::json!({"id":request["id"],"result":{"config":policy}}))
					.await;
			}
		};
		let (result, ()) =
			tokio::join!(native::initialize(&client, Path::new(PRIVATE_HOME)), simulate);

		assert_eq!(result, expected);
		assert!(server.requests.try_recv().is_err());
	}
}

#[cfg(target_os = "macos")]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "requires DECODEX_TEST_CODEX_BINARY and an isolated TMPDIR"]
async fn installed_login_profile_uses_a_private_file_store_without_signing_in() {
	let binary = std::env::var_os("DECODEX_TEST_CODEX_BINARY").expect("signed native binary");
	let session = decodex_core::ServerIdentity::generate().unwrap();
	let mut home = decodex_account_login::LoginHome::create(session.as_str(), false).unwrap();
	let config = home.codex_home().join("config.toml");
	let settings = std::fs::read_to_string(&config).unwrap();

	std::fs::write(
		config,
		format!(
			r#"model="gpt-5.6-sol"
model_provider="fixture"
chatgpt_base_url="http://127.0.0.1:1"
check_for_update_on_startup=false
{settings}
remote_plugins=false
hooks=false
memories=false
[analytics]
enabled=false
[model_providers.fixture]
name="Local fixture"
base_url="http://127.0.0.1:1"
wire_api="responses"
requires_openai_auth=true
supports_websockets=false
"#
		),
	)
	.unwrap();

	let profile = crate::account_launch::process::native_control_tests::attested_profile(
		&binary,
		home.path(),
	);
	let process = profile.spawn_login(&home).expect("private login process");
	let result = time::timeout(super::START_TIMEOUT, async {
		native::initialize(&process.client, &home.codex_home()).await.expect("private file store");

		let account = process
			.client
			.request("account/read", serde_json::json!({"refreshToken":false}))
			.await
			.expect("private account state");

		assert!(account.get("account").is_some_and(Value::is_null));
		assert!(account["requiresOpenaiAuth"] == true);
	})
	.await;

	process.shutdown().expect("confirmed native process exit");
	result.expect("bounded handshake");
	home.verify_fresh().expect("no credential file");
	home.cleanup().expect("remove login home");

	assert!(!home.path().exists());
}

#[tokio::test(start_paused = true)]
async fn browser_and_device_prompts_match_the_requested_method_even_on_early_completion() {
	for method in [BrowserRedirect, DeviceCode] {
		let (client, mut events, mut server) = Fixture::new();
		let session_id = session();
		let shared = Shared::new(session_id.clone(), method);
		let simulate = async {
			let response = server.start(method).await;

			server.complete("another-login", false, Some("ignored")).await;
			server.send(serde_json::json!({"method":"account/updated","params":{}})).await;
			server.complete(LOGIN_ID, true, None).await;
			server.send(response).await;
		};
		let (result, ()) = tokio::join!(
			native::authorize(&client, &mut events, &shared, &session_id, method),
			simulate
		);

		assert_eq!(result, Ok(Authorization::Completed));

		let waiting = shared.status();

		assert_eq!(waiting.state, AccountLoginState::WaitingForBrowser);
		assert_eq!(waiting.session_id, session_id);
		assert!(waiting.validate().is_ok());

		match method {
			BrowserRedirect => assert_eq!(waiting.authorization_url.unwrap().as_str(), BROWSER_URL),
			DeviceCode => {
				let prompt = waiting.prompt.unwrap();

				assert_eq!(prompt.verification_url.as_str(), CODE_URL);
				assert_eq!(prompt.user_code.as_str(), "CODE-12345");
			},
		}
	}
}

#[tokio::test(start_paused = true)]
async fn malformed_start_replies_never_publish_a_prompt() {
	for (field, invalid) in [
		("loginId", Value::Null),
		("loginId", serde_json::json!("\n")),
		("loginId", serde_json::json!("a".repeat(129))),
		("type", serde_json::json!("chatgptDeviceCode")),
		("authUrl", serde_json::json!("file:///tmp/untrusted")),
	] {
		let (client, mut events, mut server) = Fixture::new();
		let session_id = session();
		let shared = Shared::new(session_id.clone(), BrowserRedirect);
		let simulate = async {
			let mut response = server.start(BrowserRedirect).await;

			response["result"][field] = invalid;

			server.send(response).await;
		};
		let (result, ()) = tokio::join!(
			native::authorize(&client, &mut events, &shared, &session_id, BrowserRedirect),
			simulate
		);

		assert_eq!(result, Err(LoginFailed));
		assert_eq!(shared.status().state, AccountLoginState::OpeningBrowser);
	}
}

#[tokio::test(start_paused = true)]
async fn cancellation_and_expiry_use_the_native_id_and_never_accept_a_late_success() {
	for cancel in [false, true] {
		let (client, mut events, mut server) = Fixture::new();
		let session_id = session();
		let shared = Shared::new(session_id.clone(), DeviceCode);
		let simulate = async {
			let response = server.start(DeviceCode).await;

			server.send(response).await;
			server.complete("unrelated-login", true, None).await;

			if cancel {
				for _ in 0..32 {
					if shared.status().state == AccountLoginState::WaitingForBrowser {
						break;
					}

					task::yield_now().await;
				}

				assert_eq!(shared.status().state, AccountLoginState::WaitingForBrowser);

				shared.cancel();
			}

			let request = server.request("account/login/cancel").await;

			assert_eq!(request["params"], serde_json::json!({"loginId":LOGIN_ID}));

			server.complete(LOGIN_ID, true, None).await;

			if cancel {
				server
					.send(serde_json::json!({"id":request["id"],"result":{"status":"notFound"}}))
					.await;
			}
			// Expiry also exercises the bounded path without an acknowledgement.
		};
		let (result, ()) = tokio::join!(
			native::authorize(&client, &mut events, &shared, &session_id, DeviceCode),
			simulate
		);

		assert_eq!(result, if cancel { Ok(Authorization::Cancelled) } else { Err(LoginTimedOut) });
	}
}

#[tokio::test(start_paused = true)]
async fn cancellation_before_or_during_start_needs_no_native_id() {
	for before in [true, false] {
		let (client, mut events, mut server) = Fixture::new();
		let session_id = session();
		let shared = Shared::new(session_id.clone(), BrowserRedirect);

		if before {
			shared.cancel();
		}

		let simulate = async {
			if !before {
				server.request("account/login/start").await;
				shared.cancel();
			}
		};
		let (result, ()) = tokio::join!(
			native::authorize(&client, &mut events, &shared, &session_id, BrowserRedirect),
			simulate
		);

		assert_eq!(result, Ok(Authorization::Cancelled));
		assert!(server.requests.try_recv().is_err());
	}
}

#[tokio::test(start_paused = true)]
async fn provider_failures_and_malformed_successes_do_not_disclose_native_errors() {
	for (success, error, expected) in [
		(false, "Login timed out", LoginTimedOut),
		(false, "device auth timed out after 15 minutes", LoginTimedOut),
		(false, "device auth failed with status 401 Unauthorized", DeviceAuthorizationRejected),
		(false, "device auth failed with status 429 Too Many Requests", LoginFailed),
		(false, "device auth failed with status 500 Internal Server Error", LoginFailed),
		(false, "private diagnostic", LoginFailed),
		(true, "unexpected error", LoginFailed),
	] {
		let (client, mut events, mut server) = Fixture::new();
		let session_id = session();
		let shared = Shared::new(session_id.clone(), DeviceCode);
		let simulate = async {
			let response = server.start(DeviceCode).await;

			server.send(response).await;
			server.complete(LOGIN_ID, success, Some(error)).await;
		};
		let (result, ()) = tokio::join!(
			native::authorize(&client, &mut events, &shared, &session_id, DeviceCode),
			simulate
		);

		assert_eq!(result, Err(expected));
	}
}
