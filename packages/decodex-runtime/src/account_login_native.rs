//! Native sign-in contract from openai/codex f8cc658d4616a071489aa0d2d67a04b57cb20412.
//! Codex owns browser callbacks, device polling, token exchange and credential persistence.

use std::{
	net::{Ipv4Addr, TcpListener},
	path::Path,
	time::Duration,
};

use serde_json::Value;
use tokio::{sync::mpsc::Receiver, time};

use crate::{
	account_login::{self, Shared},
	native_preparation::NativePreparation,
};
use decodex_account_login::LoginHome;
use decodex_codex::app_server_client::{AppServerClient, ServerEvent};
use decodex_protocol::{
	AccountLoginFailure::{
		self, DeviceAuthorizationRejected, LoginFailed, LoginTimedOut, ServiceUnavailable,
	},
	AccountLoginMethod, AccountLoginPrompt, AccountLoginStart, AccountLoginState,
	AccountLoginStatus, AccountLoginUrl, EntityId, WireText,
};

const START_TIMEOUT: Duration = Duration::from_secs(45);
const LOGIN_TIMEOUT: Duration = Duration::from_secs(15 * 60);
const CANCEL_TIMEOUT: Duration = Duration::from_secs(2);

#[derive(Clone)]
pub(super) struct Provider {
	pub(super) preparation: NativePreparation,
	pub(super) system_proxy_fallback: bool,
}
impl Provider {
	/// The daemon runs this future on its single dedicated login worker.
	pub(super) async fn run(
		&self,
		shared: &Shared,
		start: &AccountLoginStart,
		home: &LoginHome,
	) -> Result<Authorization, AccountLoginFailure> {
		let profile = tokio::select! {
			biased;

			_ = shared.cancelled() => return Ok(Authorization::Cancelled),
			result = time::timeout(START_TIMEOUT, self.preparation.profile()) =>
				result.ok().flatten().ok_or(ServiceUnavailable)?,
		};
		let mut process = profile.spawn_login(home).map_err(|_| ServiceUnavailable)?;
		let result = run_process(shared, start, home, &process.client, &mut process.events).await;

		process.shutdown().map_err(|_| ServiceUnavailable)?;

		result
	}
}

#[derive(Debug, Eq, PartialEq)]
pub(super) enum Authorization {
	Completed,
	Cancelled,
}

fn waiting_status(
	session_id: &EntityId,
	method: AccountLoginMethod,
	response: &Value,
) -> Result<AccountLoginStatus, AccountLoginFailure> {
	let (prompt, url) = match method {
		AccountLoginMethod::BrowserRedirect => {
			let url = response["authUrl"]
				.as_str()
				.filter(|url| {
					url.starts_with("https://auth.openai.com/oauth/authorize?")
						&& !url.chars().any(char::is_control)
				})
				.ok_or(LoginFailed)?;

			(None, Some(AccountLoginUrl::new(url).map_err(|_| LoginFailed)?))
		},
		AccountLoginMethod::DeviceCode => {
			let url = response["verificationUrl"]
				.as_str()
				.filter(|url| *url == "https://auth.openai.com/codex/device")
				.ok_or(LoginFailed)?;
			let code = response["userCode"]
				.as_str()
				.filter(|code| {
					(9..=10).contains(&code.len())
						&& code.as_bytes()[4] == b'-'
						&& code.bytes().enumerate().all(|(index, c)| {
							index == 4 || c.is_ascii_uppercase() || c.is_ascii_digit()
						})
				})
				.ok_or(LoginFailed)?;

			(
				Some(AccountLoginPrompt {
					verification_url: AccountLoginUrl::new(url).map_err(|_| LoginFailed)?,
					user_code: WireText::new(code).map_err(|_| LoginFailed)?,
				}),
				None,
			)
		},
	};

	Ok(account_login::status(
		session_id.clone(),
		AccountLoginState::WaitingForBrowser,
		prompt,
		url,
		None,
		None,
	))
}

async fn run_process(
	shared: &Shared,
	start: &AccountLoginStart,
	home: &LoginHome,
	client: &AppServerClient,
	events: &mut Receiver<ServerEvent>,
) -> Result<Authorization, AccountLoginFailure> {
	let codex_home = home.codex_home();

	tokio::select! {
		biased;

		_ = shared.cancelled() => return Ok(Authorization::Cancelled),
		result = time::timeout(START_TIMEOUT, initialize(client, &codex_home)) =>
			result.map_err(|_| ServiceUnavailable)??,
	}

	home.verify_fresh().map_err(|_| ServiceUnavailable)?;

	// The native browser server sends /cancel to an incumbent listener before trying its
	// fallback port. Avoid starting that flow when another application owns this port.
	if start.method == AccountLoginMethod::BrowserRedirect
		&& TcpListener::bind((Ipv4Addr::LOCALHOST, 1_455)).is_err()
	{
		return Err(AccountLoginFailure::BrowserPortUnavailable);
	}

	authorize(client, events, shared, &start.session_id, start.method).await
}

async fn initialize(
	client: &AppServerClient,
	codex_home: &Path,
) -> Result<(), AccountLoginFailure> {
	client
		.initialize(
			serde_json::json!({"clientInfo":{"name":"decodex","version":env!("CARGO_PKG_VERSION")}}),
		)
		.await
		.map_err(|_| ServiceUnavailable)?;

	if client.native_home() != Some(codex_home) {
		return Err(ServiceUnavailable);
	}

	// A managed requirement can override the private home's requested file store. A keyring
	// credential would survive directory cleanup, so reject that session before login/start.
	let response = client
		.request("config/read", serde_json::json!({"includeLayers":false,"excludeOrigins":true}))
		.await
		.map_err(|_| ServiceUnavailable)?;

	if response["config"]["cli_auth_credentials_store"] != "file" {
		return Err(ServiceUnavailable);
	}

	Ok(())
}

async fn authorize(
	client: &AppServerClient,
	events: &mut Receiver<ServerEvent>,
	shared: &Shared,
	session_id: &EntityId,
	method: AccountLoginMethod,
) -> Result<Authorization, AccountLoginFailure> {
	let kind = match method {
		AccountLoginMethod::BrowserRedirect => "chatgpt",
		AccountLoginMethod::DeviceCode => "chatgptDeviceCode",
	};
	// The app-server client queues notifications even when completion beats the start reply.
	let start = client.request("account/login/start", serde_json::json!({"type":kind}));
	let response = tokio::select! {
		biased;

		_ = shared.cancelled() => return Ok(Authorization::Cancelled),
		result = time::timeout(START_TIMEOUT, start) =>
			result.map_err(|_| LoginTimedOut)?.map_err(|_| LoginFailed)?,
	};
	let login_id = response["loginId"]
		.as_str()
		.filter(|id| {
			!id.is_empty()
				&& id.len() <= 128
				&& id.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'-')
		})
		.ok_or(LoginFailed)?;

	if response["type"] != kind {
		return Err(LoginFailed);
	}

	let prompt = waiting_status(session_id, method, &response)?;

	shared.set_status(prompt);

	let completion = tokio::select! {
		biased;

		_ = shared.cancelled() => Ok(Authorization::Cancelled),
		result = time::timeout(LOGIN_TIMEOUT, wait_for_completion(events, method, login_id)) => {
			if let Ok(result) = result {
				return result;
			}

			Err(LoginTimedOut)
		}
	};
	// Cancellation can race completion or lose its acknowledgement. The process owner must
	// still confirm exit and remove the home. No late success can authorize installation.
	let cancel = client.request("account/login/cancel", serde_json::json!({"loginId":login_id}));
	let _ = time::timeout(CANCEL_TIMEOUT, cancel).await;

	completion
}

async fn wait_for_completion(
	events: &mut Receiver<ServerEvent>,
	method: AccountLoginMethod,
	login_id: &str,
) -> Result<Authorization, AccountLoginFailure> {
	while let Some(event) = events.recv().await {
		let ServerEvent::Notification { method: name, params } = event else {
			return Err(LoginFailed);
		};

		if name != "account/login/completed" || params["loginId"].as_str() != Some(login_id) {
			continue;
		}

		// Diagnostic text can include provider details. Only closed local outcomes leave here.
		return match params["success"].as_bool() {
			Some(true) if params["error"].is_null() => Ok(Authorization::Completed),
			Some(false) => match params["error"].as_str() {
				Some("Login timed out" | "device auth timed out after 15 minutes") =>
					Err(LoginTimedOut),
				Some("device auth failed with status 401 Unauthorized")
					if method == AccountLoginMethod::DeviceCode =>
					Err(DeviceAuthorizationRejected),
				_ => Err(LoginFailed),
			},
			_ => Err(LoginFailed),
		};
	}

	Err(LoginFailed)
}

#[cfg(test)]
#[path = "account_login_native_tests.rs"]
mod tests;
