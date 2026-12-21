//! Keep the shared navigation preferences, including drafts and unknown fields, intact.
use nsh_base::{PopoverEvent, popover};
use nsh_core::prelude::{
	AccessibilityRole, AccessibilityState, Accessible, Align, Animation, AnyElement, Bounds,
	Cursor, Easing, Element, FluentBuilder, Interactive, IntoElement, ParentElement, Placement,
	Points, Signal, Styled, Timing, animated_value, cleanup, effect, measure_text, px, rgb, signal,
	view,
};
use serde_json::Value;

use super::{Group, Sidebar, hover, icon, ink, label, muted, row, settings};

const KEY: &str = "DecodexNavigation";

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct Preference {
	pub alphabetical: bool,
	pub auto_scroll: bool,
}

impl Group {
	pub(super) fn key(self) -> &'static str {
		match self {
			Self::Pinned => "pin",
			Self::Projects => "projects",
			Self::Chats => "chats",
		}
	}
}

fn read() -> Option<Value> {
	match crate::settings::preference(KEY, None) {
		Some(text) => serde_json::from_str(&text).ok(),
		None => Some(serde_json::json!({})),
	}
}

pub(super) fn load() -> [Preference; 3] {
	let data = read().unwrap_or_default();
	Group::ALL.map(|group| {
		let values = &data["sections"][group.key()];
		Preference {
			alphabetical: match values["sort"].as_str() {
				Some("alphabetical") => true,
				Some("updated") => false,
				_ => group == Group::Projects,
			},
			auto_scroll: values["auto_scroll"].as_bool().unwrap_or(false),
		}
	})
}

fn apply(data: &mut Value, group: Group, preference: Preference) -> Option<()> {
	let sections = data.as_object_mut()?.entry("sections").or_insert_with(|| serde_json::json!({}));
	let entry =
		sections.as_object_mut()?.entry(group.key()).or_insert_with(|| serde_json::json!({}));
	let fields = entry.as_object_mut()?;
	fields.insert(
		"sort".into(),
		if preference.alphabetical { "alphabetical" } else { "updated" }.into(),
	);
	fields.insert("auto_scroll".into(), preference.auto_scroll.into());
	Some(())
}

impl Sidebar {
	fn set_preference(self, group: Group, value: Preference) {
		self.preferences.update(|prefs| prefs[group as usize] = value);
		if let Some(mut data) = read()
			&& apply(&mut data, group, value).is_some()
		{
			crate::settings::preference(KEY, Some(&data.to_string()));
		} else {
			self.client.error("The navigation settings could not be saved. This change applies only to this window.".into());
		}
	}

	pub(super) fn options(self, group: Group, open: Signal<bool>) -> impl IntoElement {
		let preference = self.preferences.get()[group as usize];
		let trigger = view()
			.test_id(&format!("navigation-options-{}", group.key()))
			.role(AccessibilityRole::Button)
			.label(format!("{} options", group.info().0))
			.w(px(20.))
			.h(px(24.))
			.rounded(px(5.))
			.items_center()
			.justify_center()
			.cursor(Cursor::Pointer)
			.hover(|v| v.bg(hover()))
			.focus_visible(|v| v.bg(hover()))
			.child(icon("navigation-sort", 14., muted()));
		let mut menu = view().w(px(176.)).p(px(4.)).rounded(px(9.)).bg(rgb(settings::canvas()));
		for (name, checked, value) in [
			(
				"Last updated",
				!preference.alphabetical,
				Preference { alphabetical: false, ..preference },
			),
			(
				"Alphabetical",
				preference.alphabetical,
				Preference { alphabetical: true, ..preference },
			),
			(
				"Scroll titles when idle",
				preference.auto_scroll,
				Preference { auto_scroll: !preference.auto_scroll, ..preference },
			),
		] {
			if value.auto_scroll != preference.auto_scroll {
				menu = menu.child(view().mx(px(4.)).my(px(3.)).h(px(1.)).bg(hover()));
			}
			menu = menu.child(
				row(false, name, move || {
					open.set(false);
					self.set_preference(group, value);
				})
				.px(px(7.))
				.accessibility_state(AccessibilityState { selected: checked, ..Default::default() })
				.child(label(name, ink()).flex_1())
				.when(checked, |v| v.child(icon("confirm", 12., ink()))),
			);
		}
		popover()
			.placement(Placement::Bottom)
			.align(Align::End)
			.offset(px(4.))
			.margin(px(8.))
			.open(move || Some(open.get()))
			.on_open_change(move |event: &PopoverEvent| {
				if let PopoverEvent::OpenChange(value, _) = event {
					open.set(*value);
				}
			})
			.trigger(trigger)
			.child(menu)
	}

	pub(super) fn title(self, group: Group, title: &str) -> AnyElement {
		let title = title.replace(['\n', '\r'], " ");
		if !self.preferences.get()[group as usize].auto_scroll || settings::reduced_motion() {
			return label(title, ink()).flex_shrink(1.).into_element();
		}
		// The compositor owns the loop. Short labels need no animation.
		let width = measure_text(&format!("12.5px {}", settings::font_family()), &title).0.ceil();
		let visible = signal(width);
		let offset = animated_value(0.);
		effect(move || {
			let distance = width - visible.get();
			offset.set(0.);
			if distance <= 1. {
				return;
			}
			let travel = Timing::new((distance * 1000. / 28.).max(700.), Easing::EaseInOut);
			let repeat = Animation::sequence([
				Animation::timing(&offset, -distance, travel),
				Animation::delay(1200.),
				Animation::timing(&offset, 0., travel),
				Animation::delay(1200.),
			])
			.looped(None);
			let run = Animation::sequence([Animation::delay(500.), repeat]);
			run.start();
			cleanup(move || run.stop());
		});
		view()
			.w(px(width))
			.min_w_0()
			.flex_shrink(1.)
			.overflow_hidden()
			.on_layout(move |bounds: &Bounds<Points>| visible.set(bounds.size.width.0))
			.child(label(title, ink()).w(px(width)).bind_translate_x(&offset))
			.into_element()
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn changing_sort_keeps_existing_drafts_and_other_preferences() {
		let mut data = serde_json::json!({
			"sections":{"pin":{"sort":"updated","auto_scroll":true},"projects":{"future":3}},
			"project_drafts":{"pending":{"draft":"in progress"}}
		});
		let before = data.clone();
		apply(&mut data, Group::Projects, Preference { alphabetical: true, auto_scroll: false })
			.unwrap();
		assert_eq!(data["project_drafts"], before["project_drafts"]);
		assert_eq!(data["sections"]["pin"], before["sections"]["pin"]);
		assert_eq!(data["sections"]["projects"]["future"], 3);
		assert_eq!(data["sections"]["projects"]["sort"], "alphabetical");
		assert_eq!(data["sections"]["projects"]["auto_scroll"], false);
	}
}
