//! A single source-bound native fork. The caller owns intent and reply recovery.

use std::iter;

use serde_json::Value;

use crate::{
	ThreadCwd,
	app_server_client::{AppServerClient, ClientError, HistoryGuard, NativeThreadModelSettings},
};

/// Select the exact persisted prefix of a source conversation.
pub enum ThreadForkBoundary<'a> {
	/// Exclude the selected input turn. The first turn produces an empty native fork.
	BeforeInput(&'a str),
	/// Include the selected completed turn.
	AfterTurn(&'a str),
	/// Keep the reviewed completed prefix attached to its native source.
	AttachedAfterTurn(&'a str),
	/// Snapshot the source at the time of the request, including an active turn.
	AttachedCurrent,
	/// An in-memory copy of the source, optionally up to a completed turn.
	TemporarySideChat(Option<&'a str>),
}

impl AppServerClient {
	/// Submit once after durable reservation. This never reverts the source or submits input.
	/// Persist the acknowledged identity before subsequent history reads can fail.
	pub async fn fork_thread_at_boundary(
		&self,
		source: &str,
		boundary: ThreadForkBoundary<'_>,
		guard: HistoryGuard,
	) -> Result<Value, ClientError> {
		self.fork_thread_with_provider(source, boundary, guard, None).await
	}

	/// Explicit recovery may create a new branch on the native current provider.
	/// The ordinary fork continues to retain its source provider.
	pub async fn fork_thread_with_provider(
		&self,
		source: &str,
		boundary: ThreadForkBoundary<'_>,
		guard: HistoryGuard,
		current_provider: Option<&str>,
	) -> Result<Value, ClientError> {
		let attached = matches!(
			boundary,
			ThreadForkBoundary::AttachedAfterTurn(_) | ThreadForkBoundary::AttachedCurrent
		);
		let cutoff = match boundary {
			ThreadForkBoundary::AttachedCurrent | ThreadForkBoundary::TemporarySideChat(None) =>
				None,
			ThreadForkBoundary::TemporarySideChat(Some(turn)) => Some(("lastTurnId", turn)),
			ThreadForkBoundary::BeforeInput(turn) => Some(("beforeTurnId", turn)),
			ThreadForkBoundary::AfterTurn(turn) => Some(("lastTurnId", turn)),
			ThreadForkBoundary::AttachedAfterTurn(turn) => Some(("lastTurnId", turn)),
		};

		if iter::once(source)
			.chain(cutoff.map(|(_, turn)| turn))
			.any(|id| id.is_empty() || id.len() > 512 || id.chars().any(char::is_control))
		{
			return Err(ClientError::InvalidFrame);
		}

		let mut params = serde_json::json!({"threadId":source,"excludeTurns":true});
		// Native attached forks neither inherit the Goal snapshot nor admit deferred continuation.
		let temporary = matches!(boundary, ThreadForkBoundary::TemporarySideChat(_));

		if temporary {
			params["ephemeral"] = true.into();
		} else if attached {
			params["attachToSource"] = true.into();
		} else {
			params["deferGoalContinuation"] = true.into();
		}

		if let Some((field, turn)) = cutoff {
			params[field] = serde_json::json!(turn);
		}

		let guard =
			self.with_thread_settings_guard(source, guard).ok_or(ClientError::StaleHistory)?;
		// Omitted roots and provider use creation defaults. Read the exact parent once,
		// even when a settings notification already supplied its configured model.
		let metadata = self
			.read_thread_metadata(source, guard.clone())
			.await
			.map_err(|_| ClientError::StaleHistory)?;

		if let Some(roots) = local_workspace_roots(&metadata["thread"]["environments"])
			.map_err(|_| ClientError::StaleHistory)?
		{
			params["runtimeWorkspaceRoots"] = roots;
		}

		let settings = NativeThreadModelSettings::from_read_response(metadata, source)
			.map_err(|_| ClientError::StaleHistory)?
			.ok_or(ClientError::StaleHistory)?;
		let settings = self.published_thread_model_settings(source, &guard).unwrap_or(settings);
		let provider = settings.model_provider.as_ref().ok_or(ClientError::StaleHistory)?;
		let provider = if let Some(target) = current_provider {
			let mismatch = self.provider_mismatch(source).ok_or(ClientError::StaleHistory)?;

			if &mismatch.model_provider != provider || mismatch.current_model_provider != target {
				return Err(ClientError::StaleHistory);
			}
			if !self.provider_matches_configuration(source, target).await?
				|| self.provider_mismatch(source).as_ref() != Some(&mismatch)
			{
				return Err(ClientError::StaleHistory);
			}

			target.to_owned()
		} else {
			provider.clone()
		};

		params["modelProvider"] = serde_json::json!(provider);

		if current_provider.is_none() {
			// Native creation defaults can differ from the source's current settings.
			if let Some(model) = settings.model {
				params["model"] = serde_json::json!(model);
			}
			if let Some(effort) = settings.reasoning_effort {
				params["config"] = serde_json::json!({"model_reasoning_effort":effort});
			}
			if let Some(tier) = settings.service_tier {
				params["serviceTier"] = if tier == "default" { Value::Null } else { tier.into() };
			}
		}

		let response = self.request_with_history("thread/fork", params, guard).await?;
		let thread = &response["thread"];

		if (temporary && thread["ephemeral"] != true)
			|| thread["forkedFromId"] != source
			|| thread["id"].as_str().is_none_or(|id| {
				id.is_empty() || id.len() > 512 || id == source || id.chars().any(char::is_control)
			}) {
			return Err(ClientError::InvalidFrame);
		}

		Ok(response)
	}
}

/// Accept only the absolute local paths used in the native runtime roots list.
pub fn is_fork_workspace_roots(value: &Value) -> bool {
	value.as_array().is_some_and(|roots| {
		roots
			.iter()
			.all(|root| root.as_str().is_some_and(|path| ThreadCwd::from_protocol(path).is_ok()))
	})
}

fn local_workspace_roots(environments: &Value) -> Result<Option<Value>, ClientError> {
	if environments.is_null() {
		return Ok(None);
	}

	let environments = environments.as_array().ok_or(ClientError::InvalidFrame)?;

	if environments.is_empty() {
		return Ok(Some(Value::Array(Vec::new())));
	}

	let Some(local) = environments.iter().find(|env| env["environmentId"] == "local") else {
		return Ok(None);
	};
	let roots = &local["runtimeWorkspaceRoots"];

	if !is_fork_workspace_roots(roots) {
		return Err(ClientError::InvalidFrame);
	}

	Ok(Some(roots.clone()))
}

#[cfg(test)]
mod tests {
	use tokio::io::{self, AsyncBufReadExt as _, AsyncWriteExt as _, BufReader};

	use crate::app_server_client::thread_fork::{
		self, AppServerClient, ClientError, ThreadForkBoundary, Value,
	};

	#[test]
	fn only_the_local_environment_supplies_fork_roots() {
		let remote =
			serde_json::json!({"environmentId":"other","runtimeWorkspaceRoots":["/remote"]});
		let local =
			serde_json::json!({"environmentId":"local","runtimeWorkspaceRoots":["/one","/two"]});

		assert_eq!(thread_fork::local_workspace_roots(&Value::Null).unwrap(), None);
		assert_eq!(
			thread_fork::local_workspace_roots(&serde_json::json!([])).unwrap(),
			Some(serde_json::json!([]))
		);
		assert_eq!(thread_fork::local_workspace_roots(&serde_json::json!([remote])).unwrap(), None);
		assert_eq!(
			thread_fork::local_workspace_roots(&serde_json::json!([remote, local])).unwrap(),
			Some(serde_json::json!(["/one", "/two"]))
		);
	}

	#[tokio::test]
	async fn provider_fork_rechecks_current_config_and_never_sends_input() {
		for changed in [false, true] {
			let (local, remote) = io::duplex(16_384);
			let (read, write) = io::split(local);
			let (client, _events) = AppServerClient::from_io(read, write);
			let server = tokio::spawn(async move {
				let (read, mut write) = io::split(remote);
				let mut lines = BufReader::new(read).lines();

				for step in 0..if changed { 4 } else { 5 } {
					let request: Value =
						serde_json::from_str(&lines.next_line().await.unwrap().unwrap()).unwrap();
					let result = match step {
						0 => {
							assert_eq!(request["method"], "thread/resume");

							let error = serde_json::json!({"id":request["id"],"error":{"code":-32_600,"message":"mismatch","data":{"type":"modelProviderMismatch","modelProvider":"old","currentModelProvider":"new"}}});

							write.write_all(format!("{error}\n").as_bytes()).await.unwrap();

							continue;
						},
						1 | 2 => {
							assert_eq!(request["method"], "thread/read");

							serde_json::json!({"thread":{"id":"source","modelProvider":"old","model":"model","reasoningEffort":null,"cwd":"/workspace"}})
						},
						3 => {
							assert_eq!(request["method"], "config/read");
							assert_eq!(request["params"]["cwd"], "/workspace");

							serde_json::json!({"config":{"model_provider":if changed {"third"} else {"new"}}})
						},
						_ => {
							assert_eq!(request["method"], "thread/fork");
							assert_eq!(request["params"]["modelProvider"], "new");
							assert!(request["params"].get("model").is_none());
							assert!(request["params"].get("config").is_none());
							assert_eq!(request["params"]["lastTurnId"], "turn");
							assert_eq!(request["params"]["deferGoalContinuation"], true);

							serde_json::json!({"thread":{"id":"branch","forkedFromId":"source","modelProvider":"new"}})
						},
					};

					write
						.write_all(
							format!(
								"{}\n",
								serde_json::json!({"id":request["id"],"result":result})
							)
							.as_bytes(),
						)
						.await
						.unwrap();
				}

				assert!(
					lines.next_line().await.unwrap().is_none(),
					"no input, configuration write, or second fork"
				);
			});

			assert!(client.thread_resume(serde_json::json!({"threadId":"source"})).await.is_err());

			let result = client
				.fork_thread_with_provider(
					"source",
					ThreadForkBoundary::AfterTurn("turn"),
					client.thread_settings_guard("source").unwrap(),
					Some("new"),
				)
				.await;

			assert_eq!(result.is_ok(), !changed);

			client.close();
			server.await.unwrap();
		}
	}

	#[tokio::test]
	async fn fork_rejects_missing_changed_or_invalid_source_settings_before_submission() {
		for (changed, provider, environments) in [
			(false, None, Value::Null),
			(true, Some("source-provider"), Value::Null),
			(
				false,
				Some("source-provider"),
				serde_json::json!([{"environmentId":"local","runtimeWorkspaceRoots":["relative"]}]),
			),
		] {
			let (local, remote) = io::duplex(4_096);
			let (read, write) = io::split(local);
			let (client, _events) = AppServerClient::from_io(read, write);
			let server = tokio::spawn(async move {
				let (read, mut write) = io::split(remote);
				let mut lines = BufReader::new(read).lines();
				let request: Value =
					serde_json::from_str(&lines.next_line().await.unwrap().unwrap()).unwrap();

				assert_eq!(request["method"], "thread/read");

				if changed {
					write.write_all(b"{\"method\":\"thread/settings/updated\",\"params\":{\"threadId\":\"source\",\"threadSettings\":{}}}\n").await.unwrap();
				}

				write.write_all(format!("{}\n", serde_json::json!({"id":request["id"],"result":{"thread":{"id":"source","model":"model","reasoningEffort":null,"modelProvider":provider,"environments":environments}}})).as_bytes()).await.unwrap();

				assert!(lines.next_line().await.unwrap().is_none(), "must not submit a fork");
			});
			let result = client
				.fork_thread_at_boundary(
					"source",
					ThreadForkBoundary::BeforeInput("first"),
					client.thread_settings_guard("source").unwrap(),
				)
				.await;

			assert!(matches!(result, Err(ClientError::StaleHistory)));

			client.close();
			server.await.unwrap();
		}
	}

	#[tokio::test]
	async fn fork_selects_one_boundary_and_never_sends_a_turn_or_revert() {
		for mode in 0..6 {
			let before = mode == 0;
			let (local, mut remote) = io::duplex(65_536);
			let (read, write) = io::split(local);
			let (client, mut events) = AppServerClient::from_io(read, write);

			if mode == 5 {
				let notice = serde_json::json!({"method":"thread/settings/updated","params":{"threadId":"source","threadSettings":{"model":"current-source-model","modelProvider":"source-provider","effort":"low","serviceTier":"priority"}}});

				remote.write_all(format!("{notice}\n").as_bytes()).await.unwrap();
				events.recv().await.unwrap();
			}

			let server = tokio::spawn(async move {
				let (read, mut write) = io::split(remote);
				let mut lines = BufReader::new(read).lines();
				let read: Value =
					serde_json::from_str(&lines.next_line().await.unwrap().unwrap()).unwrap();

				assert_eq!(read["method"], "thread/read");
				assert_eq!(
					read["params"],
					serde_json::json!({"threadId":"source","includeTurns":false})
				);

				let tier = if mode == 2 { Value::Null } else { serde_json::json!("flex") };
				let environments = serde_json::json!([{"environmentId":"local","runtimeWorkspaceRoots":["/one","/two"]}]);

				write.write_all(format!("{}\n", serde_json::json!({"id":read["id"],"result":{"thread":{"id":"source","model":"current-source-model","reasoningEffort":"low","modelProvider":"source-provider","serviceTier":tier,"environments":environments}}})).as_bytes()).await.unwrap();

				let request: Value =
					serde_json::from_str(&lines.next_line().await.unwrap().unwrap()).unwrap();

				assert_eq!(request["method"], "thread/fork");

				let mut expected = if before {
					serde_json::json!({"threadId":"source","beforeTurnId":"first","deferGoalContinuation":true,"excludeTurns":true,"modelProvider":"source-provider"})
				} else if mode == 1 {
					serde_json::json!({"threadId":"source","lastTurnId":"first","deferGoalContinuation":true,"excludeTurns":true,"modelProvider":"source-provider"})
				} else {
					serde_json::json!({"threadId":"source","lastTurnId":"first","attachToSource":true,"excludeTurns":true,"modelProvider":"source-provider"})
				};

				if mode >= 4 {
					expected.as_object_mut().unwrap().remove("attachToSource");

					expected["ephemeral"] = true.into();
				}
				if mode == 3 || mode == 4 {
					expected.as_object_mut().unwrap().remove("lastTurnId");
				}

				expected["model"] = serde_json::json!("current-source-model");
				expected["config"] = serde_json::json!({"model_reasoning_effort":"low"});
				expected["serviceTier"] =
					if mode == 5 { serde_json::json!("priority") } else { tier };
				expected["runtimeWorkspaceRoots"] = serde_json::json!(["/one", "/two"]);

				assert_eq!(request["params"], expected);

				write
					.write_all(
						format!(
							"{}\n",
							serde_json::json!({"id":request["id"],"result":{"thread":{"id":"branch","forkedFromId":"source","ephemeral":mode>=4}}})
						)
						.as_bytes(),
					)
					.await
					.unwrap();

				assert!(lines.next_line().await.unwrap().is_none());
			});
			let guard = client.thread_settings_guard("source").unwrap();
			let boundary = if before {
				ThreadForkBoundary::BeforeInput("first")
			} else if mode == 1 {
				ThreadForkBoundary::AfterTurn("first")
			} else if mode >= 4 {
				ThreadForkBoundary::TemporarySideChat((mode == 5).then_some("first"))
			} else if mode == 3 {
				ThreadForkBoundary::AttachedCurrent
			} else {
				ThreadForkBoundary::AttachedAfterTurn("first")
			};

			assert_eq!(
				client.fork_thread_at_boundary("source", boundary, guard).await.unwrap()["thread"]
					["id"],
				"branch"
			);

			client.close();
			server.await.unwrap();
		}
	}
}
