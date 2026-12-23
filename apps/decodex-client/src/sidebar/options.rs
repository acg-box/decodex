//! Keep the shared navigation preferences, including drafts and unknown fields, intact.
use nsh_base::{PopoverEvent, popover};
use nsh_core::prelude::{
	AccessibilityRole, AccessibilityState, Accessible, Align, Cursor, FluentBuilder, Interactive,
	IntoElement, ParentElement, Placement, Signal, Styled, px, rgb, view,
};
use serde_json::Value;

use super::{Group, Sidebar, hover, icon, ink, label, muted, row_body, settings};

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
		let trigger = view()
			.test_id(&format!("navigation-options-{}", group.key()))
			.role(AccessibilityRole::Button)
			.label(format!("{} options", group.info().0))
			.w(px(24.))
			.h(px(24.))
			.rounded(px(5.))
			.items_center()
			.justify_center()
			.cursor(Cursor::Pointer)
			.hover(|v| v.bg(hover()))
			.focus_visible(|v| v.bg(hover()))
			.child(icon("navigation-sort", 14., muted));
		let first = nsh_core::prelude::element_ref();
		popover()
			.placement(Placement::Bottom)
			.align(Align::End)
			.offset(px(4.))
			.margin(px(8.))
			.open(move || Some(open.get()))
			.on_open(move || first.focus())
			.on_open_change(move |event: &PopoverEvent| {
				if let PopoverEvent::OpenChange(value, _) = event {
					open.set(*value);
				}
			})
			.trigger(trigger)
			.child(nsh_core::prelude::dynamic(move || {
				let preference = self.preferences.get()[group as usize];
				let keys = crate::option_keys::OptionKeys::new(first);
				let mut menu =
					view().w(px(176.)).p(px(4.)).rounded(px(9.)).bg(rgb(settings::canvas()));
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
						keys.attach(
							row_body(false, name),
							checked && value.auto_scroll == preference.auto_scroll,
							move || {
								open.set(false);
								self.set_preference(group, value);
							},
						)
						.px(px(7.))
						.accessibility_state(AccessibilityState {
							selected: checked,
							..Default::default()
						})
						.child(label(name, ink()).flex_1())
						.when(checked, |v| v.child(icon("confirm", 12., ink))),
					);
				}
				menu
			}))
	}
}

#[cfg(test)]
mod tests {
	use super::{Group, Preference, apply};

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
