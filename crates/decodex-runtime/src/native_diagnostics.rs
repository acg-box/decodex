//! Keep observations of the supervised process separate from isolated self-tests.
#[path = "native_capability_diagnostics.rs"] mod capabilities;
mod plugins;
mod simulations;

pub(crate) use simulations::Simulations;

use std::time::Duration;

use serde::Deserialize;
use serde_json::Value;
use tokio::time;

use crate::native_preparation::PreparationState;
use decodex_codex::app_server_client::{AppServerClient, ClientError};
use decodex_core::ProcessGenerationId;
use decodex_protocol::{
	AppServerCapability, CodexDiagnosticIssue, DoctorCheck, DoctorComponent,
	NativeProcessDiagnostics,
};

const CHECK_BUDGET: Duration = Duration::from_secs(2);

pub(crate) struct NativeDiagnostics {
	pub(crate) process: NativeProcessDiagnostics,
	pub(crate) plugins: DoctorCheck,
	capabilities: capabilities::Capabilities,
}
impl NativeDiagnostics {
	pub(crate) fn capability(&self, capability: AppServerCapability) -> DoctorCheck {
		self.capabilities.observation(capability)
	}
}

pub(crate) async fn read(
	source: impl Fn() -> Option<(ProcessGenerationId, AppServerClient)>,
	preparation: Option<&PreparationState>,
) -> NativeDiagnostics {
	let mut capabilities = capabilities::Capabilities::installed(preparation);
	let Some((generation, client)) = source() else {
		let plugins = plugins::unknown(match preparation {
			Some(PreparationState::Ready(_)) => CodexDiagnosticIssue::NoActiveProcess,
			Some(PreparationState::Pending) => CodexDiagnosticIssue::RuntimePreparing,
			_ => CodexDiagnosticIssue::RuntimeUnavailable,
		});

		return NativeDiagnostics {
			process: NativeProcessDiagnostics::Inactive,
			plugins,
			capabilities,
		};
	};
	let (process, plugins, ()) =
		tokio::join!(sample(&client), plugins::read(&client), capabilities.check(&client));

	if source().is_none_or(|(current, _)| current != generation) {
		capabilities = capabilities::Capabilities::installed(preparation);

		capabilities.process_changed();

		return NativeDiagnostics {
			process: NativeProcessDiagnostics::Unavailable,
			plugins: plugins::unknown(CodexDiagnosticIssue::ProcessChanged),
			capabilities,
		};
	}

	NativeDiagnostics { process, plugins, capabilities }
}

fn project(value: &Value) -> Option<NativeProcessDiagnostics> {
	#[derive(Deserialize)]
	#[serde(rename_all = "camelCase")]
	struct Process {
		id: u32,
		resident_memory_bytes: Option<u64>,
		physical_footprint_bytes: Option<u64>,
	}

	let process: Process = serde_json::from_value(value["process"].clone()).ok()?;

	(process.id != 0).then_some(NativeProcessDiagnostics::Available {
		process_id: process.id,
		resident_memory_bytes: process.resident_memory_bytes,
		physical_footprint_bytes: process.physical_footprint_bytes,
	})
}

async fn sample(client: &AppServerClient) -> NativeProcessDiagnostics {
	let response =
		time::timeout(CHECK_BUDGET, client.request("server/diagnostics", serde_json::json!({})))
			.await;

	match response {
		Ok(Ok(value)) => project(&value).unwrap_or(NativeProcessDiagnostics::Unavailable),
		Ok(Err(ClientError::Remote(error))) if error.code == -32_601 =>
			NativeProcessDiagnostics::Unsupported,
		_ => NativeProcessDiagnostics::Unavailable,
	}
}

#[cfg(test)]
mod tests {
	use std::{
		collections::HashSet,
		sync::atomic::{AtomicBool, Ordering},
	};

	use tokio::{
		io::{self, AsyncBufReadExt as _, AsyncWriteExt as _, BufReader},
		time::{self, Duration, Instant},
	};

	use crate::native_diagnostics::{
		self, AppServerClient, NativeProcessDiagnostics, ProcessGenerationId, Value,
	};
	use decodex_protocol::{AppServerCapability, CodexDiagnosticIssue, DoctorStatus};

	#[derive(Clone, Copy, Eq, PartialEq)]
	enum History {
		MissingThread,
		MissingTurn,
		SavedTurn,
	}

	#[test]
	fn resource_samples_keep_unknown_memory_and_ignore_unselected_gauges() {
		assert_eq!(
			native_diagnostics::project(
				&serde_json::json!({"process":{"id":17,"residentMemoryBytes":42},"gauges":[{"name":"PRIVATE","value":7}]})
			),
			Some(NativeProcessDiagnostics::Available {
				process_id: 17,
				resident_memory_bytes: Some(42),
				physical_footprint_bytes: None
			})
		);

		for value in [
			serde_json::json!({}),
			serde_json::json!({"process":{"id":0}}),
			serde_json::json!({"process":{"id":17,"residentMemoryBytes":-1}}),
		] {
			assert!(native_diagnostics::project(&value).is_none());
		}
	}

	fn mock_native(history: History) -> (AppServerClient, tokio::task::JoinHandle<()>) {
		mock_with_slow_search(history, 0)
	}

	fn mock_with_slow_search(
		history: History,
		seconds: u64,
	) -> (AppServerClient, tokio::task::JoinHandle<()>) {
		let (local, remote) = io::duplex(4_096);
		let (reader, writer) = io::split(local);
		let (client, events) = AppServerClient::from_io(reader, writer);
		let server = tokio::spawn(async move {
			let _events = events;
			let (reader, mut writer) = io::split(remote);
			let mut lines = BufReader::new(reader).lines();
			let mut methods = HashSet::new();
			let mut delayed = None;
			let request_count = match history {
				History::MissingThread => 5,
				History::MissingTurn => 7,
				History::SavedTurn => 8,
			};

			for _ in 0..request_count {
				let line = lines.next_line().await.unwrap().unwrap();
				let request: Value = serde_json::from_str(&line).unwrap();
				let method = request["method"].as_str().unwrap();

				assert!(methods.insert(method.to_owned()));

				let mut reply = mock_reply(history, method, &request["params"]);

				reply["id"] = request["id"].clone();

				if seconds > 0 && method == "thread/search" {
					delayed = Some(reply);

					continue;
				}

				writer.write_all(format!("{reply}\n").as_bytes()).await.unwrap();
			}

			if let Some(reply) = delayed {
				time::sleep(std::time::Duration::from_secs(seconds)).await;

				writer.write_all(format!("{reply}\n").as_bytes()).await.unwrap();
			}
		});

		(client, server)
	}

	fn mock_reply(history: History, method: &str, params: &Value) -> Value {
		let result = match method {
			"plugin/installed" => {
				assert_eq!(params, &serde_json::json!({}));

				serde_json::json!({"marketplaces":[{"plugins":[{"id":"egm@egm","name":"egm","enabled":true,"installed":true,"availability":"AVAILABLE"}]}]})
			},
			"server/diagnostics" => serde_json::json!({"process":{"id":17},"gauges":[]}),
			"account/read" => {
				assert_eq!(params, &serde_json::json!({"refreshToken":false}));

				serde_json::json!({"account":{"type":"chatgpt"},"requiresOpenaiAuth":true})
			},
			"thread/list" => {
				assert_eq!(
					params,
					&serde_json::json!({"limit":1,"archived":false,"currentAccountOnly":true,"useStateDbOnly":true})
				);

				if history == History::MissingThread {
					serde_json::json!({"data":[],"nextCursor":null})
				} else {
					serde_json::json!({"data":[{"id":"selected"}],"nextCursor":null})
				}
			},
			"thread/search" => {
				assert_eq!(params["limit"], 1);
				assert_eq!(params["currentAccountOnly"], true);
				assert!(
					params["searchTerm"]
						.as_str()
						.is_some_and(|term| term.starts_with("decodex-diagnostics-"))
				);

				if history != History::SavedTurn {
					return serde_json::json!({"error":{"code":-32_601,"message":"Method not found"}});
				}

				serde_json::json!({"data":[],"nextCursor":null})
			},
			"thread/read" if history != History::MissingThread => {
				assert_eq!(
					params,
					&serde_json::json!({"threadId":"selected","includeTurns":false})
				);

				serde_json::json!({"thread":{"id":"selected"}})
			},
			"thread/turns/list" if history != History::MissingThread => {
				assert_eq!(
					params,
					&serde_json::json!({"threadId":"selected","limit":1,"sortDirection":"desc","itemsView":"notLoaded"})
				);

				if history == History::MissingTurn {
					serde_json::json!({"data":[],"nextCursor":null})
				} else {
					serde_json::json!({"data":[{"id":"saved-turn"}],"nextCursor":null})
				}
			},
			"thread/items/list" if history == History::SavedTurn => {
				assert_eq!(
					params,
					&serde_json::json!({"threadId":"selected","turnId":"saved-turn","limit":1,"deferOutput":{"commandExecution":true}})
				);

				serde_json::json!({"data":[],"nextCursor":null})
			},
			_ => panic!("unexpected native diagnostic method: {method}"),
		};

		serde_json::json!({"result":result})
	}

	#[tokio::test]
	async fn diagnostic_read_does_not_start_a_process_and_rejects_changed_generation() {
		let idle = native_diagnostics::read(|| None, None).await;

		assert_eq!(idle.process, NativeProcessDiagnostics::Inactive);
		assert_eq!(
			idle.capability(AppServerCapability::Initialize).codex_issue,
			Some(CodexDiagnosticIssue::RuntimeUnavailable)
		);

		for state in ["same", "stopped", "replaced"] {
			let (client, server) = mock_native(History::MissingThread);
			let called = AtomicBool::new(false);
			let result = native_diagnostics::read(
				|| {
					let after_response = called.swap(true, Ordering::SeqCst);

					if after_response && state == "stopped" {
						return None;
					}

					let id = if after_response && state == "replaced" {
						"10000000-0000-4000-8000-000000000002"
					} else {
						"10000000-0000-4000-8000-000000000001"
					};

					Some((ProcessGenerationId::new(id).unwrap(), client.clone()))
				},
				None,
			)
			.await;

			server.await.unwrap();

			if state == "same" {
				assert_eq!(result.plugins.status, DoctorStatus::Ready);
				assert_eq!(
					result.process,
					NativeProcessDiagnostics::Available {
						process_id: 17,
						resident_memory_bytes: None,
						physical_footprint_bytes: None,
					}
				);
				assert_eq!(
					result.capability(AppServerCapability::ThreadList).status,
					DoctorStatus::Ready
				);
				assert_eq!(
					result.capability(AppServerCapability::PaginatedHistory).codex_issue,
					Some(CodexDiagnosticIssue::NoHistory)
				);
			} else {
				assert_eq!(result.plugins.codex_issue, Some(CodexDiagnosticIssue::ProcessChanged));
				assert!(result.plugins.evidence.is_none());
				assert_eq!(result.process, NativeProcessDiagnostics::Unavailable);
				assert_eq!(
					result.capability(AppServerCapability::ThreadList).codex_issue,
					Some(CodexDiagnosticIssue::ProcessChanged)
				);
			}
		}
	}

	#[tokio::test]
	async fn native_diagnostics_checks_one_saved_turn_and_reports_method_rejection() {
		for history in [History::MissingTurn, History::SavedTurn] {
			let (client, server) = mock_native(history);
			let generation =
				ProcessGenerationId::new("10000000-0000-4000-8000-000000000001").unwrap();
			let result =
				native_diagnostics::read(|| Some((generation.clone(), client.clone())), None).await;

			server.await.unwrap();

			for capability in [
				AppServerCapability::Initialize,
				AppServerCapability::AccountRead,
				AppServerCapability::ThreadList,
				AppServerCapability::ThreadRead,
			] {
				assert_eq!(
					result.capability(capability).status,
					DoctorStatus::Ready,
					"{capability:?}"
				);
			}

			assert_eq!(
				result.capability(AppServerCapability::PaginatedHistory).codex_issue,
				if history == History::SavedTurn {
					None
				} else {
					Some(CodexDiagnosticIssue::NoHistory)
				}
			);
			assert_eq!(
				result.capability(AppServerCapability::ThreadSearch).codex_issue,
				if history == History::SavedTurn {
					None
				} else {
					Some(CodexDiagnosticIssue::MethodUnsupported)
				}
			);
			assert_eq!(
				result.capability(AppServerCapability::ThreadArchive).codex_issue,
				Some(CodexDiagnosticIssue::RuntimeUnavailable)
			);
		}
	}

	#[tokio::test(start_paused = true)]
	async fn slow_search_does_not_consume_the_saved_history_checks() {
		for seconds in [4, 30] {
			let (client, server) = mock_with_slow_search(History::SavedTurn, seconds);
			let generation =
				ProcessGenerationId::new("10000000-0000-4000-8000-000000000001").unwrap();
			let started = Instant::now();
			let report =
				native_diagnostics::read(|| Some((generation.clone(), client.clone())), None).await;

			for capability in [
				AppServerCapability::ThreadList,
				AppServerCapability::ThreadRead,
				AppServerCapability::PaginatedHistory,
			] {
				assert_eq!(
					report.capability(capability).status,
					DoctorStatus::Ready,
					"{capability:?}"
				);
			}

			let search = report.capability(AppServerCapability::ThreadSearch);

			if seconds == 4 {
				assert_eq!(search.status, DoctorStatus::Ready);
			} else {
				assert_eq!(search.codex_issue, Some(CodexDiagnosticIssue::CheckTimedOut));
				assert!(started.elapsed() < Duration::from_secs(15));
			}

			server.abort();
		}
	}
}
