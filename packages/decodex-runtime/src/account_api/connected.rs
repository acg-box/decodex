//! Reuse only a retained child authenticated from this exact credential.

use std::sync::Weak;

use tokio::time;

use crate::{
	account_api::{AccountApiRuntimeError, HTTP_TIMEOUT, map_protocol_error},
	account_service::AccountApiCredential,
};
use decodex_codex::{
	AccountApiUsage,
	app_server_client::{AppServerClient, ClientError},
};

pub(super) async fn connected_usage(
	credential: &AccountApiCredential,
	details: bool,
) -> Result<Option<AccountApiUsage>, AccountApiRuntimeError> {
	if credential.is_recovery_probe() {
		return Ok(None);
	}

	let Some(mut source) = credential.quota_source.clone() else { return Ok(None) };
	let Some(user) = credential.usage_user() else { return Ok(None) };
	let account = credential.binding.provider.account_id();
	let client =
		source.borrow().as_ref().ok_or(AccountApiRuntimeError::AccountChanged)?.client.clone();
	let usage = async {
		// The full RPC favors the detail endpoint's count. Polling and confirmed
		// resets both need the independent usage count, even when details say zero.
		let Some(mut summary) = read_limits(&client, account, &user, false).await? else {
			return Ok(None);
		};

		if details && summary.reported_available_count.is_some_and(|count| count > 0) {
			match read_limits(&client, account, &user, true).await {
				Ok(Some(detail)) if detail.reset_credits.is_some() => {
					summary.reset_credits = detail.reset_credits;
				},
				Ok(None) | Err(AccountApiRuntimeError::AccountChanged) =>
					return Err(AccountApiRuntimeError::AccountChanged),
				// Retain fresh usage. The existing bounded detail retry can still
				// complete these rows under the same account lock.
				Ok(Some(_)) | Err(_) => {},
			}
		}

		Ok(Some(summary))
	};

	// Keep the issue-time watch version. A replacement or callback must win even
	// if a response is ready in the same poll.
	tokio::select! {
		biased;

		_ = source.changed() => Err(AccountApiRuntimeError::AccountChanged),
		result = usage => result,
	}
}

async fn read_limits(
	source: &Weak<AppServerClient>,
	account: &str,
	user: &str,
	details: bool,
) -> Result<Option<AccountApiUsage>, AccountApiRuntimeError> {
	// Clone only the transport. The process slot alone must keep this source eligible.
	let Some(client) = source.upgrade().as_deref().cloned() else { return Ok(None) };
	let result = time::timeout(HTTP_TIMEOUT, client.account_rate_limits(!details)).await;

	if source.strong_count() == 0 {
		return Err(AccountApiRuntimeError::AccountChanged);
	}

	let value = match result {
		Ok(Ok(value)) => value,
		Ok(Err(ClientError::Closed)) => return Ok(None),
		Ok(Err(ClientError::Remote(error))) if matches!(error.code, -32_601 | -32_602) =>
			return Ok(None),
		// Codex wraps usage HTTP failures, including 401, as internal errors. Check
		// the status once with the account client. Never infer auth from error text.
		Ok(Err(ClientError::Remote(error))) if error.code == -32_603 && !details =>
			return Ok(None),
		Ok(Err(_)) | Err(_) => return Err(AccountApiRuntimeError::ProviderUnavailable),
	};

	if !value["accountId"].is_null() && value["accountId"].as_str() != Some(account) {
		return Err(AccountApiRuntimeError::AccountChanged);
	}
	// Provider-specific usage and older responses can lack a verified identity. Keep the
	// account-owned direct read in that case. Never assign a thread's usage to the account.
	if value["accountId"].is_null() || value["ordinaryUsageAllowed"].is_null() {
		return Ok(None);
	}

	AccountApiUsage::from_rate_limits(&value, account, user).map(Some).map_err(map_protocol_error)
}

#[cfg(test)]
mod tests {
	use std::{sync::Arc, time::Duration};

	use serde_json::Value;
	use tokio::{
		io::{AsyncBufReadExt as _, AsyncWriteExt as _, BufReader},
		net::TcpListener,
		sync::mpsc,
		time,
	};

	use crate::{
		account_api::{AccountApiRuntime, AccountApiRuntimeError, connected},
		account_service::{self, AccountService},
	};
	use decodex_codex::app_server_client::AppServerClient;
	use decodex_core::{
		AccountId, AccountOperationId, ProcessGenerationAccountBinding, ProcessGenerationId,
	};
	use decodex_database::SqliteStore;

	fn limits(count: i64, details: bool) -> Value {
		let credits = details.then(|| {
			if count == 0 {
				return serde_json::json!([]);
			}

			serde_json::json!([{
				"id":"exact-fixture-credit", "status":"available", "resetType":"codexRateLimits",
				"grantedAt":1_800_000_000, "expiresAt":null
			}])
		});

		serde_json::json!({
			"accountId":"pat-provider-1", "ordinaryUsageAllowed":false,
			"rateLimits":{"limitId":"codex","primary":{
				"usedPercent":if details {17} else {91},"windowDurationMins":300,"resetsAt":2_000_000_000
			}},
			"rateLimitResetCredits":{"availableCount":count,"credits":credits}
		})
	}

	async fn process_binding(
		accounts: &AccountService,
		id: &AccountId,
	) -> (ProcessGenerationId, ProcessGenerationAccountBinding) {
		let account = accounts.inspect(id).await.expect("fixture account").account;
		let generation =
			ProcessGenerationId::new("32000000-0000-4000-8000-000000000001").expect("generation");
		let binding = ProcessGenerationAccountBinding::new(
			account.revision,
			account.credential.expect("binding"),
			"1".repeat(64),
		)
		.expect("process binding");

		(generation, binding)
	}

	async fn local_api(
		store: SqliteStore,
		accounts: Arc<AccountService>,
	) -> (AccountApiRuntime, TcpListener) {
		let listener = TcpListener::bind("127.0.0.1:0").await.expect("local fixture");
		let api = AccountApiRuntime {
			accounts,
			store,
			activation_profile: None,
			loopback_port: Some(listener.local_addr().expect("address").port()),
			client: reqwest::Client::builder().no_proxy().build().expect("local client"),
		};

		(api, listener)
	}

	async fn serve_account_reads(
		listener: TcpListener,
		expected_profiles: usize,
		usage_statuses: &[&str],
	) -> (usize, usize) {
		let mut profiles = 0;
		let mut usage = 0;

		for _ in 0..expected_profiles + usage_statuses.len() {
			let (socket, _) = listener.accept().await.expect("fixture request");
			let mut socket = BufReader::new(socket);
			let mut first = String::new();

			socket.read_line(&mut first).await.expect("request line");

			loop {
				let mut line = String::new();

				assert!(socket.read_line(&mut line).await.expect("header") > 0);

				if line == "\r\n" {
					break;
				}
			}

			let status = if first.starts_with("GET /backend-api/wham/usage ") {
				let status = usage_statuses[usage];

				usage += 1;

				status
			} else {
				assert!(first.starts_with("GET /backend-api/wham/profiles/me "));

				profiles += 1;

				"200 OK"
			};
			let body = r#"{"stats":{}}"#;
			let response = format!(
				"HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
				body.len()
			);

			socket.get_mut().write_all(response.as_bytes()).await.expect("response");
		}

		(profiles, usage)
	}

	#[tokio::test]
	async fn retained_poll_and_reset_preflight_preserve_binding_and_independent_count() {
		let (_dir, store, accounts, id, other) = account_service::connected_quota_fixture().await;
		let (generation, binding) = process_binding(&accounts, &id).await;
		let (incoming, frames) = mpsc::channel(8);
		let (outgoing, mut requests) = mpsc::channel(8);
		let (client, _events) = AppServerClient::from_framed(10, frames, outgoing).expect("client");
		let client = Arc::new(client);
		let (api, _unused) = local_api(store, Arc::clone(&accounts)).await;
		let mut stale = binding.clone();

		stale.account_revision += 1;

		accounts.bind_connected_quota(id.clone(), generation.clone(), stale, &client);

		assert!(
			accounts
				.api_credential_for_observation(&id, Duration::ZERO)
				.await
				.expect("credential")
				.quota_source
				.is_none()
		);

		accounts.bind_connected_quota(id.clone(), generation, binding, &client);

		assert!(
			accounts
				.api_credential_for_observation(&other, Duration::ZERO)
				.await
				.expect("other credential")
				.quota_source
				.is_none()
		);

		let server = async {
			for (exclude, count) in [(true, 1), (true, 1), (false, 1), (true, 2), (false, 1)] {
				let request = requests.recv().await.expect("one rate-limit request");

				assert_eq!(request["method"], "account/rateLimits/read");
				assert_eq!(
					request["params"],
					serde_json::json!({"excludeResetCreditDetails":exclude})
				);

				incoming
					.send(Ok(
						serde_json::json!({"id":request["id"],"result":limits(count, !exclude)}),
					))
					.await
					.expect("rate limits");
			}
		};
		let observe = async {
			let observation = api.observe_account(&id, false).await;
			let inventory = observation.inventory.expect("native read");

			assert_eq!(observation.profile, Ok(None));
			assert_eq!(inventory.ordinary_usage_allowed, Some(false));
			assert_eq!(inventory.quota_windows[1].result, Ok(None));
			assert!(!inventory.details_complete);

			let credential = accounts
				.api_credential_for_observation(&id, Duration::ZERO)
				.await
				.expect("bound credential");
			let details = api.reset_inventory(&credential).await.expect("matching counts");

			assert!(details.details_complete);
			assert_eq!(details.credits[0].exact_id().as_str(), "exact-fixture-credit");

			let disputed = api.reset_inventory(&credential).await.expect("summary only");

			assert_eq!(disputed.reported_available_count, Some(2));
			assert!(!disputed.details_complete);
			assert!(disputed.credits.is_empty());
		};

		time::timeout(Duration::from_secs(5), async { tokio::join!(observe, server) })
			.await
			.expect("all reads must finish");

		assert!(requests.try_recv().is_err());
	}

	#[tokio::test]
	async fn background_reads_keep_the_summary_and_check_ambiguous_auth_once() {
		let (_dir, store, accounts, id, _) = account_service::connected_quota_fixture().await;
		let (generation, binding) = process_binding(&accounts, &id).await;
		let (incoming, frames) = mpsc::channel(8);
		let (outgoing, mut requests) = mpsc::channel(8);
		let (client, _events) = AppServerClient::from_framed(10, frames, outgoing).expect("client");
		let owner = Arc::new(client);

		accounts.bind_connected_quota(id.clone(), generation, binding, &owner);

		let (api, listener) = local_api(store, accounts).await;
		let server = async {
			for (exclude, count) in [(true, 2), (false, 1), (true, 2), (false, 0), (true, 0)] {
				let request = requests.recv().await.expect("native read");

				assert_eq!(request["method"], "account/rateLimits/read");
				assert_eq!(
					request["params"],
					serde_json::json!({"excludeResetCreditDetails":exclude})
				);

				incoming
					.send(Ok(
						serde_json::json!({"id":request["id"],"result":limits(count, !exclude)}),
					))
					.await
					.expect("limits");
			}
			for code in [-32_001, -32_603, -32_603, -32_603] {
				let request = requests.recv().await.expect("summary read");

				assert_eq!(
					request["params"],
					serde_json::json!({"excludeResetCreditDetails":true})
				);

				incoming
					.send(Ok(
						serde_json::json!({"id":request["id"], "error":{"code":code,"message":"unclassified"}}),
					))
					.await
					.expect("failure");
			}
		};
		let observe = async {
			for _ in 0..2 {
				let observation = api.observe_account(&id, true).await;
				let inventory = observation.inventory.expect("fresh summary");

				assert!(matches!(observation.profile, Ok(Some(_))));
				assert_eq!(inventory.reported_available_count, Some(2));
				assert_eq!(inventory.quota_windows[0].result.unwrap().unwrap().used_percent, 91);
				assert!(!inventory.details_complete);
				assert!(inventory.credits.is_empty());
			}

			let empty = api.observe_account(&id, true).await.inventory.expect("verified zero");

			assert!(empty.details_complete && empty.reported_available_count == Some(0));

			let other = api.observe_with_current_credential(&id, false).await;

			assert!(!other.requires_auth_retry());
			assert_eq!(
				other.into_observation().inventory,
				Err(AccountApiRuntimeError::ProviderUnavailable)
			);

			for details in [false, true] {
				let pending = api.observe_with_current_credential(&id, details).await;

				assert!(pending.requires_auth_retry());

				let observation = pending.into_observation();

				assert_eq!(observation.inventory, Err(AccountApiRuntimeError::Unauthorized));
				assert_eq!(observation.profile.expect("profile").is_some(), details);
			}

			let unavailable = api.observe_with_current_credential(&id, false).await;

			assert!(!unavailable.requires_auth_retry());
			assert_eq!(
				unavailable.into_observation().inventory,
				Err(AccountApiRuntimeError::ProviderUnavailable)
			);
		};
		let statuses = ["401 Unauthorized", "401 Unauthorized", "503 Service Unavailable"];
		let (_, _, counts) = time::timeout(Duration::from_secs(5), async {
			tokio::join!(observe, server, serve_account_reads(listener, 4, &statuses))
		})
		.await
		.expect("bounded reads");

		assert_eq!(counts, (4, 3));
		assert!(requests.try_recv().is_err());
	}

	#[tokio::test(start_paused = true)]
	async fn retired_mismatched_and_timed_out_sources_cannot_publish_usage() {
		let (incoming, frames) = mpsc::channel(8);
		let (outgoing, mut requests) = mpsc::channel(8);
		let (client, _events) = AppServerClient::from_framed(10, frames, outgoing).expect("client");
		let owner = Arc::new(client);
		let source = Arc::downgrade(&owner);
		let read = || connected::read_limits(&source, "pat-provider-1", "user-1", false);

		assert_eq!(read().await, Err(AccountApiRuntimeError::ProviderUnavailable));

		requests.recv().await.expect("timed-out request");

		for (value, expected) in [
			(serde_json::json!({"accountId":"other"}), Err(AccountApiRuntimeError::AccountChanged)),
			(
				serde_json::json!({"accountId":"pat-provider-1","ordinaryUsageAllowed":null}),
				Ok(None),
			),
		] {
			let reply = async {
				let request = requests.recv().await.expect("read");

				incoming
					.send(Ok(serde_json::json!({"id":request["id"],"result":value})))
					.await
					.expect("reply");
			};
			let (actual, ()) = tokio::join!(read(), reply);

			assert_eq!(actual, expected);
		}

		let retire = async {
			let request = requests.recv().await.expect("last read");

			drop(owner);

			incoming
				.send(Ok(serde_json::json!({"id":request["id"],"result":limits(1,false)})))
				.await
				.expect("reply");
		};
		let (actual, ()) = tokio::join!(read(), retire);

		assert_eq!(actual, Err(AccountApiRuntimeError::AccountChanged));
		assert_eq!(read().await, Ok(None));
		assert!(requests.try_recv().is_err());
	}

	#[tokio::test]
	async fn callback_revokes_an_inflight_read_before_waiting_for_its_lock() {
		let (_dir, _store, accounts, id, _other) = account_service::connected_quota_fixture().await;
		let (generation, binding) = process_binding(&accounts, &id).await;
		let other =
			ProcessGenerationId::new("32000000-0000-4000-8000-000000000002").expect("other");
		let (_incoming, frames) = mpsc::channel(8);
		let (outgoing, mut requests) = mpsc::channel(8);
		let (client, _events) = AppServerClient::from_framed(10, frames, outgoing).expect("client");
		let owner = Arc::new(client);

		accounts.bind_connected_quota(id.clone(), generation.clone(), binding.clone(), &owner);

		let held =
			accounts.api_credential_for_observation(&id, Duration::ZERO).await.expect("guard");
		let mut read = std::pin::pin!(connected::connected_usage(&held, false));

		assert!(futures_util::poll!(read.as_mut()).is_pending());

		requests.recv().await.expect("native request");

		for candidate in [&other, &generation] {
			let mut refresh = std::pin::pin!(accounts.refresh_for_process(
				AccountOperationId::generate().expect("fixture operation"),
				&id,
				(candidate, &binding),
				None,
				&binding.credential,
			));

			// Never release the account lock or run a refresh in this fixture.
			assert!(futures_util::poll!(refresh.as_mut()).is_pending());

			if candidate == &other {
				assert!(futures_util::poll!(read.as_mut()).is_pending());
			}
		}

		assert_eq!(
			futures_util::poll!(read.as_mut()),
			std::task::Poll::Ready(Err(AccountApiRuntimeError::AccountChanged))
		);
	}
}
