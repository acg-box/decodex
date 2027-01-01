//! Codex owns tier availability. Published ChatGPT usage rates only annotate those choices.
mod rates;

use nsh_core::{
	geometry::Axis,
	prelude::{self, ComponentBuilder, Interactive, Memo, ParentElement, Styled, View},
};

use crate::{
	composer,
	composer::options::{self, AgentModelDto, Client},
	overlay, settings,
};
use decodex_protocol::ServiceTier;
use rates::Rate;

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

pub(crate) fn default_speed_hint(client: Client, tier: &ServiceTier) -> Option<String> {
	let model = options::selected_model(client)?;
	let hint = details(client, tier).description();

	if hint.is_empty() {
		return None;
	}

	let speed = super::speed_label(tier.as_str());

	Some(format!("Shared with Codex. {speed} on {} ({hint}).", model.name))
}

pub(super) fn choices(client: Client, model: &AgentModelDto) -> Option<View> {
	let tiers = super::speed_choices(model);

	if tiers.len() < 2 {
		return None;
	}

	let current = prelude::computed(move || {
		super::effective_speed(client).unwrap_or_else(ServiceTier::standard)
	});
	let info = prelude::computed(move || details(client, &current.get()));
	let choices = nsh_base::radio_group()
		.axis(Some(Axis::Horizontal))
		.accessibility_label(Some("Speed".into()))
		.flex_row()
		.gap(prelude::px(2.))
		.p(prelude::px(2.))
		.rounded(prelude::px(9.))
		.bg(|| prelude::rgb(settings::ink()).alpha(0.06))
		.children(tiers.into_iter().map(move |tier| {
			let id = prelude::stored(tier);
			let name = options::speed_label(id.get().as_str()).to_owned();
			let checked = prelude::computed(move || current.get() == id.get());
			let hint = move || {
				let value = id.get();
				let speed = options::speed_label(value.as_str());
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
				.h(prelude::px(26.))
				.rounded(prelude::px(7.))
				.bg(move || {
					prelude::rgb(settings::accent()).alpha(if checked.get() { 0.22 } else { 0. })
				})
				.transition_colors()
				.duration(super::super::motion_ms)
				.ease_out()
				.hover(|s| s.bg(|| prelude::rgb(settings::accent()).alpha(0.14)))
				.focus_visible(crate::overlay::focus_choice)
				.child(
					prelude::text(name).text_size(prelude::px(12.)).number_of_lines(1).text_color(
						move || {
							prelude::rgb(if checked.get() {
								settings::ink()
							} else {
								settings::muted()
							})
						},
					),
				)
		}));

	Some(prelude::view().child(composer::separator()).child(metrics(info)).child(choices))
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

fn generation(tier: &str, description: &str, limit: Option<&str>) -> Option<String> {
	if tier == "default" {
		return Some("1×".into());
	}

	advertised_speed(description).or_else(|| {
		// A new numeric claim needs review before a documented limit can replace it.
		if description.bytes().any(|b| b.is_ascii_digit()) {
			return None;
		}

		Some(format!("up to {}×", limit?))
	})
}

fn details(client: Client, tier: &ServiceTier) -> Details {
	let Some(model) = options::selected_model(client) else { return Details::default() };

	if model.effective_service_tier(tier) != *tier {
		return Details::default();
	}

	let entry = model.service_tiers.iter().find(|entry| entry.id == *tier);
	let description = entry.map_or("", |entry| entry.description.as_str());
	let published = entry.and_then(|entry| entry.published.as_ref());

	Details {
		speed: generation(
			tier.as_str(),
			description,
			published.and_then(|p| p.max_speed.as_deref()),
		),
		rate: rates::usage(tier.as_str(), published),
	}
}

fn metrics(info: Memo<Details>) -> View {
	let metric = |name: &'static str, value: Option<String>| {
		prelude::view()
			.flex_row()
			.items_center()
			.gap(prelude::px(6.))
			.child(
				prelude::text(name)
					.text_size(prelude::px(12.))
					.text_color(|| prelude::rgb(settings::muted())),
			)
			.children(value.map(|value| {
				prelude::text(value)
					.text_size(prelude::px(12.))
					.text_color(|| prelude::rgb(settings::ink()))
			}))
	};

	prelude::view()
		.flex_row()
		.flex_wrap()
		.justify_between()
		.items_center()
		.px(prelude::px(8.))
		.min_h(prelude::px(22.))
		.child(prelude::dynamic(move || metric("Speed", info.get().speed)))
		.child(prelude::dynamic(move || {
			let rate = info.get().rate?;
			let hint = match rate.credits {
				Some(credits) =>
					format!("Included usage at base rates. {credits} compared with Standard."),
				None => "Base usage compared with Standard.".into(),
			};

			Some(metric("Usage", Some(rate.included)).tooltip(overlay::hint(hint)))
		}))
}

#[cfg(test)]
mod tests {
	use crate::composer::options::speed::{self};

	#[test]
	fn the_catalog_describes_speed_independently_of_usage() {
		assert_eq!(speed::advertised_speed("2x speed, increased usage").as_deref(), Some("2×"));
		assert_eq!(speed::advertised_speed("1.5x speed").as_deref(), Some("1.5×"));
		assert_eq!(speed::advertised_speed("2× speed").as_deref(), Some("2×"));

		for claim in
			["Fast", "", "2x usage", "Fast, 2x speed", "2x speed limit", "-2x speed", "0x speed"]
		{
			assert_eq!(speed::advertised_speed(claim), None);
		}

		assert_eq!(
			speed::generation("priority", "2x speed, increased usage", None).as_deref(),
			Some("2×")
		);

		let ultra = |s| speed::generation("ultrafast", s, Some("4.5"));

		assert_eq!(ultra("Fastest").as_deref(), Some("up to 4.5×"));
		assert_eq!(ultra("up to 5x speed, increased usage").as_deref(), Some("up to 5×"));
		assert_eq!(ultra("3x speed").as_deref(), Some("3×"));
		assert_eq!(ultra("around 5x speed"), None);
		assert_eq!(speed::generation("ultrafast", "", None), None);
		assert_eq!(speed::generation("priority", "", None), None);
		assert_eq!(speed::generation("default", "", None).as_deref(), Some("1×"));
	}
}
