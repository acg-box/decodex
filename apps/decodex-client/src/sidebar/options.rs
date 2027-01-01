//! Keep the shared navigation preferences, including drafts and unknown fields, intact.
use nsh_core::prelude::{
	self, AccessibilityRole, AccessibilityState, Accessible as _, Cursor, FluentBuilder as _,
	Interactive as _, IntoElement, ParentElement as _, Signal, Styled as _,
};
use serde_json::Value;

use crate::{
	option_keys::OptionKeys,
	overlay::{self, Overlay},
	settings,
	sidebar::{self, Group, Sidebar},
};

const KEY: &str = "DecodexNavigation";

#[derive(Clone, Copy, Eq, PartialEq)]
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

impl Sidebar {
	fn set_preference(self, group: Group, value: Preference) {
		self.preferences.update(|prefs| prefs[group as usize] = value);

		if let Some(mut data) = read()
			&& apply(&mut data, group, value).is_some()
		{
			settings::preference(KEY, Some(&data.to_string()));
		} else {
			self.client.error("The navigation settings could not be saved. This change applies only to this window.".into());
		}
	}

	pub(super) fn options(self, group: Group, open: Signal<bool>) -> impl IntoElement {
		let title = format!("{} options", group.info().0);
		let trigger = prelude::view()
			.test_id(&format!("navigation-options-{}", group.key()))
			.role(AccessibilityRole::Button)
			.label(title.clone())
			.tooltip(overlay::trigger_hint(title, move || open.get()))
			.w(prelude::px(24.))
			.h(prelude::px(24.))
			.rounded(prelude::px(5.))
			.items_center()
			.justify_center()
			.cursor(Cursor::Pointer)
			.hover(|v| v.bg(sidebar::hover()))
			.focus_visible(|v| v.bg(sidebar::hover()))
			.child(crate::icon("navigation-sort", 14., settings::muted));
		let first = prelude::element_ref();

		overlay::popover(open).on_open(move || first.focus()).trigger(trigger).child(
			prelude::dynamic(move || {
				let preference = self.preferences.get()[group as usize];
				let keys = OptionKeys::new(first);
				let mut menu = Overlay::Menu.view().w(prelude::px(176.)).p(prelude::px(4.));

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
						menu = menu.child(
							prelude::view()
								.mx(prelude::px(4.))
								.my(prelude::px(3.))
								.h(prelude::px(1.))
								.bg(sidebar::hover()),
						);
					}

					menu = menu.child(
						keys.attach(
							sidebar::row_body(false, name),
							checked && value.auto_scroll == preference.auto_scroll,
							move || {
								open.set(false);
								self.set_preference(group, value);
							},
						)
						.px(prelude::px(7.))
						.accessibility_state(AccessibilityState {
							selected: checked,
							..Default::default()
						})
						.child(sidebar::label(name, settings::ink()).flex_1())
						.when(checked, |v| v.child(crate::icon("confirm", 12., settings::ink))),
					);
				}

				menu
			}),
		)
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

fn read() -> Option<Value> {
	match settings::preference(KEY, None) {
		Some(text) => serde_json::from_str(&text).ok(),
		None => Some(serde_json::json!({})),
	}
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

#[cfg(test)]
mod tests {
	use crate::sidebar::options::{self, Group, Preference};

	#[test]
	fn changing_sort_keeps_existing_drafts_and_other_preferences() {
		let mut data = serde_json::json!({
			"sections":{"pin":{"sort":"updated","auto_scroll":true},"projects":{"future":3}},
			"project_drafts":{"pending":{"draft":"in progress"}}
		});
		let before = data.clone();

		options::apply(
			&mut data,
			Group::Projects,
			Preference { alphabetical: true, auto_scroll: false },
		)
		.unwrap();

		assert_eq!(data["project_drafts"], before["project_drafts"]);
		assert_eq!(data["sections"]["pin"], before["sections"]["pin"]);
		assert_eq!(data["sections"]["projects"]["future"], 3);
		assert_eq!(data["sections"]["projects"]["sort"], "alphabetical");
		assert_eq!(data["sections"]["projects"]["auto_scroll"], false);
	}
}
