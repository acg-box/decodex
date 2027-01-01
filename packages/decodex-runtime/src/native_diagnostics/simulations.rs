//! Run self-tests on throwaway data. No live client or user thread can enter these checks.

mod model;

use std::{
	fs,
	net::Ipv4Addr,
	path::Path,
	sync::{Arc, Mutex, PoisonError},
	time::Duration,
};

use futures_util::future::{BoxFuture, FutureExt as _, Shared, WeakShared};
use serde_json::Value;
use tokio::{net::TcpListener, process::Command, sync::mpsc::Receiver, task, time};

use crate::{
	account_launch::AttestedAppServerProfile,
	native_agents,
	native_diagnostics::{
		AppServerClient, ClientError, DoctorCheck, DoctorComponent, PreparationState,
	},
};
use decodex_codex::{
	Capability,
	app_server_client::{ServerEvent, ThreadArchiveState},
};
use decodex_core::{BlobStore, DecodexRoot, ServerIdentity, StorageError};
use decodex_protocol::{
	AppServerCapability, CodexDiagnosticIssue, DoctorEvidence, DoctorIssue, DoctorStatus,
};
use model::{ARCHIVE, DELEGATE, REPLY};

type Outcome<T = ()> = Result<T, CodexDiagnosticIssue>;

type Run = BoxFuture<'static, SelfTests>;

const SAMPLE: &str = "Decodex local sample";

/// Only readers own a run. The last reader to leave also drops the isolated child.
#[derive(Default)]
pub(crate) struct Simulations {
	running: Mutex<Option<WeakShared<Run>>>,
}
impl Simulations {
	pub(crate) async fn run(
		&self,
		preparation: Option<&PreparationState>,
		storage_available: bool,
	) -> SelfTests {
		// A service has one immutable profile once prepared. A storage-only check
		// during preparation must not suppress the first native run.
		let Some(PreparationState::Ready(profile)) = preparation else {
			return SelfTests { storage: storage_check(storage_available).await, native: None };
		};
		let profile = profile.clone();

		self.share(async move {
			let (storage, native) =
				tokio::join!(storage_check(storage_available), native_checks(profile));

			SelfTests { storage, native }
		})
		.await
	}

	fn share(&self, run: impl Future<Output = SelfTests> + Send + 'static) -> Shared<Run> {
		let mut running = self.running.lock().unwrap_or_else(PoisonError::into_inner);

		// A slow reader can still hold a completed run. Refreshes need fresh results.
		if let Some(current) = running.as_ref().and_then(WeakShared::upgrade)
			&& current.peek().is_none()
		{
			return current;
		}

		let next = run.boxed().shared();

		*running = next.downgrade();

		next
	}
}

#[derive(Clone, Copy)]
pub(crate) struct SelfTests {
	pub(crate) storage: Option<DoctorCheck>,
	native: Option<NativeTests>,
}
impl SelfTests {
	pub(crate) fn result(&self, check: DoctorCheck) -> DoctorCheck {
		let Some(results) = self.native else { return check };

		// A successful simulation must never override a missing native capability.
		if check.codex_issue != Some(CodexDiagnosticIssue::SchemaOnly) {
			return check;
		}

		let outcome = match check.component {
			DoctorComponent::AppServerCapability(AppServerCapability::ThreadArchive) =>
				results.archive,
			DoctorComponent::AppServerCapability(AppServerCapability::ThreadSearch) =>
				results.search,
			DoctorComponent::AppServerCapability(AppServerCapability::NativeCollaboration) =>
				results.collaboration,
			_ => return check,
		};
		let status = if outcome.is_ok() {
			DoctorStatus::Ready
		} else {
			DoctorStatus::Unavailable(DoctorIssue::Simulation)
		};

		DoctorCheck::new(check.component, status)
			.with_evidence(DoctorEvidence::Simulation)
			.with_codex_issue(outcome.err())
	}
}

#[derive(Clone, Copy)]
struct NativeTests {
	search: Outcome,
	archive: Outcome,
	collaboration: Outcome,
}

// Do not send any input if the host selected a different provider or project.
fn sample_thread<'a>(thread: &'a Value, home: &Path, provider: &str) -> Option<&'a str> {
	if thread["modelProvider"] != provider || Path::new(thread["cwd"].as_str()?) != home {
		return None;
	}

	thread["thread"]["id"].as_str().filter(|id| !id.is_empty())
}

fn check_bytes() -> Option<()> {
	let dir = tempfile::tempdir().ok()?;
	let root = DecodexRoot::new(dir.path().canonicalize().ok()?.join("storage")).ok()?;
	let store = BlobStore::open(root.paths()).ok()?;
	let sample = b"Decodex storage sample";
	let hash = store.put(sample).ok()?;

	if store.read(hash).ok()? != sample {
		return None;
	}

	fs::write(store.path_for(hash), b"Decodex storage change").ok()?;

	matches!(store.read(hash), Err(StorageError::BlobIntegrityMismatch)).then_some(())
}

async fn storage_check(available: bool) -> Option<DoctorCheck> {
	if !available {
		return None;
	}

	let status =
		match time::timeout(Duration::from_secs(2), task::spawn_blocking(check_bytes)).await {
			Ok(Ok(Some(()))) => DoctorStatus::Ready,
			_ => DoctorStatus::Unavailable(DoctorIssue::Simulation),
		};

	Some(
		DoctorCheck::new(DoctorComponent::BlobIntegrity, status)
			.with_evidence(DoctorEvidence::Simulation),
	)
}

async fn native_checks(profile: Arc<AttestedAppServerProfile>) -> Option<NativeTests> {
	let schema = profile.diagnostic_schema();
	let archive = schema.advertises_capability(Capability::ThreadArchive);
	let search = schema.advertises_capability(Capability::ThreadSearch);
	let collaboration = schema.advertises_capability(Capability::NativeCollaboration);

	if !archive && !search && !collaboration {
		return None;
	}

	let failed =
		|issue| NativeTests { archive: Err(issue), search: Err(issue), collaboration: Err(issue) };
	// A later check can use the rest of the shared budget. Keep each result
	// as it arrives so the deadline cannot invalidate a completed check.
	let mut tests = failed(CodexDiagnosticIssue::CheckTimedOut);
	let run = isolated(profile, archive, search, collaboration, &mut tests);

	match time::timeout(Duration::from_secs(9), run).await {
		Ok(Err(issue)) => Some(failed(issue)),
		_ => Some(tests),
	}
}

async fn isolated(
	profile: Arc<AttestedAppServerProfile>,
	archive: bool,
	search: bool,
	collaboration: bool,
	tests: &mut NativeTests,
) -> Outcome {
	let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))
		.await
		.map_err(|_| CodexDiagnosticIssue::ConnectionUnavailable)?;
	let port =
		listener.local_addr().map_err(|_| CodexDiagnosticIssue::ConnectionUnavailable)?.port();
	let (dir, home, command, session) = task::spawn_blocking(move || {
		let dir = tempfile::tempdir().ok()?;
		let home = dir.path().canonicalize().ok()?;
		let session = ServerIdentity::generate().ok()?;

		fs::write(home.join("config.toml"), model::config(port, &session)).ok()?;

		let command = profile.diagnostic_command(&home).ok()?;

		Some((dir, home, command, session))
	})
	.await
	.ok()
	.flatten()
	.ok_or(CodexDiagnosticIssue::ConnectionUnavailable)?;
	let mut child = Command::from(command)
		.kill_on_drop(true)
		.spawn()
		.map_err(|_| CodexDiagnosticIssue::ConnectionUnavailable)?;
	let (client, mut events) = AppServerClient::from_io(
		child.stdout.take().ok_or(CodexDiagnosticIssue::ConnectionUnavailable)?,
		child.stdin.take().ok_or(CodexDiagnosticIssue::ConnectionUnavailable)?,
	);
	let result = tokio::select! {
		_ = model::serve(listener, session) => Err(CodexDiagnosticIssue::ConnectionUnavailable),
		result = exercise(&client, &mut events, &home, archive, search, collaboration, tests) => result,
	};
	// Reap this specific child before disposing of its home. Cancellation also
	// kills the child, even if the caller leaves Diagnostics mid-request.
	let _ = child.kill().await;

	drop(dir);

	result
}

async fn exercise(
	client: &AppServerClient,
	events: &mut Receiver<ServerEvent>,
	home: &Path,
	archive: bool,
	search: bool,
	collaboration: bool,
	tests: &mut NativeTests,
) -> Outcome {
	let response = client
		.initialize(serde_json::json!({
			"clientInfo":{"name":"decodex_diagnostics","version":env!("CARGO_PKG_VERSION")},
			"capabilities":{"experimentalApi":true}
		}))
		.await
		.map_err(|_| CodexDiagnosticIssue::ConnectionUnavailable)?;

	if response["codexHome"].as_str().map(Path::new) != Some(home) {
		return Err(CodexDiagnosticIssue::ResponseInvalid);
	}
	// The search and archive checks share a completed local turn. A search failure
	// must not suppress the archive check, or require an active account.
	if search || archive {
		let sample = bounded(async {
			let (id, turn) = start(client, home, ARCHIVE).await?;

			wait_for_reply(events, &id, &turn, false).await?;

			Ok(id)
		})
		.await;

		if search {
			tests.search = match &sample {
				Ok(id) => bounded(search_sample(client, id)).await,
				Err(issue) => Err(*issue),
			};
		}
		if archive {
			tests.archive = match &sample {
				Ok(id) => bounded(archive_round_trip(client, id)).await,
				Err(issue) => Err(*issue),
			};
		}
	}
	if collaboration {
		tests.collaboration = bounded(delegated_reply(client, events, home)).await;
	}

	Ok(())
}

async fn bounded<T>(test: impl Future<Output = Result<T, ClientError>>) -> Outcome<T> {
	match time::timeout(Duration::from_secs(3), test).await {
		Ok(Ok(value)) => Ok(value),
		Ok(Err(ClientError::InvalidFrame)) => Err(CodexDiagnosticIssue::ResponseInvalid),
		Ok(Err(_)) => Err(CodexDiagnosticIssue::CheckRejected),
		Err(_) => Err(CodexDiagnosticIssue::CheckTimedOut),
	}
}

async fn start(
	client: &AppServerClient,
	home: &Path,
	provider: &str,
) -> Result<(String, String), ClientError> {
	let thread = client
		.thread_start(serde_json::json!({
			"cwd": home,
			"historyMode": "paginated",
			"modelProvider": provider,
			"approvalPolicy": "never",
			"sandbox": "read-only"
		}))
		.await?;
	let id = sample_thread(&thread, home, provider).ok_or(ClientError::InvalidFrame)?;
	let started = client
		.turn_start(serde_json::json!({"threadId":id,"input":[{"type":"text","text":SAMPLE}]}))
		.await?;
	let turn = started["turn"]["id"].as_str().ok_or(ClientError::InvalidFrame)?;

	Ok((id.to_owned(), turn.to_owned()))
}

async fn search_sample(client: &AppServerClient, id: &str) -> Result<(), ClientError> {
	let page = client
		.search_threads(
			serde_json::json!({
				"searchTerm": SAMPLE, "limit": 1, "archived": false, "currentAccountOnly": true
			}),
			|_| async {},
		)
		.await?;
	let Some([hit]) = page["data"].as_array().map(Vec::as_slice) else {
		return Err(ClientError::InvalidFrame);
	};

	if hit["thread"]["id"] != id || !hit["snippet"].as_str().is_some_and(|s| s.contains(SAMPLE)) {
		return Err(ClientError::InvalidFrame);
	}

	Ok(())
}

async fn archive_round_trip(client: &AppServerClient, id: &str) -> Result<(), ClientError> {
	if client.thread_archive_state(id).await? != ThreadArchiveState::Active {
		return Err(ClientError::InvalidFrame);
	}

	client.request("thread/archive", serde_json::json!({"threadId":id})).await?;

	if client.thread_archive_state(id).await? != ThreadArchiveState::Archived {
		return Err(ClientError::InvalidFrame);
	}

	client.thread_unarchive(id).await?;

	if client.thread_archive_state(id).await? != ThreadArchiveState::Active {
		return Err(ClientError::InvalidFrame);
	}

	Ok(())
}

async fn delegated_reply(
	client: &AppServerClient,
	events: &mut Receiver<ServerEvent>,
	home: &Path,
) -> Result<(), ClientError> {
	let (id, turn) = start(client, home, DELEGATE).await?;
	let child = wait_for_reply(events, &id, &turn, true).await?.ok_or(ClientError::InvalidFrame)?;
	let list = client
		.request(
			"thread/list",
			serde_json::json!({
				"ancestorThreadId":id,
				"sourceKinds":["subAgentThreadSpawn"],
				"archived":false,
				"modelProviders":[],
				"limit":2,
				"useStateDbOnly":true
			}),
		)
		.await?;
	let member = native_agents::observation(&list["data"][0]).ok_or(ClientError::InvalidFrame)?;

	if member.thread_id != child || member.parent_thread_id != id || child == id {
		return Err(ClientError::InvalidFrame);
	}

	Ok(())
}

// Parent and child completion notifications may arrive in either order.
async fn wait_for_reply(
	events: &mut Receiver<ServerEvent>,
	root: &str,
	turn: &str,
	delegate: bool,
) -> Result<Option<String>, ClientError> {
	let mut parent_done = false;
	let mut child = None;
	let mut child_done = false;

	while let Some(event) = events.recv().await {
		let ServerEvent::Notification { method, params } = event else { continue };
		let thread = &params["threadId"];

		if delegate
			&& child.is_none()
			&& method == "item/completed"
			&& thread != root
			&& params["item"]["type"] == "agentMessage"
			&& params["item"]["text"] == REPLY
		{
			child = Some((
				thread.as_str().ok_or(ClientError::InvalidFrame)?.to_owned(),
				params["turnId"].as_str().ok_or(ClientError::InvalidFrame)?.to_owned(),
			));
		}
		if method != "turn/completed" {
			continue;
		}

		let completed = &params["turn"];

		if thread == root && completed["id"] == turn {
			parent_done = true;
		} else if child
			.as_ref()
			.is_some_and(|(id, child_turn)| thread == id && completed["id"] == *child_turn)
		{
			child_done = true;
		} else {
			continue;
		}
		if completed["status"] != "completed" {
			return Err(ClientError::InvalidFrame);
		}
		if parent_done && (!delegate || child_done) {
			return Ok(child.map(|(id, _)| id));
		}
	}

	Err(ClientError::Closed)
}

#[cfg(test)]
mod tests {
	use std::path::Path;

	use serde_json::Value;
	use tokio::sync::{mpsc, oneshot};

	use crate::native_diagnostics::simulations::{
		self, AppServerCapability, CodexDiagnosticIssue, DoctorCheck, DoctorComponent,
		DoctorEvidence, DoctorIssue, DoctorStatus, NativeTests, SelfTests, ServerEvent,
		Simulations, model,
	};

	#[test]
	fn only_a_thread_in_the_test_home_on_the_local_provider_can_receive_input() {
		let home = Path::new("/fixture");
		let mut reply = serde_json::json!({
			"cwd": "/fixture", "modelProvider": "diagnostic_archive", "thread": {"id":"sample"}
		});

		assert_eq!(simulations::sample_thread(&reply, home, model::ARCHIVE), Some("sample"));
		assert!(simulations::sample_thread(&reply, Path::new("/other"), model::ARCHIVE).is_none());

		reply["modelProvider"] = serde_json::json!("diagnostic_delegate");

		assert!(simulations::sample_thread(&reply, home, model::ARCHIVE).is_none());
	}

	#[test]
	fn a_failed_test_leaves_other_results_and_missing_capabilities_intact() {
		let tests = SelfTests {
			storage: None,
			native: Some(NativeTests {
				search: Ok(()),
				archive: Err(CodexDiagnosticIssue::CheckTimedOut),
				collaboration: Ok(()),
			}),
		};
		let initial = |capability, issue| {
			DoctorCheck::new(
				DoctorComponent::AppServerCapability(capability),
				DoctorStatus::Unknown(DoctorIssue::NotProbed),
			)
			.with_codex_issue(Some(issue))
		};
		let failed = tests
			.result(initial(AppServerCapability::ThreadArchive, CodexDiagnosticIssue::SchemaOnly));

		assert_eq!(failed.status, DoctorStatus::Unavailable(DoctorIssue::Simulation));
		assert_eq!(failed.codex_issue, Some(CodexDiagnosticIssue::CheckTimedOut));

		let child =
			initial(AppServerCapability::NativeCollaboration, CodexDiagnosticIssue::SchemaOnly);

		assert_eq!(tests.result(child).status, DoctorStatus::Ready);

		let missing = initial(
			AppServerCapability::NativeCollaboration,
			CodexDiagnosticIssue::MethodUnsupported,
		);

		assert_eq!(tests.result(missing), missing);

		let search = tests
			.result(initial(AppServerCapability::ThreadSearch, CodexDiagnosticIssue::SchemaOnly));

		assert_eq!(search.status, DoctorStatus::Ready);
		assert_eq!(search.evidence, Some(DoctorEvidence::Simulation));

		let live = initial(AppServerCapability::ThreadSearch, CodexDiagnosticIssue::NoHistory);

		assert_eq!(tests.result(live), live);
	}

	#[tokio::test]
	async fn search_needs_the_sample_in_the_final_page_of_the_exact_conversation() {
		let (send, frames) = mpsc::channel(8);
		let (out, mut requests) = mpsc::channel(8);
		let (client, _events) = simulations::AppServerClient::from_framed(1, frames, out).unwrap();
		let sample = simulations::SAMPLE;
		let hit = serde_json::json!({"thread":{"id":"local"},"snippet":sample});

		for (rows, expected) in [
			(serde_json::json!([]), false),
			(serde_json::json!([{"thread":{"id":"other"},"snippet":sample}]), false),
			(serde_json::json!([{"thread":{"id":"local"},"snippet":"unrelated"}]), false),
			(serde_json::json!([hit]), true),
		] {
			let server = async {
				let frame = requests.recv().await.unwrap();

				assert_eq!(frame["method"], "thread/search/stream");
				assert_eq!(frame["params"]["searchTerm"], sample);

				let id = &frame["id"];

				send.send(Ok(
					serde_json::json!({"method":"thread/search/partial","params":{"requestId":id,"data":[hit]}}),
				))
				.await
				.unwrap();
				send.send(Ok(
					serde_json::json!({"id":id,"result":{"data":rows,"nextCursor":null}}),
				))
				.await
				.unwrap();
			};
			let (result, ()) = tokio::join!(simulations::search_sample(&client, "local"), server);

			assert_eq!(result.is_ok(), expected);
		}
	}

	#[tokio::test]
	async fn overlapping_reports_share_one_run_but_a_refresh_skips_completed_results() {
		let simulations = Simulations::default();
		let (finish, done) = oneshot::channel();
		let mut first = simulations.share(async move {
			done.await.expect("release the first simulation");

			SelfTests {
				storage: None,
				native: Some(NativeTests {
					search: Ok(()),
					archive: Ok(()),
					collaboration: Err(CodexDiagnosticIssue::CheckTimedOut),
				}),
			}
		});

		assert!(futures_util::poll!(&mut first).is_pending());

		let second = simulations.share(async { panic!("duplicate run") });
		let slow = simulations.share(async { panic!("duplicate run") });

		finish.send(()).expect("waiting for completion");

		for report in [first.await, second.await] {
			let native = report.native.expect("shared native results");

			assert_eq!(native.archive, Ok(()));
			assert_eq!(native.collaboration, Err(CodexDiagnosticIssue::CheckTimedOut));
		}

		// The slow reader has not consumed the first result yet.
		let fresh = simulations
			.share(async {
				SelfTests {
					storage: None,
					native: Some(NativeTests {
						search: Ok(()),
						archive: Ok(()),
						collaboration: Ok(()),
					}),
				}
			})
			.await;

		assert_eq!(fresh.native.expect("new result").collaboration, Ok(()));
		assert_eq!(
			slow.await.native.expect("first result").collaboration,
			Err(CodexDiagnosticIssue::CheckTimedOut)
		);
	}

	#[tokio::test]
	async fn dropping_one_reader_preserves_the_run_until_the_last_reader_leaves() {
		let simulations = Simulations::default();
		let (finish, done) = oneshot::channel::<()>();
		let mut first = simulations.share(async move {
			done.await.expect("finish simulation");

			SelfTests { storage: None, native: None }
		});

		assert!(futures_util::poll!(&mut first).is_pending());

		let mut second = simulations.share(async { panic!("duplicate run") });

		drop(first);

		assert!(!finish.is_closed());
		assert!(futures_util::poll!(&mut second).is_pending());

		drop(second);

		assert!(finish.is_closed());

		let retry = simulations.share(async { SelfTests { storage: None, native: None } }).await;

		assert!(retry.native.is_none());
	}

	#[tokio::test]
	async fn storage_sample_does_not_override_an_unavailable_store() {
		let simulations = Simulations::default();
		let tests = simulations.run(None, true).await;

		assert!(tests.native.is_none());
		assert_eq!(
			tests.storage,
			Some(
				DoctorCheck::new(DoctorComponent::BlobIntegrity, DoctorStatus::Ready)
					.with_evidence(DoctorEvidence::Simulation)
			)
		);
		assert!(simulations.run(None, false).await.storage.is_none());
	}

	#[tokio::test]
	async fn collaboration_needs_the_matching_successful_child_turn_and_parent() {
		let event = |method: &str, params: Value| ServerEvent::Notification {
			method: method.to_owned(),
			params,
		};
		let done = |thread: &str, turn: &str, status: &str| {
			event(
				"turn/completed",
				serde_json::json!({"threadId":thread, "turn":{"id":turn, "status":status}}),
			)
		};
		let reply = |thread: &str, text: &str| {
			event(
				"item/completed",
				serde_json::json!({"threadId":thread,"turnId":"b","item":{"type":"agentMessage","text":text}}),
			)
		};

		for (thread, text, turn, status, parent_first, valid) in [
			("child", model::REPLY, "b", "completed", true, true),
			("child", model::REPLY, "b", "completed", false, true),
			("child", model::REPLY, "b", "failed", true, false),
			("child", model::REPLY, "wrong", "completed", false, false),
			("root", model::REPLY, "b", "completed", true, false),
			("child", "wrong reply", "b", "completed", true, false),
		] {
			let (tx, mut rx) = mpsc::channel(4);

			if parent_first {
				tx.try_send(done("root", "a", "completed")).unwrap();
			}

			tx.try_send(reply(thread, text)).unwrap();
			tx.try_send(done("child", turn, status)).unwrap();

			if !parent_first {
				tx.try_send(done("root", "a", "completed")).unwrap();
			}

			drop(tx);

			let result = simulations::wait_for_reply(&mut rx, "root", "a", true).await;

			assert_eq!(result.is_ok(), valid);

			if valid {
				assert_eq!(result.unwrap().as_deref(), Some("child"));
			}
		}
	}
}
