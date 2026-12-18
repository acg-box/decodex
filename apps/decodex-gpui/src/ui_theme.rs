// UI copy: use sentence case for labels, headings, tooltips and accessibility names.
// Keep product names, abbreviations and native macOS menu names in their official case.
// Use “sign in” / “sign out”, “reset card”, “conversation” and “All work” consistently.
// Describe actions and outcomes; keep transport and storage details in diagnostics.
//! Shared visual tokens for the native Decodex operating shell.
//!
//! Page owners keep their domain-specific layout. This module owns only the
//! material, color, and motion values that must remain stable across pages.

#[path = "ui_appearance.rs"] pub(crate) mod appearance;
#[path = "ui_material.rs"] pub(crate) mod material;
#[cfg(all(target_os = "macos", not(test)))]
#[path = "native_bridge.rs"]
pub(crate) mod native_bridge;
#[cfg(all(target_os = "macos", not(test)))]
#[path = "native_material_panel.rs"]
pub(crate) mod native_material_panel;
#[path = "ui_typography.rs"] pub(crate) mod typography;
#[path = "window_chrome.rs"] pub(crate) mod window_chrome;
#[path = "window_material.rs"] pub(crate) mod window_material;
pub(crate) mod foreground {
	//! Reading roles for the workspace. Materials and composer tokens stay separate.
	pub(crate) const PRIMARY: u32 = 0xf2f1f4;
	pub(crate) const BODY: u32 = 0xdfdee4;
	pub(crate) const SECONDARY: u32 = 0xbbb8c4;
	pub(crate) const CAPTION_SIZE: f32 = super::CAPTION_SIZE;
	pub(crate) const METRIC_SIZE: f32 = 11.;
	pub(crate) const READING_SIZE: f32 = super::BODY_SIZE;
	pub(crate) const READING_LINE_HEIGHT: f32 = 20.;
}

#[path = "ui_color_theme.rs"] mod color_themes;
#[path = "ui_navigation_palette.rs"] mod navigation_palette;
#[path = "ui_palette.rs"] mod palette;

pub(crate) use self::{color_themes::ColorTheme, palette::ColorScheme};
#[cfg(test)] pub(crate) use palette::MASCOT_FAMILIES;

use std::{
	sync::{Arc, OnceLock},
	time::Duration,
};

use gpui::{
	self, AnyElement, Div, FontWeight, InteractiveElement as _, IntoElement, ParentElement as _,
	Rgba, Role, Stateful, StatefulInteractiveElement as _, Styled, prelude::FluentBuilder as _,
};

use appearance::Theme;
use material::Surface;

pub(crate) const FONT_FAMILY: &str = ".SystemUIFont";
pub(crate) const BODY_SIZE: f32 = 12.5;
// PT Mono has a smaller x-height than the system face at the same point size.
pub(crate) const CODE_FONT_FAMILY: &str = "PT Mono";
pub(crate) const CODE_BLOCK_SIZE: f32 = BODY_SIZE;
pub(crate) const COMPACT_BODY_SIZE: f32 = 12.;
pub(crate) const COMPACT_BODY_LINE_HEIGHT: f32 = 18.;
pub(crate) const CONTROL_LABEL_SIZE: f32 = BODY_SIZE - 1.;
pub(crate) const CAPTION_SIZE: f32 = 10.5;
pub(crate) const CAPTION_LINE_HEIGHT: f32 = 14.;
pub(crate) const HEADING_SIZE: f32 = 15.0;
pub(crate) const BODY_LINE_HEIGHT: f32 = 19.0;
pub(crate) const TREE_ROW_HEIGHT: f32 = 24.0;
pub(crate) const CONVERSATION_TAB_SIZE: f32 = 28.0;
pub(crate) const CONVERSATION_TAB_GAP: f32 = 2.0;
pub(crate) const SIDEBAR_INSET: f32 = 6.0;
pub(crate) const MESSAGE_GAP: f32 = 24.0;
/// Execution steps and their answer form one reading group.
pub(crate) const PROCESS_CONTENT_GAP: f32 = 6.;
pub(crate) const PROCESS_STEP_GAP: f32 = 6.;
pub(crate) const PROCESS_ROW_HEIGHT: f32 = 24.;
pub(crate) const PROCESS_ICON_SIZE: f32 = 12.;
pub(crate) const PROCESS_ICON_SLOT: f32 = 16.;
pub(crate) const WORK_INDICATOR_SIZE: f32 = 18.;
pub(crate) const USER_MESSAGE_INSET: f32 = 14.0;
pub(crate) const USER_MESSAGE_ACTION_SIZE: f32 = 24.0;
pub(crate) const METADATA_GAP: f32 = 4.0;
/// Running status and finished turn metrics share this row below the response.
pub(crate) const RESPONSE_FOOTER_HEIGHT: f32 = 24.;
pub(crate) const RESPONSE_FOOTER_EXTENT: f32 = METADATA_GAP + RESPONSE_FOOTER_HEIGHT;
pub(crate) const METRIC_GROUP_GAP: f32 = 8.0;
pub(crate) const CONTROL_SIZE: f32 = 28.0;
pub(crate) const CHROME_CONTROL_SIZE: f32 = 24.0;
/// Space between controls that perform different tasks in the same toolbar.
pub(crate) const ACTION_GROUP_GAP: f32 = 6.;
pub(crate) const CONTROL_GROUP_HEIGHT: f32 = CONTROL_SIZE;
pub(crate) const CONTROL_MARGIN: f32 = 8.0;
pub(crate) const CONTROL_INSET: f32 = 4.0;
pub(crate) const CONTROL_GAP: f32 = 4.0;
pub(crate) const SMALL_CONTROL_RADIUS: f32 = 5.0;
pub(crate) const CONTROL_RADIUS: f32 = 8.0;
pub(crate) const POPOVER_RADIUS: f32 = 10.;
pub(crate) const POPOVER_PADDING: f32 = 8.;
pub(crate) const POPOVER_CONTENT_PADDING: f32 = 6.;
pub(crate) const POPOVER_GAP: f32 = 8.;
pub(crate) const POPOVER_ARRIVAL: Duration = Duration::from_millis(160);
pub(crate) const POPOVER_OFFSET: f32 = 4.;
pub(crate) const WORKSPACE_GUTTER: f32 = 8.0;
pub(crate) const MAIN_WINDOW_MIN_WIDTH: f32 = 480.;
pub(crate) const MAIN_WINDOW_MIN_HEIGHT: f32 = 360.;
pub(crate) const WORKSPACE_RADIUS: f32 = 16.0;
pub(crate) const CONVERSATION_HEADER_HEIGHT: f32 = 36.0;
// Composer, find, and loading views use a bounded width.
pub(crate) const CONVERSATION_WIDTH: f32 = 880.0;
pub(crate) const CONVERSATION_INSET: f32 = 16.0;
pub(crate) const COMPOSER_RADIUS: f32 = 14.0;
// Align the text and accessory edges with the leading attachment symbol.
pub(crate) const COMPOSER_TEXT_INSET: f32 = 9.0;
pub(crate) const COMPOSER_TEXT_TOP_INSET: f32 = 5.0;
pub(crate) const COMPOSER_TEXT_BOTTOM_INSET: f32 = 3.0;
pub(crate) const COMPOSER_SUGGESTION_GAP: f32 = 6.0;
// The leading 24-point target contains about 10 points of visible plus artwork.
// Match that optical inset at the edge of the filled trailing button.
pub(crate) const COMPOSER_PRIMARY_INSET: f32 = CONTROL_MARGIN + (CHROME_CONTROL_SIZE - 10.0) / 2.0;
// A one-line editor and its toolbar keep the same footprint in read-only states.
pub(crate) const COMPOSER_MIN_HEIGHT: f32 = BODY_LINE_HEIGHT
	+ COMPOSER_TEXT_TOP_INSET
	+ COMPOSER_TEXT_BOTTOM_INSET
	+ CONTROL_SIZE
	+ CONTROL_MARGIN
	+ COMPOSER_PRIMARY_INSET
	+ 2.0;
pub(crate) const COMPOSER_TOP_GAP: f32 = 8.0;
pub(crate) const COMPOSER_BOTTOM_GAP: f32 = 12.0;
// Settings use readable form text and one bounded content width.
pub(crate) const SETTINGS_WIDTH: f32 = 620.0;
pub(crate) const SETTINGS_INSET: f32 = 24.0;
pub(crate) const SETTINGS_TOP: f32 = 16.0;
pub(crate) const SETTINGS_GROUP_GAP: f32 = 16.0;
pub(crate) const SETTINGS_CARD_INSET: f32 = 12.0;
pub(crate) const SETTINGS_LABEL_SIZE: f32 = 11.5;
pub(crate) const SETTINGS_HELP_SIZE: f32 = 10.5;
pub(crate) const SETTINGS_SECTION_SIZE: f32 = 12.0;
pub(crate) const SETTINGS_CONTROL_HEIGHT: f32 = 24.0;
pub(crate) const SETTINGS_CONTROL_RADIUS: f32 = 5.0;
pub(crate) const PANEL_DIVIDER: u32 = 0xffffff10;
// Navigation and collaboration use the same compact reading hierarchy.
pub(crate) const NAVIGATION_SECTION_GAP: f32 = 18.0;
pub(crate) const NAVIGATION_ROW_RADIUS: f32 = 8.0;
pub(crate) const NAVIGATION_TITLE_SIZE: f32 = BODY_SIZE;
pub(crate) const NAVIGATION_DETAIL_SIZE: f32 = 10.5;
pub(crate) const NAVIGATION_SECTION_SIZE: f32 = BODY_SIZE;
pub(crate) const NAVIGATION_ICON_SIZE: f32 = 16.0;
pub(crate) const NAVIGATION_ACTION_SIZE: f32 = 14.0;
pub(crate) const NAVIGATION_UTILITY_GAP: f32 = 12.0;
// Color values below are stable role IDs. ColorScheme resolves display colors.
pub(crate) const CANVAS: u32 = 0x0b0a0f;
// One bounded glass hierarchy. Large regions always own a material, while
// nested components target a final composite opacity instead of repeating the
// same local alpha. This avoids both unreadable bare blur and opaque stacks of
// translucent black.
pub(crate) const SHELL_MATERIAL: u32 = 0x10101459;
pub(crate) const CONTENT_MATERIAL: u32 = 0x14141978;
pub(crate) const TOPBAR_MATERIAL: u32 = 0x15151b68;
// Agent sidebar is a direct child of the shell, never a child of content tint.
pub(crate) const AGENT_SIDEBAR_MATERIAL: u32 = 0x17171c58;
pub(crate) const AGENT_CHAT_OVERLAY: u32 = 0x17171c0e;
pub(crate) const SIDEBAR_MATERIAL: u32 = 0x100e1584;
pub(crate) const SURFACE_RAISED_MATERIAL: u32 = 0x17151e46;
pub(crate) const COMPOSER_MATERIAL: u32 = 0x22222888;
pub(crate) const MESSAGE_MATERIAL: u32 = 0x222c3a94;
// Neutral feedback brightens the existing material without replacing it with an opaque tile.
pub(crate) const HOVER_FILL: u32 = 0xffffff0c;
pub(crate) const PRESSED_FILL: u32 = 0xffffff18;
pub(crate) const SELECTED_FILL: u32 = 0xe49a7024;
pub(crate) const SELECTED_HOVER_FILL: u32 = 0xe49a7030;
pub(crate) const SELECTED_BORDER: u32 = 0xe49a7088;
pub(crate) const CONTROL_SELECTED_FILL: u32 = 0xf2f1f418;
pub(crate) const CONTROL_SELECTED_HOVER: u32 = 0xf2f1f430;
pub(crate) const CONTROL_SELECTED_BORDER: u32 = 0xf2f1f40c;
pub(crate) const FIELD_MATERIAL: u32 = 0xffffff08;
pub(crate) const SURFACE_OVERLAY_MATERIAL: u32 = 0x1d1a2470;
pub(crate) const LINE_STRONG: u32 = 0x403b48;
pub(crate) const PANEL_HEADER_TINT: u32 = 0xffffff05;
pub(crate) const TEXT: u32 = 0xeeeaf0;
pub(crate) const TEXT_MUTED: u32 = 0xaaa4af;
pub(crate) const TEXT_FAINT: u32 = 0xaaa4af;
pub(crate) const ACCENT: u32 = 0xe49a70;
// Primary surfaces are independent of the text and selection accent.
pub(crate) const PRIMARY_FILL: u32 = 0xd9363e;
pub(crate) const CONTROL_ACTIVE_FILL: u32 = 0x375ca8;
pub(crate) const ON_PRIMARY: u32 = 0xfdfdfd;
pub(crate) const BLUE: u32 = 0x8baaf7;
pub(crate) const GREEN: u32 = 0x77c99a;
pub(crate) const AMBER: u32 = 0xe0b56f;
// Semantic roles stay separate from chart hues and primary button colors.
pub(crate) const INFO: u32 = 0x6495ed;
pub(crate) const SUCCESS: u32 = 0x2e8b57;
pub(crate) const WARNING: u32 = 0xdaa520;
pub(crate) const ERROR: u32 = 0xef4444;
pub(crate) const MOTION_PANEL: Duration = Duration::from_millis(240);
/// Stable gutter shared by conversation history and composer alignment.
pub(crate) const HISTORY_RAIL_WIDTH: f32 = CONVERSATION_INSET;

/// The reading plane keeps its tone when the outer frame becomes translucent.
pub(crate) struct WorkspacePalette {
	pub(crate) graph: Rgba,
	pub(crate) conversation: Rgba,
}

pub(crate) fn navigation_category_label(label: Div) -> Div {
	label
		.text_size(typography::text_size(NAVIGATION_SECTION_SIZE))
		.font_weight(FontWeight::MEDIUM)
		.text_color(ColorScheme::current().navigation_heading())
}

/// Keyboard cues remain separate from editable or suggested text.
pub(crate) fn shortcut_keycap(label: impl Into<gpui::SharedString>) -> Div {
	gpui::div()
		.min_w(gpui::px(18.))
		.h(gpui::px(18.))
		.px(gpui::px(CONTROL_INSET))
		.flex()
		.items_center()
		.justify_center()
		.rounded(gpui::px(4.))
		.border(gpui::px(0.5))
		.border_color(rgb(TEXT).opacity(0.24))
		.bg(rgb(TEXT).opacity(0.06))
		.text_size(typography::text_size(CAPTION_SIZE))
		.line_height(typography::text_size(CAPTION_LINE_HEIGHT))
		.text_color(rgb(TEXT).opacity(0.85))
		.child(label.into())
}

pub(crate) fn rgb(token: u32) -> Rgba {
	ColorScheme::current().rgb(token)
}

/// Keep changing numeric values aligned without changing their text face.
pub(crate) fn tabular_figures() -> gpui::FontFeatures {
	static FEATURES: OnceLock<gpui::FontFeatures> = OnceLock::new();

	FEATURES.get_or_init(|| gpui::FontFeatures(Arc::new(vec![("tnum".into(), 1)]))).clone()
}

/// Compact times and counters share type, numeric alignment and hierarchy.
pub(crate) fn metric_text() -> Div {
	gpui::div()
		.text_size(typography::text_size(CAPTION_SIZE))
		.line_height(typography::text_size(CAPTION_LINE_HEIGHT))
		.font_weight(FontWeight::NORMAL)
		.font_features(tabular_figures())
}

pub(crate) fn metric_ink() -> Rgba {
	rgb(TEXT_MUTED).opacity(0.85)
}

/// Content annotations remain readable without adding a glass layer per Agent.
pub(crate) fn annotation_surface() -> Rgba {
	ColorScheme::current().annotation()
}

/// Dim the parent workspace with its current palette.
pub(crate) fn workspace_overlay_scrim() -> Rgba {
	let scheme = ColorScheme::current();

	if scheme.is_light() {
		scheme.rgb(TEXT).opacity(0.12)
	} else {
		scheme.rgb(CANVAS).opacity(0.32)
	}
}

/// Inline menus retain a stable reading surface when native glass is unavailable.
pub(crate) fn popover_surface() -> Rgba {
	rgb(SURFACE_OVERLAY_MATERIAL >> 8)
}

/// Thin and Regular use the theme tint. Classic and Clear use the system appearance.
pub(crate) fn popover_tint(
	material: material::Material,
	style: material::GlassStyle,
) -> Option<Rgba> {
	match (material, style) {
		(material::Material::Thin, _) => Some(popover_surface()),
		(material::Material::LiquidGlass, material::GlassStyle::Regular) =>
			Some(popover_surface().opacity(0.12)),
		(material::Material::ClassicGlass, _)
		| (material::Material::LiquidGlass, material::GlassStyle::Clear) => None,
	}
}

/// Menu rows use neutral feedback; selection is a check, danger uses ERROR text.
/// Primary actions keep their filled treatment outside selection menus.
pub(crate) fn menu_row(id: impl Into<gpui::SharedString>, enabled: bool) -> Stateful<Div> {
	gpui::div()
		.id(id.into())
		.role(Role::Button)
		.tab_index(0)
		.tab_stop(enabled)
		.w_full()
		.min_w_0()
		.min_h(typography::control_height(CONTROL_SIZE))
		.px(gpui::px(POPOVER_PADDING))
		.py(gpui::px(4.))
		.rounded(gpui::px(6.))
		.text_size(typography::text_size(COMPACT_BODY_SIZE))
		.line_height(typography::text_size(18.))
		.text_color(rgb(TEXT))
		.when(enabled, |d| {
			d.cursor_pointer()
				.hover(|s| s.bg(rgba(HOVER_FILL)))
				.active(|s| s.bg(rgba(PRESSED_FILL)))
				.focus_visible(|s| s.bg(rgba(HOVER_FILL)))
		})
}

/// A restrained edge separates the foreground from either native material.
pub(crate) fn menu_outline<T>(surface: T) -> T
where
	T: Styled,
{
	surface
		.rounded(gpui::px(POPOVER_RADIUS))
		.border(gpui::px(0.5))
		.border_color(rgb(TEXT).opacity(0.1))
}

pub(crate) fn menu_separator() -> Div {
	gpui::div().h(gpui::px(0.5)).mx(gpui::px(8.)).my(gpui::px(3.)).bg(rgb(TEXT).opacity(0.1))
}

pub(crate) fn menu_section(label: &'static str, content: impl IntoElement) -> Div {
	gpui::div()
		.flex()
		.flex_col()
		.gap(gpui::px(3.))
		.child(
			gpui::div()
				.px(gpui::px(POPOVER_PADDING))
				.h(typography::control_height(TREE_ROW_HEIGHT))
				.flex()
				.items_center()
				.text_size(typography::text_size(COMPACT_BODY_SIZE))
				.line_height(typography::text_size(COMPACT_BODY_LINE_HEIGHT))
				.font_weight(FontWeight::MEDIUM)
				.text_color(rgb(TEXT))
				.child(label),
		)
		.child(content)
}

pub(crate) fn rgba(token: u32) -> Rgba {
	let colors = ColorScheme::current();
	let surface = match token {
		COMPOSER_MATERIAL => Surface::InputBar,
		SHELL_MATERIAL
		| SIDEBAR_MATERIAL
		| AGENT_SIDEBAR_MATERIAL
		| TOPBAR_MATERIAL
		| CONTENT_MATERIAL
		| AGENT_CHAT_OVERLAY
		| SURFACE_OVERLAY_MATERIAL => Surface::Window,
		_ => return colors.rgba(token),
	};

	colors.material(token, surface.material())
}

pub(crate) fn workspace_palette() -> WorkspacePalette {
	ColorScheme::current().workspace(Surface::Window.material())
}

pub(crate) fn window_background() -> Rgba {
	ColorScheme::current().window_background(Surface::Window.material())
}

pub(crate) fn titlebar_button() -> Div {
	inline_action_slot()
}

pub(crate) fn titlebar_group() -> Div {
	floating_group().gap(gpui::px(CONTROL_GAP))
}

/// Related icon actions have touching, nonoverlapping targets. Put spacing outside the
/// group, between distinct functions. Primary actions and text controls can size to fit.
pub(crate) fn inline_action_group() -> Div {
	gpui::div().flex_none().flex().items_center().gap_0()
}

pub(crate) fn spaced_actions() -> Div {
	inline_action_group().gap(gpui::px(ACTION_GROUP_GAP))
}

pub(crate) fn inline_action_size<T>(target: T) -> T
where
	T: Styled,
{
	target.size(gpui::px(CHROME_CONTROL_SIZE)).flex_none()
}

pub(crate) fn inline_action_slot() -> Div {
	inline_action_size(gpui::div())
		.flex()
		.items_center()
		.justify_center()
		.rounded(gpui::px(SMALL_CONTROL_RADIUS))
}

pub(crate) fn inline_icon_button(
	id: impl Into<gpui::SharedString>,
	label: impl Into<gpui::SharedString>,
) -> Stateful<Div> {
	let id = id.into();

	inline_action_slot()
		.id(id.clone())
		.debug_selector(move || id.to_string())
		.role(Role::Button)
		.aria_label(label)
		.tab_index(0)
		.cursor_pointer()
		.text_color(rgb(TEXT_MUTED))
		.border(gpui::px(0.5))
		.border_color(gpui::transparent_black())
		.hover(|s| s.bg(rgba(HOVER_FILL)).text_color(rgb(TEXT)))
		.active(|s| s.bg(rgba(PRESSED_FILL)))
		.focus_visible(|s| s.bg(rgba(HOVER_FILL)).border_color(rgb(ACCENT)))
}

/// Graph controls share shell geometry, with a clear surface of their own.
pub(crate) fn canvas_control_group() -> Div {
	floating_group()
		.rounded(gpui::px(10.))
		.border_color(gpui::transparent_black())
		.bg(rgba(FIELD_MATERIAL))
}

/// Reading regions and sidebars share quiet framing over the window backing.
pub(crate) fn workspace_surface() -> Div {
	gpui::div()
		.relative()
		.rounded(gpui::px(WORKSPACE_RADIUS))
		.bg(rgba(FIELD_MATERIAL))
		.overflow_hidden()
}

/// Keep detached workspace content on the same reading baseline as docked panes.
pub(crate) fn workspace_panel_content() -> Div {
	gpui::div()
		.font_family(typography::text_family())
		.text_size(typography::text_size(BODY_SIZE))
		.line_height(typography::text_size(BODY_LINE_HEIGHT))
		.text_color(rgb(TEXT))
}

pub(crate) fn settings_header_inset() -> Div {
	gpui::div().px(gpui::px(SETTINGS_INSET)).pt(gpui::px(SETTINGS_TOP)).flex().justify_center()
}

pub(crate) fn settings_row() -> Div {
	gpui::div()
		.w_full()
		.min_h(gpui::px(40.0))
		.py(gpui::px(6.0))
		.flex()
		.items_center()
		.gap(gpui::px(16.0))
		.text_size(typography::text_size(SETTINGS_LABEL_SIZE))
		.line_height(typography::text_size(18.0))
		.text_color(rgb(TEXT))
}

/// Rows own their vertical padding; lists must not add another item gap.
pub(crate) fn settings_rows() -> Div {
	gpui::div().w_full().min_w_0().flex().flex_col()
}

pub(crate) fn settings_disclosure_trigger(row: Stateful<Div>) -> Stateful<Div> {
	row.rounded(gpui::px(4.))
		.border(gpui::px(1.))
		.border_color(rgba(0))
		.cursor_pointer()
		.active(|row| row.opacity(0.8))
		.focus_visible(|row| row.border_color(rgb(ACCENT)))
}

pub(crate) fn settings_sections() -> Div {
	settings_rows().gap(gpui::px(SETTINGS_GROUP_GAP))
}

pub(crate) fn settings_section_title(title: &'static str) -> Stateful<Div> {
	gpui::div()
		.id(gpui::SharedString::from(format!("settings-group-{title}")))
		.role(Role::Heading)
		.aria_level(2)
		.aria_label(title)
		.text_size(typography::text_size(SETTINGS_SECTION_SIZE))
		.line_height(typography::text_size(18.0))
		.font_weight(FontWeight::MEDIUM)
		.text_color(rgb(TEXT_MUTED))
		.child(title)
}

pub(crate) fn settings_description(text: impl Into<gpui::SharedString>) -> Div {
	gpui::div()
		.text_size(typography::text_size(SETTINGS_HELP_SIZE))
		.line_height(typography::text_size(16.5))
		.text_color(rgb(TEXT_MUTED))
		.child(text.into())
}

pub(crate) fn settings_field(label: &'static str, input: impl IntoElement) -> Div {
	settings_rows()
		.gap(gpui::px(5.))
		.child(
			gpui::div()
				.text_size(typography::text_size(SETTINGS_HELP_SIZE))
				.line_height(typography::text_size(16.5))
				.text_color(rgb(TEXT))
				.child(label),
		)
		.child(input)
}

pub(crate) fn settings_title(title: &'static str) -> Stateful<Div> {
	gpui::div()
		.id(title)
		.role(Role::Heading)
		.aria_level(1)
		.aria_label(title)
		.text_size(typography::text_size(14.0))
		.line_height(typography::text_size(20.0))
		.font_weight(FontWeight::MEDIUM)
		.text_color(rgb(TEXT))
		.child(title)
}

pub(crate) fn settings_label(
	title: impl Into<gpui::SharedString>,
	description: impl Into<gpui::SharedString>,
) -> Div {
	let description = description.into();

	gpui::div()
		.flex_1()
		.min_w_0()
		.flex()
		.flex_col()
		.gap(gpui::px(2.0))
		.child(
			gpui::div()
				.text_size(typography::text_size(SETTINGS_LABEL_SIZE))
				.line_height(typography::text_size(18.0))
				.child(title.into()),
		)
		.when(!description.is_empty(), |label| label.child(settings_description(description)))
}

pub(crate) fn settings_group(title: &'static str, rows: Vec<AnyElement>) -> Div {
	settings_rows()
		.gap(gpui::px(8.))
		.child(settings_section_title(title).px(gpui::px(SETTINGS_CARD_INSET)))
		.child(settings_panel(settings_divided_rows(rows)))
}

/// One quiet surface groups related controls without framing each row.
pub(crate) fn settings_panel(content: impl IntoElement) -> Div {
	settings_rows()
		.rounded(gpui::px(8.))
		.border(gpui::px(0.5))
		.border_color(rgba(PANEL_DIVIDER))
		.bg(rgba(FIELD_MATERIAL))
		.px(gpui::px(SETTINGS_CARD_INSET))
		.child(content)
}

pub(crate) fn settings_divided_rows(rows: Vec<AnyElement>) -> Div {
	settings_rows().children(rows.into_iter().enumerate().map(|(index, row)| {
		gpui::div()
			.w_full()
			.min_w_0()
			.when(index > 0, |row| row.border_t_1().border_color(rgba(PANEL_DIVIDER)))
			.child(row)
	}))
}

pub(crate) fn settings_detail(content: impl IntoElement) -> Div {
	settings_rows()
		.border_t_1()
		.border_color(rgba(PANEL_DIVIDER))
		.p(gpui::px(14.))
		.text_size(typography::text_size(SETTINGS_LABEL_SIZE))
		.line_height(typography::text_size(18.))
		.text_color(rgb(TEXT))
		.child(content)
}

pub(crate) fn settings_primary_button(
	id: impl Into<gpui::SharedString>,
	label: impl Into<gpui::SharedString>,
) -> Stateful<Div> {
	settings_button_base(id, label)
		.cursor_pointer()
		.bg(rgb(CONTROL_ACTIVE_FILL))
		.border_color(rgba(0x00000000))
		.text_color(rgb(ON_PRIMARY))
		.hover(|s| s.bg(rgb(CONTROL_ACTIVE_FILL)).opacity(0.9))
		.active(|s| s.bg(rgb(CONTROL_ACTIVE_FILL)).opacity(0.8))
		.focus_visible(|s| s.border_color(rgb(ACCENT)))
}

pub(crate) fn settings_button(
	id: impl Into<gpui::SharedString>,
	label: impl Into<gpui::SharedString>,
) -> Stateful<Div> {
	settings_button_base(id, label)
		.cursor_pointer()
		.hover(|s| s.bg(rgba(HOVER_FILL)))
		.active(|s| s.bg(rgba(PRESSED_FILL)))
		.focus_visible(|s| s.border_color(rgb(ACCENT)))
}

pub(crate) fn settings_destructive_button(
	id: impl Into<gpui::SharedString>,
	label: impl Into<gpui::SharedString>,
) -> Stateful<Div> {
	let danger = rgb(ERROR);

	settings_button_base(id, label)
		.cursor_pointer()
		.text_color(danger)
		.border_color(danger.opacity(0.35))
		.bg(danger.opacity(0.06))
		.hover(move |s| s.bg(danger.opacity(0.12)).border_color(danger.opacity(0.55)))
		.active(move |s| s.bg(danger.opacity(0.2)))
		.focus_visible(move |s| s.border_color(danger))
}

pub(crate) fn settings_button_base(
	id: impl Into<gpui::SharedString>,
	label: impl Into<gpui::SharedString>,
) -> Stateful<Div> {
	let id = id.into();
	let label = label.into();

	gpui::div()
		.id(id.clone())
		.debug_selector(move || id.to_string())
		.role(Role::Button)
		.aria_label(label.clone())
		.tab_index(0)
		.h(typography::control_height(SETTINGS_CONTROL_HEIGHT))
		.px(gpui::px(8.0))
		.flex_none()
		.flex()
		.items_center()
		.justify_center()
		.rounded(gpui::px(SETTINGS_CONTROL_RADIUS))
		.border(gpui::px(0.5))
		.border_color(rgba(PANEL_DIVIDER))
		.bg(rgb(TEXT).opacity(0.025))
		.text_size(typography::text_size(CONTROL_LABEL_SIZE))
		.line_height(typography::text_size(16.0))
		.text_color(rgb(TEXT))
		.child(gpui::div().min_w_0().truncate().child(label))
}

pub(crate) fn settings_button_group(label: &'static str) -> Stateful<Div> {
	let light = Theme::current() == Theme::Light;

	gpui::div()
		.id(gpui::SharedString::from(format!("settings-segments-{label}")))
		.role(Role::Group)
		.aria_label(label)
		.flex()
		.flex_none()
		.gap(gpui::px(2.0))
		.p(gpui::px(2.0))
		.rounded(gpui::px(6.))
		.bg(gpui::rgba(if light { 0x00000008 } else { 0x00000020 }))
}

fn floating_group() -> Div {
	inline_action_group()
		.h(gpui::px(CONTROL_GROUP_HEIGHT))
		.px(gpui::px(CONTROL_INSET))
		.rounded(gpui::px(CONTROL_RADIUS))
		.bg(rgb(TOPBAR_MATERIAL >> 8))
		.border_1()
		.border_color(rgba(0xffffff12))
}

#[cfg(test)]
mod tests {
	use gpui::{
		Context, InteractiveElement as _, ParentElement as _, Render, Styled as _, TestAppContext,
		Window,
	};

	use crate::ui_theme::{self, IntoElement, gpui};

	struct Menu;
	impl Render for Menu {
		fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
			gpui::div().flex().flex_col().children([
				ui_theme::menu_row("enabled-first", true)
					.debug_selector(|| "enabled-first".into())
					.child("First"),
				ui_theme::menu_row("disabled", false).child("Unavailable"),
				ui_theme::menu_row("enabled-last", true)
					.debug_selector(|| "enabled-last".into())
					.child("Last"),
			])
		}
	}

	#[gpui::test]
	fn menu_keyboard_navigation_skips_disabled_rows_in_both_directions(cx: &mut TestAppContext) {
		let (_, visual) = cx.add_window_view(|_, _| Menu);

		visual.update(crate::ui_frame::draw_current_frame);

		let first = visual.debug_bounds("enabled-first").unwrap().center();
		let last = visual.debug_bounds("enabled-last").unwrap().center();

		visual.simulate_click(first, Default::default());

		let first = visual.update(|window, cx| window.focused(cx).expect("first row focus"));

		visual.simulate_click(last, Default::default());

		let last = visual.update(|window, cx| window.focused(cx).expect("last row focus"));

		visual.update(|window, cx| {
			assert!(!first.is_focused(window));

			window.focus_next(cx);

			assert!(first.is_focused(window), "forward navigation must wrap past disabled rows");

			window.focus_prev(cx);

			assert!(last.is_focused(window), "reverse navigation must skip disabled rows");
		});
	}
}
