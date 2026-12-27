//! This Mac can show fewer stops without changing existing conversations or Codex settings.
use decodex_protocol::ConversationReasoningEffort as Level;
use nsh_core::prelude::{
	ComponentBuilder, IntoElement, ParentElement, Styled, computed, dynamic, font_scale, global,
	px, rgba, scroll, signal, view, when,
};

use super::{accent, accent_fill, appearance, body, muted, note, preference, row, tint};
use crate::{
	Client,
	composer::{available_efforts, effort_label},
};

const KEY: &str = "DecodexReasoningSliderLevels";

// An empty list follows the entire native catalog, including future levels.
#[derive(Clone, Default, PartialEq)]
struct Levels(Vec<Level>);

impl Levels {
	fn includes(&self, level: &Level) -> bool {
		self.0.is_empty() || self.0.contains(level)
	}

	fn filtered(&self, mut levels: Vec<Level>) -> Vec<Level> {
		levels.retain(|level| self.includes(level));
		levels
	}

	fn on_switch(
		&self,
		previous: Option<Level>,
		supported: &[Level],
		default: Option<Level>,
	) -> Option<Level> {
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

	fn with_level(&self, level: &Level, show: bool, available: &[Level]) -> Self {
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
		preference(KEY, Some(&serde_json::json!(self.0).to_string()));
		global::<Self>().set(self);
	}
}

pub(super) fn restore() {
	let selected =
		preference(KEY, None).and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default();
	global::<Levels>().set(Levels(selected));
}

pub(crate) fn visible(supported: Vec<Level>) -> Vec<Level> {
	global::<Levels>().with(|levels| levels.filtered(supported))
}

pub(crate) fn on_model_switch(
	previous: Option<Level>,
	model: &decodex_protocol::AgentModelDto,
) -> Option<Level> {
	global::<Levels>()
		.with(|levels| levels.on_switch(previous, &model.efforts, model.default_effort.clone()))
}

fn summary(names: &[Level], total: usize) -> String {
	match names.len() {
		0 => "Model defaults".into(),
		n if n == total => "All levels".into(),
		1..=3 => names.iter().map(effort_label).collect::<Vec<_>>().join(", "),
		n => format!("{n} levels"),
	}
}

pub(super) fn preferences(client: Client) -> impl IntoElement {
	let available = computed(move || available_efforts(client));
	let levels = global::<Levels>();
	let visible = computed(move || levels.with(|prefs| prefs.filtered(available.get())));
	let open = signal(false);
	let control = dynamic(move || {
		let choices = available.get();
		if choices.is_empty() {
			return note("Connect to load reasoning levels.").into_element();
		}
		let value = move || summary(&visible.get(), available.with(Vec::len));
		let trigger = appearance::trigger(move || format!("Reasoning slider: {}", value()), open)
			.min_w(|| px(174. * font_scale().max(1.)))
			.max_w_full()
			.child(
				view().flex_grow(1.0f32).child(dynamic(move || body(value()).number_of_lines(1))),
			)
			.child(crate::icon("chevron-down", 10., muted));
		let items = choices.into_iter().map(|level| {
			let label = effort_label(&level);
			let checked = computed({
				let level = level.clone();
				move || levels.with(|prefs| prefs.includes(&level))
			});
			nsh_base::menu_item()
				.accessibility_label(Some(label.clone().into()))
				.checked(move || Some(checked.get()))
				.disabled(move || checked.get() && visible.with(|list| list.len() == 1))
				.close_on_select(false)
				.on_select(move || {
					levels.get().with_level(&level, !checked.get(), &available.get()).save();
				})
				.cursor_pointer()
				.flex_row()
				.items_center()
				.px(px(8.))
				.gap(px(6.))
				.h(px(26.))
				.rounded(px(5.))
				.hover(|s| s.bg(|| rgba(accent_fill(0x30))))
				.focus_visible(crate::overlay::focus_choice)
				.child(body(label).flex_1().number_of_lines(1))
				.child(when(move || checked.get(), || crate::icon("confirm", 12., accent)))
		});
		crate::overlay::menu(open)
			.trigger(trigger)
			.child(
				scroll()
					.w(|| px(162. * font_scale().max(1.)))
					.max_h(px(280.))
					.child(view().children(items)),
			)
			.into_element()
	});
	view().border_t(px(0.5)).border_color(|| rgba(tint())).child(row(
		"Reasoning slider",
		"Show selected levels when the model supports them.",
		control,
	))
}

#[cfg(test)]
mod tests {
	use super::{Level::*, Levels};

	#[test]
	fn the_menu_names_a_short_selection_in_catalog_order() {
		let all = [Low, Medium, High, XHigh, Max, Ultra, Persistent];
		let selection = Levels(vec![Persistent, Medium, XHigh]).filtered(all.to_vec());
		assert_eq!(super::summary(&selection, all.len()), "Medium, Extra High, Persistent");
		assert_eq!(super::summary(&all, all.len()), "All levels");
		assert_eq!(super::summary(&all[..4], all.len()), "4 levels");
		assert_eq!(super::summary(&[], all.len()), "Model defaults");
	}

	#[test]
	fn no_filter_tracks_the_current_model_including_future_levels() {
		let advertised = vec![Max, Low, super::Level::new("focused").unwrap(), Persistent];
		assert_eq!(Levels::default().filtered(advertised.clone()), advertised);
		assert!(Levels::default().filtered(vec![]).is_empty());
	}

	#[test]
	fn reselecting_the_last_hidden_level_restores_discovery() {
		let available = [Medium, XHigh, Persistent];
		let prefs = Levels::default().with_level(&Medium, false, &available);
		assert!(!prefs.includes(&High));
		assert!(prefs.with_level(&Medium, true, &available).includes(&High));
	}

	#[test]
	fn selected_stops_never_grant_capabilities_or_reorder_a_model() {
		let prefs = Levels(vec![Persistent, Medium, XHigh]);
		assert_eq!(
			prefs.filtered(vec![Low, Medium, High, XHigh, Max, Ultra, Persistent]),
			vec![Medium, XHigh, Persistent]
		);
		assert_eq!(prefs.filtered(vec![Low, Medium, High, XHigh]), vec![Medium, XHigh]);
		assert!(prefs.filtered(vec![Low, Max]).is_empty());
		assert_eq!(prefs.filtered(vec![Persistent]), vec![Persistent]);
	}

	#[test]
	fn switching_models_only_replaces_an_unavailable_stop() {
		let prefs = Levels(vec![Persistent, XHigh, Medium]);
		let supported = [Low, Medium, High, XHigh];
		let fallback = |old| prefs.on_switch(old, &supported, Some(Low));
		assert_eq!(fallback(Some(Persistent)), Some(Medium));
		assert_eq!(fallback(Some(XHigh)), Some(XHigh));
		assert_eq!(fallback(Some(High)), Some(High));
		assert_eq!(fallback(Option::None), Some(Low));
		assert_eq!(prefs.on_switch(Some(Persistent), &supported, Some(XHigh)), Some(XHigh));
		assert_eq!(prefs.on_switch(Some(Persistent), &[Low], Some(Low)), Some(Low));
		assert_eq!(Levels::default().on_switch(Some(Persistent), &supported, Some(Low)), Some(Low));
	}

	#[test]
	fn editing_one_catalog_preserves_choices_in_another_and_keeps_a_last_stop() {
		let all = [Low, Medium, XHigh, Persistent];
		let subset = [Low, Medium, XHigh];
		let prefs =
			Levels::default().with_level(&Low, false, &all).with_level(&Medium, false, &subset);
		assert_eq!(prefs.filtered(all.to_vec()), vec![XHigh, Persistent]);
		assert_eq!(
			prefs.with_level(&XHigh, false, &subset).filtered(all.to_vec()),
			vec![XHigh, Persistent]
		);
		assert_eq!(
			prefs.with_level(&Medium, true, &subset).filtered(all.to_vec()),
			vec![Medium, XHigh, Persistent]
		);
	}
}
