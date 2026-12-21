//! Display preferences retain their macOS keys and remain independent of service profiles.
use super::{
	Request, action, actions, body, choice_button, divided, group, note, preference, row, toggle,
};
use nsh_core::prelude::{
	Accessible, AnyElement, ComponentBuilder, IntoElement, ParentElement, SharedString, Styled,
	View, dynamic, global, px, reduce_motion, rgb, rgba, run_on_main_thread, screen_reader,
	set_font_scale, signal, text, view,
};
use serde::{Deserialize, Serialize};

const THEME: &str = "DecodexColorTheme";
const FONTS: &str = "DecodexTypography";
const PANELS: &str = "DecodexPanelDefaults";
const REDUCE: &str = "DecodexReduceMotion";

#[derive(Clone, Copy, Default)]
struct Theme(usize);

// Each preset keeps its original dark and light canvas, text, secondary text and accent.
type Palette = [u32; 4];
const PRESETS: [(&str, &str, Palette, Palette); 14] = [
	(
		"decodex",
		"Decodex",
		[0x141a24, 0xdee2ea, 0xa7b1c0, 0x89b2f7],
		[0xf6f7f9, 0x252c39, 0x556378, 0x2b5eb8],
	),
	(
		"tokyo-night",
		"Tokyo Night",
		[0x1a1b26, 0xc0caf5, 0xa9b1d6, 0xbb9af7],
		[0xe1e2e7, 0x274386, 0x495684, 0x6c40aa],
	),
	(
		"nightfox",
		"Nightfox",
		[0x192330, 0xcdcecf, 0xaeafb0, 0x719cd6],
		[0xf6f2ee, 0x3d2b5a, 0x643f61, 0x2848a9],
	),
	(
		"catppuccin-mocha",
		"Catppuccin",
		[0x1e1e2e, 0xcdd6f4, 0xa6adc8, 0xcba6f7],
		[0xeff1f5, 0x4c4f69, 0x5c5f77, 0x7a33d7],
	),
	(
		"dracula",
		"Dracula",
		[0x282a36, 0xf8f8f2, 0xbfc1d6, 0xbd93f9],
		[0xfffbeb, 0x1f1f1f, 0x6c664b, 0x644ac9],
	),
	(
		"nord",
		"Nord",
		[0x2e3440, 0xeceff4, 0xd8dee9, 0x88c0d0],
		[0xeceff4, 0x2e3440, 0x4c566a, 0x0b6875],
	),
	(
		"gruvbox-dark",
		"Gruvbox",
		[0x282828, 0xebdbb2, 0xbdae93, 0xfe8019],
		[0xfbf1c7, 0x3c3836, 0x665c54, 0xa63703],
	),
	(
		"one-dark",
		"Atom One",
		[0x282c34, 0xabb2bf, 0x9da5b4, 0xc678dd],
		[0xfafafa, 0x383a42, 0x5f616b, 0xa626a4],
	),
	(
		"ayu-dark",
		"Ayu",
		[0x10141c, 0xbfbdb6, 0x8a9199, 0xe6b450],
		[0xfcfcfc, 0x575f65, 0x626a73, 0x915b0e],
	),
	(
		"rose-pine",
		"Rosé Pine",
		[0x191724, 0xe0def4, 0x9996b1, 0xc4a7e7],
		[0xfaf4ed, 0x464261, 0x67637d, 0x6c5c7f],
	),
	(
		"kanagawa",
		"Kanagawa",
		[0x1f1f28, 0xdcd7ba, 0xc8c093, 0x957fb8],
		[0xf2ecbc, 0x4c4c4c, 0x605e52, 0x624c83],
	),
	(
		"everforest",
		"Everforest",
		[0x272e33, 0xd3c6aa, 0x9da9a0, 0xa7c080],
		[0xfffbef, 0x4e5a61, 0x626d61, 0x637101],
	),
	(
		"solarized-dark",
		"Solarized",
		[0x002b36, 0xeee8d5, 0x98a5a5, 0x2aa198],
		[0xfdf6e3, 0x46585e, 0x56696f, 0x1d716a],
	),
	(
		"github-dark",
		"GitHub",
		[0x0d1117, 0xe6edf3, 0x8b949e, 0xa371f7],
		[0xffffff, 0x24292f, 0x57606a, 0x8250df],
	),
];

fn palette() -> Palette {
	let (_, _, dark, light) = PRESETS[global::<Theme>().get().0];
	if crate::dark() { dark } else { light }
}
pub(crate) fn canvas() -> u32 {
	palette()[0]
}
pub(crate) fn ink() -> u32 {
	palette()[1]
}
pub(crate) fn muted() -> u32 {
	palette()[2]
}
pub(crate) fn accent() -> u32 {
	palette()[3]
}
pub(crate) fn accent_fill(alpha: u8) -> u32 {
	(accent() << 8) | u32::from(alpha)
}

#[derive(Clone, Copy, Default)]
struct Reduced(bool);
pub(crate) fn reduced_motion() -> bool {
	reduce_motion() || screen_reader() || global::<Reduced>().get().0
}

pub(super) fn motion() -> View {
	toggle(
		"Reduce motion",
		"Limit animations in Decodex. macOS accessibility preferences still apply.",
		global::<Reduced>().get().0,
		true,
		|on| {
			preference(REDUCE, Some(if on { "true" } else { "false" }));
			global::<Reduced>().set(Reduced(on));
		},
	)
}

pub(super) fn themes() -> View {
	let selected = global::<Theme>();
	group(
		"Color theme",
		dynamic(move || {
			let active = selected.get().0;
			actions().py(px(10.)).children(PRESETS.iter().enumerate().map(
				|(index, &(id, name, dark, light))| {
					let [background, foreground, _, mark] =
						if crate::dark() { dark } else { light };
					nsh_base::button()
						.accessibility_label(format!("Color theme ({name})"))
						.selected(active == index)
						.cursor_pointer()
						.rounded(px(7.))
						.flex_row()
						.items_center()
						.gap(px(7.))
						.px(px(8.))
						.py(px(6.))
						.w(px(140.))
						.bg(rgb(background))
						.border(px(1.5))
						.border_color(rgba(if active == index {
							accent_fill(255)
						} else {
							super::tint()
						}))
						.hover(|s| s.border_color(rgb(mark)))
						.focus_visible(|s| s.border_color(rgb(mark)))
						.child(view().size(px(10.)).rounded(px(5.)).bg(rgb(mark)))
						.child(body(name).text_color(rgb(foreground)))
						.on_press(move || {
							preference(THEME, Some(id));
							selected.set(Theme(index));
						})
				},
			))
		}),
	)
}

#[derive(Clone, Default, Deserialize, Serialize)]
#[serde(default)]
struct Font {
	family: Option<String>,
	size: Option<f32>,
}
#[derive(Clone, Default, Deserialize, Serialize)]
#[serde(default)]
struct Fonts {
	text: Font,
	code: Font,
}
impl Fonts {
	fn scale(&self) -> Option<f32> {
		self.text.size.filter(|v| (9.0..=20.0).contains(v)).map(|v| v / 12.5)
	}

	fn save(self) {
		let value = serde_json::to_string(&self).expect("finite font sizes");
		preference(FONTS, Some(&value));
		set_font_scale(self.scale());
		global::<Self>().set(self);
	}
}

pub(crate) fn font_family() -> SharedString {
	global::<Fonts>().with(|v| {
		v.text
			.family
			.as_deref()
			.filter(|f| !f.is_empty() && *f != ".SystemUIFont")
			.unwrap_or("system-ui")
			.to_owned()
			.into()
	})
}
pub(crate) fn code_font_family() -> SharedString {
	global::<Fonts>().with(|v| {
		v.code.family.as_deref().filter(|f| !f.is_empty()).unwrap_or("PT Mono").to_owned().into()
	})
}
pub(crate) fn code_font_size() -> f32 {
	global::<Fonts>().with(|v| v.code.size.filter(|s| (8.0..=36.0).contains(s)).unwrap_or(12.5))
}

pub(super) fn restore() {
	let id = preference(THEME, None);
	let index = PRESETS.iter().position(|p| Some(p.0) == id.as_deref()).unwrap_or(0);
	global::<Theme>().set(Theme(index));
	global::<Reduced>()
		.set(Reduced(matches!(preference(REDUCE, None).as_deref(), Some("true" | "YES" | "1"))));
	let mut fonts = preference(FONTS, None)
		.and_then(|s| serde_json::from_str::<Fonts>(&s).ok())
		.unwrap_or_default();
	fonts.text.size = fonts.text.size.filter(|s| (9.0..=20.0).contains(s));
	fonts.code.size = fonts.code.size.filter(|s| (8.0..=36.0).contains(s));
	set_font_scale(fonts.scale());
	global::<Fonts>().set(fonts);
}

fn font_options(code: bool) -> View {
	let title = if code { "Code font" } else { "Text font" };
	let choices = if code {
		["PT Mono", "Menlo", "Monaco", "Courier New"]
	} else {
		["System", "Avenir Next", "Helvetica Neue", "Georgia"]
	};
	let current = global::<Fonts>().get();
	let family = if code { code_font_family() } else { font_family() };
	let size = if code { code_font_size() } else { current.text.size.unwrap_or(12.5) };
	let (min, max) = if code { (8., 36.) } else { (9., 20.) };
	let adjust = move |delta: f32| {
		let mut value = global::<Fonts>().get_untracked();
		let font = if code { &mut value.code } else { &mut value.text };
		font.size = Some((size + delta).clamp(min, max));
		value.save();
	};
	let sample = if code { "fn main() {}" } else { "The quick brown fox" };
	let selected = if family.as_ref() == "system-ui" { "System" } else { family.as_ref() };
	view()
		.py(px(9.))
		.gap(px(6.))
		.child(row(
			title,
			format!("{selected} ({size} pt)"),
			actions()
				.child(
					choice_button("−", format!("Decrease {title} size"), false, move || {
						adjust(-0.5)
					})
					.disabled(size <= min),
				)
				.child(
					choice_button("+", format!("Increase {title} size"), false, move || {
						adjust(0.5)
					})
					.disabled(size >= max),
				),
		))
		.child(actions().children(choices.into_iter().enumerate().map(|(index, name)| {
			choice_button(name, format!("{title} ({name})"), name == selected, move || {
				let mut value = global::<Fonts>().get_untracked();
				let font = if code { &mut value.code } else { &mut value.text };
				font.family = (index != 0).then(|| name.to_owned());
				value.save();
			})
		})))
		.child(family_search(code))
		.child(
			text(sample)
				.allow_font_scaling(false)
				.font_family(family)
				.text_size(px(size))
				.text_color(rgb(ink())),
		)
}

async fn installed_families() -> Result<Vec<String>, String> {
	run_on_main_thread(|| {
		let main =
			objc2::MainThreadMarker::new().ok_or("The macOS font catalog is unavailable.")?;
		let manager = objc2_app_kit::NSFontManager::sharedFontManager(main);
		let families = manager.availableFontFamilies();
		let mut names = (0..families.count())
			.map(|index| families.objectAtIndex(index).to_string())
			.filter(|name| !name.is_empty() && !name.starts_with('.'))
			.collect::<Vec<_>>();
		names.sort_by_key(|name| name.to_lowercase());
		names.dedup();
		Ok(names)
	})
	.await
	.map_err(|e| e.to_string())?
}

fn family_search(code: bool) -> AnyElement {
	let request = Request::<Vec<String>>::new();
	let query = signal(String::new());
	let open = signal(false);
	let title = if code { "Search code fonts" } else { "Search text fonts" };
	dynamic(move || {
		if !open.get() {
			return actions().child(choice_button("More fonts…", title, false, move || {
				open.set(true);
				request.run("Reading installed fonts…", installed_families());
			}));
		}
		let field = nsh_core::element::input()
			.label(title)
			.placeholder("Search installed fonts")
			.auto_focus(true)
			.auto_correct(false)
			.value(query)
			.on_change(move |s: &str| query.set(s.to_owned()))
			.flex_1()
			.px(px(8.))
			.h(px(28.))
			.rounded(px(6.))
			.bg(rgba(super::tint()))
			.text_color(rgb(ink()))
			.text_size(px(12.5));
		view()
			.gap(px(6.))
			.child(actions().child(field).child(action("Close", move || open.set(false))))
			.child(dynamic(move || {
				let filter = query.get().to_lowercase();
				let Some(families) = request.data.get() else {
					return request.feedback();
				};
				let mut filtered = families
					.into_iter()
					.filter(|name| name.to_lowercase().contains(&filter))
					.peekable();
				if filtered.peek().is_none() {
					return view().child(note("No matching fonts."));
				}
				let mut results = actions().children(filtered.by_ref().take(12).map(|name| {
					choice_button(name.clone(), format!("Select {name}"), false, move || {
						let mut fonts = global::<Fonts>().get_untracked();
						let role = if code { &mut fonts.code } else { &mut fonts.text };
						role.family = Some(name.clone());
						fonts.save();
					})
				}));
				if filtered.next().is_some() {
					results =
						results.child(note("Showing 12 matches. Type more to narrow the list."));
				}
				results
			}))
	})
}

pub(super) fn fonts() -> View {
	group(
		"Fonts",
		dynamic(|| {
			divided(vec![
				font_options(false).into_element(),
				font_options(true).into_element(),
				actions()
					.py(px(8.))
					.justify_end()
					.child(action("Reset fonts", || Fonts::default().save()))
					.into_element(),
			])
		}),
	)
}

#[derive(Clone, Copy, PartialEq, Debug)]
struct Dimensions {
	sidebar: u16,
	dock: u16,
}
impl Default for Dimensions {
	fn default() -> Self {
		Self { sidebar: 240, dock: 240 }
	}
}
impl Dimensions {
	fn decode(value: u32) -> Self {
		Self {
			sidebar: (value as u16).clamp(160, 480),
			dock: ((value >> 16) as u16).clamp(120, 480),
		}
	}

	fn encode(self) -> u32 {
		u32::from(self.sidebar) | (u32::from(self.dock) << 16)
	}
}
pub(super) fn panels() -> View {
	let current = signal(
		preference(PANELS, None)
			.and_then(|s| s.parse().ok())
			.map(Dimensions::decode)
			.unwrap_or_default(),
	);
	let save = move |next: Dimensions| {
		preference(PANELS, Some(&next.encode().to_string()));
		current.set(next);
		crate::workspace::apply_panel_defaults(next.sidebar, next.dock);
	};
	group(
		"Panel sizes",
		dynamic(move || {
			let sizes = current.get();
			let mut rows = Vec::new();
			for (sidebar, title, size, min) in [
				(true, "Default sidebar width", sizes.sidebar, 160),
				(false, "Default Dock height", sizes.dock, 120),
			] {
				let control = |step: i32, label: &'static str, verb: &'static str| {
					let value = (i32::from(size) + step).clamp(min, 480) as u16;
					choice_button(label, format!("{verb} {title}"), false, move || {
						let mut next = sizes;
						if sidebar {
							next.sidebar = value;
						} else {
							next.dock = value;
						}
						save(next);
					})
					.disabled(value == size)
				};
				rows.push(
					row(
						title,
						format!("{size} px"),
						actions()
							.child(control(-24, "−", "Decrease"))
							.child(control(24, "+", "Increase")),
					)
					.into_element(),
				);
			}
			rows.push(
				row(
					"Reset sizes",
					"Double-click a panel divider to restore its default size.",
					action("Reset sizes", move || save(Dimensions::default())),
				)
				.into_element(),
			);
			divided(rows)
		}),
	)
}

#[cfg(test)]
mod tests {
	use super::{Dimensions, Fonts, PRESETS};
	#[test]
	fn saved_panel_dimensions_preserve_the_original_packed_format() {
		let sizes = Dimensions { sidebar: 180, dock: 408 };
		assert_eq!(Dimensions::decode(sizes.encode()), sizes);
		assert_eq!(Dimensions::decode(0), Dimensions { sidebar: 160, dock: 120 });
		assert_eq!(Dimensions::decode(u32::MAX), Dimensions { sidebar: 480, dock: 480 });
	}
	#[test]
	fn themes_retain_distinct_saved_names() {
		let ids = PRESETS.iter().map(|entry| entry.0).collect::<std::collections::BTreeSet<_>>();
		assert_eq!(ids.len(), 14);
	}
	#[test]
	fn legacy_text_size_is_independent_of_code_font() {
		let fonts = serde_json::from_str::<Fonts>(r#"{"text":{"family":"Georgia","size":18.5}}"#)
			.expect("legacy setting");
		assert_eq!(fonts.scale(), Some(18.5 / 12.5));
		assert!(fonts.code.size.is_none());
	}
}
