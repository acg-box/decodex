//! Read and edit selected native defaults without overriding loaded conversations.
use std::{path::Path, time::Duration};

use serde_json::Value;
use sha2::{Digest as _, Sha256};
use tokio::{sync::mpsc::Sender, time};

use crate::app_server_client::{AppServerClient, ClientError, Outbound, app_link_settings};

/// Native context feature keys, in presentation order.
pub const CONTEXT_FEATURES: [&str; 2] = ["async_compaction", "retain_client_tool_outputs"];

const IMAGE_STORAGE: &str = "tools.image_generation.storage";

/// Native user settings and effective project configuration from one observation.
#[derive(Clone)]
pub struct NativeContextSettings {
	connection: Sender<Outbound>,
	cwd: String,
	file: String,
	version: String,
	user_features: Value,
	/// Effective configured defaults. Native runtime eligibility still applies.
	pub effective: [bool; 2],
	/// Explicit user values; absent values use the native default.
	pub preference: [Option<bool>; 2],
	/// Effective workspace storage and explicit user choice, if both layers are understood.
	pub workspace_images: Option<(bool, Option<bool>)>,
	/// Startup defaults for existing user-configured MCP servers, without their credentials.
	pub mcp_startup: Vec<(String, bool, Option<bool>)>,
}
impl NativeContextSettings {
	/// Bind a settings review to the native file version and effective configuration.
	pub fn fingerprint(&self) -> String {
		Sha256::digest(
			serde_json::json!([
				self.cwd,
				self.file,
				self.version,
				self.user_features,
				self.effective,
				self.preference,
				self.workspace_images,
				self.mcp_startup
			])
			.to_string()
			.as_bytes(),
		)
		.iter()
		.map(|b| format!("{b:02x}"))
		.collect()
	}
}

impl AppServerClient {
	/// Read the native user layer and effective project context defaults.
	pub async fn context_settings(&self, cwd: &str) -> Result<NativeContextSettings, ClientError> {
		if !Path::new(cwd).is_absolute() {
			return Err(ClientError::InvalidFrame);
		}

		let config = time::timeout(
			Duration::from_secs(15),
			self.request("config/read", serde_json::json!({"cwd":cwd,"includeLayers":true})),
		)
		.await
		.map_err(|_| ClientError::Io)??;
		let user = config["layers"]
			.as_array()
			.ok_or(ClientError::InvalidFrame)?
			.iter()
			.find(|layer| layer["name"]["type"] == "user")
			.ok_or(ClientError::InvalidFrame)?;

		if !user["disabledReason"].is_null() || !config["config"].is_object() {
			return Err(ClientError::InvalidFrame);
		}

		let file = string(&user["name"]["file"])?;

		if !Path::new(&file).is_absolute() {
			return Err(ClientError::InvalidFrame);
		}

		let user_features = user["config"]["features"].clone();
		let mut effective = [false; 2];
		let mut preference = [None; 2];
		let mut native_defaults = Value::Null;

		for (index, key) in CONTEXT_FEATURES.iter().enumerate() {
			effective[index] = match enabled(&config["config"]["features"][key], index)? {
				Some(value) => value,
				None => {
					if native_defaults.is_null() {
						native_defaults = time::timeout(
							Duration::from_secs(15),
							self.request("experimentalFeature/list", serde_json::json!({})),
						)
						.await
						.map_err(|_| ClientError::Io)??;
					}

					// Catalog enablement can use another cwd. Only its native default fills
					// an omitted value in the requested project's effective configuration.
					native_defaults["data"]
						.as_array()
						.and_then(|features| {
							features.iter().find(|feature| feature["name"] == *key)
						})
						.and_then(|feature| feature["defaultEnabled"].as_bool())
						.ok_or(ClientError::InvalidFrame)?
				},
			};
			preference[index] = enabled(&user_features[key], index)?;
		}

		Ok(NativeContextSettings {
			connection: self.outbound.clone(),
			cwd: cwd.into(),
			file,
			version: string(&user["version"])?,
			user_features,
			effective,
			preference,
			workspace_images: effective_image_storage(&config)
				.zip(image_storage(&user["config"]))
				.map(|(effective, saved)| (effective.unwrap_or(false), saved)),
			mcp_startup: mcp_startup(
				&user["config"]["mcp_servers"],
				&config["config"]["mcp_servers"],
			),
		})
	}

	/// Save one explicit on/off value with native compare-and-swap, then read it back.
	/// Preserve async thresholds and respect higher-priority configuration layers.
	pub async fn write_context_preference(
		&self,
		observed: &NativeContextSettings,
		feature: &str,
		enabled: bool,
	) -> Result<NativeContextSettings, ClientError> {
		let index = CONTEXT_FEATURES
			.iter()
			.position(|key| *key == feature)
			.ok_or(ClientError::InvalidFrame)?;
		let key = if index == 0 && observed.user_features[feature].is_object() {
			"features.async_compaction.enabled".to_owned()
		} else {
			format!("features.{feature}")
		};

		self.write_native_default(observed, key, serde_json::json!(enabled)).await
	}

	/// Change only the native image destination. The executor owns each file write.
	pub async fn write_workspace_images_preference(
		&self,
		observed: &NativeContextSettings,
		enabled: bool,
	) -> Result<NativeContextSettings, ClientError> {
		if observed.workspace_images.is_none() {
			return Err(ClientError::InvalidFrame);
		}

		self.write_native_default(
			observed,
			IMAGE_STORAGE.into(),
			serde_json::json!(if enabled { "workspace" } else { "codex_home" }),
		)
		.await
	}

	/// Save catalog readiness for one existing user-configured server, then read it back.
	pub async fn write_mcp_startup_preference(
		&self,
		observed: &NativeContextSettings,
		server: &str,
		enabled: bool,
	) -> Result<NativeContextSettings, ClientError> {
		if !observed.mcp_startup.iter().any(|(name, _, _)| name == server) {
			return Err(ClientError::InvalidFrame);
		}

		self.write_native_default(
			observed,
			format!("mcp_servers.{}.startup_readiness", app_link_settings::quoted_key(server)),
			serde_json::json!(if enabled { "catalog" } else { "connection" }),
		)
		.await
	}

	async fn write_native_default(
		&self,
		observed: &NativeContextSettings,
		key: String,
		value: Value,
	) -> Result<NativeContextSettings, ClientError> {
		if !self.outbound.same_channel(&observed.connection) {
			return Err(ClientError::InvalidFrame);
		}

		let receipt = time::timeout(
			Duration::from_secs(15),
			self.request(
				"config/batchWrite",
				serde_json::json!({
					"filePath":observed.file,"expectedVersion":observed.version,"reloadUserConfig":false,
					"edits":[{"keyPath":key,"value":value,"mergeStrategy":"replace"}]
				}),
			),
		)
		.await
		.map_err(|_| ClientError::Io)??;

		if !matches!(receipt["status"].as_str(), Some("ok" | "okOverridden"))
			|| receipt["filePath"] != observed.file
			|| string(&receipt["version"]).is_err()
		{
			return Err(ClientError::InvalidFrame);
		}

		self.context_settings(&observed.cwd).await
	}
}

/// Permit one versioned edit for an exposed native preference.
pub fn is_context_preference_write(params: &Value) -> bool {
	params.as_object().is_some_and(|v| v.len() == 4)
		&& params["reloadUserConfig"] == false
		&& params["filePath"].as_str().is_some_and(|p| Path::new(p).is_absolute())
		&& string(&params["expectedVersion"]).is_ok()
		&& params["edits"].as_array().is_some_and(|edits| {
			edits.len() == 1
				&& edits[0].as_object().is_some_and(|v| v.len() == 3)
				&& edits[0]["mergeStrategy"] == "replace"
				&& valid_preference_edit(&edits[0])
		})
}

fn valid_preference_edit(edit: &Value) -> bool {
	let Some(path) = edit["keyPath"].as_str() else { return false };

	if path == IMAGE_STORAGE {
		return matches!(edit["value"].as_str(), Some("workspace" | "codex_home"));
	}

	if matches!(
		path,
		"features.async_compaction"
			| "features.async_compaction.enabled"
			| "features.retain_client_tool_outputs"
	) {
		return edit["value"].is_boolean();
	}

	path.strip_prefix("mcp_servers.").and_then(app_link_settings::take_quoted_key).is_some_and(
		|(server, field)| {
			app_link_settings::valid_identity(&server) && field == ".startup_readiness"
		},
	) && matches!(edit["value"].as_str(), Some("catalog" | "connection"))
}

// ToolsV2 projects web search only. Resolve this leaf from the origin that Codex
// selected instead of treating a missing typed field as an effective default.
fn effective_image_storage(read: &Value) -> Option<Option<bool>> {
	let origin = &read["origins"][IMAGE_STORAGE];

	if origin.is_null() {
		return image_storage(&read["config"]);
	}

	let layer = read["layers"].as_array()?.iter().find(|layer| {
		layer["name"] == origin["name"]
			&& layer["version"] == origin["version"]
			&& layer["disabledReason"].is_null()
	})?;

	image_storage(&layer["config"])?.map(Some)
}

fn image_storage(config: &Value) -> Option<Option<bool>> {
	let tools = &config["tools"];
	let image = &tools["image_generation"];

	if !(tools.is_null() || tools.is_object()) || !(image.is_null() || image.is_object()) {
		return None;
	}

	match &image["storage"] {
		Value::Null => Some(None),
		Value::String(value) if value == "workspace" => Some(Some(true)),
		Value::String(value) if value == "codex_home" => Some(Some(false)),
		_ => None,
	}
}

fn mcp_startup(user: &Value, effective: &Value) -> Vec<(String, bool, Option<bool>)> {
	let Some(servers) = user.as_object() else { return Vec::new() };

	servers
		.iter()
		.filter_map(|(name, entry)| {
			if !app_link_settings::valid_identity(name) || !entry.is_object() {
				return None;
			}

			let preference = catalog_readiness(&entry["startup_readiness"])?;
			let effective = catalog_readiness(&effective[name]["startup_readiness"])?;

			Some((name.clone(), effective.unwrap_or(false), preference))
		})
		.collect()
}

fn catalog_readiness(value: &Value) -> Option<Option<bool>> {
	match value {
		Value::Null => Some(None),
		Value::String(value) if value == "catalog" => Some(Some(true)),
		Value::String(value) if value == "connection" => Some(Some(false)),
		_ => None,
	}
}

fn enabled(value: &Value, index: usize) -> Result<Option<bool>, ClientError> {
	match value {
		Value::Null => Ok(None),
		Value::Bool(value) => Ok(Some(*value)),
		Value::Object(config) if index == 0 => match config.get("enabled") {
			None | Some(Value::Null) => Ok(None),
			Some(Value::Bool(value)) => Ok(Some(*value)),
			_ => Err(ClientError::InvalidFrame),
		},
		_ => Err(ClientError::InvalidFrame),
	}
}

fn string(value: &Value) -> Result<String, ClientError> {
	value
		.as_str()
		.filter(|v| !v.is_empty() && v.len() <= 4_096 && !v.chars().any(char::is_control))
		.map(str::to_owned)
		.ok_or(ClientError::InvalidFrame)
}

#[cfg(test)]
#[path = "context_preferences_tests.rs"]
mod tests;
