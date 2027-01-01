//! Observe native provider refusals without changing configuration or replaying input.
use std::{collections::HashMap, sync::Mutex, time::Duration};

use serde::Deserialize;
use serde_json::Value;
use tokio::time;

use crate::app_server_client::{AppServerClient, ClientError, RpcError};

/// Structured provider errors from a particular resume or turn on this connection.
#[derive(Clone, Debug, Eq, PartialEq, Deserialize)]
#[serde(tag = "type", rename_all_fields = "camelCase")]
pub enum NativeProviderRefusal {
	/// Codex reported both providers.
	#[serde(rename = "modelProviderMismatch")]
	Mismatch {
		/// Saved provider.
		model_provider: String,
		/// Configured replacement.
		current_model_provider: String,
	},
	/// The saved provider is missing from the configuration.
	#[serde(rename = "modelProviderNotConfigured")]
	NotConfigured {
		/// Saved provider.
		model_provider: String,
	},
	/// The saved route violates managed requirements.
	#[serde(rename = "modelProviderPolicyConflict")]
	PolicyConflict {
		/// Saved provider.
		model_provider: String,
		/// The required provider can have the same ID with different settings.
		required_model_provider: String,
	},
}
impl NativeProviderRefusal {
	/// A message string or a changed default alone never authorizes a recovery fork.
	pub fn from_error(error: &RpcError) -> Option<Self> {
		if error.code != -32_600 {
			return None;
		}

		let refusal: Self = serde_json::from_value(error.data.clone()?).ok()?;
		let valid = |id: &str| {
			!id.trim().is_empty() && id.len() <= 512 && !id.chars().any(char::is_control)
		};
		let complete = match &refusal {
			Self::Mismatch { model_provider, current_model_provider } =>
				valid(model_provider)
					&& valid(current_model_provider)
					&& model_provider != current_model_provider,
			Self::NotConfigured { model_provider } => valid(model_provider),
			Self::PolicyConflict { model_provider, required_model_provider } =>
				valid(model_provider) && valid(required_model_provider),
		};

		complete.then_some(refusal)
	}
}

/// Revalidated next step for a thread that Codex could not resume.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ProviderRecovery {
	/// A user can explicitly choose to continue on another provider.
	Fork {
		/// Provider retained by the original thread.
		model_provider: String,
		/// Provider currently selected for this folder.
		current_model_provider: String,
	},
	/// The original provider must be restored or managed requirements must be resolved.
	Unavailable {
		/// Provider retained by the original thread.
		model_provider: String,
		/// Provider required by managed configuration, if any.
		required_model_provider: Option<String>,
	},
}

#[derive(Default)]
pub(super) struct ProviderRefusals(Mutex<HashMap<String, NativeProviderRefusal>>);
impl ProviderRefusals {
	pub(super) fn observe(&self, thread: &str, result: &Result<Value, RpcError>) {
		let Ok(mut rows) = self.0.lock() else { return };
		let mismatch = result.as_ref().err().and_then(NativeProviderRefusal::from_error);

		if let Some(mismatch) = mismatch {
			rows.insert(thread.into(), mismatch);
		} else {
			rows.remove(thread);
		}
	}

	pub(super) fn get(&self, thread: &str) -> Option<NativeProviderRefusal> {
		self.0.lock().ok()?.get(thread).cloned()
	}

	pub(super) fn clear(&self) {
		if let Ok(mut rows) = self.0.lock() {
			rows.clear();
		}
	}

	pub(super) fn clear_if(&self, thread: &str, expected: &NativeProviderRefusal) {
		if let Ok(mut rows) = self.0.lock()
			&& rows.get(thread) == Some(expected)
		{
			rows.remove(thread);
		}
	}
}

impl AppServerClient {
	/// Read the effective configuration only after an explicit native refusal.
	pub async fn provider_recovery(
		&self,
		thread: &str,
	) -> Result<Option<ProviderRecovery>, ClientError> {
		let Some(refusal) = self.provider_refusal(thread) else { return Ok(None) };

		if let NativeProviderRefusal::PolicyConflict { model_provider, required_model_provider } =
			refusal
		{
			return Ok(Some(ProviderRecovery::Unavailable {
				model_provider,
				required_model_provider: Some(required_model_provider),
			}));
		}

		let recovery = time::timeout(Duration::from_secs(8), async {
			let metadata = self.thread_read(serde_json::json!({"threadId":thread})).await?;
			let cwd = metadata["thread"]["cwd"].as_str().ok_or(ClientError::InvalidFrame)?;

			if metadata["thread"]["id"] != thread {
				return Err(ClientError::InvalidFrame);
			}

			let response = self
				.request("config/read", serde_json::json!({"cwd":cwd,"includeLayers":false}))
				.await?;
			let config = response["config"].as_object().ok_or(ClientError::InvalidFrame)?;
			let (original, reported) = match &refusal {
				NativeProviderRefusal::Mismatch { model_provider, current_model_provider } =>
					(model_provider, Some(current_model_provider)),
				NativeProviderRefusal::NotConfigured { model_provider } => {
					if config.get("model_providers").and_then(|m| m.get(model_provider)).is_some() {
						return Ok(None);
					}

					(model_provider, None)
				},
				NativeProviderRefusal::PolicyConflict { .. } =>
					return Err(ClientError::StaleHistory),
			};

			if metadata["thread"]["modelProvider"].as_str() != Some(original.as_str()) {
				return Err(ClientError::StaleHistory);
			}

			// Config can omit the default. Only Codex can resolve that value under managed policy.
			let selected = match config.get("model_provider") {
				Some(Value::String(value))
					if reported.is_some_and(|expected| expected != value) =>
					return Ok(None),
				None | Some(Value::Null) => None,
				Some(Value::String(value))
					if !value.trim().is_empty()
						&& value.len() <= 512
						&& !value.chars().any(char::is_control) =>
					Some(value),
				_ => return Err(ClientError::InvalidFrame),
			};
			let Some(selected) = selected.filter(|value| *value != original) else {
				return Ok(Some(ProviderRecovery::Unavailable {
					model_provider: original.clone(),
					required_model_provider: None,
				}));
			};

			Ok(Some(ProviderRecovery::Fork {
				model_provider: original.clone(),
				current_model_provider: selected.to_owned(),
			}))
		})
		.await
		.map_err(|_| ClientError::Io)??;

		if self.provider_refusal(thread).as_ref() != Some(&refusal) {
			return Err(ClientError::StaleHistory);
		}
		if recovery.is_none() {
			self.server_requests.clear_provider_refusal(thread, &refusal);
		}

		Ok(recovery)
	}

	/// Only a structured refusal observed on this live connection permits provider recovery.
	pub fn provider_refusal(&self, thread: &str) -> Option<NativeProviderRefusal> {
		if *self.closed.borrow() || self.outbound.is_closed() {
			return None;
		}

		self.server_requests.provider_refusal(thread)
	}
}

#[cfg(test)]
mod tests {
	use serde_json::Value;
	use tokio::io::{self, AsyncBufReadExt as _, AsyncWriteExt as _, BufReader};

	use crate::app_server_client::provider_recovery::{
		AppServerClient, NativeProviderRefusal, ProviderRecovery,
	};

	#[tokio::test]
	async fn only_a_missing_provider_can_use_the_configured_alternative_and_restoring_it_clears_the_offer()
	 {
		let (local, remote) = io::duplex(16_384);
		let (read, write) = io::split(local);
		let (client, _events) = AppServerClient::from_io(read, write);
		let server = tokio::spawn(async move {
			let (read, mut write) = io::split(remote);
			let mut lines = BufReader::new(read).lines();

			for step in 0..8 {
				let request: Value =
					serde_json::from_str(&lines.next_line().await.unwrap().unwrap()).unwrap();
				let mut reply = serde_json::json!({"id":request["id"]});

				match step {
					0 | 1 => {
						assert_eq!(request["method"], "thread/resume");

						let error = if step == 0 {
							serde_json::json!({"type":"modelProviderPolicyConflict","modelProvider":"old","requiredModelProvider":"new"})
						} else {
							serde_json::json!({"type":"modelProviderNotConfigured","modelProvider":"old"})
						};

						reply["error"] = serde_json::json!({"code":-32_600,"message":"unavailable","data":error});
					},
					2 | 4 | 6 => {
						assert_eq!(request["method"], "thread/read");

						reply["result"] = serde_json::json!({"thread":{"id":"source","modelProvider":"old","cwd":"/workspace"}});
					},
					_ => {
						assert_eq!(request["method"], "config/read");
						assert_eq!(request["params"]["cwd"], "/workspace");

						let mut routes = serde_json::json!({"new":{}});

						if step == 7 {
							routes["old"] = serde_json::json!({});
						}

						let selected = (step != 3).then_some("new");

						reply["result"] = serde_json::json!({"config":{"model_provider":selected,"model_providers":routes}});
					},
				}

				write.write_all(format!("{reply}\n").as_bytes()).await.unwrap();
			}

			assert!(lines.next_line().await.unwrap().is_none());
		});
		let resume = || client.thread_resume(serde_json::json!({"threadId":"source"}));

		assert!(resume().await.is_err());
		assert_eq!(
			client.provider_recovery("source").await.unwrap(),
			Some(ProviderRecovery::Unavailable {
				model_provider: "old".into(),
				required_model_provider: Some("new".into()),
			})
		);
		assert!(resume().await.is_err());
		assert_eq!(
			client.provider_recovery("source").await.unwrap(),
			Some(ProviderRecovery::Unavailable {
				model_provider: "old".into(),
				required_model_provider: None
			})
		);
		assert_eq!(
			client.provider_recovery("source").await.unwrap(),
			Some(ProviderRecovery::Fork {
				model_provider: "old".into(),
				current_model_provider: "new".into(),
			})
		);
		assert!(client.provider_recovery("source").await.unwrap().is_none());
		assert!(client.provider_refusal("source").is_none());

		client.close();

		drop(client);

		server.await.unwrap();
	}

	#[tokio::test]
	async fn provider_recovery_requires_exact_native_refusal_and_clears_after_resume() {
		let (local, remote) = io::duplex(16_384);
		let (read, write) = io::split(local);
		let (client, _events) = AppServerClient::from_io(read, write);
		let server = tokio::spawn(async move {
			let (read, mut write) = io::split(remote);
			let mut lines = BufReader::new(read).lines();

			for data in [
				serde_json::json!({"type":"otherError","modelProvider":"old","currentModelProvider":"new"}),
				serde_json::json!({"type":"modelProviderMismatch","modelProvider":"old","currentModelProvider":"new"}),
				Value::Null,
			] {
				let request: Value =
					serde_json::from_str(&lines.next_line().await.unwrap().unwrap()).unwrap();

				assert_eq!(request["method"], "thread/resume");

				let response = if data.is_null() {
					serde_json::json!({"id":request["id"],"result":{"thread":{"id":"source"}}})
				} else {
					serde_json::json!({"id":request["id"],"error":{"code":-32_600,"message":"private context is not a recovery signal","data":data}})
				};

				write.write_all(format!("{response}\n").as_bytes()).await.unwrap();
			}
		});

		assert!(client.thread_resume(serde_json::json!({"threadId":"source"})).await.is_err());
		assert_eq!(client.provider_refusal("source"), None);
		assert!(client.thread_resume(serde_json::json!({"threadId":"source"})).await.is_err());
		assert_eq!(
			client.provider_refusal("source"),
			Some(NativeProviderRefusal::Mismatch {
				model_provider: "old".into(),
				current_model_provider: "new".into()
			})
		);
		assert_eq!(client.provider_refusal("unrelated"), None);

		client.thread_resume(serde_json::json!({"threadId":"source"})).await.unwrap();

		assert_eq!(client.provider_refusal("source"), None);

		client.close();
		server.await.unwrap();
	}
}
