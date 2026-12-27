//! Codex owns tier availability. Published ChatGPT usage rates only annotate those choices.
use std::time::{SystemTime, UNIX_EPOCH};

use super::{Client, selected_model};
use decodex_protocol::ServiceTier;

// https://learn.chatgpt.com/docs/pricing, Speed multipliers, 2026-12-27.
// Rate relative to Standard on this model. The native description gives generation speed,
// not this ratio. Expire temporary rates at midnight Pacific, regardless of local time.
const BUSINESS_END: u64 = 1_798_790_400; // 2027-01-01
const OVERAGE_END: u64 = 1_803_888_000; // 2027-03-01

fn usage(model: &str, tier: &str, plan: Option<&str>, now: u64) -> Option<&'static str> {
	match tier {
		"default" => Some("1×"),
		"priority" => {
			let rate = match model {
				"gpt-6.3-astra" | "gpt-6.2-astra" | "gpt-6.2-sol" => "2×",
				"gpt-6.1-sol" | "gpt-6.1-terra" | "gpt-6-astra" | "gpt-6-sol" | "gpt-6-luna" =>
					"2.5× included / 2× credits",
				_ => return None,
			};
			if now < BUSINESS_END && matches!(plan, Some("business" | "team")) {
				return Some("1×");
			}
			Some(rate)
		},
		"ultrafast" => match model {
			"gpt-6.2-astra" | "gpt-6.2-sol" if now < OVERAGE_END =>
				Some("6× included / 3× eligible credits"),
			"gpt-6.2-astra" | "gpt-6.2-sol" => Some("6×"),
			"gpt-6-astra" | "gpt-6.1-sol" => Some("8× included / 6× credits"),
			_ => None,
		},
		_ => None,
	}
}

fn now_seconds() -> u64 {
	SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs()
}

fn plan_type(client: Client) -> Option<String> {
	client.composer.options.catalog.get().account.as_ref().and_then(crate::accounts::plan_type)
}

pub(super) fn usage_hint(client: Client, tier: &ServiceTier) -> Option<String> {
	let model = selected_model(client)?;
	if model.effective_service_tier(tier) != *tier {
		return None;
	}
	let now = now_seconds();
	let plan = plan_type(client);
	let rate = usage(model.model.as_str(), tier.as_str(), plan.as_deref(), now)?;
	let mut hint = if rate.ends_with('×') { format!("{rate} usage") } else { rate.to_owned() };
	if plan.is_none() && now < BUSINESS_END && tier.as_str() == "priority" {
		hint.push_str(", 1× on Business");
	}
	Some(hint)
}

pub(crate) fn default_speed_hint(client: Client, tier: &ServiceTier) -> Option<String> {
	let model = selected_model(client)?;
	let hint = usage_hint(client, tier)?;
	let speed = super::speed_label(tier.as_str());
	Some(format!("Shared with Codex. {speed} on {} uses {hint}.", model.name))
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn rates_distinguish_generation_speed_from_usage_and_expire_promotions() {
		let fast = |m, p, now| usage(m, "priority", p, now);
		assert_eq!(fast("gpt-6.3-astra", Some("team"), BUSINESS_END - 1), Some("1×"));
		assert_eq!(fast("gpt-6.3-astra", Some("business"), BUSINESS_END), Some("2×"));
		assert_eq!(fast("gpt-6.1-terra", Some("pro"), 0), Some("2.5× included / 2× credits"));
		assert_eq!(fast("gpt-future", None, 0), None);
		assert_eq!(
			usage("gpt-6.2-sol", "ultrafast", None, OVERAGE_END - 1),
			Some("6× included / 3× eligible credits")
		);
		assert_eq!(usage("gpt-6.2-sol", "ultrafast", None, OVERAGE_END), Some("6×"));
		assert_eq!(usage("gpt-6.3-astra", "ultrafast", None, 0), None);
	}
}
