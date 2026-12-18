//! Host-local fonts for the desktop app.

use std::cell::RefCell;

use gpui::{App, Pixels, SharedString};
use serde::{Deserialize, Serialize};

use crate::{
	ui_preferences,
	ui_theme::{BODY_SIZE, CODE_BLOCK_SIZE, CODE_FONT_FAMILY, FONT_FAMILY},
};

thread_local! {
	static APPEARANCE: RefCell<Appearance> = RefCell::new(
		ui_preferences::string(KEY, None)
			.as_deref()
			.map_or_else(Appearance::default, Appearance::decode),
	);
}

const KEY: &str = "DecodexTypography";

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(usize)]
pub(crate) enum Role {
	Text,
	Code,
}
impl Role {
	pub(crate) const ALL: [Self; 2] = [Self::Text, Self::Code];

	pub(crate) const fn label(self) -> &'static str {
		match self {
			Self::Text => "Text font",
			Self::Code => "Code font",
		}
	}

	pub(crate) const fn default_family(self) -> &'static str {
		match self {
			Self::Text => FONT_FAMILY,
			Self::Code => CODE_FONT_FAMILY,
		}
	}

	pub(crate) const fn default_size(self) -> Option<f32> {
		match self {
			Self::Text => Some(BODY_SIZE),
			Self::Code => Some(CODE_BLOCK_SIZE),
		}
	}

	pub(crate) const fn min_size(self) -> f32 {
		match self {
			Self::Text => 9.,
			Self::Code => 8.,
		}
	}

	pub(crate) const fn max_size(self) -> f32 {
		match self {
			Self::Text => 20.,
			Self::Code => 36.,
		}
	}

	fn accepts_size(self, size: f32) -> bool {
		(self.min_size()..=self.max_size()).contains(&size)
	}
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct FontPreference {
	pub family: SharedString,
	pub size: Option<f32>,
}

#[derive(Default, Deserialize, Serialize)]
#[serde(default)]
struct Appearance {
	text: FontOverride,
	code: FontOverride,
}
impl Appearance {
	fn get(&self, role: Role) -> &FontOverride {
		match role {
			Role::Text => &self.text,
			Role::Code => &self.code,
		}
	}

	fn get_mut(&mut self, role: Role) -> &mut FontOverride {
		match role {
			Role::Text => &mut self.text,
			Role::Code => &mut self.code,
		}
	}

	fn decode(value: &str) -> Self {
		serde_json::from_str(value).unwrap_or_default()
	}
}

#[derive(Default, Deserialize, Serialize)]
#[serde(default)]
struct FontOverride {
	family: Option<SharedString>,
	size: Option<f32>,
}

pub(crate) fn font(role: Role) -> FontPreference {
	APPEARANCE.with_borrow(|appearance| {
		let custom = appearance.get(role);

		FontPreference {
			family: custom
				.family
				.as_ref()
				.filter(|family| !family.is_empty())
				.cloned()
				.unwrap_or_else(|| role.default_family().into()),
			size: custom.size.filter(|size| role.accepts_size(*size)),
		}
	})
}

pub(crate) fn family(role: Role) -> SharedString {
	font(role).family
}

pub(crate) fn text_family() -> SharedString {
	family(Role::Text)
}

pub(crate) fn code_family() -> SharedString {
	family(Role::Code)
}

pub(crate) fn text_scale() -> f32 {
	APPEARANCE.with_borrow(|appearance| {
		appearance.text.size.filter(|size| Role::Text.accepts_size(*size)).unwrap_or(BODY_SIZE)
			/ BODY_SIZE
	})
}

/// Scale the app's existing type hierarchy from the user's normal font size.
pub(crate) fn text_size(base: f32) -> Pixels {
	gpui::px(base * text_scale())
}

pub(crate) fn control_height(base: f32) -> Pixels {
	text_size(base).max(gpui::px(base))
}

pub(crate) fn code_size(base: f32) -> Pixels {
	let size = APPEARANCE.with_borrow(|appearance| {
		appearance
			.code
			.size
			.filter(|size| Role::Code.accepts_size(*size))
			.unwrap_or(CODE_BLOCK_SIZE)
	});

	gpui::px(base * size / CODE_BLOCK_SIZE)
}

pub(crate) fn set_family(role: Role, family: Option<SharedString>, cx: &mut App) {
	update(cx, |appearance| {
		appearance.get_mut(role).family =
			family.filter(|family| !family.is_empty() && family.as_ref() != role.default_family());
	});
}

pub(crate) fn set_size(role: Role, size: Option<f32>, cx: &mut App) {
	update(cx, |appearance| {
		appearance.get_mut(role).size = size.filter(|size| role.accepts_size(*size));
	});
}

pub(crate) fn reset(cx: &mut App) {
	update(cx, |appearance| *appearance = Appearance::default());
}

fn update(cx: &mut App, change: impl FnOnce(&mut Appearance)) {
	APPEARANCE.with_borrow_mut(|appearance| {
		change(appearance);

		let value = serde_json::to_string(appearance).expect("serialize typography preferences");

		ui_preferences::string(KEY, Some(&value));
	});

	cx.refresh_windows();
}

#[cfg(test)]
mod tests {
	use crate::ui_theme::typography::{Appearance, Role};

	#[test]
	fn font_preferences_retain_each_role_and_default_missing_fields() {
		let preferences = Appearance::decode(r#"{"text":{"family":"Georgia","size":18.5}}"#);

		assert_eq!(preferences.get(Role::Text).family.as_deref(), Some("Georgia"));
		assert_eq!(preferences.get(Role::Text).size, Some(18.5));
		assert!(preferences.get(Role::Code).family.is_none());
		assert!(preferences.get(Role::Code).size.is_none());

		let saved = serde_json::to_string(&preferences).unwrap();

		assert_eq!(Appearance::decode(&saved).get(Role::Text).size, Some(18.5));
		assert!(Appearance::decode("invalid").get(Role::Text).size.is_none());
	}
}
