//! Account-bound backend recovery copy, independent of profile and reset-card availability.

use serde::{Deserialize, Serialize};
use url::Url;

use crate::{AgentModelDto, EntityId, EntityRevision, WireText};

/// One account's daemon-owned recovery observation.
#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct AccountRecoveryResult {
	/// Requested account; never the backend's nested untrusted identity.
	pub account_id: EntityId,
	/// Exact account revision requested by the client.
	pub account_revision: EntityRevision,
	/// Time of the last accepted full usage response, if known.
	pub observed_at_unix_micros: Option<i64>,
	/// Freshness and supported content are separate from account permission.
	pub state: AccountRecoveryState,
}
impl AccountRecoveryResult {
	/// Select the first different ordinary model in backend order for this exact account revision.
	/// `models` must be the complete visible native catalog for the same account/process.
	/// This does not authorize an effect: the owner must also check freshness, task ownership,
	/// native authentication, pending recovery, and concurrent manual settings before dispatch.
	pub fn ordinary_fallback_model<'a>(
		&self,
		account: &EntityId,
		revision: EntityRevision,
		current_model: &str,
		models: &'a [AgentModelDto],
	) -> Option<&'a AgentModelDto> {
		let AccountRecoveryState::Current(banner) = &self.state else {
			return None;
		};

		if !self.valid_for(account, revision)
			|| banner.banner_type.as_str() == "luna_reserve"
			|| current_model == "gpt-reserve"
			|| banner.blocked_model_slug.as_ref().map(WireText::as_str) != Some(current_model)
		{
			return None;
		}

		banner.fallback_model_slugs.iter().find_map(|candidate| {
			let candidate = candidate.as_str();

			if candidate == current_model || candidate == "gpt-reserve" {
				return None;
			}

			models.iter().find(|model| model.model.as_str() == candidate)
		})
	}

	/// Validate the exact requested source and bounded display content.
	/// Freshness and effect-time authorization require separate checks.
	pub fn valid_for(&self, account: &EntityId, revision: EntityRevision) -> bool {
		if &self.account_id != account
			|| self.account_revision != revision
			|| revision.0 == 0
			|| self.observed_at_unix_micros.is_some_and(|at| at <= 0)
		{
			return false;
		}

		match &self.state {
			AccountRecoveryState::Unavailable => true,
			AccountRecoveryState::Absent | AccountRecoveryState::Unsupported =>
				self.observed_at_unix_micros.is_some(),
			AccountRecoveryState::Current(banner) | AccountRecoveryState::Stale(banner) => {
				let scalar = |v: &WireText, max| {
					!v.as_str().trim().is_empty()
						&& v.as_str().len() <= max
						&& !v.as_str().chars().any(char::is_control)
				};

				self.observed_at_unix_micros.is_some()
					&& scalar(&banner.banner_type, 256)
					&& !banner.title.as_str().trim().is_empty()
					&& banner.title.as_str().len() <= 1_024
					&& banner.title.as_str().lines().count() <= 3
					&& banner.title.as_str().chars().all(|c| !c.is_control() || c == '\n')
					&& banner.description.as_str().len() <= 4_096
					&& banner.description.as_str().lines().count() <= 12
					&& banner.description.as_str().chars().all(|c| !c.is_control() || c == '\n')
					&& banner.actions.len() <= 8
					&& banner.actions.iter().all(|a| scalar(&a.label, 256))
					&& banner.fallback_model_slugs.len() <= 16
					&& banner.fallback_model_slugs.iter().all(|s| scalar(s, 256))
					&& banner.model_slug.as_ref().is_none_or(|s| scalar(s, 256))
					&& banner.blocked_model_slug.as_ref().is_none_or(|s| scalar(s, 256))
			},
		}
	}
}

/// Banner availability; only Current carries actionable fresh copy.
#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(tag = "status", content = "banner", rename_all = "snake_case", deny_unknown_fields)]
pub enum AccountRecoveryState {
	/// No matching observation is available.
	Unavailable,
	/// A fresh matching full response explicitly has no banner.
	Absent,
	/// A fresh response has a banner with an unsupported shape.
	Unsupported,
	/// Fresh matching content; individual actions still require source revalidation.
	Current(Box<AccountRecoveryBanner>),
	/// Retained copy after a failed or expired read; its actions must not execute.
	Stale(Box<AccountRecoveryBanner>),
}

/// Bounded backend copy and model scope. Suggestions never change models by themselves.
#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct AccountRecoveryBanner {
	/// Backend occurrence category.
	pub banner_type: WireText,
	/// Display title.
	pub title: WireText,
	/// Display description.
	pub description: WireText,
	/// Unix reset time in seconds; not permission to resume.
	pub reset_at: Option<i64>,
	/// Model described by this copy.
	pub model_slug: Option<WireText>,
	/// Exact blocked model; does not block other models or accounts.
	pub blocked_model_slug: Option<WireText>,
	/// Ordered ordinary fallback instructions requiring task-bound automatic recovery.
	pub fallback_model_slugs: Vec<WireText>,
	/// Whether the user can dismiss this occurrence.
	pub dismissible: bool,
	/// Ordered known actions with backend labels.
	pub actions: Vec<AccountRecoveryCta>,
}

/// One explicitly named backend action; effects are owned by the account service.
#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct AccountRecoveryCta {
	/// Known action category.
	pub action: AccountRecoveryAction,
	/// Backend display label.
	pub label: WireText,
}

/// Closed action vocabulary; receiving a result executes none of these actions.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum AccountRecoveryAction {
	/// Open credits settings.
	AddCredits,
	/// Open reset purchase information.
	BuyReset,
	/// Open the existing reset picker.
	ResetUsage,
	/// Open personal usage settings.
	ViewUsage,
	/// Open Plus information.
	PlusPricing,
	/// Open Pro information.
	ProPricing,
	/// Open pricing for the current plan.
	Pricing,
}

/// Prepared destination after the daemon revalidates a displayed recovery action.
#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(tag = "status", rename_all = "snake_case", deny_unknown_fields)]
pub enum AccountRecoveryPreparation {
	/// Source is unavailable, stale, changed, or no longer offers this action.
	Unavailable,
	/// No side effect has occurred; the client may continue the explicit interaction.
	Ready {
		/// Fresh account-bound source used for preparation.
		source: Box<AccountRecoveryResult>,
		/// Exact requested action.
		action: AccountRecoveryAction,
		/// Native-equivalent destination, not a completed effect.
		destination: AccountRecoveryDestination,
	},
}
impl AccountRecoveryPreparation {
	/// Validate the prepared source, action and destination against the explicit selection.
	pub fn valid_for(
		&self,
		expected: &AccountRecoveryResult,
		requested: AccountRecoveryAction,
	) -> bool {
		let Self::Ready { source, action, destination } = self else {
			return true;
		};

		if *action != requested
			|| !source.valid_for(&expected.account_id, expected.account_revision)
			|| source.observed_at_unix_micros < expected.observed_at_unix_micros
		{
			return false;
		}

		let (AccountRecoveryState::Current(before), AccountRecoveryState::Current(after)) =
			(&expected.state, &source.state)
		else {
			return false;
		};

		if before != after || !after.actions.iter().any(|cta| cta.action == requested) {
			return false;
		}

		match destination {
			AccountRecoveryDestination::ResetPicker =>
				requested == AccountRecoveryAction::ResetUsage,
			AccountRecoveryDestination::OpenUrl(value) =>
				value.as_str().len() <= 4_096
					&& !value.as_str().chars().any(char::is_control)
					&& Url::parse(value.as_str()).is_ok_and(|url| {
						url.scheme() == "https"
							&& url.host_str() == Some("chatgpt.com")
							&& url.port().is_none()
							&& url.username().is_empty()
							&& url.password().is_none()
							&& match requested {
								AccountRecoveryAction::ResetUsage => false,
								AccountRecoveryAction::AddCredits
								| AccountRecoveryAction::ViewUsage => url.path() == "/settings/usage",
								AccountRecoveryAction::BuyReset =>
									url.path() == "/codex/purchase/reset",
								AccountRecoveryAction::PlusPricing => url.path() == "/explore/plus",
								AccountRecoveryAction::ProPricing => url.path() == "/explore/pro",
								AccountRecoveryAction::Pricing =>
									url.path() == "/" && url.fragment() == Some("pricing"),
							}
					}),
		}
	}
}

/// Finite account recovery destinations; none execute during a read.
#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(tag = "kind", content = "value", rename_all = "snake_case", deny_unknown_fields)]
pub enum AccountRecoveryDestination {
	/// Open a validated ChatGPT address after the user's action.
	OpenUrl(WireText),
	/// Open the existing inventory picker and explicit reset confirmation.
	ResetPicker,
}

#[cfg(test)]
mod tests {
	use crate::{
		AccountRecoveryBanner, AccountRecoveryResult, AccountRecoveryState, AgentModelDto,
		EntityId, EntityRevision, WireText,
	};
	#[test]
	fn ordinary_fallback_uses_backend_order_and_exact_current_source() {
		let account = EntityId::new("10000000-0000-4000-8000-000000000001").unwrap();
		let model = |name: &str| AgentModelDto {
			model: crate::ConversationModel::new(name).unwrap(),
			name: name.into(),
			efforts: vec![crate::ConversationReasoningEffort::Medium],
			default_effort: Some(crate::ConversationReasoningEffort::Medium),
			supports_fast: false,
			service_tiers: Vec::new(),
			default_service_tier: None,
			available_cyber_programs: None,
			specialty: None,
			supports_images: false,
			availability: None,
			upgrade: None,
		};
		// Catalog order must not replace backend order. Hidden models are omitted upstream.
		let catalog = vec![model("last"), model("first"), model("old"), model("gpt-reserve")];
		let banner = AccountRecoveryBanner {
			banner_type: WireText::new("model_recovery").unwrap(),
			title: WireText::new("Limit").unwrap(),
			description: WireText::new("Choose an available model").unwrap(),
			reset_at: None,
			model_slug: None,
			blocked_model_slug: Some(WireText::new("old").unwrap()),
			fallback_model_slugs: ["hidden", "missing", "old", "gpt-reserve", "first", "last"]
				.into_iter()
				.map(|m| WireText::new(m).unwrap())
				.collect(),
			dismissible: false,
			actions: Vec::new(),
		};
		let original = AccountRecoveryResult {
			account_id: account.clone(),
			account_revision: EntityRevision(7),
			observed_at_unix_micros: Some(1),
			state: AccountRecoveryState::Current(Box::new(banner.clone())),
		};
		let choose = |result: &AccountRecoveryResult, current: &str| {
			result
				.ordinary_fallback_model(&account, EntityRevision(7), current, &catalog)
				.map(|m| m.model.as_str())
		};

		assert_eq!(choose(&original, "old"), Some("first"));
		assert_eq!(
			choose(&original, "first"),
			None,
			"recovery must not switch an already selected replacement"
		);
		assert_eq!(choose(&original, "other"), None);
		assert_eq!(choose(&original, "gpt-reserve"), None);
		assert!(
			original
				.ordinary_fallback_model(&account, EntityRevision(8), "old", &catalog)
				.is_none()
		);

		let other = EntityId::new("10000000-0000-4000-8000-000000000002").unwrap();

		assert!(
			original.ordinary_fallback_model(&other, EntityRevision(7), "old", &catalog).is_none()
		);

		for state in [
			AccountRecoveryState::Stale(Box::new(banner.clone())),
			AccountRecoveryState::Absent,
			AccountRecoveryState::Unavailable,
			AccountRecoveryState::Unsupported,
		] {
			let mut result = original.clone();

			result.state = state;

			assert_eq!(choose(&result, "old"), None);
		}
		for change in ["reserve", "no_blocked", "no_candidates", "only_ineligible"] {
			let mut next = banner.clone();

			match change {
				"reserve" => next.banner_type = WireText::new("luna_reserve").unwrap(),
				"no_blocked" => next.blocked_model_slug = None,
				"no_candidates" => next.fallback_model_slugs.clear(),
				_ =>
					next.fallback_model_slugs = vec![
						WireText::new("missing").unwrap(),
						WireText::new("old").unwrap(),
						WireText::new("gpt-reserve").unwrap(),
					],
			}

			let mut result = original.clone();

			result.state = AccountRecoveryState::Current(Box::new(next));

			assert_eq!(choose(&result, "old"), None, "{change}");
		}
	}
	#[test]
	fn client_validation_rejects_foreign_sources_and_unsafe_labels() {
		let account = EntityId::new("10000000-0000-4000-8000-000000000001").unwrap();
		let banner = AccountRecoveryBanner {
			banner_type: WireText::new("limit").unwrap(),
			title: WireText::new("Title").unwrap(),
			description: WireText::new("Description").unwrap(),
			reset_at: None,
			model_slug: None,
			blocked_model_slug: None,
			fallback_model_slugs: Vec::new(),
			dismissible: false,
			actions: Vec::new(),
		};
		let mut result = AccountRecoveryResult {
			account_id: account.clone(),
			account_revision: EntityRevision(1),
			observed_at_unix_micros: Some(100),
			state: AccountRecoveryState::Current(Box::new(banner)),
		};

		assert!(result.valid_for(&account, EntityRevision(1)));
		assert!(!result.valid_for(&account, EntityRevision(2)));
		assert!(!result.valid_for(
			&EntityId::new("10000000-0000-4000-8000-000000000002").unwrap(),
			EntityRevision(1)
		));

		let AccountRecoveryState::Current(banner) = &mut result.state else { panic!("current") };

		banner.actions.push(crate::AccountRecoveryCta {
			action: crate::AccountRecoveryAction::ViewUsage,
			label: WireText::new("Invalid\nlabel").unwrap(),
		});

		assert!(!result.valid_for(&account, EntityRevision(1)));
	}
}
#[cfg(test)]
mod preparation_tests {
	use crate::{
		AccountRecoveryAction, AccountRecoveryBanner, AccountRecoveryCta,
		AccountRecoveryDestination, AccountRecoveryPreparation, AccountRecoveryResult,
		AccountRecoveryState, EntityId, EntityRevision, WireText,
	};

	fn current(action: AccountRecoveryAction) -> AccountRecoveryResult {
		AccountRecoveryResult {
			account_id: EntityId::new("10000000-0000-4000-8000-000000000001").unwrap(),
			account_revision: EntityRevision(1),
			observed_at_unix_micros: Some(100),
			state: AccountRecoveryState::Current(Box::new(AccountRecoveryBanner {
				banner_type: WireText::new("limit").unwrap(),
				title: WireText::new("Limit").unwrap(),
				description: WireText::new("Description").unwrap(),
				reset_at: None,
				model_slug: None,
				blocked_model_slug: None,
				fallback_model_slugs: Vec::new(),
				dismissible: false,
				actions: vec![AccountRecoveryCta {
					action,
					label: WireText::new("Action").unwrap(),
				}],
			})),
		}
	}

	#[test]
	fn usage_rejects_admin_and_unrelated_destinations() {
		let action = AccountRecoveryAction::ViewUsage;
		let source = current(action);
		let valid = |url: &str| {
			AccountRecoveryPreparation::Ready {
				source: Box::new(source.clone()),
				action,
				destination: AccountRecoveryDestination::OpenUrl(WireText::new(url).unwrap()),
			}
			.valid_for(&source, action)
		};

		assert!(valid("https://chatgpt.com/settings/usage"));
		assert!(!valid("https://chatgpt.com/admin/billing"));
		assert!(!valid("https://chatgpt.com/codex/purchase/reset"));
		assert!(!valid("https://example.test/settings/usage"));
		assert!(!valid("javascript:alert(1)"));
	}

	#[test]
	fn preparation_rejects_changed_source_action_and_effect_kind() {
		let source = current(AccountRecoveryAction::ResetUsage);
		let mut prepared = AccountRecoveryPreparation::Ready {
			source: Box::new(source.clone()),
			action: AccountRecoveryAction::ResetUsage,
			destination: AccountRecoveryDestination::ResetPicker,
		};

		assert!(prepared.valid_for(&source, AccountRecoveryAction::ResetUsage));
		assert!(!prepared.valid_for(&source, AccountRecoveryAction::ViewUsage));

		let mut changed = source.clone();

		changed.account_revision = EntityRevision(2);

		assert!(!prepared.valid_for(&changed, AccountRecoveryAction::ResetUsage));

		let AccountRecoveryPreparation::Ready { destination, .. } = &mut prepared else {
			unreachable!()
		};

		*destination =
			AccountRecoveryDestination::OpenUrl(WireText::new("https://chatgpt.com/").unwrap());

		assert!(!prepared.valid_for(&source, AccountRecoveryAction::ResetUsage));
	}
}
