//! Codex owns tier availability. Published ChatGPT usage rates only annotate those choices.
use std::time::{SystemTime, UNIX_EPOCH};

use super::{Client, selected_model};
use decodex_protocol::ServiceTier;

// https://learn.chatgpt.com/docs/pricing, Speed multipliers, 2026-12-27.
// Rate relative to Standard on this model. The native description gives generation speed,
// not this ratio. Expire temporary rates at midnight Pacific, regardless of local time.
const BUSINESS_END: u64 = 1_798_790_400; // 2027-01-01
const OVERAGE_END: u64 = 1_803_888_000; // 2027-03-01

#[derive(Clone, Copy, Debug, PartialEq)]
struct Rate {
	included: &'static str,
	credits: Option<&'static str>,
}

impl Rate {
	const fn new(included: &'static str) -> Self {
		Self { included, credits: None }
	}

	fn description(self) -> String {
		match self.credits {
			Some(credits) => format!("{} included / {credits}", self.included),
			None => format!("{} usage", self.included),
		}
	}
}

fn usage(model: &str, tier: &str, plan: Option<&str>, now: u64) -> Option<Rate> {
	match tier {
		"default" => Some(Rate::new("1×")),
		"priority" => {
			let rate = match model {
				"gpt-6.3-astra" | "gpt-6.2-astra" | "gpt-6.2-sol" => Rate::new("2×"),
				"gpt-6.1-sol" | "gpt-6.1-terra" | "gpt-6-astra" | "gpt-6-sol" | "gpt-6-luna" =>
					Rate { included: "2.5×", credits: Some("2× credits") },
				_ => return None,
			};
			if now < BUSINESS_END && matches!(plan, Some("business" | "team")) {
				return Some(Rate::new("1×"));
			}
			Some(rate)
		},
		"ultrafast" => match model {
			"gpt-6.2-astra" | "gpt-6.2-sol" if now < OVERAGE_END =>
				Some(Rate { included: "6×", credits: Some("3× eligible credits") }),
			"gpt-6.2-astra" | "gpt-6.2-sol" => Some(Rate::new("6×")),
			"gpt-6-astra" | "gpt-6.1-sol" =>
				Some(Rate { included: "8×", credits: Some("6× credits") }),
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

pub(super) fn multiplier(client: Client, tier: &ServiceTier) -> Option<&'static str> {
	let model = selected_model(client)?;
	let now = now_seconds();
	let plan = plan_type(client);
	// During a promotion, an unknown plan does not determine a unique multiplier.
	if plan.is_none() && now < BUSINESS_END && tier.as_str() == "priority" {
		return None;
	}
	usage(model.model.as_str(), tier.as_str(), plan.as_deref(), now).map(|rate| rate.included)
}

pub(super) fn usage_hint(client: Client, tier: &ServiceTier) -> Option<String> {
	let model = selected_model(client)?;
	if model.effective_service_tier(tier) != *tier {
		return None;
	}
	let now = now_seconds();
	let plan = plan_type(client);
	let rate = usage(model.model.as_str(), tier.as_str(), plan.as_deref(), now)?;
	let mut hint = rate.description();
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

pub(super) fn choices(
	client: Client,
	model: &super::AgentModelDto,
) -> Option<nsh_core::prelude::View> {
	use super::{accent, ink, muted, speed_label};
	use nsh_core::{
		geometry::Axis,
		prelude::{
			ComponentBuilder, ParentElement, Styled, computed, dynamic, px, rgb, stored, text,
		},
	};

	let tiers = super::speed_choices(model);
	if tiers.len() < 2 {
		return None;
	}
	let current =
		computed(move || super::effective_speed(client).unwrap_or_else(ServiceTier::standard));
	let info = move || usage_hint(client, &current.get()).unwrap_or_default();
	let choices = nsh_base::radio_group()
		.axis(Some(Axis::Horizontal))
		.accessibility_label(Some("Speed".into()))
		.flex_row()
		.gap(px(2.))
		.p(px(2.))
		.rounded(px(9.))
		.bg(|| rgb(ink()).alpha(0.06))
		.children(tiers.into_iter().map(move |tier| {
			let id = stored(tier);
			let name = speed_label(id.get().as_str()).to_owned();
			let checked = computed(move || current.get() == id.get());
			let hint = move || {
				let value = id.get();
				let speed = speed_label(value.as_str());
				match usage_hint(client, &value) {
					Some(hint) => format!("{speed} ({hint})"),
					None => format!("{speed} speed"),
				}
			};
			nsh_base::radio()
				.accessibility_label(move || Some(hint().into()))
				.checked(move || checked.get())
				.on_change(move |on: &bool| {
					if *on {
						client
							.composer
							.execution
							.update(|choice| choice.service_tier = Some(id.get()));
					}
				})
				.cursor_pointer()
				.flex_row()
				.items_center()
				.justify_center()
				.flex_1()
				.min_w_0()
				.h(px(26.))
				.gap(px(4.))
				.rounded(px(7.))
				.bg(move || rgb(accent()).alpha(if checked.get() { 0.22 } else { 0. }))
				.transition_colors()
				.duration(super::super::motion_ms)
				.ease_out()
				.hover(|s| s.bg(|| rgb(accent()).alpha(0.14)))
				.focus_visible(crate::overlay::focus_choice)
				.child(
					text(name)
						.text_size(px(12.))
						.number_of_lines(1)
						.text_color(move || rgb(if checked.get() { ink() } else { muted() })),
				)
				.child(dynamic(move || {
					multiplier(client, &id.get()).filter(|rate| *rate != "1×").map(|rate| {
						text(rate)
							.number_of_lines(1)
							.text_size(px(12.))
							.text_color(move || rgb(if checked.get() { accent() } else { muted() }))
					})
				}))
		}));
	Some(super::option_group("Speed", info).child(choices))
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn rates_distinguish_generation_speed_from_usage_and_expire_promotions() {
		let fast = |m, p, now| usage(m, "priority", p, now);
		assert_eq!(fast("gpt-6.3-astra", Some("team"), BUSINESS_END - 1), Some(Rate::new("1×")));
		assert_eq!(fast("gpt-6.3-astra", Some("business"), BUSINESS_END), Some(Rate::new("2×")));
		assert_eq!(
			fast("gpt-6.1-terra", Some("pro"), 0),
			Some(Rate { included: "2.5×", credits: Some("2× credits") })
		);
		assert_eq!(fast("gpt-future", None, 0), None);
		assert_eq!(
			usage("gpt-6.2-sol", "ultrafast", None, OVERAGE_END - 1),
			Some(Rate { included: "6×", credits: Some("3× eligible credits") })
		);
		assert_eq!(usage("gpt-6.2-sol", "ultrafast", None, OVERAGE_END), Some(Rate::new("6×")));
		assert_eq!(usage("gpt-6.3-astra", "ultrafast", None, 0), None);
	}
}
