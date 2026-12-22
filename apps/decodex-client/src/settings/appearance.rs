//! Display preferences retain their macOS keys and remain independent of service profiles.
use super::{
	Request, action, actions, body, choice_button, divided, group, note, preference, row, toggle,
};
use nsh_base::{
	PopoverEvent, SelectElement, SelectEntry, SelectEvent, SelectItem, SelectValue, popover, select,
};
use nsh_core::prelude::{
	AccessibilityRole, Accessible, Align, AnyElement, Bounds, ComponentBuilder, FluentBuilder,
	FontWeight, Interactive, IntoElement, Painter, ParentElement, Placement, Points, SharedString,
	Signal, Styled, View, dynamic, font_scale, global, point, px, reduce_motion, relative, rgb,
	rgba, run_on_main_thread, screen_reader, set_font_scale, signal, size, view, when,
};
use serde::{Deserialize, Serialize};

const THEME: &str = "DecodexColorTheme";
const FONTS: &str = "DecodexTypography";
const PANELS: &str = "DecodexPanelDefaults";
const SMOOTH: &str = "DecodexSmoothScrolling";

#[derive(Clone, Copy, Default)]
struct Theme(usize);

use super::colors::{PRESETS, Palette};

pub(crate) fn palette() -> &'static Palette {
	let (_, _, dark, light) = PRESETS[global::<Theme>().get().0];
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
	reduce_motion() || screen_reader()
}

#[derive(Clone, Copy)]
struct SmoothWheel(bool);

impl Default for SmoothWheel {
	fn default() -> Self {
		Self(!matches!(preference(SMOOTH, None).as_deref(), Some("false" | "NO" | "0")))
	}
}

pub(crate) fn smooth_wheel() -> bool {
	global::<SmoothWheel>().get().0 && !reduced_motion()
}

pub(super) fn motion() -> View {
	toggle(
		"Smooth scrolling",
		"Animate mouse-wheel scrolling. Trackpad gestures stay direct.",
		global::<SmoothWheel>().get().0,
		true,
		|on| {
			preference(SMOOTH, Some(if on { "true" } else { "false" }));
			global::<SmoothWheel>().set(SmoothWheel(on));
		},
	)
}

pub(super) fn themes() -> View {
	let selected = global::<Theme>();
	group(
		"Color theme",
		dynamic(move || {
			let active = selected.get().0;
			view().w_full().flex_row().flex_wrap().gap_y(px(8.)).py(px(8.)).children(
				PRESETS.iter().enumerate().map(|(index, &(id, name, dark, light))| {
					let checked = active == index;
					let colors = if crate::dark() { dark } else { light };
					nsh_base::button()
						.accessibility_label(format!("Color theme ({name})"))
						.selected(checked)
						.cursor_pointer()
						.rounded(px(8.))
						.flex_col()
						.flex_none()
						.gap(px(4.))
						.px(px(4.))
						.py(px(2.))
						.w(relative(0.2))
						.min_w(px(96.))
						.border(px(1.))
						.border_color(rgba(0))
						.transition_colors()
						.duration(super::hover_duration)
						.ease_out()
						.hover(|s| s.bg(rgba(super::tint())))
						.active(|s| s.bg(rgba(accent_fill(0x30))))
						.focus_visible(|s| s.border_color(rgb(accent())))
						.child(preview(colors, checked))
						.child(
							view()
								.flex_row()
								.items_center()
								.gap(px(4.))
								.min_w(px(0.))
								.px(px(3.))
								.child(
									body(name)
										.number_of_lines(1)
										.line_height(px(15.))
										.font_weight(FontWeight::MEDIUM),
								)
								.when(checked, |v| {
									v.child(
										body("✓").line_height(px(15.)).text_color(|| rgb(accent())),
									)
								}),
						)
						.on_press(move || {
							preference(THEME, Some(id));
							selected.set(Theme(index));
						})
				}),
			)
		}),
	)
}

// Use the same miniature workspace proportions for all palettes, including at narrow widths.
fn preview(palette: &Palette, checked: bool) -> View {
	let (background, foreground, muted, accent) =
		(palette.canvas, palette.text, palette.text_muted, palette.accent);
	let width = signal(108.);
	let foreground = foreground << 8;
	let muted = muted << 8;
	let accent = accent << 8;
	view()
		.w_full()
		.h(px(36.))
		.flex_none()
		.rounded(px(6.))
		.overflow_hidden()
		.border(px(1.))
		.border_color(rgba(if checked { accent | 0xff } else { super::tint() }))
		.bg(rgb(background))
		.child(
			nsh_core::element::canvas(move || {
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
						point(px(x * unit), px(y * 34. / 80.)),
						size(px(w * unit), px(h * 34. / 80.)),
					);
					painter = painter
						.begin_path()
						.fill_color(rgba(color))
						.round_rect(rect, px(radius))
						.fill();
				}
				painter
			})
			.w_full()
			.h_full()
			.on_layout(move |bounds: &Bounds<Points>| width.set(bounds.size.width.0)),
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

/// NSH scales Markdown spans with the paragraph. Code blocks use their own
/// point size, while inline code inherits the size of its surrounding text.
pub(crate) fn code_block_size() -> f32 {
	code_font_size() / font_scale()
}

pub(super) fn restore() {
	let id = preference(THEME, None);
	let index = PRESETS.iter().position(|p| Some(p.0) == id.as_deref()).unwrap_or(0);
	global::<Theme>().set(Theme(index));
	let mut fonts = preference(FONTS, None)
		.and_then(|s| serde_json::from_str::<Fonts>(&s).ok())
		.unwrap_or_default();
	fonts.text.size = fonts.text.size.filter(|s| (9.0..=20.0).contains(s));
	fonts.code.size = fonts.code.size.filter(|s| (8.0..=36.0).contains(s));
	set_font_scale(fonts.scale());
	global::<Fonts>().set(fonts);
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

	fn range(self) -> std::ops::RangeInclusive<f32> {
		match self {
			Self::Text => 9.0..=20.,
			Self::Code => 8.0..=36.,
		}
	}

	fn size(self) -> f32 {
		match self {
			Self::Text => global::<Fonts>()
				.with(|fonts| fonts.text.size.filter(|v| self.range().contains(v)).unwrap_or(12.5)),
			Self::Code => code_font_size(),
		}
	}

	fn update(self, change: impl FnOnce(&mut Font)) {
		let mut fonts = global::<Fonts>().get_untracked();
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

// NSH owns pointer and keyboard selection, typeahead, scrolling and focus return.
pub(crate) fn choices(open: Signal<bool>, trigger: View, width: f32) -> SelectElement {
	use nsh_core::{
		GlassEffect,
		prelude::{MacOsBackdrop, MacOsBackdropMaterial, MacOsViewProps},
	};
	let material = super::overlay_material();
	let backdrop = match material {
		super::Material::LiquidGlass => MacOsViewProps::default(),
		super::Material::Thin => {
			let mut fallback = MacOsBackdrop::default();
			fallback.material = MacOsBackdropMaterial::Sidebar;
			MacOsViewProps::default().backdrop(fallback)
		},
		super::Material::ClassicGlass =>
			MacOsViewProps::default().backdrop(MacOsBackdrop::default()),
	};
	let glass =
		if super::overlay_clear_glass() { GlassEffect::Clear } else { GlassEffect::Regular };
	select()
		.cover(false)
		.placement(Placement::Bottom)
		.align(Align::End)
		.offset(px(4.))
		.margin(px(8.))
		.popup_macos(backdrop)
		.popup_style(move |s| {
			let s = s.min_w(px(width)).rounded(px(12.)).p(px(6.)).gap(px(6.));
			match material {
				super::Material::LiquidGlass => s.backdrop_blur(px(20.)).glass_effect(glass),
				_ => s,
			}
		})
		.popup_class(|| Some(SharedString::from(if reduced_motion() {
			"duration-0"
		} else {
			"transition-opacity duration-[160ms] ease-out"
		})))
		.popup_starting_class("opacity-0")
		.popup_ending_class("opacity-0")
		.open(move || Some(open.get()))
		.on_open_change(move |event: &SelectEvent| {
			if let SelectEvent::OpenChange(value, _) = event {
				open.set(*value)
			}
		})
		.item_class(format!(
			"cursor-pointer justify-center rounded-[5px] selected:bg-[#{:08x}] focus:bg-[#{:08x}] hover:bg-[#{:08x}]",
			accent_fill(0x21), accent_fill(0x50), accent_fill(0x30),
		))
		.trigger(trigger)
}

pub(crate) fn choice_label(name: impl Into<String>, checked: bool) -> View {
	view()
		.min_w_0()
		.flex_row()
		.items_center()
		.px(px(8.))
		.min_h(px(26.))
		.gap(px(6.))
		.child(body(name.into()).flex_1().truncate())
		.when(checked, |v| v.child(crate::icon("confirm", 12., ink)))
}

fn popup(open: Signal<bool>, trigger: View, show: impl Fn() -> View + 'static) -> AnyElement {
	let width = 260.;
	popover()
		.placement(Placement::Bottom)
		.align(Align::End)
		.margin(px(8.))
		.offset(px(4.))
		.popup_class(|| {
			Some(SharedString::from(if reduced_motion() {
				"duration-0"
			} else {
				"transition-opacity duration-[160ms] ease-out"
			}))
		})
		.popup_starting_class("opacity-0")
		.popup_ending_class("opacity-0")
		.open(move || Some(open.get()))
		.on_open_change(move |event: &PopoverEvent| {
			if let PopoverEvent::OpenChange(value, _) = event {
				open.set(*value)
			}
		})
		.trigger(trigger)
		.child(when(
			move || open.get(),
			move || {
				crate::material(
					view()
						.rounded(px(12.))
						.w(px(width))
						.max_w(|| px((nsh_core::element::window().width.0 - 16.).max(100.)))
						.p(px(8.))
						.gap(px(6.)),
					super::overlay_material(),
					super::overlay_clear_glass(),
				)
				.child(show())
			},
		))
		.into_element()
}

pub(super) fn trigger(label: impl Fn() -> String + 'static, open: Signal<bool>) -> View {
	view()
		.role(AccessibilityRole::Button)
		.focusable(true)
		.label(label)
		.rounded(px(5.))
		.min_h(px(26.))
		.border(px(0.5))
		.border_color(|| rgba(super::tint()))
		.px(px(6.))
		.cursor_pointer()
		.items_center()
		.justify_center()
		.flex_row()
		.gap(px(4.))
		.transition_colors()
		.duration(super::hover_duration)
		.ease_out()
		.bg(move || rgba(if open.get() { accent_fill(0x32) } else { super::tint() }))
		.hover(|s| s.bg(rgba(accent_fill(0x30))))
		.focus_visible(|s| s.border_color(rgb(accent())))
}

fn size_field(role: FontRole) -> AnyElement {
	let open = signal(false);
	let label = move || format!("{} pt", role.size());
	let button = trigger(move || format!("{} size: {}", role.title(), label()), open)
		.w(|| px(52. * font_scale().max(1.)))
		.child(dynamic(move || body(label())));
	popup(open, button, move || {
		let value = signal(role.size().to_string());
		let invalid = signal(false);
		let apply = move |raw: &str| match role.parse(raw) {
			Ok(size) => {
				open.set(false);
				role.update(|font| font.size = size);
			},
			Err(()) => invalid.set(true),
		};
		let range = role.range();
		let field = nsh_core::element::input()
			.label(format!("{} size in points", role.title()))
			.auto_focus(true)
			.auto_correct(false)
			.value(value)
			.on_change(move |s: &str| {
				value.set(s.into());
				invalid.set(false);
			})
			.on_submit(apply)
			.rounded(px(5.))
			.bg(rgba(super::tint()))
			.text_size(px(11.5))
			.text_color(|| rgb(ink()))
			.px(px(8.))
			.h(px(28.));
		view()
			.gap(px(6.))
			.child(body(format!("{} size", role.title())))
			.child(field)
			.child(dynamic(move || {
				if invalid.get() {
					note(format!("Enter {}–{} points.", range.start(), range.end()))
						.text_color(rgb(palette().status_warning))
				} else {
					note(format!("{}–{} points", range.start(), range.end()))
				}
			}))
			.child(
				actions()
					.child(action("Use default", move || apply("")))
					.child(view().flex_1())
					.child(action("Apply", move || apply(&value.get_untracked()))),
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
		choice_button(label, format!("{name} {title} size"), false, move || {
			role.update(|font| font.size = Some(next()))
		})
		.w(px(26.))
		.px(px(0.))
		.items_center()
		.disabled(move || role.size() == next())
	};
	row(
		title,
		description,
		actions()
			.w(|| px(250. * font_scale().max(1.)))
			.max_w(relative(1.))
			.gap(px(8.))
			.child(family_search(role))
			.child(
				actions()
					.gap(px(4.))
					.child(step("−", "Decrease", -0.5))
					.child(size_field(role))
					.child(step("+", "Increase", 0.5)),
			),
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

fn family_search(role: FontRole) -> AnyElement {
	let is_code = role == FontRole::Code;
	let current = move || if is_code { code_font_family() } else { font_family() };
	let label = move || format!("{}: {}", role.title(), role.label(&current()));
	let open = signal(false);
	let trigger = trigger(label, open)
		.min_w(px(108.))
		.flex_1()
		.child(view().min_w_0().flex_1().items_center().child(dynamic(move || {
			let name = current();
			// Keep the default marker in the menu and accessible label.
			let displayed = if is_code { name.to_string() } else { role.label(&name) };
			body(displayed).truncate()
		})))
		.child(crate::icon("chevron-down", 11., muted));
	let request = Request::<Vec<String>>::new();
	let title = if is_code { "Search code fonts" } else { "Search text fonts" };
	let default = if is_code { "PT Mono" } else { "system-ui" };
	// A letter can follow Down before the popup's editor has keyboard focus.
	// NSH delivers these characters only while no text editor or IME is active.
	let query = signal(String::new());
	let focused = signal(false);
	let trigger = trigger.on_focus(move || focused.set(true)).on_blur(move || focused.set(false));
	let visible = signal(false);
	nsh_core::prelude::effect(move || {
		if open.get() {
			// Mount with the query from the opening event batch. Once the
			// field has focus, all edits and selection belong to NSH.
			nsh_core::prelude::request_animation_frame(move |_| visible.set(true));
		} else {
			visible.set(false);
			query.set(String::new());
		}
	});
	nsh_core::prelude::effect(move || {
		if !focused.get() {
			return;
		}
		let owner = nsh_core::prelude::Owner::current();
		nsh_core::element::after_render(move || {
			owner.run(move || {
				nsh_core::prelude::on_key_char(Default::default(), move |text| {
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
			std::iter::once(default.to_owned()).chain(families.into_iter().filter(|name|name != default))
				.map(|name| SelectItem::new(name.clone(),role.label(&name))).collect::<Vec<_>>()
		})
		.render_item(move |e:&SelectEntry| choice_label(e.title.to_string(),e.value == current()))
		.empty(dynamic(move || {
			if request.data.with(|d| d.is_some()) { view().p(px(8.)).child(note("No matching fonts.")) }
			else { request.feedback() }
		}))
		.on_change(move |value:&Option<SharedString>| {
			let Some(name) = value.as_ref() else { return };
			role.update(|font| font.family = (name.as_ref() != default).then(|| name.to_string()));
		})
		.into_element()
}

pub(super) fn fonts() -> View {
	group(
		"Fonts",
		// Keep controls mounted so the native picker can restore keyboard focus.
		divided(vec![
			font_options(FontRole::Text).into_element(),
			font_options(FontRole::Code).into_element(),
			actions()
				.py(px(8.))
				.justify_end()
				.child(action("Reset fonts", || Fonts::default().save()))
				.into_element(),
		]),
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
		"Panel layout",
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
	use super::{Dimensions, Fonts, PRESETS, rgb, rgba};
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
				let background = rgba(p.message_material).to_hsla();
				let contrast = rgb(p.text).to_hsla().contrast_ratio(background);
				assert!(contrast >= 4.5, "{id} message contrast was {contrast}");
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
