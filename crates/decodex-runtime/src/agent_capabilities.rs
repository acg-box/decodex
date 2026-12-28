//! Read native capabilities on the retained process. Never expose raw configuration.
use std::{future::Future, time::Duration};

use serde_json::Value;
use tokio::time;

use decodex_codex::app_server_client::AppServerClient;
use decodex_core::ServiceTier;
use decodex_protocol::{
	AgentCapabilitiesResult, AgentModelDto, AgentModelUpgradeDto, AgentServiceTierDto,
	ConversationModel,
};

/// Shared model-page projection for retained Agent and ordinary process transports.
#[derive(Default)]
pub(crate) struct ModelCatalogPages {
	pub models: Vec<AgentModelDto>,
	pub default_model: Option<ConversationModel>,
	// model/list reports the shared V2 runtime for both V2 and V3 tools.
	pub board_models: std::collections::HashSet<String>,
	seen: std::collections::HashSet<String>,
	pages: usize,
	complete: bool,
}
impl ModelCatalogPages {
	/// Keep incomplete catalogs unavailable, including repeated cursors and identities.
	pub fn push(&mut self, page: &Value) -> Result<Option<String>, ()> {
		if self.complete || self.pages >= 8 {
			return Err(());
		}

		self.pages += 1;

		let entries = page["data"].as_array().filter(|entries| entries.len() <= 100).ok_or(())?;

		for entry in entries {
			if entry["hidden"] == true {
				continue;
			}

			let model = project_model(entry).ok_or(())?;

			if entry["isDefault"] == true {
				if self.default_model.is_some() {
					return Err(());
				}

				self.default_model = Some(model.model.clone());
			}
			if self.models.len() >= 100
				|| self.models.iter().any(|known| known.model == model.model)
			{
				return Err(());
			}

			if entry["multiAgentVersion"] == "v2" {
				self.board_models.insert(model.model.as_str().to_owned());
			}
			self.models.push(model);
		}

		if page["nextCursor"].is_null() {
			self.complete = true;

			return Ok(None);
		}

		let next = page["nextCursor"]
			.as_str()
			.filter(|next| !next.is_empty() && next.len() <= 4_096)
			.ok_or(())?;

		if !self.seen.insert(next.into()) {
			return Err(());
		}

		Ok(Some(next.into()))
	}
}

/// Discard a catalog if its account revision or retained process changed during discovery.
pub(crate) async fn read_scoped<K, F, Fut>(source: F) -> AgentCapabilitiesResult
where
	K: PartialEq,
	F: Fn() -> Fut,
	Fut: Future<Output = Option<(K, AppServerClient)>>,
{
	let Some((before, client)) = source().await else {
		return AgentCapabilitiesResult::Unavailable;
	};
	let result = read(&client).await;

	if source().await.is_some_and(|(after, _)| after == before) {
		result
	} else {
		AgentCapabilitiesResult::Unavailable
	}
}

pub(crate) async fn read(client: &AppServerClient) -> AgentCapabilitiesResult {
	time::timeout(Duration::from_secs(8), read_inner(client))
		.await
		.unwrap_or(AgentCapabilitiesResult::Unavailable)
}

pub(crate) async fn feature_enabled(
	client: &AppServerClient,
	name: &str,
	thread: Option<&str>,
) -> Option<bool> {
	features(client, thread).await?.get(name).copied()
}

pub(crate) async fn read_available_catalog(
	client: &AppServerClient,
	thread: Option<&str>,
) -> Option<(ModelCatalogPages, Option<bool>)> {
	let mut catalog = read_catalog(client).await?;
	let features = features(client, thread).await;

	for model in &mut catalog.models {
		model.service_tiers.retain(|tier| {
			let feature = match tier.id.as_str() {
				"priority" => "fast_mode",
				"ultrafast" => "ultrafast_mode",
				_ => return true,
			};

			features.as_ref().and_then(|features| features.get(feature)).copied() != Some(false)
		});
		model.supports_fast = model.service_tiers.iter().any(|tier| tier.id.as_str() == "priority");
	}

	let memory_enabled = features.and_then(|features| features.get("memories").copied());

	Some((catalog, memory_enabled))
}

pub(crate) async fn read_catalog(client: &AppServerClient) -> Option<ModelCatalogPages> {
	time::timeout(Duration::from_secs(8), read_catalog_inner(client)).await.ok().flatten()
}

fn project_model(value: &Value) -> Option<AgentModelDto> {
	let model = ConversationModel::new(value["model"].as_str()?).ok()?;
	let name = value["displayName"].as_str()?;

	if name.is_empty() || name.len() > 256 || name.chars().any(char::is_control) {
		return None;
	}

	let mut efforts = Vec::new();

	for level in value["supportedReasoningEfforts"].as_array()? {
		if let Ok(effort) = serde_json::from_value(level["reasoningEffort"].clone())
			&& !efforts.contains(&effort)
		{
			efforts.push(effort);
		}
	}

	let default_effort = serde_json::from_value(value["defaultReasoningEffort"].clone())
		.ok()
		.filter(|effort| efforts.contains(effort));
	let service_tiers = project_service_tiers(value)?;
	let default_service_tier = if value["defaultServiceTier"].is_null() {
		None
	} else {
		Some(ServiceTier::new(value["defaultServiceTier"].as_str()?).ok()?)
	};
	let supports_fast = service_tiers.iter().any(|tier| tier.id.as_str() == "priority");
	let available_cyber_programs = if value["availableAccessPrograms"].is_null() {
		None
	} else {
		let programs = value["availableAccessPrograms"]["cyber"]
			.as_array()
			.filter(|programs| programs.len() <= 32)?;
		let mut known = Vec::new();

		for program in programs {
			let program = program.as_str()?;

			if matches!(program, "standard" | "daybreakBlue" | "daybreakRed")
				&& !known.iter().any(|value| value == program)
			{
				known.push(program.to_owned());
			}
		}

		Some(known)
	};
	let supports_images = value["inputModalities"]
		.as_array()
		.is_none_or(|modes| modes.iter().any(|mode| mode == "image"));
	let notice = |text: &Value| {
		text.as_str()
			.filter(|text| !text.trim().is_empty() && text.len() <= 4_096)
			.map(str::to_owned)
	};
	let upgrade_model = value
		.pointer("/upgradeInfo/model")
		.and_then(Value::as_str)
		.or_else(|| value["upgrade"].as_str())
		.and_then(|model| ConversationModel::new(model).ok());
	let upgrade = upgrade_model.map(|model| AgentModelUpgradeDto {
		model,
		notice: notice(&value["upgradeInfo"]["upgradeCopy"]),
		retirement_at: value["upgradeInfo"]["retirementAt"].as_i64(),
	});

	Some(AgentModelDto {
		model,
		name: name.into(),
		efforts,
		default_effort,
		supports_fast,
		service_tiers,
		default_service_tier,
		available_cyber_programs,
		specialty: value["modelSpecialty"]
			.as_str()
			.filter(|value| {
				!value.trim().is_empty()
					&& value.len() <= 128
					&& !value.chars().any(char::is_control)
			})
			.map(str::to_owned),
		supports_images,
		availability: notice(&value["availabilityNux"]["message"]),
		upgrade,
	})
}

fn project_service_tiers(value: &Value) -> Option<Vec<AgentServiceTierDto>> {
	let mut service_tiers = Vec::new();

	if !value["serviceTiers"].is_null() {
		let tiers = value["serviceTiers"].as_array().filter(|tiers| tiers.len() <= 32)?;

		for tier in tiers {
			let id = ServiceTier::new(tier["id"].as_str()?).ok()?;

			if service_tiers.iter().any(|known: &AgentServiceTierDto| known.id == id) {
				return None;
			}

			let name = tier["name"].as_str().unwrap_or(id.as_str());
			let description = tier["description"].as_str().unwrap_or("");

			if name.is_empty()
				|| name.len() > 256
				|| name.chars().any(char::is_control)
				|| description.len() > 2_048
				|| description.chars().any(|c| c.is_control() && c != '\n')
			{
				return None;
			}

			service_tiers.push(AgentServiceTierDto {
				published: None,
				name: name.into(),
				description: description.into(),
				id,
			});
		}
	}
	if service_tiers.is_empty()
		&& value["additionalSpeedTiers"]
			.as_array()
			.is_some_and(|tiers| tiers.iter().any(|tier| tier == "fast" || tier == "priority"))
	{
		service_tiers.push(AgentServiceTierDto {
			published: None,
			id: ServiceTier::priority(),
			name: "Fast".into(),
			description: String::new(),
		});
	}

	Some(service_tiers)
}

async fn features(
	client: &AppServerClient,
	thread: Option<&str>,
) -> Option<std::collections::BTreeMap<String, bool>> {
	let mut features = std::collections::BTreeMap::new();
	let mut cursor = Value::Null;
	let mut seen = std::collections::HashSet::new();

	for _ in 0..8 {
		let page = client
			.request(
				"experimentalFeature/list",
				serde_json::json!({"limit":100,"cursor":cursor,"threadId":thread}),
			)
			.await
			.ok()?;

		for feature in page["data"].as_array().filter(|entries| entries.len() <= 100)? {
			if let (Some(name), Some(enabled)) =
				(feature["name"].as_str(), feature["enabled"].as_bool())
			{
				features.insert(name.to_owned(), enabled);
			}
		}

		cursor = page["nextCursor"].clone();

		if cursor.is_null() {
			return Some(features);
		}

		let next = cursor.as_str()?;

		if next.is_empty() || next.len() > 4_096 || !seen.insert(next.to_owned()) {
			return None;
		}
	}

	None
}

async fn read_inner(client: &AppServerClient) -> AgentCapabilitiesResult {
	let Some((catalog, memory_enabled)) = read_available_catalog(client, None).await else {
		return AgentCapabilitiesResult::Unavailable;
	};

	AgentCapabilitiesResult::Available { models: catalog.models, memory_enabled }
}

async fn read_catalog_inner(client: &AppServerClient) -> Option<ModelCatalogPages> {
	let mut catalog = ModelCatalogPages::default();
	let mut cursor = Value::Null;

	for _ in 0..8 {
		let Ok(page) = client
			.request(
				"model/list",
				serde_json::json!({"limit":100,"includeHidden":false,"cursor":cursor}),
			)
			.await
		else {
			return None;
		};

		match catalog.push(&page) {
			Ok(Some(next)) => cursor = serde_json::json!(next),
			Ok(None) => return Some(catalog),
			Err(()) => return None,
		}
	}

	None
}

#[cfg(test)]
mod tests {
	use std::sync::atomic::{AtomicU64, Ordering};

	use tokio::io::{self, AsyncBufReadExt as _, AsyncWriteExt as _, BufReader};

	use crate::agent_capabilities::{
		self, AgentCapabilitiesResult, AppServerClient, ModelCatalogPages, Value,
	};

	#[test]
	fn model_defined_efforts_survive_native_catalog_projection() {
		let value = serde_json::json!({"model":"custom","displayName":"Custom",
            "supportedReasoningEfforts":[{"reasoningEffort":"none"},{"reasoningEffort":"minimal"},{"reasoningEffort":"provider-defined-effort"}],
            "defaultReasoningEffort":"provider-defined-effort"});
		let model = agent_capabilities::project_model(&value).expect("native model-defined effort");

		assert_eq!(
			model.efforts.iter().map(|effort| effort.as_str()).collect::<Vec<_>>(),
			["none", "minimal", "provider-defined-effort"]
		);
		assert_eq!(
			model.default_effort.as_ref().map(|effort| effort.as_str()),
			Some("provider-defined-effort")
		);
	}

	#[test]
	fn access_programs_preserve_unknown_empty_and_changed_catalog_metadata() {
		let mut value = serde_json::json!({"model":"custom","displayName":"Custom","supportedReasoningEfforts":[],"defaultReasoningEffort":"high"});

		assert_eq!(
			agent_capabilities::project_model(&value).unwrap().available_cyber_programs,
			None
		);

		let mut observations = Vec::new();

		for (metadata, expected) in [
			(Value::Null, None),
			(
				serde_json::json!({"cyber":["standard","daybreakBlue","future","daybreakBlue"]}),
				Some(vec!["standard".to_string(), "daybreakBlue".to_string()]),
			),
			(serde_json::json!({"cyber":[]}), Some(vec![])),
		] {
			value["availableAccessPrograms"] = metadata;

			let mut catalog = ModelCatalogPages::default();

			catalog.push(&serde_json::json!({"data":[value.clone()],"nextCursor":null})).unwrap();

			assert_eq!(catalog.models[0].available_cyber_programs, expected);

			observations.push(serde_json::to_value(&catalog.models).unwrap());
		}

		assert_ne!(observations[0], observations[2]);
		assert_ne!(observations[1], observations[2]);

		value["availableAccessPrograms"] = serde_json::json!({"cyber":[1]});

		assert!(agent_capabilities::project_model(&value).is_none());
	}

	#[test]
	fn advertised_persistent_effort_retains_native_value() {
		let value = serde_json::json!({"model":"custom","displayName":"Custom","supportedReasoningEfforts":[{"reasoningEffort":"persistent"}],"defaultReasoningEffort":"persistent"});
		let model = agent_capabilities::project_model(&value).expect("advertised model");

		assert_eq!(model.efforts[0].as_str(), "persistent");
		assert_eq!(model.default_effort, Some(model.efforts[0].clone()));

		let mut value = value;

		value["supportedReasoningEfforts"] = serde_json::json!([{"reasoningEffort":"high"}]);

		let model =
			agent_capabilities::project_model(&value).expect("model without persistent support");

		assert_eq!(model.efforts.len(), 1);
		assert_eq!(model.efforts[0].as_str(), "high");
		assert_eq!(model.default_effort, None, "an unadvertised default is not selected");
	}

	#[test]
	fn custom_catalog_efforts_and_default_keep_exact_native_values() {
		let custom = "future-provider-reasoning-effort-over-32-bytes";
		let value = serde_json::json!({"model":"custom","displayName":"Custom","supportedReasoningEfforts":[{"reasoningEffort":"high"},{"reasoningEffort":custom},{"reasoningEffort":custom}],"defaultReasoningEffort":custom});
		let model = agent_capabilities::project_model(&value).expect("advertised model");

		assert_eq!(model.efforts.len(), 2);
		assert_eq!(model.efforts[1].as_str(), custom);
		assert_eq!(model.default_effort.as_ref().unwrap().as_str(), custom);

		let native = decodex_codex::ConversationReasoningEffort::new(custom).unwrap();

		assert_eq!(native.as_str(), model.efforts[1].as_str());
	}

	#[test]
	fn shared_catalog_rejects_partial_repeated_and_oversized_pages() {
		let model = serde_json::json!({"model":"custom","displayName":"Custom","supportedReasoningEfforts":[],"defaultReasoningEffort":"high"});
		let mut pages = ModelCatalogPages::default();

		assert_eq!(
			pages.push(&serde_json::json!({"data":[model.clone()],"nextCursor":"next"})),
			Ok(Some("next".into()))
		);
		assert!(
			pages.push(&serde_json::json!({"data":[model.clone()],"nextCursor":null})).is_err()
		);

		let mut pages = ModelCatalogPages::default();

		assert!(pages.push(&serde_json::json!({"data":[],"nextCursor":"next"})).is_ok());
		assert!(pages.push(&serde_json::json!({"data":[],"nextCursor":"next"})).is_err());

		let mut pages = ModelCatalogPages::default();

		assert!(
			pages
				.push(&serde_json::json!({"data":vec![model.clone();101],"nextCursor":null}))
				.is_err()
		);

		let mut pages = ModelCatalogPages::default();
		let mut hidden = model.clone();

		hidden["hidden"] = serde_json::json!(true);

		assert_eq!(
			pages.push(&serde_json::json!({"data":[hidden,model],"nextCursor":null})),
			Ok(None)
		);
		assert_eq!(pages.models.len(), 1);
		assert!(pages.push(&serde_json::json!({"data":[],"nextCursor":null})).is_err());

		let mut default = serde_json::json!({"model":"default","displayName":"Default","supportedReasoningEfforts":[],"defaultReasoningEffort":"high","isDefault":true});
		let mut pages = ModelCatalogPages::default();

		assert_eq!(
			pages.push(&serde_json::json!({"data":[default.clone()],"nextCursor":null})),
			Ok(None)
		);
		assert_eq!(pages.default_model.unwrap().as_str(), "default");

		let mut second = default.clone();

		second["model"] = serde_json::json!("second");

		assert!(
			ModelCatalogPages::default()
				.push(&serde_json::json!({"data":[default.clone(),second],"nextCursor":null}))
				.is_err()
		);

		default["hidden"] = serde_json::json!(true);

		let mut hidden = ModelCatalogPages::default();

		assert_eq!(hidden.push(&serde_json::json!({"data":[default],"nextCursor":null})), Ok(None));
		assert!(hidden.default_model.is_none());
	}

	#[test]
	fn catalog_exposes_bounded_upgrade_notices_without_changing_selected_model() {
		let mut value = serde_json::json!({"model":"old","displayName":"Old","supportedReasoningEfforts":[{"reasoningEffort":"high"}],"defaultReasoningEffort":"high","upgradeInfo":{"model":"new","upgradeCopy":"New model available","retirementAt":1_800_000_000},"availabilityNux":{"message":"Available for this account"}});
		let model = agent_capabilities::project_model(&value).unwrap();

		assert_eq!(model.model.as_str(), "old");
		assert_eq!(model.upgrade.as_ref().unwrap().model.as_str(), "new");
		assert_eq!(model.upgrade.unwrap().retirement_at, Some(1_800_000_000));
		assert_eq!(model.availability.as_deref(), Some("Available for this account"));

		value["availabilityNux"]["message"] = serde_json::json!("x".repeat(4_097));
		value["upgradeInfo"] = Value::Null;
		value["upgrade"] = serde_json::json!("fallback");

		let model = agent_capabilities::project_model(&value).unwrap();

		assert!(model.availability.is_none());
		assert_eq!(model.upgrade.unwrap().model.as_str(), "fallback");
	}

	#[test]
	fn catalog_preserves_named_service_tiers_and_default_without_selecting_them() {
		let mut value = serde_json::json!({"model":"custom","displayName":"Custom","supportedReasoningEfforts":[],"defaultReasoningEffort":"high","serviceTiers":[{"id":"priority","name":"Fast","description":"Increased usage"},{"id":"ultrafast","name":"Ultrafast","description":"Latency-sensitive work"}],"defaultServiceTier":"ultrafast"});
		let projected = agent_capabilities::project_model(&value).unwrap();

		assert_eq!(projected.service_tiers.len(), 2);
		assert_eq!(projected.service_tiers[1].id.as_str(), "ultrafast");
		assert_eq!(projected.service_tiers[1].description, "Latency-sensitive work");
		assert_eq!(projected.default_service_tier.unwrap().as_str(), "ultrafast");

		value["serviceTiers"][1]["id"] = serde_json::json!("future-tier");

		assert_eq!(
			agent_capabilities::project_model(&value).unwrap().service_tiers[1].id.as_str(),
			"future-tier"
		);

		value["serviceTiers"][1]["id"] = serde_json::json!("priority");

		assert!(
			agent_capabilities::project_model(&value).is_none(),
			"duplicate tier identities are ambiguous"
		);

		value["serviceTiers"] = serde_json::json!([]);
		value["defaultServiceTier"] = serde_json::json!("flex");

		let projected = agent_capabilities::project_model(&value).unwrap();

		assert_eq!(projected.default_service_tier.unwrap().as_str(), "flex");
		assert!(projected.service_tiers.is_empty(), "a default is not an advertised selection");
	}

	#[test]
	fn catalog_preserves_specialty_without_guessing_from_model_names() {
		let mut value = serde_json::json!({"model":"cyber-example","displayName":"Example","supportedReasoningEfforts":[]});

		assert_eq!(agent_capabilities::project_model(&value).unwrap().specialty, None);

		for specialty in ["cyber", "future-specialty"] {
			value["modelSpecialty"] = serde_json::json!(specialty);

			assert_eq!(
				agent_capabilities::project_model(&value).unwrap().specialty.as_deref(),
				Some(specialty)
			);
		}
		for invalid in [
			Value::Null,
			serde_json::json!(42),
			serde_json::json!(""),
			serde_json::json!("bad\nlabel"),
			serde_json::json!("x".repeat(129)),
		] {
			value["modelSpecialty"] = invalid;

			assert_eq!(agent_capabilities::project_model(&value).unwrap().specialty, None);
		}
	}

	#[test]
	fn catalog_uses_advertised_values_not_model_name_guesses() {
		let value = serde_json::json!({"model":"custom-model","displayName":"Custom","supportedReasoningEfforts":[{"reasoningEffort":"medium"},{"reasoningEffort":"future-level"}],"defaultReasoningEffort":"medium","inputModalities":["text"],"serviceTiers":[{"id":"priority"}]});
		let model = agent_capabilities::project_model(&value).expect("native model");

		assert_eq!(
			model.efforts,
			vec![
				decodex_protocol::ConversationReasoningEffort::Medium,
				decodex_protocol::ConversationReasoningEffort::new("future-level").unwrap()
			]
		);
		assert_eq!(model.default_effort, model.efforts.first().cloned());
		assert!(model.supports_fast);
		assert!(!model.supports_images);

		let mut invalid = value;

		invalid["displayName"] = serde_json::json!("invalid\nlabel");

		assert!(agent_capabilities::project_model(&invalid).is_none());
	}

	#[tokio::test]
	async fn catalog_discards_account_changes_while_native_discovery_is_in_flight() {
		for change in [0, 1, 2] {
			let revision = std::sync::Arc::new(AtomicU64::new(1));
			let (client_io, server_io) = io::duplex(65_536);
			let (reader, writer) = io::split(client_io);
			let (client, _events) = AppServerClient::from_io(reader, writer);
			let current = revision.clone();
			let server = tokio::spawn(async move {
				let (reader, mut writer) = io::split(server_io);
				let mut lines = BufReader::new(reader).lines();

				for method in ["model/list", "experimentalFeature/list"] {
					let request: Value =
						serde_json::from_str(&lines.next_line().await.unwrap().unwrap()).unwrap();

					assert_eq!(request["method"], method);

					if method == "model/list" && change != 0 {
						current.store(if change == 1 { 2 } else { 0 }, Ordering::SeqCst);
					}

					writer
						.write_all(
							format!(
								"{}\n",
								serde_json::json!({"id":request["id"],"result":{"data":[],"nextCursor":null}})
							)
							.as_bytes(),
						)
						.await
						.unwrap();
				}
			});
			let result = agent_capabilities::read_scoped(|| async {
				let revision = revision.load(Ordering::SeqCst);

				(revision != 0).then(|| (revision, client.clone()))
			})
			.await;

			server.await.unwrap();

			assert_eq!(matches!(result, AgentCapabilitiesResult::Available { .. }), change == 0);
		}
	}

	#[tokio::test]
	async fn reads_all_pages_without_a_turn_and_projects_enabled_speed_tiers_and_memory() {
		let (client_io, server_io) = io::duplex(65_536);
		let (reader, writer) = io::split(client_io);
		let (client, _events) = AppServerClient::from_io(reader, writer);
		let server = tokio::spawn(async move {
			let (reader, mut writer) = io::split(server_io);
			let mut lines = BufReader::new(reader).lines();

			for (index, method) in
				["model/list", "model/list", "experimentalFeature/list"].into_iter().enumerate()
			{
				let request: Value =
					serde_json::from_str(&lines.next_line().await.unwrap().unwrap()).unwrap();

				assert_eq!(request["method"], method);

				let result = if index == 2 {
					serde_json::json!({"data":[{"name":"memories","enabled":true},{"name":"fast_mode","enabled":true},{"name":"ultrafast_mode","enabled":false}],"private":"DO_NOT_PROJECT"})
				} else {
					assert_eq!(
						request["params"]["cursor"],
						if index == 0 { Value::Null } else { serde_json::json!("page2") }
					);

					serde_json::json!({"data":[{"model":format!("model-{index}"),"displayName":"Model","supportedReasoningEfforts":[{"reasoningEffort":"high"}],"defaultReasoningEffort":"high","serviceTiers":[{"id":"priority"},{"id":"ultrafast"}]}],"nextCursor":if index == 0 {serde_json::json!("page2")} else {Value::Null}})
				};

				writer
					.write_all(
						format!("{}\n", serde_json::json!({"id":request["id"],"result":result}))
							.as_bytes(),
					)
					.await
					.unwrap();
			}
		});
		let result = agent_capabilities::read(&client).await;

		server.await.unwrap();

		assert!(
			matches!(&result,AgentCapabilitiesResult::Available { models,memory_enabled:Some(true) } if models.len()==2)
		);
		assert!(!serde_json::to_string(&result).unwrap().contains("DO_NOT_PROJECT"));

		let AgentCapabilitiesResult::Available { models, .. } = result else { unreachable!() };

		assert!(models.iter().all(|model| model.supports_fast
			&& model.service_tiers.len() == 1
			&& model.service_tiers[0].id.as_str() == "priority"));
	}

	#[tokio::test]
	async fn feature_discovery_uses_task_config_and_rejects_oversized_pages() {
		for thread in [None, Some("opaque thread/1")] {
			for oversized in [false, true] {
				let (client_io, server_io) = io::duplex(65_536);
				let (reader, writer) = io::split(client_io);
				let (client, _events) = AppServerClient::from_io(reader, writer);
				let server = tokio::spawn(async move {
					let (reader, mut writer) = io::split(server_io);
					let mut lines = BufReader::new(reader).lines();

					for index in 0..2 {
						let request: Value =
							serde_json::from_str(&lines.next_line().await.unwrap().unwrap())
								.unwrap();

						assert_eq!(request["method"], "experimentalFeature/list");
						assert_eq!(
							request["params"],
							serde_json::json!({"threadId":thread,"limit":100,"cursor":if index == 0 {Value::Null} else {serde_json::json!("page2")}})
						);

						let result = if index == 0 {
							serde_json::json!({"data":[],"nextCursor":"page2"})
						} else {
							serde_json::json!({"data":vec![serde_json::json!({"name":"fast_mode","enabled":thread.is_some()});if oversized {101} else {1}],"nextCursor":null})
						};

						writer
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
				});

				assert_eq!(
					agent_capabilities::feature_enabled(&client, "fast_mode", thread).await,
					if oversized { None } else { Some(thread.is_some()) }
				);

				server.await.unwrap();
			}
		}
	}
}
