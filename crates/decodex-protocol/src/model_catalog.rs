//! Account-scoped model discovery before a conversation exists.
use serde::{Deserialize, Serialize};

use crate::{
	AgentModelDto, ConversationExecutionSettings, ConversationModel, ConversationReasoningEffort,
	ConversationWorkingDirectory, EntityId, EntityRevision, HistoryText, ServiceTier,
};

/// Select the same account policy that the intended conversation will use.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ModelCatalogPurpose {
	/// Ordinary conversation routing settings.
	Conversation,
	/// Agent account selection, optionally with an explicit account preference.
	Agent,
}

/// Metadata inspection without creating a thread or sending a turn.
#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct InitialModelCatalogRequest {
	/// Directory whose native provider configuration applies.
	pub working_directory: ConversationWorkingDirectory,
	/// Account policy for the intended task.
	pub purpose: ModelCatalogPurpose,
	/// Explicit Agent account preference; ordinary routing uses its saved policy.
	pub account_id: Option<EntityId>,
}

/// A complete native catalog with its observed account and directory.
#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(tag = "outcome", rename_all = "snake_case", deny_unknown_fields)]
pub enum InitialModelCatalogResult {
	/// The native query and process cleanup completed with unchanged account identity.
	Available {
		/// Exact selected local account.
		account_id: EntityId,
		/// Account revision verified after the native process closed.
		account_revision: i64,
		/// Directory used for native configuration resolution.
		working_directory: ConversationWorkingDirectory,
		/// Visible models projected from the complete native catalog.
		models: Vec<AgentModelDto>,
		/// Native defaults, absent when an older service cannot provide them.
		#[serde(skip_serializing_if = "Option::is_none")]
		defaults: Option<Box<InitialModelDefaults>>,
	},
	/// A complete, current observation could not be obtained.
	Unavailable,
}

/// Native defaults observed without creating a conversation or overriding user choices.
#[derive(Clone, Debug, Default, Eq, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct InitialExecutionDefaults {
	/// Model from the corresponding native configuration layer.
	pub model: Option<ConversationModel>,
	/// Reasoning effort from that layer, before model-specific resolution.
	pub reasoning_effort: Option<ConversationReasoningEffort>,
	/// Service tier from that layer; null means no configured override.
	pub service_tier: Option<ServiceTier>,
}

/// Separate sources of defaults; managed defaults do not enforce user selection.
#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct InitialModelDefaults {
	/// Effective account and directory configuration.
	pub configured: InitialExecutionDefaults,
	/// Managed new-thread defaults; explicit model or effort opts out of that pair.
	pub managed: InitialExecutionDefaults,
	/// Provider catalog default, used for an absent selection or a confirmed retired model.
	pub catalog_model: Option<ConversationModel>,
}

impl AgentModelDto {
	/// Resolve a speed preference against this account's native model capabilities.
	pub fn effective_service_tier(&self, requested: &ServiceTier) -> ServiceTier {
		if matches!(requested.as_str(), "default" | "flex")
			|| self.service_tiers.iter().any(|tier| tier.id == *requested)
		{
			return requested.clone();
		}

		self.default_service_tier
			.as_ref()
			.filter(|tier| {
				matches!(tier.as_str(), "default" | "flex")
					|| self.service_tiers.iter().any(|choice| &choice.id == *tier)
			})
			.cloned()
			.unwrap_or_else(ServiceTier::standard)
	}

	/// Select the native default when a complete catalog omits the saved model or reports
	/// its retirement deadline. Empty and unavailable catalogs cannot supply a replacement.
	pub fn unavailable_default<'a>(
		current: &str,
		models: &'a [Self],
		default_model: Option<&ConversationModel>,
		now: i64,
	) -> Option<(&'a Self, Option<i64>)> {
		let current_model = models.iter().find(|model| model.model.as_str() == current);
		let retirement_at = current_model.and_then(|model| model.retired_at(now));

		if current_model.is_some() && retirement_at.is_none() {
			return None;
		}

		let target = models.iter().find(|model| Some(&model.model) == default_model)?;

		if target.model.as_str() == current
			|| target.model.as_str() == "gpt-reserve"
			|| target.retired_at(now).is_some()
		{
			return None;
		}

		Some((target, retirement_at))
	}

	/// Return an elapsed, positive native retirement deadline.
	pub fn retired_at(&self, now: i64) -> Option<i64> {
		self.upgrade.as_ref()?.retirement_at.filter(|at| *at > 0 && *at <= now)
	}

	/// Choose the current native default only after the selected model's explicit retirement
	/// deadline. Missing catalog entries and upgrade suggestions alone do not prove retirement.
	pub fn retired_default<'a>(
		current: &str,
		models: &'a [Self],
		default_model: Option<&ConversationModel>,
		now: i64,
	) -> Option<(&'a Self, i64)> {
		let (target, retirement_at) =
			Self::unavailable_default(current, models, default_model, now)?;

		Some((target, retirement_at?))
	}
}

/// Account observation used to choose a new conversation's execution settings.
#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct InitialModelSource {
	/// Exact local account observed by model discovery.
	pub account_id: EntityId,
	/// Positive account revision returned by discovery.
	pub account_revision: i64,
}

/// Saved request and fresh capabilities for explicit model review before first launch.
#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ConversationModelReview {
	/// Conversation whose request supplied the directory and original input.
	pub conversation_id: EntityId,
	/// Exact revision checked before and after discovery.
	pub conversation_revision: EntityRevision,
	/// Original user input; review must not replace it with a later composer draft.
	pub message: HistoryText,
	/// Saved choices to present for review rather than silently replace.
	pub execution: ConversationExecutionSettings,
	/// Fresh native catalog observed at the saved working directory.
	pub catalog: InitialModelCatalogResult,
}

/// Review discovery never starts a conversation or clears its review requirement.
#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(tag = "outcome", content = "data", rename_all = "snake_case", deny_unknown_fields)]
pub enum ConversationModelReviewResult {
	/// Complete observation of the same unchanged blocked request.
	Available(Box<ConversationModelReview>),
	/// The task changed, is not reviewable, or discovery failed.
	Unavailable,
}

#[cfg(test)]
mod tests {
	use crate::InitialModelCatalogResult;

	#[test]
	fn old_catalogs_remain_readable_and_default_sources_round_trip() {
		let mut wire = serde_json::json!({"outcome":"available","account_id":"account","account_revision":1,"working_directory":"/tmp","models":[]});
		let old: InitialModelCatalogResult = serde_json::from_value(wire.clone()).unwrap();

		assert!(matches!(old, InitialModelCatalogResult::Available { defaults: None, .. }));
		assert_eq!(serde_json::to_value(old).unwrap(), wire);

		wire["defaults"] = serde_json::json!({"configured":{"model":"project-model","reasoning_effort":"future-effort","service_tier":"flex"},"managed":{"model":"managed-model","reasoning_effort":null,"service_tier":null},"catalog_model":"catalog-model"});

		let projected: InitialModelCatalogResult = serde_json::from_value(wire.clone()).unwrap();

		assert_eq!(serde_json::to_value(projected).unwrap(), wire);

		wire["defaults"]["configured"]["reasoning_effort"] = serde_json::json!(42);

		assert!(serde_json::from_value::<InitialModelCatalogResult>(wire).is_err());
	}
}
