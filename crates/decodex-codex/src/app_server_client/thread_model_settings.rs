//! Read configured thread settings without resuming or dispatching work.
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::Value;
use tokio::time;

use crate::app_server_client::{AppServerClient, ClientError, HistoryGuard};

/// Native configured settings, not the model used by an individual turn.
#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NativeThreadModelSettings {
	/// Native provider identity. Missing metadata must not inherit a local default.
	pub model_provider: Option<String>,
	/// Current loaded setting or latest persisted model. Null means unavailable.
	pub model: Option<String>,
	/// Native effort spelling, including future levels. Null means unset or unavailable.
	pub reasoning_effort: Option<String>,
	/// Actual native service tier; None means not reported.
	pub service_tier: Option<String>,
}
impl NativeThreadModelSettings {
	/// Project one exact thread/read response. Missing fields are invalid native metadata.
	/// Callers must independently verify process and account ownership of the read.
	pub fn from_read_response(
		value: Value,
		expected_thread: &str,
	) -> Result<Option<Self>, ClientError> {
		if !valid(expected_thread, 512) {
			return Err(ClientError::InvalidFrame);
		}

		project(value, expected_thread)
	}
}

impl AppServerClient {
	/// Read one exact thread without activation. The current native response must contain model
	/// metadata. The caller must verify account/process ownership before and after this read.
	pub async fn thread_model_settings(
		&self,
		thread: &str,
		guard: HistoryGuard,
	) -> Result<Option<NativeThreadModelSettings>, ClientError> {
		if !valid(thread, 512) {
			return Err(ClientError::InvalidFrame);
		}
		let guard =
			self.with_thread_settings_guard(thread, guard).ok_or(ClientError::StaleHistory)?;
		if let Some(settings) = self.published_thread_model_settings(thread, &guard) {
			return Ok(Some(settings));
		}

		let response = self.read_thread_metadata(thread, guard).await?;

		NativeThreadModelSettings::from_read_response(response, thread)
	}

	pub(super) fn published_thread_model_settings(
		&self,
		thread: &str,
		guard: &HistoryGuard,
	) -> Option<NativeThreadModelSettings> {
		if let Some((settings, observed)) = self.configured_task_models(thread)
			&& observed.is_live()
			&& observed.settings_revision() == guard.settings_revision()
		{
			// Complete native settings publications include the configured tier even
			// when thread/read omits it. Keep the same thread and revision authority.
			Some(NativeThreadModelSettings {
				model_provider: Some(settings.model_provider),
				model: Some(settings.model),
				reasoning_effort: settings.effort,
				service_tier: Some(settings.service_tier.unwrap_or_else(|| "default".into())),
			})
		} else {
			None
		}
	}

	pub(super) async fn read_thread_metadata(
		&self,
		thread: &str,
		guard: HistoryGuard,
	) -> Result<Value, ClientError> {
		time::timeout(
			Duration::from_secs(8),
			self.request_with_history(
				"thread/read",
				serde_json::json!({"threadId":thread,"includeTurns":false}),
				guard,
			),
		)
		.await
		.map_err(|_| ClientError::Io)?
	}
}

fn valid(value: &str, limit: usize) -> bool {
	!value.trim().is_empty() && value.len() <= limit && !value.chars().any(char::is_control)
}

fn project(value: Value, expected: &str) -> Result<Option<NativeThreadModelSettings>, ClientError> {
	let thread = value.get("thread").ok_or(ClientError::InvalidFrame)?;

	if thread["id"].as_str() != Some(expected) {
		return Err(ClientError::InvalidFrame);
	}
	if thread.get("model").is_none() || thread.get("reasoningEffort").is_none() {
		return Err(ClientError::InvalidFrame);
	}

	let mut settings: NativeThreadModelSettings =
		serde_json::from_value(thread.clone()).map_err(|_| ClientError::InvalidFrame)?;

	if thread.get("serviceTier").is_some_and(Value::is_null) {
		settings.service_tier = Some("default".into());
	}
	if settings.model_provider.as_deref().is_some_and(|v| !valid(v, 512))
		|| settings.model.as_deref().is_some_and(|v| !valid(v, 512))
		|| settings.reasoning_effort.as_deref().is_some_and(|v| !valid(v, 128))
		|| settings.service_tier.as_deref().is_some_and(|v| !valid(v, 128))
	{
		return Err(ClientError::InvalidFrame);
	}

	Ok(Some(settings))
}

#[cfg(test)]
mod tests {
	use std::time::Duration;

	use tokio::io::{self, AsyncBufReadExt as _, AsyncWriteExt as _, BufReader};

	use crate::app_server_client::thread_model_settings::{self, AppServerClient, Value};

	#[test]
	fn nullable_settings_are_distinct_from_missing_or_invalid_metadata() {
		for (model, effort) in [
			(Value::Null, Value::Null),
			(serde_json::json!("future-model"), serde_json::json!("future-effort")),
		] {
			let settings = thread_model_settings::project(
				serde_json::json!({"thread":{"id":"t","model":model,"reasoningEffort":effort}}),
				"t",
			)
			.unwrap()
			.unwrap();

			assert_eq!(
				serde_json::to_value(settings).unwrap(),
				serde_json::json!({"model":model,"reasoningEffort":effort,"modelProvider":null,"serviceTier":null})
			);
		}

		assert!(
			thread_model_settings::project(serde_json::json!({"thread":{"id":"t"}}), "t").is_err()
		);

		for thread in [
			serde_json::json!({"id":"other"}),
			serde_json::json!({"id":"t","model":42,"reasoningEffort":null}),
			serde_json::json!({"id":"t","model":"ok","reasoningEffort":"\n"}),
		] {
			assert!(
				thread_model_settings::project(serde_json::json!({"thread":thread}), "t").is_err()
			);
		}
	}

	#[test]
	fn provider_is_native_metadata_and_never_a_local_fallback() {
		for provider in
			[serde_json::json!("server-ollama"), serde_json::json!("server-bedrock"), Value::Null]
		{
			let value = thread_model_settings::project(
				serde_json::json!({"thread":{"id":"t","model":"m","reasoningEffort":null,"modelProvider":provider}}),
				"t",
			)
			.unwrap()
			.unwrap();

			assert_eq!(value.model_provider.as_deref(), provider.as_str());
		}
		for provider in [
			serde_json::json!(""),
			serde_json::json!("\n"),
			serde_json::json!(42),
			serde_json::json!("x".repeat(513)),
		] {
			assert!(
				thread_model_settings::project(
					serde_json::json!({"thread":{"id":"t","model":"m","reasoningEffort":null,"modelProvider":provider}}),
					"t"
				)
				.is_err()
			);
		}
	}

	#[tokio::test]
	async fn configured_speed_uses_the_exact_native_settings_publication_without_a_read_rpc() {
		for tier in [None, Some("ultrafast")] {
			let (local, mut remote) = io::duplex(4_096);
			let (r, w) = io::split(local);
			let (client, mut events) = AppServerClient::from_io(r, w);
			let notice = serde_json::json!({"method":"thread/settings/updated","params":{"threadId":"t","threadSettings":{"model":"configured","modelProvider":"fixture","effort":"high","serviceTier":tier}}});
			remote.write_all(format!("{notice}\n").as_bytes()).await.unwrap();
			events.recv().await.unwrap();
			let guard = client.thread_settings_guard("t").unwrap();
			let settings = client.thread_model_settings("t", guard.clone()).await.unwrap().unwrap();
			assert_eq!(settings.model.as_deref(), Some("configured"));
			assert_eq!(settings.reasoning_effort.as_deref(), Some("high"));
			assert_eq!(settings.service_tier.as_deref(), Some(tier.unwrap_or("default")));
			let mut bytes = [0; 1];
			use tokio::io::AsyncReadExt as _;
			assert!(
				tokio::time::timeout(Duration::from_millis(20), remote.read(&mut bytes))
					.await
					.is_err(),
				"warm settings must not request metadata or resume the thread"
			);
			let changed = serde_json::json!({"method":"thread/settings/updated","params":{"threadId":"t","threadSettings":{"model":"configured","modelProvider":"fixture","effort":"low","serviceTier":tier}}});
			remote.write_all(format!("{changed}\n").as_bytes()).await.unwrap();
			events.recv().await.unwrap();
			assert!(matches!(
				client.thread_model_settings("t", guard).await,
				Err(super::ClientError::StaleHistory)
			));
		}
	}

	#[tokio::test]
	async fn settings_read_uses_only_exact_thread_read() {
		let (local, remote) = io::duplex(4_096);
		let (r, w) = io::split(local);
		let (client, _events) = AppServerClient::from_io(r, w);
		let guard = client.history_guard(0).unwrap();
		let server = tokio::spawn(async move {
			let (r, mut w) = io::split(remote);
			let mut lines = BufReader::new(r).lines();
			let request: Value =
				serde_json::from_str(&lines.next_line().await.unwrap().unwrap()).unwrap();

			assert_eq!(request["method"], "thread/read");
			assert_eq!(request["params"], serde_json::json!({"threadId":"t","includeTurns":false}));

			w.write_all(format!("{}\n",serde_json::json!({"id":request["id"],"result":{"thread":{"id":"t","model":"configured","reasoningEffort":null,"turns":[]}}})).as_bytes()).await.unwrap();
		});
		let settings = client.thread_model_settings("t", guard).await.unwrap().unwrap();

		assert_eq!(settings.model.as_deref(), Some("configured"));
		assert_eq!(settings.reasoning_effort, None);

		server.await.unwrap();
	}
}
