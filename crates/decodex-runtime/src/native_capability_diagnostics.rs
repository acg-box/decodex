//! Bounded read-only checks against the retained native Agent connection.

use std::{future::Future, time::Duration};

use serde_json::Value;
use tokio::time;

use crate::{native_diagnostics::CHECK_BUDGET, native_preparation::PreparationState};
use decodex_codex::{
	Capability, SchemaContract,
	app_server_client::{AppServerClient, ClientError},
};
use decodex_protocol::{
	AppServerCapability, CodexDiagnosticIssue, DoctorCheck, DoctorComponent, DoctorIssue,
	DoctorStatus,
};

// A native content search can also scan compressed history. Leave headroom for the
// service round trip inside the 15-second Doctor client timeout.
const SEARCH_BUDGET: Duration = Duration::from_secs(10);

pub(super) struct Capabilities {
	issues: [Option<CodexDiagnosticIssue>; AppServerCapability::ALL.len()],
}
impl Capabilities {
	pub(super) fn installed(preparation: Option<&PreparationState>) -> Self {
		let issues = AppServerCapability::ALL.map(|capability| {
			Some(match preparation {
				Some(PreparationState::Ready(profile)) => {
					if !advertises(profile.diagnostic_schema(), capability) {
						CodexDiagnosticIssue::MethodUnsupported
					} else if schema_only(capability) {
						CodexDiagnosticIssue::SchemaOnly
					} else {
						CodexDiagnosticIssue::NoActiveProcess
					}
				},
				Some(PreparationState::Pending) => CodexDiagnosticIssue::RuntimePreparing,
				_ => CodexDiagnosticIssue::RuntimeUnavailable,
			})
		});

		Self { issues }
	}

	pub(super) fn process_changed(&mut self) {
		for capability in AppServerCapability::ALL {
			if !schema_only(capability) && self.can_run(capability) {
				self.set(capability, Some(CodexDiagnosticIssue::ProcessChanged));
			}
		}
	}

	pub(super) async fn check(&mut self, client: &AppServerClient) {
		// Admission completed the typed initialize handshake before publishing this client.
		if self.can_run(AppServerCapability::Initialize) {
			self.set(AppServerCapability::Initialize, None);
		}

		let (account, search, ()) = tokio::join!(
			when_enabled(self.can_run(AppServerCapability::AccountRead), account(client)),
			when_enabled(self.can_run(AppServerCapability::ThreadSearch), thread_search(client)),
			self.check_saved_history(client),
		);

		if let Some(account) = account {
			self.set(AppServerCapability::AccountRead, account.err());
		}
		if let Some(search) = search {
			self.set(AppServerCapability::ThreadSearch, search.err());
		}
	}

	// Only the conversation list is a prerequisite for these two checks.
	async fn check_saved_history(&mut self, client: &AppServerClient) {
		let list =
			when_enabled(self.can_run(AppServerCapability::ThreadList), thread_list(client)).await;
		let thread = match list {
			Some(Ok(thread)) => {
				self.set(AppServerCapability::ThreadList, None);

				thread.ok_or(CodexDiagnosticIssue::NoHistory)
			},
			Some(Err(issue)) => {
				self.set(AppServerCapability::ThreadList, Some(issue));

				Err(CodexDiagnosticIssue::HistoryLookupFailed)
			},
			None => Err(CodexDiagnosticIssue::HistoryLookupFailed),
		};
		let (metadata, history) = tokio::join!(
			when_enabled(
				self.can_run(AppServerCapability::ThreadRead),
				read_thread(client, &thread)
			),
			when_enabled(
				self.can_run(AppServerCapability::PaginatedHistory),
				read_history(client, &thread)
			),
		);

		if let Some(metadata) = metadata {
			self.set(AppServerCapability::ThreadRead, metadata.err());
		}
		if let Some(history) = history {
			self.set(AppServerCapability::PaginatedHistory, history.err());
		}
	}

	pub(super) fn observation(&self, capability: AppServerCapability) -> DoctorCheck {
		let issue = self.issues[index(capability)];
		let status = match issue {
			None => DoctorStatus::Ready,
			Some(CodexDiagnosticIssue::SignInRequired) =>
				DoctorStatus::Unavailable(DoctorIssue::Authentication),
			Some(
				CodexDiagnosticIssue::MethodUnsupported
				| CodexDiagnosticIssue::CheckTimedOut
				| CodexDiagnosticIssue::CheckRejected
				| CodexDiagnosticIssue::ResponseInvalid
				| CodexDiagnosticIssue::ConnectionUnavailable,
			) => DoctorStatus::Unavailable(DoctorIssue::NotProbed),
			Some(_) => DoctorStatus::Unknown(DoctorIssue::NotProbed),
		};

		DoctorCheck::new(DoctorComponent::AppServerCapability(capability), status)
			.with_codex_issue(issue)
	}

	fn set(&mut self, capability: AppServerCapability, issue: Option<CodexDiagnosticIssue>) {
		self.issues[index(capability)] = issue;
	}

	fn can_run(&self, capability: AppServerCapability) -> bool {
		self.issues[index(capability)] != Some(CodexDiagnosticIssue::MethodUnsupported)
	}
}

pub(super) async fn request(
	client: &AppServerClient,
	method: &'static str,
	params: Value,
) -> Result<Value, CodexDiagnosticIssue> {
	let budget = if method == "thread/search" { SEARCH_BUDGET } else { CHECK_BUDGET };

	match time::timeout(budget, client.request(method, params)).await {
		Ok(Ok(result)) => Ok(result),
		Ok(Err(ClientError::Remote(error))) if error.code == -32_601 =>
			Err(CodexDiagnosticIssue::MethodUnsupported),
		Ok(Err(ClientError::Remote(_))) => Err(CodexDiagnosticIssue::CheckRejected),
		Ok(Err(ClientError::InvalidFrame | ClientError::FrameTooLarge)) =>
			Err(CodexDiagnosticIssue::ResponseInvalid),
		Ok(Err(_)) => Err(CodexDiagnosticIssue::ConnectionUnavailable),
		Err(_) => Err(CodexDiagnosticIssue::CheckTimedOut),
	}
}

fn index(capability: AppServerCapability) -> usize {
	AppServerCapability::ALL
		.iter()
		.position(|item| *item == capability)
		.expect("all native capabilities have a diagnostic slot")
}

fn schema_only(capability: AppServerCapability) -> bool {
	matches!(
		capability,
		AppServerCapability::ThreadArchive | AppServerCapability::NativeCollaboration
	)
}

fn advertises(schema: &SchemaContract, capability: AppServerCapability) -> bool {
	match capability {
		AppServerCapability::Initialize => schema.advertises_capability(Capability::Initialize),
		AppServerCapability::AccountRead => schema.advertises_capability(Capability::AccountRead),
		AppServerCapability::ThreadList => schema.advertises_capability(Capability::ThreadList),
		AppServerCapability::ThreadRead => schema.advertises_capability(Capability::ThreadRead),
		AppServerCapability::ThreadArchive =>
			schema.advertises_capability(Capability::ThreadArchive),
		AppServerCapability::PaginatedHistory =>
			schema.advertises_request("thread/turns/list")
				&& schema.advertises_request("thread/items/list"),
		AppServerCapability::NativeCollaboration =>
			schema.advertises_capability(Capability::NativeCollaboration),
		AppServerCapability::ThreadSearch => schema.advertises_capability(Capability::ThreadSearch),
	}
}

fn page_rows(value: &Value) -> Result<&[Value], CodexDiagnosticIssue> {
	if !matches!(value.get("nextCursor"), None | Some(Value::Null)) {
		let cursor = value["nextCursor"].as_str().filter(|s| !s.is_empty() && s.len() <= 4_096);

		if cursor.is_none() {
			return Err(CodexDiagnosticIssue::ResponseInvalid);
		}
	}

	value["data"]
		.as_array()
		.filter(|rows| rows.len() <= 1)
		.map(Vec::as_slice)
		.ok_or(CodexDiagnosticIssue::ResponseInvalid)
}

fn id(value: &Value) -> Result<&str, CodexDiagnosticIssue> {
	value
		.as_str()
		.filter(|id| !id.is_empty() && id.len() <= 512 && !id.chars().any(char::is_control))
		.ok_or(CodexDiagnosticIssue::ResponseInvalid)
}

async fn account(client: &AppServerClient) -> Result<(), CodexDiagnosticIssue> {
	let account =
		request(client, "account/read", serde_json::json!({"refreshToken":false})).await?;

	if account["requiresOpenaiAuth"].as_bool().is_none() {
		return Err(CodexDiagnosticIssue::ResponseInvalid);
	}

	match account.get("account") {
		Some(Value::Null) => Err(CodexDiagnosticIssue::SignInRequired),
		Some(identity) if identity["type"].as_str().is_some_and(|kind| !kind.is_empty()) => Ok(()),
		_ => Err(CodexDiagnosticIssue::ResponseInvalid),
	}
}

async fn thread_list(client: &AppServerClient) -> Result<Option<String>, CodexDiagnosticIssue> {
	let page = request(
		client,
		"thread/list",
		serde_json::json!({
			"limit":1, "archived":false, "currentAccountOnly":true, "useStateDbOnly":true
		}),
	)
	.await?;
	let rows = page_rows(&page)?;

	rows.first().map(|row| id(&row["id"]).map(str::to_owned)).transpose()
}

async fn thread_search(client: &AppServerClient) -> Result<(), CodexDiagnosticIssue> {
	let page = request(
		client,
		"thread/search",
		serde_json::json!({
			"searchTerm":"decodex-diagnostics-6fbaf35a-e051-49e6-a172-7b6afd99a1ea",
			"limit":1, "archived":false, "currentAccountOnly":true
		}),
	)
	.await?;

	for row in page_rows(&page)? {
		id(&row["thread"]["id"])?;
	}

	Ok(())
}

async fn read_thread(
	client: &AppServerClient,
	thread: &Result<String, CodexDiagnosticIssue>,
) -> Result<(), CodexDiagnosticIssue> {
	let thread = thread.as_deref().map_err(|issue| *issue)?;
	let response =
		request(client, "thread/read", serde_json::json!({"threadId":thread,"includeTurns":false}))
			.await?;

	if response["thread"]["id"].as_str() == Some(thread) {
		Ok(())
	} else {
		Err(CodexDiagnosticIssue::ResponseInvalid)
	}
}

async fn read_history(
	client: &AppServerClient,
	thread: &Result<String, CodexDiagnosticIssue>,
) -> Result<(), CodexDiagnosticIssue> {
	let thread = thread.as_deref().map_err(|issue| *issue)?;
	let turns = request(
		client,
		"thread/turns/list",
		serde_json::json!({
			"threadId":thread,"limit":1,"sortDirection":"desc","itemsView":"notLoaded"
		}),
	)
	.await?;
	let turn = page_rows(&turns)?.first().ok_or(CodexDiagnosticIssue::NoHistory)?;
	let turn_id = id(&turn["id"])?;
	let items = request(
		client,
		"thread/items/list",
		serde_json::json!({
			"threadId":thread,"turnId":turn_id,"limit":1,"deferOutput":{"commandExecution":true}
		}),
	)
	.await?;

	for row in page_rows(&items)? {
		if row["turnId"].as_str() != Some(turn_id) {
			return Err(CodexDiagnosticIssue::ResponseInvalid);
		}

		id(&row["item"]["id"])?;
	}

	Ok(())
}

async fn when_enabled<T>(enabled: bool, read: impl Future<Output = T>) -> Option<T> {
	if enabled { Some(read.await) } else { None }
}
