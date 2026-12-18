use gpui::{
	Div, FontWeight, Role, SharedString,
	prelude::{
		InteractiveElement as _, ParentElement as _, StatefulInteractiveElement as _, Styled as _,
	},
};

use crate::{
	shell::workspace_symbols::{self, Symbol},
	ui_theme::{self, BODY_SIZE, COMPACT_BODY_SIZE, ColorScheme, TEXT, TEXT_MUTED, typography},
};

pub(crate) fn centered() -> Div {
	gpui::div().w_full().flex().flex_col().items_center().justify_center().text_center()
}

/// Center a list placeholder and any recovery actions in its available space.
pub(crate) fn list_state(symbol: Symbol, title: &'static str, detail: &'static str) -> Div {
	centered()
		.flex_1()
		.px(gpui::px(12.))
		.py(gpui::px(12.))
		.gap(gpui::px(3.))
		.child(
			gpui::div()
				.mb(gpui::px(3.))
				.text_color(ColorScheme::current().navigation_heading())
				.child(workspace_symbols::icon_sized(symbol, 24.)),
		)
		.child(
			gpui::div()
				.id("empty-list-title")
				.debug_selector(|| "empty-list-title".into())
				.role(Role::Heading)
				.aria_level(3)
				.aria_label(title)
				.text_size(typography::text_size(BODY_SIZE + 1.))
				.line_height(typography::text_size(18.))
				.font_weight(FontWeight::MEDIUM)
				.text_color(ui_theme::rgb(TEXT))
				.child(title),
		)
		.child(
			gpui::div()
				.id("empty-list-detail")
				.role(Role::Label)
				.aria_label(detail)
				.max_w(gpui::px(340.))
				.text_size(typography::text_size(COMPACT_BODY_SIZE))
				.line_height(typography::text_size(17.))
				.text_color(ui_theme::rgb(TEXT_MUTED))
				.child(detail),
		)
}

pub(crate) fn catalog_heading(symbol: Symbol, title: impl Into<SharedString>) -> Div {
	let title = title.into();

	gpui::div()
		.flex_none()
		.flex()
		.items_center()
		.gap(gpui::px(7.))
		.pl(gpui::px(3.))
		.h(gpui::px(24.))
		.child(
			gpui::div()
				.text_color(ColorScheme::current().navigation_heading())
				.child(workspace_symbols::icon_sized(symbol, 16.)),
		)
		.child(
			gpui::div()
				.id("catalog-heading")
				.role(Role::Heading)
				.aria_level(2)
				.aria_label(title.clone())
				.text_size(typography::text_size(BODY_SIZE))
				.font_weight(FontWeight::MEDIUM)
				.child(title),
		)
}
