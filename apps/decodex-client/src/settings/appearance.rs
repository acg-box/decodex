//! Display preferences retain their macOS keys and remain independent of service profiles.
use std::{iter, ops::RangeInclusive};

use nsh_base::{SelectElement, SelectEntry, SelectEvent, SelectItem, SelectValue};
use nsh_core::{
	element,
	prelude::{
		self, AccessibilityRole, Accessible as _, AnyElement, Bounds, ComponentBuilder as _,
		FluentBuilder as _, FontWeight, Interactive as _, IntoElement as _, Owner, Painter,
		ParentElement as _, Points, SharedString, Signal, Styled as _, View, size,
	},
};
use objc2::MainThreadMarker;
use objc2_app_kit::NSFontManager;
use serde::{Deserialize, Serialize};

use crate::{
	overlay::{self, Overlay},
	settings::{
		self, Request,
		colors::{PRESETS, Palette},
	},
	workspace,
};

const THEME: &str = "DecodexColorTheme";
const FONTS: &str = "DecodexTypography";
const PANELS: &str = "DecodexPanelDefaults";
const SMOOTH: &str = "DecodexSmoothScrolling";

#[derive(Clone, Copy, Default)]
struct Theme(usize);

#[derive(Clone, Copy)]
struct SmoothWheel(bool);
impl Default for SmoothWheel {
	fn default() -> Self {
		Self(!matches!(settings::preference(SMOOTH, None).as_deref(), Some("false" | "NO" | "0")))
	}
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

		settings::preference(FONTS, Some(&value));
		prelude::set_font_scale(self.scale());
		prelude::global::<Self>().set(self);
	}
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Dimensions {
	sidebar: u16,
	dock: u16,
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

impl Default for Dimensions {
	fn default() -> Self {
		Self { sidebar: 240, dock: 240 }
	}
}

#[derive(Clone, Copy, PartialEq)]
enum FontRole {
	Text,
	Code,
}
impl FontRole {
	fn title(self) -> &'static str {
		match self {
			Self::Text => "Text font",
			Self::Code => "Code font",
		}
	}

	fn label(self, name: &str) -> String {
		match name {
			".SystemUIFont" | "system-ui" => "System font".into(),
			"PT Mono" if self == Self::Code => "PT Mono (Default)".into(),
			_ => name.to_string(),
		}
	}

	fn range(self) -> RangeInclusive<f32> {
		match self {
			Self::Text => 9.0..=20.,
			Self::Code => 8.0..=36.,
		}
	}

	fn size(self) -> f32 {
		match self {
			Self::Text => prelude::global::<Fonts>()
				.with(|fonts| fonts.text.size.filter(|v| self.range().contains(v)).unwrap_or(12.5)),
			Self::Code => code_font_size(),
		}
	}

	fn update(self, change: impl FnOnce(&mut Font)) {
		let mut fonts = prelude::global::<Fonts>().get_untracked();

		change(match self {
			Self::Text => &mut fonts.text,
			Self::Code => &mut fonts.code,
		});

		fonts.save();
	}

	fn parse(self, text: &str) -> Result<Option<f32>, ()> {
		let text = text.trim();

		if text.is_empty() {
			return Ok(None);
		}

		text.parse::<f32>().ok().filter(|v| self.range().contains(v)).map(Some).ok_or(())
	}
}

pub(crate) fn palette() -> &'static Palette {
	let (_, _, dark, light) = PRESETS[prelude::global::<Theme>().get().0];

	if crate::dark() { dark } else { light }
}

pub(crate) fn canvas() -> u32 {
	palette().canvas
}

pub(crate) fn ink() -> u32 {
	palette().text
}

pub(crate) fn muted() -> u32 {
	palette().text_muted
}

pub(crate) fn accent() -> u32 {
	palette().accent
}

pub(crate) fn accent_fill(alpha: u8) -> u32 {
	(accent() << 8) | u32::from(alpha)
}

pub(crate) fn reduced_motion() -> bool {
	prelude::reduce_motion() || prelude::screen_reader()
}

pub(crate) fn smooth_wheel() -> bool {
	prelude::global::<SmoothWheel>().get().0 && !reduced_motion()
}

pub(crate) fn font_family() -> SharedString {
	prelude::global::<Fonts>().with(|v| {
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
	prelude::global::<Fonts>().with(|v| {
		v.code.family.as_deref().filter(|f| !f.is_empty()).unwrap_or("PT Mono").to_owned().into()
	})
}

pub(crate) fn code_font_size() -> f32 {
	prelude::global::<Fonts>()
		.with(|v| v.code.size.filter(|s| (8.0..=36.0).contains(s)).unwrap_or(12.5))
}

/// NSH scales Markdown spans with the paragraph. Code blocks use their own
/// point size, while inline code inherits the size of its surrounding text.
pub(crate) fn code_block_size() -> f32 {
	code_font_size() / prelude::font_scale()
}

// NSH owns pointer and keyboard selection, typeahead, scrolling and focus return.
pub(crate) fn choices(open: Signal<bool>, trigger: View, width: f32) -> SelectElement {
	overlay::dismiss_on_dialog(open);

	overlay::select(width)
		.open(move || Some(open.get()))
		.on_open_change(move |event: &SelectEvent| {
			if let SelectEvent::OpenChange(value, _) = event {
				open.set(*value)
			}
		})
		.item_class(format!(
			"cursor-pointer justify-center rounded-[5px] selected:bg-[#{:08x}] hover:bg-[#{:08x}] {}",
			accent_fill(0x21),
			accent_fill(0x30),
			overlay::choice_class(),
		))
		.trigger(trigger)
}

pub(crate) fn choice_label(name: impl Into<String>, checked: bool) -> View {
	prelude::view()
		.min_w_0()
		.flex_row()
		.items_center()
		.px(prelude::px(8.))
		.min_h(prelude::px(26.))
		.gap(prelude::px(6.))
		.child(settings::body(name.into()).flex_1().truncate())
		.when(checked, |v| v.child(crate::icon("confirm", 12., ink)))
}

pub(super) fn motion() -> View {
	settings::toggle(
		"Smooth scrolling",
		"Animate mouse-wheel scrolling. Trackpad gestures stay direct.",
		prelude::global::<SmoothWheel>().get().0,
		true,
		|on| {
			settings::preference(SMOOTH, Some(if on { "true" } else { "false" }));
			prelude::global::<SmoothWheel>().set(SmoothWheel(on));
		},
	)
}

pub(super) fn themes() -> View {
	let selected = prelude::global::<Theme>();

	settings::group(
		"Color theme",
		prelude::dynamic(move || {
			let active = selected.get().0;

			prelude::view()
				.w_full()
				.flex_row()
				.flex_wrap()
				.gap_y(prelude::px(8.))
				.py(prelude::px(8.))
				.children(PRESETS.iter().enumerate().map(|(index, &(id, name, dark, light))| {
					let checked = active == index;
					let colors = if crate::dark() { dark } else { light };

					nsh_base::button()
						.accessibility_label(format!("Color theme ({name})"))
						.selected(checked)
						.cursor_pointer()
						.rounded(prelude::px(8.))
						.flex_col()
						.flex_none()
						.gap(prelude::px(4.))
						.px(prelude::px(4.))
						.py(prelude::px(2.))
						.w(prelude::relative(0.2))
						.min_w(prelude::px(96.))
						.border(prelude::px(1.))
						.border_color(prelude::rgba(0))
						.transition_colors()
						.duration(super::hover_duration)
						.ease_out()
						.hover(|s| s.bg(prelude::rgba(super::tint())))
						.active(|s| s.bg(prelude::rgba(accent_fill(0x30))))
						.focus_visible(|s| s.border_color(prelude::rgb(accent())))
						.child(preview(colors, checked))
						.child(
							prelude::view()
								.flex_row()
								.items_center()
								.gap(prelude::px(4.))
								.min_w(prelude::px(0.))
								.px(prelude::px(3.))
								.child(
									settings::body(name)
										.number_of_lines(1)
										.line_height(prelude::px(15.))
										.font_weight(FontWeight::MEDIUM),
								)
								.when(checked, |v| {
									v.child(
										settings::body("✓")
											.line_height(prelude::px(15.))
											.text_color(|| prelude::rgb(accent())),
									)
								}),
						)
						.on_press(move || {
							settings::preference(THEME, Some(id));

							selected.set(Theme(index));
						})
				}))
		}),
	)
}

pub(super) fn restore() {
	let id = settings::preference(THEME, None);
	let index = PRESETS.iter().position(|p| Some(p.0) == id.as_deref()).unwrap_or(0);

	prelude::global::<Theme>().set(Theme(index));

	let mut fonts = settings::preference(FONTS, None)
		.and_then(|s| serde_json::from_str::<Fonts>(&s).ok())
		.unwrap_or_default();

	fonts.text.size = fonts.text.size.filter(|s| (9.0..=20.0).contains(s));
	fonts.code.size = fonts.code.size.filter(|s| (8.0..=36.0).contains(s));

	prelude::set_font_scale(fonts.scale());
	prelude::global::<Fonts>().set(fonts);
}

pub(super) fn trigger(label: impl Fn() -> String + 'static, open: Signal<bool>) -> View {
	prelude::view()
		.role(AccessibilityRole::Button)
		.focusable(true)
		.label(label)
		.rounded(prelude::px(5.))
		.min_h(prelude::px(26.))
		.border(prelude::px(0.5))
		.border_color(|| prelude::rgba(super::tint()))
		.px(prelude::px(6.))
		.cursor_pointer()
		.items_center()
		.justify_center()
		.flex_row()
		.gap(prelude::px(4.))
		.transition_colors()
		.duration(super::hover_duration)
		.ease_out()
		.bg(move || prelude::rgba(if open.get() { accent_fill(0x32) } else { super::tint() }))
		.hover(|s| s.bg(prelude::rgba(accent_fill(0x30))))
		.focus_visible(|s| s.border_color(prelude::rgb(accent())))
}

pub(super) fn fonts() -> View {
	settings::group(
		"Fonts",
		// Keep controls mounted so the native picker can restore keyboard focus.
		settings::divided(vec![
			font_options(FontRole::Text).into_element(),
			font_options(FontRole::Code).into_element(),
			settings::actions()
				.py(prelude::px(8.))
				.justify_end()
				.child(settings::action("Reset fonts", || Fonts::default().save()))
				.into_element(),
		]),
	)
}

pub(super) fn panels() -> View {
	let current = prelude::signal(
		settings::preference(PANELS, None)
			.and_then(|s| s.parse().ok())
			.map(Dimensions::decode)
			.unwrap_or_default(),
	);
	let save = move |next: Dimensions| {
		settings::preference(PANELS, Some(&next.encode().to_string()));

		current.set(next);

		workspace::apply_panel_defaults(next.sidebar, next.dock);
	};

	settings::group(
		"Panel layout",
		prelude::dynamic(move || {
			let sizes = current.get();
			let mut rows = Vec::new();

			for (sidebar, title, size, min) in [
				(true, "Default sidebar width", sizes.sidebar, 160),
				(false, "Default Dock height", sizes.dock, 120),
			] {
				let control = |step: i32, label: &'static str, verb: &'static str| {
					let value = (i32::from(size) + step).clamp(min, 480) as u16;

					settings::choice_button(label, format!("{verb} {title}"), false, move || {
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
					settings::row(
						title,
						format!("{size} px"),
						settings::actions()
							.child(control(-24, "−", "Decrease"))
							.child(control(24, "+", "Increase")),
					)
					.into_element(),
				);
			}

			rows.push(
				settings::row(
					"Reset sizes",
					"Double-click a panel divider to restore its default size.",
					settings::action("Reset sizes", move || save(Dimensions::default())),
				)
				.into_element(),
			);

			settings::divided(rows)
		}),
	)
}

// Use the same miniature workspace proportions for all palettes, including at narrow widths.
fn preview(palette: &Palette, checked: bool) -> View {
	let (background, foreground, muted, accent) =
		(palette.canvas, palette.text, palette.text_muted, palette.accent);
	let width = prelude::signal(108.);
	let foreground = foreground << 8;
	let muted = muted << 8;
	let accent = accent << 8;

	prelude::view()
		.w_full()
		.h(prelude::px(36.))
		.flex_none()
		.rounded(prelude::px(6.))
		.overflow_hidden()
		.border(prelude::px(1.))
		.border_color(prelude::rgba(if checked { accent | 0xff } else { super::tint() }))
		.bg(prelude::rgb(background))
		.child(
			element::canvas(move || {
				let mut painter = Painter::new();
				let unit = width.get() / 160.;

				for (x, y, w, h, radius, color) in [
					(0., 0., 34., 80., 0., muted | 0x1c),
					(34., 0., 126., 80., 0., foreground | 0x05),
					(5., 23., 24., 10., 2., accent | 0x48),
					(98., 20., 51., 13., 3., muted | 0x36),
					(43., 60., 107., 15., 4., foreground | 0x18),
					(135., 64., 8., 8., 3., accent | 0xff),
					(9., 10., 18., 2., 1., muted | 0xff),
					(9., 27., 16., 2., 1., foreground | 0xff),
					(9., 40., 14., 2., 1., muted | 0xff),
					(44., 9., 43., 2., 1., foreground | 0xff),
					(104., 26., 34., 2., 1., foreground | 0xff),
					(44., 40., 92., 2., 1., foreground | 0xff),
					(44., 47., 66., 2., 1., muted | 0xff),
					(48., 66., 47., 2., 1., muted | 0xff),
				] {
					let rect = Bounds::new(
						prelude::point(prelude::px(x * unit), prelude::px(y * 34. / 80.)),
						size(prelude::px(w * unit), prelude::px(h * 34. / 80.)),
					);

					painter = painter
						.begin_path()
						.fill_color(prelude::rgba(color))
						.round_rect(rect, prelude::px(radius))
						.fill();
				}

				painter
			})
			.w_full()
			.h_full()
			.on_layout(move |bounds: &Bounds<Points>| width.set(bounds.size.width.0)),
		)
}

fn popup(open: Signal<bool>, trigger: View, show: impl Fn() -> View + 'static) -> AnyElement {
	let width = 260.;

	overlay::popover(open)
		.trigger(trigger)
		.child(prelude::when(
			move || open.get(),
			move || {
				Overlay::Menu
					.view()
					.w(prelude::px(width))
					.max_w(|| prelude::px((element::window().width.0 - 16.).max(100.)))
					.p(prelude::px(8.))
					.gap(prelude::px(6.))
					.child(show())
			},
		))
		.into_element()
}

fn size_field(role: FontRole) -> AnyElement {
	let open = prelude::signal(false);
	let label = move || format!("{} pt", role.size());
	let button = trigger(move || format!("{} size: {}", role.title(), label()), open)
		.w(|| prelude::px(52. * prelude::font_scale().max(1.)))
		.child(prelude::dynamic(move || settings::body(label())));

	popup(open, button, move || {
		let value = prelude::signal(role.size().to_string());
		let invalid = prelude::signal(false);
		let apply = move |raw: &str| match role.parse(raw) {
			Ok(size) => {
				open.set(false);

				role.update(|font| font.size = size);
			},
			Err(()) => invalid.set(true),
		};
		let range = role.range();
		let field = element::input()
			.label(format!("{} size in points", role.title()))
			.auto_focus(true)
			.auto_correct(false)
			.value(value)
			.on_change(move |s: &str| {
				value.set(s.into());
				invalid.set(false);
			})
			.on_submit(apply)
			.rounded(prelude::px(5.))
			.bg(prelude::rgba(super::tint()))
			.text_size(prelude::px(11.5))
			.text_color(|| prelude::rgb(ink()))
			.px(prelude::px(8.))
			.h(prelude::px(28.));

		prelude::view()
			.gap(prelude::px(6.))
			.child(settings::body(format!("{} size", role.title())))
			.child(field)
			.child(prelude::dynamic(move || {
				if invalid.get() {
					settings::note(format!("Enter {}–{} points.", range.start(), range.end()))
						.text_color(prelude::rgb(palette().status_warning))
				} else {
					settings::note(format!("{}–{} points", range.start(), range.end()))
				}
			}))
			.child(
				settings::actions()
					.child(settings::action("Use default", move || apply("")))
					.child(prelude::view().flex_1())
					.child(settings::action("Apply", move || apply(&value.get_untracked()))),
			)
	})
}

fn font_options(role: FontRole) -> View {
	let title = role.title();
	let description = match role {
		FontRole::Text => "Used for regular text throughout the app.",
		FontRole::Code => "Inline code uses this font at the surrounding text size.",
	};
	let step = move |label: &'static str, name: &'static str, delta: f32| {
		let next = move || {
			let range = role.range();

			(role.size() + delta).clamp(*range.start(), *range.end())
		};

		settings::choice_button(label, format!("{name} {title} size"), false, move || {
			role.update(|font| font.size = Some(next()))
		})
		.w(prelude::px(26.))
		.px(prelude::px(0.))
		.items_center()
		.disabled(move || role.size() == next())
	};

	settings::row(
		title,
		description,
		settings::actions()
			.w(|| prelude::px(250. * prelude::font_scale().max(1.)))
			.max_w(prelude::relative(1.))
			.gap(prelude::px(8.))
			.child(family_search(role))
			.child(
				settings::actions()
					.gap(prelude::px(4.))
					.child(step("−", "Decrease", -0.5))
					.child(size_field(role))
					.child(step("+", "Increase", 0.5)),
			),
	)
}

fn family_search(role: FontRole) -> AnyElement {
	let is_code = role == FontRole::Code;
	let current = move || if is_code { code_font_family() } else { font_family() };
	let label = move || format!("{}: {}", role.title(), role.label(&current()));
	let open = prelude::signal(false);
	let trigger = trigger(label, open)
		.min_w(prelude::px(108.))
		.flex_1()
		.child(prelude::view().min_w_0().flex_1().items_center().child(prelude::dynamic(
			move || {
				let name = current();
				// Keep the default marker in the menu and accessible label.
				let displayed = if is_code { name.to_string() } else { role.label(&name) };

				settings::body(displayed).truncate()
			},
		)))
		.child(crate::icon("chevron-down", 11., muted));
	let request = Request::<Vec<String>>::new();
	let title = if is_code { "Search code fonts" } else { "Search text fonts" };
	let default = if is_code { "PT Mono" } else { "system-ui" };
	// A letter can follow Down before the popup's editor has keyboard focus.
	// NSH delivers these characters only while no text editor or IME is active.
	let query = prelude::signal(String::new());
	let focused = prelude::signal(false);
	let trigger = trigger.on_focus(move || focused.set(true)).on_blur(move || focused.set(false));
	let visible = prelude::signal(false);

	prelude::effect(move || {
		if open.get() {
			// Mount with the query from the opening event batch. Once the
			// field has focus, all edits and selection belong to NSH.
			prelude::request_animation_frame(move |_| visible.set(true));
		} else {
			visible.set(false);
			query.set(String::new());
		}
	});

	prelude::effect(move || {
		if !focused.get() {
			return;
		}

		let owner = Owner::current();

		element::after_render(move || {
			owner.run(move || {
				prelude::on_key_char(Default::default(), move |text| {
					open.set(true);
					query.update(|value| value.push_str(text));
				});
			})
		});
	});

	choices(open, trigger, 260.)
		.open(move || Some(visible.get()))
		.query(move || Some(SharedString::from(query.get())))
		.on_query_change(move |value: &SharedString| query.set(value.to_string()))
		.accessibility_label(move || Some(SharedString::from(label())))
		.searchable(true)
		.search_placeholder("Search installed fonts")
		.search_accessibility_label(title)
		.search_class(format!("h-[28px] px-[8px] rounded-[5px] bg-[#{:08x}] text-[#{:06x}] placeholder:text-[#{:06x}] text-[11.5px]",super::tint(),ink(),muted()))
		.list_class("max-h-[270px]")
		.on_open(move || {
			if request.data.get_untracked().is_none() && request.busy.get_untracked().is_none() {
				request.run("Reading installed fonts…", installed_families());
			}
		})
		.value(move || SelectValue::from(current()))
		.items(move || {
			let Some(families) = request.data.get() else { return Vec::new() };

			iter::once(default.to_owned()).chain(families.into_iter().filter(|name|name != default))
				.map(|name| SelectItem::new(name.clone(),role.label(&name))).collect::<Vec<_>>()
		})
		.render_item(move |e:&SelectEntry| choice_label(e.title.to_string(),e.value == current()))
		.empty(prelude::dynamic(move || {
			if request.data.with(|d| d.is_some()) { prelude::view().p(prelude::px(8.)).child(settings::note("No matching fonts.")) }

			else { request.feedback() }
		}))
		.on_change(move |value:&Option<SharedString>| {
			let Some(name) = value.as_ref() else { return };

			role.update(|font| font.family = (name.as_ref() != default).then(|| name.to_string()));
		})
		.into_element()
}

async fn installed_families() -> Result<Vec<String>, String> {
	prelude::run_on_main_thread(|| {
		let main = MainThreadMarker::new().ok_or("The macOS font catalog is unavailable.")?;
		let manager = NSFontManager::sharedFontManager(main);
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

#[cfg(test)]
mod tests {
	use nsh_core::prelude;

	use crate::settings::appearance::{Dimensions, Fonts, PRESETS};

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
	fn user_messages_keep_readable_ink_in_every_theme() {
		for &(id, _, dark, light) in &PRESETS {
			for p in [dark, light] {
				let fill = prelude::rgba(p.message_material);

				assert!((1..255).contains(&(p.message_material & 0xff)));

				let canvas = prelude::rgb(p.canvas);

				for desktop in [prelude::rgb(0), prelude::rgb(0xffffff), canvas] {
					let tint = f32::from(crate::settings::WindowTint::default().0) / 100.;
					let window = desktop.blend(canvas.alpha(tint));
					let background = window.blend(fill);
					let contrast =
						prelude::rgb(p.text).to_hsla().contrast_ratio(background.to_hsla());

					assert!(contrast >= 4.5, "{id} message contrast was {contrast}");
				}
			}
		}
	}
	#[test]
	fn legacy_text_size_is_independent_of_code_font() {
		let fonts = serde_json::from_str::<Fonts>(r#"{"text":{"family":"Georgia","size":18.5}}"#)
			.expect("legacy setting");

		assert_eq!(fonts.scale(), Some(18.5 / 12.5));
		assert!(fonts.code.size.is_none());
	}
}
