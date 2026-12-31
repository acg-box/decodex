//! Revalidate backend recovery actions before opening personal settings or the reset picker.
use reqwest::Url;

use crate::account_observation::{AccountId, AccountObservationService};
use decodex_codex::AccountApiRecoveryContext;
use decodex_protocol::{
	AccountRecoveryAction, AccountRecoveryDestination, AccountRecoveryPreparation,
	AccountRecoveryResult, AccountRecoveryState, WireText,
};

impl AccountObservationService {
	pub(crate) async fn prepare_recovery(
		&self,
		expected: &AccountRecoveryResult,
		action: AccountRecoveryAction,
	) -> AccountRecoveryPreparation {
		let current = self.recovery(&expected.account_id, expected.account_revision).await;
		let (AccountRecoveryState::Current(before), AccountRecoveryState::Current(banner)) =
			(&expected.state, &current.state)
		else {
			return AccountRecoveryPreparation::Unavailable;
		};

		if before != banner
			|| !expected.valid_for(&current.account_id, current.account_revision)
			|| expected.observed_at_unix_micros > current.observed_at_unix_micros
			|| !banner.actions.iter().any(|cta| cta.action == action)
		{
			return AccountRecoveryPreparation::Unavailable;
		}

		let Ok(id) = AccountId::new(current.account_id.as_str()) else {
			return AccountRecoveryPreparation::Unavailable;
		};
		let cached = self.state.read().await.banners.get(&id).cloned();
		let Some(cached) = cached.filter(|entry| {
			entry.current && Some(entry.observed_at) == current.observed_at_unix_micros
		}) else {
			return AccountRecoveryPreparation::Unavailable;
		};
		let Some(context) = cached.context else {
			return AccountRecoveryPreparation::Unavailable;
		};
		let Some(destination) = destination(&context, action) else {
			return AccountRecoveryPreparation::Unavailable;
		};

		if self.recovery(&expected.account_id, expected.account_revision).await != current {
			return AccountRecoveryPreparation::Unavailable;
		}

		AccountRecoveryPreparation::Ready { source: Box::new(current), action, destination }
	}
}

fn destination(
	context: &AccountApiRecoveryContext,
	action: AccountRecoveryAction,
) -> Option<AccountRecoveryDestination> {
	let usage = "https://chatgpt.com/settings/usage";
	let url = match action {
		AccountRecoveryAction::ResetUsage => return Some(AccountRecoveryDestination::ResetPicker),
		AccountRecoveryAction::AddCredits => format!("{usage}?credits_modal=true"),
		AccountRecoveryAction::BuyReset => "https://chatgpt.com/codex/purchase/reset".into(),
		AccountRecoveryAction::ViewUsage => usage.into(),
		AccountRecoveryAction::PlusPricing => "https://chatgpt.com/explore/plus".into(),
		AccountRecoveryAction::ProPricing => "https://chatgpt.com/explore/pro".into(),
		AccountRecoveryAction::Pricing => {
			let plan = context.plan_type.as_deref().unwrap_or_default().to_ascii_lowercase();
			let target = if matches!(plan.as_str(), "plus" | "prolite") { "pro" } else { "plus" };
			let mut url = Url::parse("https://chatgpt.com/").ok()?;

			url.query_pairs_mut()
				.append_pair("cta_tab", "personal")
				.append_pair("highlight_plan", target);

			if plan == "prolite" {
				url.query_pairs_mut().append_pair("pro_variant", "2x");
			}

			url.set_fragment(Some("pricing"));

			url.into()
		},
	};

	Some(AccountRecoveryDestination::OpenUrl(WireText::new(url).ok()?))
}

#[cfg(test)]
mod tests {
	use crate::account_observation::recovery_actions::{
		self, AccountApiRecoveryContext, AccountRecoveryAction, AccountRecoveryDestination,
	};

	fn url(plan: Option<&str>, action: AccountRecoveryAction) -> reqwest::Url {
		let context = AccountApiRecoveryContext { plan_type: plan.map(str::to_owned) };
		let Some(AccountRecoveryDestination::OpenUrl(url)) =
			recovery_actions::destination(&context, action)
		else {
			panic!("url")
		};

		reqwest::Url::parse(url.as_str()).unwrap()
	}

	#[test]
	fn all_plans_use_personal_usage_without_account_identity() {
		for plan in [None, Some("team"), Some("enterprise"), Some("promax"), Some("future-plan")] {
			assert_eq!(
				url(plan, AccountRecoveryAction::AddCredits).as_str(),
				"https://chatgpt.com/settings/usage?credits_modal=true"
			);
			assert_eq!(
				url(plan, AccountRecoveryAction::ViewUsage).as_str(),
				"https://chatgpt.com/settings/usage"
			);
		}
	}

	#[test]
	fn pricing_preserves_personal_defaults_for_every_plan() {
		for (plan, highlighted, variant) in [
			(Some("ProLite"), "pro", Some("2x")),
			(Some("plus"), "pro", None),
			(Some("pro"), "plus", None),
			(Some("team"), "plus", None),
			(Some("future-plan"), "plus", None),
			(None, "plus", None),
		] {
			let target = url(plan, AccountRecoveryAction::Pricing);
			let parameter = |name: &str| {
				target.query_pairs().find_map(|(key, value)| (key == name).then_some(value))
			};

			assert_eq!(parameter("cta_tab").as_deref(), Some("personal"));
			assert_eq!(parameter("highlight_plan").as_deref(), Some(highlighted));
			assert_eq!(parameter("pro_variant").as_deref(), variant);
			assert_eq!(target.fragment(), Some("pricing"));
		}
	}
}
