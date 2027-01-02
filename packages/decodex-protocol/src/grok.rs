//! Read-only account and model information from the local Grok Build installation.
use serde::{Deserialize, Serialize};

/// Opening Settings does not create a provider session or send a prompt.
#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
pub struct GrokCatalog {
	/// Current first-party model, when available.
	pub current: Option<String>,
	/// First-party models only.
	pub models: Vec<GrokModel>,
}

/// The service exposes only the subscription facts used in Accounts.
#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
pub struct GrokQuota {
	/// Hundredths of a percent used this week.
	pub used_basis_points: u16,
	/// Native reset instant, in Unix seconds.
	pub resets_at: Option<i64>,
}

/// The provider can expose different choices per model.
#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
pub struct GrokModel {
	/// Native identifier.
	pub id: String,
	/// Native display name.
	pub name: String,
	/// Supported reasoning levels.
	pub effort: GrokOptions,
	/// Supported speeds.
	pub speed: GrokOptions,
}

/// Named options in provider order. Empty choices hide the control.
#[derive(Clone, Debug, Default, Eq, PartialEq, Deserialize, Serialize)]
pub struct GrokOptions {
	/// Default identifier reported by the provider.
	pub current: Option<String>,
	/// Identifier and display name pairs.
	pub choices: Vec<(String, String)>,
}
