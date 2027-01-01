//! This Mac can show fewer stops without changing existing conversations or Codex settings.
use nsh_core::prelude::{
	self, ComponentBuilder as _, IntoElement, ParentElement as _, Styled as _,
};

use crate::{
	Client,
	composer::{self},
	overlay,
	settings::{self, accent, appearance, muted},
};
use decodex_protocol::{AgentModelDto, ConversationReasoningEffort};

const KEY: &str = "DecodexReasoningSliderLevels";

// An empty list follows the entire native catalog, including future levels.
#[derive(Clone, Default, PartialEq)]
struct Levels(Vec<ConversationReasoningEffort>);
impl Levels {
	fn includes(&self, level: &ConversationReasoningEffort) -> bool {
		self.0.is_empty() || self.0.contains(level)
	}

	fn filtered(
		&self,
		mut levels: Vec<ConversationReasoningEffort>,
	) -> Vec<ConversationReasoningEffort> {
		levels.retain(|level| self.includes(level));

		levels
	}

	fn on_switch(
		&self,
		previous: Option<ConversationReasoningEffort>,
		supported: &[ConversationReasoningEffort],
		default: Option<ConversationReasoningEffort>,
	) -> Option<ConversationReasoningEffort> {
		let Some(previous) = previous else { return default };

		if supported.contains(&previous) {
			return Some(previous);
		}
		// A selected stop has disappeared. Use the new model's default when visible.
		if self.includes(&previous) && default.as_ref().is_some_and(|level| !self.includes(level)) {
			return supported.iter().find(|level| self.includes(level)).cloned().or(default);
		}

		default
	}

	fn with_level(
		&self,
		level: &ConversationReasoningEffort,
		show: bool,
		available: &[ConversationReasoningEffort],
	) -> Self {
		if !available.contains(level) || self.includes(level) == show {
			return self.clone();
		}

		let mut selected = if self.0.is_empty() { available.to_vec() } else { self.0.clone() };

		if show {
			selected.push(level.clone());

			// Re-enabling every stop restores automatic discovery of future levels.
			if available.iter().all(|level| selected.contains(level)) {
				return Self::default();
			}
		} else {
			selected.retain(|item| item != level);

			if !selected.iter().any(|item| available.contains(item)) {
				return self.clone();
			}
		}

		Self(selected)
	}

	fn save(self) {
		settings::preference(KEY, Some(&serde_json::json!(self.0).to_string()));
		prelude::global::<Self>().set(self);
	}
}

pub(super) fn restore() {
	let selected = settings::preference(KEY, None)
		.and_then(|s| serde_json::from_str(&s).ok())
		.unwrap_or_default();

	prelude::global::<Levels>().set(Levels(selected));
}

pub(super) fn preferences(client: Client) -> impl IntoElement {
	let available = prelude::computed(move || composer::available_efforts(client));
	let levels = prelude::global::<Levels>();
	let count =
		prelude::computed(move || levels.with(|prefs| prefs.filtered(available.get()).len()));
	let open = prelude::signal(false);
	let control = prelude::dynamic(move || {
		let choices = available.get();

		if choices.is_empty() {
			return settings::note("Connect to load reasoning levels.").into_element();
		}

		let value = move || format!("{} selected", count.get());
		let trigger = appearance::trigger(move || format!("Reasoning slider: {}", value()), open)
			.w(|| prelude::px(174. * prelude::font_scale().max(1.)))
			.child(
				prelude::view()
					.flex_1()
					.child(prelude::dynamic(move || settings::body(value()).number_of_lines(1))),
			)
			.child(crate::icon("chevron-down", 10., muted));
		let items = choices.into_iter().map(|level| {
			let label = composer::effort_label(&level);
			let checked = prelude::computed({
				let level = level.clone();

				move || levels.with(|prefs| prefs.includes(&level))
			});

			nsh_base::menu_item()
				.accessibility_label(Some(label.clone().into()))
				.checked(move || Some(checked.get()))
				.disabled(move || checked.get() && count.get() == 1)
				.close_on_select(false)
				.on_select(move || {
					levels.get().with_level(&level, !checked.get(), &available.get()).save();
				})
				.cursor_pointer()
				.flex_row()
				.items_center()
				.px(prelude::px(8.))
				.gap(prelude::px(6.))
				.h(prelude::px(26.))
				.rounded(prelude::px(5.))
				.hover(|s| s.bg(|| prelude::rgba(settings::accent_fill(0x30))))
				.focus_visible(crate::overlay::focus_choice)
				.child(settings::body(label).flex_1().number_of_lines(1))
				.child(prelude::when(move || checked.get(), || crate::icon("confirm", 12., accent)))
		});

		overlay::menu(open)
			.trigger(trigger)
			.child(
				prelude::scroll()
					.w(|| prelude::px(162. * prelude::font_scale().max(1.)))
					.max_h(prelude::px(280.))
					.child(prelude::view().children(items)),
			)
			.into_element()
	});

	prelude::view()
		.border_t(prelude::px(0.5))
		.border_color(|| prelude::rgba(settings::tint()))
		.child(settings::row(
			"Reasoning slider",
			"Show selected levels when the model supports them.",
			control,
		))
}

pub(crate) fn visible(
	supported: Vec<ConversationReasoningEffort>,
) -> Vec<ConversationReasoningEffort> {
	prelude::global::<Levels>().with(|levels| levels.filtered(supported))
}

pub(crate) fn on_model_switch(
	previous: Option<ConversationReasoningEffort>,
	model: &AgentModelDto,
) -> Option<ConversationReasoningEffort> {
	prelude::global::<Levels>()
		.with(|levels| levels.on_switch(previous, &model.efforts, model.default_effort.clone()))
}

#[cfg(test)]
mod tests {
	use crate::settings::reasoning::Levels;
	use decodex_protocol::ConversationReasoningEffort;

	#[test]
	fn no_filter_tracks_the_current_model_including_future_levels() {
		let advertised = vec![
			ConversationReasoningEffort::Max,
			ConversationReasoningEffort::Low,
			ConversationReasoningEffort::new("focused").unwrap(),
			ConversationReasoningEffort::Persistent,
		];

		assert_eq!(Levels::default().filtered(advertised.clone()), advertised);
		assert!(Levels::default().filtered(vec![]).is_empty());
	}

	#[test]
	fn reselecting_the_last_hidden_level_restores_discovery() {
		let available = [
			ConversationReasoningEffort::Medium,
			ConversationReasoningEffort::XHigh,
			ConversationReasoningEffort::Persistent,
		];
		let prefs =
			Levels::default().with_level(&ConversationReasoningEffort::Medium, false, &available);

		assert!(!prefs.includes(&ConversationReasoningEffort::High));
		assert!(
			prefs
				.with_level(&ConversationReasoningEffort::Medium, true, &available)
				.includes(&ConversationReasoningEffort::High)
		);
	}

	#[test]
	fn selected_stops_never_grant_capabilities_or_reorder_a_model() {
		let prefs = Levels(vec![
			ConversationReasoningEffort::Persistent,
			ConversationReasoningEffort::Medium,
			ConversationReasoningEffort::XHigh,
		]);

		assert_eq!(
			prefs.filtered(vec![
				ConversationReasoningEffort::Low,
				ConversationReasoningEffort::Medium,
				ConversationReasoningEffort::High,
				ConversationReasoningEffort::XHigh,
				ConversationReasoningEffort::Max,
				ConversationReasoningEffort::Ultra,
				ConversationReasoningEffort::Persistent
			]),
			vec![
				ConversationReasoningEffort::Medium,
				ConversationReasoningEffort::XHigh,
				ConversationReasoningEffort::Persistent
			]
		);
		assert_eq!(
			prefs.filtered(vec![
				ConversationReasoningEffort::Low,
				ConversationReasoningEffort::Medium,
				ConversationReasoningEffort::High,
				ConversationReasoningEffort::XHigh
			]),
			vec![ConversationReasoningEffort::Medium, ConversationReasoningEffort::XHigh]
		);
		assert!(
			prefs
				.filtered(vec![ConversationReasoningEffort::Low, ConversationReasoningEffort::Max])
				.is_empty()
		);
		assert_eq!(
			prefs.filtered(vec![ConversationReasoningEffort::Persistent]),
			vec![ConversationReasoningEffort::Persistent]
		);
	}

	#[test]
	fn switching_models_only_replaces_an_unavailable_stop() {
		let prefs = Levels(vec![
			ConversationReasoningEffort::Persistent,
			ConversationReasoningEffort::XHigh,
			ConversationReasoningEffort::Medium,
		]);
		let supported = [
			ConversationReasoningEffort::Low,
			ConversationReasoningEffort::Medium,
			ConversationReasoningEffort::High,
			ConversationReasoningEffort::XHigh,
		];
		let fallback =
			|old| prefs.on_switch(old, &supported, Some(ConversationReasoningEffort::Low));

		assert_eq!(
			fallback(Some(ConversationReasoningEffort::Persistent)),
			Some(ConversationReasoningEffort::Medium)
		);
		assert_eq!(
			fallback(Some(ConversationReasoningEffort::XHigh)),
			Some(ConversationReasoningEffort::XHigh)
		);
		assert_eq!(
			fallback(Some(ConversationReasoningEffort::High)),
			Some(ConversationReasoningEffort::High)
		);
		assert_eq!(fallback(Option::None), Some(ConversationReasoningEffort::Low));
		assert_eq!(
			prefs.on_switch(
				Some(ConversationReasoningEffort::Persistent),
				&supported,
				Some(ConversationReasoningEffort::XHigh)
			),
			Some(ConversationReasoningEffort::XHigh)
		);
		assert_eq!(
			prefs.on_switch(
				Some(ConversationReasoningEffort::Persistent),
				&[ConversationReasoningEffort::Low],
				Some(ConversationReasoningEffort::Low)
			),
			Some(ConversationReasoningEffort::Low)
		);
		assert_eq!(
			Levels::default().on_switch(
				Some(ConversationReasoningEffort::Persistent),
				&supported,
				Some(ConversationReasoningEffort::Low)
			),
			Some(ConversationReasoningEffort::Low)
		);
	}

	#[test]
	fn editing_one_catalog_preserves_choices_in_another_and_keeps_a_last_stop() {
		let all = [
			ConversationReasoningEffort::Low,
			ConversationReasoningEffort::Medium,
			ConversationReasoningEffort::XHigh,
			ConversationReasoningEffort::Persistent,
		];
		let subset = [
			ConversationReasoningEffort::Low,
			ConversationReasoningEffort::Medium,
			ConversationReasoningEffort::XHigh,
		];
		let prefs = Levels::default()
			.with_level(&ConversationReasoningEffort::Low, false, &all)
			.with_level(&ConversationReasoningEffort::Medium, false, &subset);

		assert_eq!(
			prefs.filtered(all.to_vec()),
			vec![ConversationReasoningEffort::XHigh, ConversationReasoningEffort::Persistent]
		);
		assert_eq!(
			prefs
				.with_level(&ConversationReasoningEffort::XHigh, false, &subset)
				.filtered(all.to_vec()),
			vec![ConversationReasoningEffort::XHigh, ConversationReasoningEffort::Persistent]
		);
		assert_eq!(
			prefs
				.with_level(&ConversationReasoningEffort::Medium, true, &subset)
				.filtered(all.to_vec()),
			vec![
				ConversationReasoningEffort::Medium,
				ConversationReasoningEffort::XHigh,
				ConversationReasoningEffort::Persistent
			]
		);
	}
}
