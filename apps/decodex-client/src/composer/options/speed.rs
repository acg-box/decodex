//! Codex owns tier availability. Published ChatGPT usage rates only annotate those choices.
mod rates;

use super::{Client, selected_model};
use decodex_protocol::ServiceTier;
use rates::{Rate, usage};

fn plan_type(client: Client) -> Option<String> {
	client.composer.options.catalog.get().account.as_ref().and_then(crate::accounts::plan_type)
}

// Parse only an explicit speed clause. A usage ratio is never a speed estimate.
fn advertised_speed(description: &str) -> Option<String> {
	let clause = description.split(',').next()?.trim();
	let (prefix, clause) = match clause.strip_prefix("up to ") {
		Some(speed) => ("up to ", speed),
		None => ("", clause),
	};
	let number = clause.strip_suffix("x speed").or_else(|| clause.strip_suffix("× speed"))?;
	let digits = |s: &str| !s.is_empty() && s.bytes().all(|c| c.is_ascii_digit());
	if !number.split_once('.').map_or_else(|| digits(number), |(a, b)| digits(a) && digits(b))
		|| number.len() > 6
		|| number.parse::<f32>().ok()? <= 0.
	{
		return None;
	}
	Some(format!("{prefix}{number}×"))
}

fn generation(model: &str, tier: &str, description: &str) -> Option<String> {
	if tier == "default" {
		return Some("1×".into());
	}
	advertised_speed(description).or_else(|| {
		// A new numeric claim needs review before a documented limit can replace it.
		if description.bytes().any(|b| b.is_ascii_digit()) {
			return None;
		}
		rates::limit(model, tier)
	})
}

#[derive(Clone, Default, PartialEq)]
struct Details {
	speed: Option<String>,
	rate: Option<Rate>,
}

impl Details {
	fn description(&self) -> String {
		let mut values = Vec::new();
		if let Some(speed) = &self.speed {
			values.push(format!("{speed} speed"));
		}
		if let Some(rate) = &self.rate {
			values.push(rate.description());
		}
		values.join(", ")
	}
}

fn details(client: Client, tier: &ServiceTier) -> Details {
	let Some(model) = selected_model(client) else { return Details::default() };
	if model.effective_service_tier(tier) != *tier {
		return Details::default();
	}
	let desc = model
		.service_tiers
		.iter()
		.find(|entry| entry.id == *tier)
		.map_or("", |entry| entry.description.as_str());
	let plan = plan_type(client);
	Details {
		speed: generation(model.model.as_str(), tier.as_str(), desc),
		rate: usage(
			model.model.as_str(),
			tier.as_str(),
			plan.as_deref(),
			time::OffsetDateTime::now_utc().unix_timestamp(),
		),
	}
}

pub(crate) fn default_speed_hint(client: Client, tier: &ServiceTier) -> Option<String> {
	let model = selected_model(client)?;
	let hint = details(client, tier).description();
	if hint.is_empty() {
		return None;
	}
	let speed = super::speed_label(tier.as_str());
	Some(format!("Shared with Codex. {speed} on {} ({hint}).", model.name))
}

fn metrics(info: nsh_core::prelude::Memo<Details>) -> nsh_core::prelude::View {
	use super::{ink, muted};
	use nsh_core::prelude::{Interactive, ParentElement, Styled, dynamic, px, rgb, text, view};
	let metric = |name: &'static str, value: Option<String>| {
		view()
			.flex_row()
			.items_center()
			.gap(px(6.))
			.child(text(name).text_size(px(12.)).text_color(|| rgb(muted())))
			.children(value.map(|value| text(value).text_size(px(12.)).text_color(|| rgb(ink()))))
	};
	view()
		.flex_row()
		.flex_wrap()
		.justify_between()
		.items_center()
		.px(px(8.))
		.min_h(px(22.))
		.child(dynamic(move || metric("Speed", info.get().speed)))
		.child(dynamic(move || {
			let rate = info.get().rate?;
			let label = metric("Usage", Some(rate.included));
			Some(if let Some(credits) = rate.credits {
				label.tooltip(crate::overlay::hint(format!(
					"Included usage is shown. {credits} compared with Standard."
				)))
			} else {
				label
			})
		}))
}

pub(super) fn choices(
	client: Client,
	model: &super::AgentModelDto,
) -> Option<nsh_core::prelude::View> {
	use super::{accent, ink, muted, speed_label};
	use nsh_core::{
		geometry::Axis,
		prelude::{ComponentBuilder, ParentElement, Styled, computed, px, rgb, stored, text},
	};

	let tiers = super::speed_choices(model);
	if tiers.len() < 2 {
		return None;
	}
	let current =
		computed(move || super::effective_speed(client).unwrap_or_else(ServiceTier::standard));
	let info = computed(move || details(client, &current.get()));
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
				let info = details(client, &value).description();
				if info.is_empty() { format!("{speed} speed") } else { format!("{speed} ({info})") }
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
		}));
	Some(nsh_core::prelude::view().child(super::separator()).child(metrics(info)).child(choices))
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn the_catalog_describes_speed_independently_of_usage() {
		assert_eq!(advertised_speed("2x speed, increased usage").as_deref(), Some("2×"));
		assert_eq!(advertised_speed("1.5x speed").as_deref(), Some("1.5×"));
		assert_eq!(advertised_speed("2× speed").as_deref(), Some("2×"));
		for claim in
			["Fast", "", "2x usage", "Fast, 2x speed", "2x speed limit", "-2x speed", "0x speed"]
		{
			assert_eq!(advertised_speed(claim), None);
		}
		assert_eq!(
			generation("gpt-6.3-astra", "priority", "2x speed, increased usage").as_deref(),
			Some("2×")
		);
		assert_eq!(
			generation("gpt-6.2-astra", "ultrafast", "Fastest").as_deref(),
			Some("up to 4.5×")
		);
		assert_eq!(generation("gpt-6-astra", "ultrafast", "").as_deref(), Some("up to 8×"));
		assert_eq!(
			generation("gpt-6.2-sol", "ultrafast", "up to 5x speed, increased usage").as_deref(),
			Some("up to 5×")
		);
		assert_eq!(generation("gpt-6.2-sol", "ultrafast", "3x speed").as_deref(), Some("3×"));
		assert_eq!(generation("gpt-6.2-sol", "ultrafast", "around 5x speed"), None);
		assert_eq!(generation("gpt-6.1-sol", "ultrafast", ""), None);
		assert_eq!(generation("gpt-future", "priority", ""), None);
		assert_eq!(generation("gpt-future", "default", "").as_deref(), Some("1×"));
	}
}
