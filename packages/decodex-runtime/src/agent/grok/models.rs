//! Read the Grok Build model catalog from initialize. The session's ACP
//! configOptions are authoritative at send time, including after a load.
use agent_client_protocol::{
	Agent,
	v1::{
		ConnectionTo,
		schema::{
			SessionConfigKind, SessionConfigOption, SessionConfigSelectOptions,
			SessionConfigValueId, SessionId, SetSessionConfigOptionRequest,
		},
	},
};
use serde_json::Value;

use decodex_core::assistant::GrokSelection;
use decodex_protocol::{GrokCatalog, GrokModel, GrokOptions};

const UNAVAILABLE: &str =
	"Check the Grok model and options in Settings → Models. Nothing was sent.";

pub(super) fn catalog(state: &Value) -> Result<GrokCatalog, &'static str> {
	let models = state["availableModels"]
		.as_array()
		.ok_or(UNAVAILABLE)?
		.iter()
		.filter_map(model)
		.collect::<Vec<_>>();

	if models.is_empty() {
		return Err(UNAVAILABLE);
	}

	let current = label(&state["currentModelId"]).filter(|id| models.iter().any(|m| m.id == *id));

	Ok(GrokCatalog { current, models })
}

pub(super) fn select(
	profile: &GrokCatalog,
	choice: Option<&GrokSelection>,
) -> Result<GrokSelection, &'static str> {
	let id = choice.map(|s| &s.model).or(profile.current.as_ref()).ok_or(UNAVAILABLE)?;
	let m = profile.models.iter().find(|m| &m.id == id).ok_or(UNAVAILABLE)?;
	let resolve =
		|options: &GrokOptions, value: Option<&String>| match value.or(options.current.as_ref()) {
			Some(id) if options.choices.iter().any(|(v, _)| v == id) => Ok(Some(id.clone())),
			None if options.choices.is_empty() => Ok(None),
			_ => Err(UNAVAILABLE),
		};

	Ok(GrokSelection {
		model: id.clone(),
		effort: resolve(&m.effort, choice.and_then(|s| s.effort.as_ref()))?,
		speed: resolve(&m.speed, choice.and_then(|s| s.speed.as_ref()))?,
	})
}

pub(super) async fn configure(
	cx: &ConnectionTo<Agent>,
	id: &SessionId,
	mut options: Vec<SessionConfigOption>,
	selection: &GrokSelection,
) -> Result<(), &'static str> {
	// Updating the model replaces the list of valid choices. Use each fresh response.
	let wanted = [
		("model", Some(selection.model.as_str())),
		("reasoning_effort", selection.effort.as_deref()),
		("fast", selection.speed.as_deref()),
	];

	for (key, value) in wanted {
		if !selected(&options, key, value)? {
			let request = SetSessionConfigOptionRequest::new(
				id.clone(),
				key,
				SessionConfigValueId::new(value.ok_or(UNAVAILABLE)?.to_owned()),
			);

			options = cx
				.send_request(request)
				.block_task()
				.await
				.map_err(|_| UNAVAILABLE)?
				.config_options;
		}
	}
	for (key, value) in wanted {
		if !selected(&options, key, value)? {
			return Err(UNAVAILABLE);
		}
	}

	Ok(())
}

fn label(value: &Value) -> Option<String> {
	value
		.as_str()
		.filter(|s| !s.trim().is_empty() && s.len() <= 128 && !s.chars().any(char::is_control))
		.map(str::to_owned)
}

fn choices(values: &Value, name: &str, current: &Value) -> GrokOptions {
	let choices = values
		.as_array()
		.into_iter()
		.flatten()
		.filter_map(|v| Some((label(&v["value"])?, label(&v[name])?)))
		.collect::<Vec<_>>();
	let current = label(current).filter(|id| choices.iter().any(|(v, _)| v == id));

	GrokOptions { current, choices }
}

fn model(entry: &Value) -> Option<GrokModel> {
	let id = label(&entry["modelId"])?;
	let meta = &entry["_meta"];

	// A signed-in Ultra account can also list Auto and third-party models.
	// Neither belongs to the first-party subscription route.
	if !id.starts_with("grok-") || meta["agentType"] != "grok-build-plan" {
		return None;
	}

	let speed = meta["modelOptions"]
		.as_array()
		.into_iter()
		.flatten()
		.find(|v| v["id"] == "fast")
		.map(|v| choices(&v["values"], "name", &v["currentValue"]))
		.unwrap_or_default();

	Some(GrokModel {
		id,
		name: label(&entry["name"])?,
		effort: choices(&meta["reasoningEfforts"], "label", &meta["reasoningEffort"]),
		speed,
	})
}

fn selected(
	options: &[SessionConfigOption],
	key: &str,
	target: Option<&str>,
) -> Result<bool, &'static str> {
	let option = options.iter().find(|opt| opt.id.0.as_ref() == key);
	let Some(value) = target else {
		return option.is_none().then_some(true).ok_or(UNAVAILABLE);
	};
	let SessionConfigKind::Select(s) = &option.ok_or(UNAVAILABLE)?.kind else {
		return Err(UNAVAILABLE);
	};
	let supports = match &s.options {
		SessionConfigSelectOptions::Ungrouped(items) =>
			items.iter().any(|v| v.value.0.as_ref() == value),
		SessionConfigSelectOptions::Grouped(groups) =>
			groups.iter().flat_map(|g| &g.options).any(|v| v.value.0.as_ref() == value),
		_ => false,
	};

	supports.then_some(s.current_value.0.as_ref() == value).ok_or(UNAVAILABLE)
}
