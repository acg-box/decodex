//! Keep the desktop creation preference while the current account still supports it.
use std::time::{SystemTime, UNIX_EPOCH};

use nsh_core::prelude;

use crate::settings;
use decodex_protocol::{
	AgentModelDto, DesktopCreationIntent, InitialExecutionDefaults, InitialModelDefaults,
	PermissionMode, ServiceTier,
};

const KEY: &str = "DecodexSessionDefaults";

#[derive(Clone, Copy)]
struct DefaultPermissions(PermissionMode);
impl Default for DefaultPermissions {
	fn default() -> Self {
		Self(serde_json::from_value(document()["permissions"].clone()).unwrap_or_default())
	}
}

pub(crate) fn permissions() -> PermissionMode {
	prelude::global::<DefaultPermissions>().get().0
}

pub(crate) fn save_permission(value: PermissionMode) {
	let mut saved = document();

	saved["permissions"] = serde_json::json!(value);

	settings::preference(KEY, Some(&saved.to_string()));
	prelude::global::<DefaultPermissions>().set(DefaultPermissions(value));
}

pub(super) fn recent() -> InitialExecutionDefaults {
	let saved = document();

	InitialExecutionDefaults {
		model: serde_json::from_value(saved["last_model"].clone()).ok(),
		reasoning_effort: serde_json::from_value(saved["last_reasoning_effort"].clone()).ok(),
		service_tier: serde_json::from_value(saved["last_service_tier"].clone()).ok(),
	}
}

pub(super) fn remember(value: InitialExecutionDefaults) {
	if value.model.is_none() || recent() == value {
		return;
	}

	let mut saved = document();

	saved["last_model"] = serde_json::json!(value.model);
	saved["last_reasoning_effort"] = serde_json::json!(value.reasoning_effort);
	saved["last_service_tier"] = serde_json::json!(value.service_tier);

	settings::preference(KEY, Some(&saved.to_string()));
}

pub(super) fn resolve(
	defaults: &InitialModelDefaults,
	intent: &DesktopCreationIntent,
	explicit: InitialExecutionDefaults,
	models: &[AgentModelDto],
	remembered: &InitialExecutionDefaults,
) -> InitialExecutionDefaults {
	let managed_pair = !intent.model && !intent.reasoning;
	let mut selected = InitialExecutionDefaults {
		model: if intent.model {
			explicit.model
		} else {
			remembered
				.model
				.as_ref()
				.cloned()
				.or_else(|| defaults.catalog_model.clone())
				.or_else(|| managed_pair.then(|| defaults.managed.model.clone()).flatten())
				.or_else(|| defaults.configured.model.clone())
		},
		reasoning_effort: if intent.reasoning {
			explicit.reasoning_effort
		} else {
			remembered
				.reasoning_effort
				.clone()
				.or_else(|| {
					managed_pair.then(|| defaults.managed.reasoning_effort.clone()).flatten()
				})
				.or_else(|| defaults.configured.reasoning_effort.clone())
		},
		service_tier: if intent.service_tier {
			explicit.service_tier
		} else {
			remembered
				.service_tier
				.clone()
				.or_else(|| defaults.managed.service_tier.clone())
				.or_else(|| defaults.configured.service_tier.clone())
				.or_else(|| Some(ServiceTier::standard()))
		},
	};
	let now = SystemTime::now()
		.duration_since(UNIX_EPOCH)
		.ok()
		.and_then(|value| i64::try_from(value.as_secs()).ok());

	if let Some((model, _)) = selected.model.as_ref().and_then(|current| {
		now.and_then(|now| {
			AgentModelDto::unavailable_default(
				current.as_str(),
				models,
				defaults.catalog_model.as_ref(),
				now,
			)
		})
	}) {
		selected.model = Some(model.model.clone());

		if selected.reasoning_effort.as_ref().is_some_and(|effort| !model.efforts.contains(effort))
		{
			selected.reasoning_effort = model.default_effort.clone();
		}
	}
	if let Some(model) = selected
		.model
		.as_ref()
		.and_then(|selected| models.iter().find(|model| &model.model == selected))
		&& selected.reasoning_effort.as_ref().is_some_and(|effort| !model.efforts.contains(effort))
	{
		selected.reasoning_effort.clone_from(&model.default_effort);
	}
	if let Some(model) = selected
		.model
		.as_ref()
		.and_then(|selected| models.iter().find(|model| &model.model == selected))
	{
		selected.reasoning_effort =
			selected.reasoning_effort.or_else(|| model.default_effort.clone());
		selected.service_tier =
			Some(model.effective_service_tier(
				&selected.service_tier.unwrap_or_else(ServiceTier::standard),
			));
	}

	selected
}

fn document() -> serde_json::Value {
	settings::preference(KEY, None)
		.and_then(|raw| serde_json::from_str::<serde_json::Value>(&raw).ok())
		.filter(serde_json::Value::is_object)
		.unwrap_or_else(|| serde_json::json!({}))
}

#[cfg(test)]
pub(super) mod tests {
	use nsh_core::{element, prelude};

	use crate::{
		composer::creation_defaults::{
			self, DesktopCreationIntent, InitialExecutionDefaults, InitialModelDefaults, KEY,
			PermissionMode, permissions,
		},
		settings,
	};
	use decodex_protocol::ConversationModel;
	#[cfg(test)] use decodex_protocol::{ConversationReasoningEffort, ServiceTier};

	pub(in crate::composer) fn catalog_model(id: &str) -> decodex_protocol::AgentModelDto {
		decodex_protocol::AgentModelDto {
			model: ConversationModel::new(id).unwrap(),
			name: id.into(),
			efforts: vec![
				decodex_protocol::ConversationReasoningEffort::Medium,
				decodex_protocol::ConversationReasoningEffort::High,
			],
			default_effort: Some(decodex_protocol::ConversationReasoningEffort::Medium),
			service_tiers: vec![decodex_protocol::AgentServiceTierDto {
				published: None,
				id: decodex_protocol::ServiceTier::priority(),
				name: "Fast".into(),
				description: String::new(),
			}],
			default_service_tier: None,
			supports_fast: true,
			supports_images: true,
			available_cyber_programs: None,
			specialty: None,
			availability: None,
			upgrade: None,
		}
	}

	#[test]
	fn permissions_keep_other_saved_defaults() {
		settings::preference(KEY, Some(r#"{"permissions":"obsolete","model":"current"}"#));

		let runtime = nsh_core::element::Runtime::default();
		let _entered = runtime.enter();
		let (owner, ()) = element::create_root(|| {
			let shown = prelude::computed(permissions);

			assert_eq!(shown.get(), PermissionMode::AskForApproval);

			creation_defaults::save_permission(PermissionMode::ReadOnly);

			assert_eq!(shown.get(), PermissionMode::ReadOnly);

			creation_defaults::save_permission(PermissionMode::AskForApproval);

			assert_eq!(shown.get(), PermissionMode::AskForApproval);
		});

		owner.dispose();

		assert_eq!(creation_defaults::document()["model"], "current");

		settings::preference(KEY, Some("{}"));
	}

	#[test]
	fn remembering_the_model_preserves_the_permission_setting() {
		let key = creation_defaults::KEY;

		settings::preference(key, Some(r#"{"permissions":"read_only"}"#));

		let execution = InitialExecutionDefaults {
			model: Some(ConversationModel::new("supported").expect("fixture")),
			reasoning_effort: Some(ConversationReasoningEffort::High),
			service_tier: Some(ServiceTier::priority()),
		};

		creation_defaults::remember(execution.clone());

		assert_eq!(creation_defaults::recent(), execution);
		assert_eq!(creation_defaults::document()["permissions"], "read_only");

		settings::preference(key, Some("{}"));
	}

	#[test]
	fn remembered_model_precedes_the_current_catalog_default() {
		let model = |name| ConversationModel::new(name).unwrap();
		let defaults = InitialModelDefaults {
			configured: InitialExecutionDefaults {
				model: Some(model("old-config")),
				..Default::default()
			},
			managed: InitialExecutionDefaults {
				model: Some(model("old-default")),
				..Default::default()
			},
			catalog_model: Some(model("latest-default")),
		};
		let last = model("last-used");

		for (remembered, expected) in [(Some(&last), "last-used"), (None, "latest-default")] {
			let selected = creation_defaults::resolve(
				&defaults,
				&DesktopCreationIntent::default(),
				Default::default(),
				&[],
				&InitialExecutionDefaults { model: remembered.cloned(), ..Default::default() },
			);

			assert_eq!(selected.model.unwrap().as_str(), expected);
		}

		let explicit = creation_defaults::resolve(
			&defaults,
			&DesktopCreationIntent { model: true, ..Default::default() },
			InitialExecutionDefaults {
				model: Some(model("explicit-choice")),
				..Default::default()
			},
			&[],
			&InitialExecutionDefaults { model: Some(last), ..Default::default() },
		);

		assert_eq!(explicit.model.unwrap().as_str(), "explicit-choice");
	}

	#[test]
	fn new_conversations_use_the_recent_group_and_only_replace_unsupported_values() {
		let models = vec![catalog_model("previous"), catalog_model("latest")];
		let defaults = InitialModelDefaults {
			configured: Default::default(),
			managed: Default::default(),
			catalog_model: Some(models[1].model.clone()),
		};
		let recent = InitialExecutionDefaults {
			model: Some(models[0].model.clone()),
			reasoning_effort: Some(ConversationReasoningEffort::High),
			service_tier: Some(ServiceTier::priority()),
		};
		let selected = creation_defaults::resolve(
			&defaults,
			&Default::default(),
			Default::default(),
			&models,
			&recent,
		);

		assert_eq!(
			selected, recent,
			"a newer catalog default must not replace supported recent choices"
		);

		let removed_model = InitialExecutionDefaults {
			model: Some(ConversationModel::new("removed").unwrap()),
			..recent.clone()
		};
		let selected = creation_defaults::resolve(
			&defaults,
			&Default::default(),
			Default::default(),
			&models,
			&removed_model,
		);

		assert_eq!(selected.model, defaults.catalog_model);
		assert_eq!(selected.reasoning_effort, recent.reasoning_effort);
		assert_eq!(selected.service_tier, recent.service_tier);

		let unsupported = InitialExecutionDefaults {
			model: recent.model.clone(),
			reasoning_effort: Some(ConversationReasoningEffort::Ultra),
			service_tier: Some(ServiceTier::new("ultrafast").unwrap()),
		};
		let selected = creation_defaults::resolve(
			&defaults,
			&Default::default(),
			Default::default(),
			&models,
			&unsupported,
		);

		assert_eq!(selected.model, recent.model);
		assert_eq!(selected.reasoning_effort, models[0].default_effort);
		assert_eq!(selected.service_tier, Some(ServiceTier::standard()));

		let initial = creation_defaults::resolve(
			&defaults,
			&Default::default(),
			Default::default(),
			&models,
			&Default::default(),
		);

		assert_eq!(initial.model, defaults.catalog_model);
		assert_eq!(initial.reasoning_effort, models[1].default_effort);
		assert_eq!(initial.service_tier, Some(ServiceTier::standard()));
	}
}
