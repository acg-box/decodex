use crate::{
	shell::workspace_symbols::{self, Symbol},
	ui_theme,
	ui_theme::typography,
};
use gpui::{
	Div, FontWeight, Role, SharedString, div,
	prelude::{InteractiveElement, ParentElement, StatefulInteractiveElement, Styled},
	px,
};

pub(crate) fn centered() -> Div {
	div().w_full().flex().flex_col().items_center().justify_center().text_center()
}

/// Center a list placeholder and any recovery actions in its available space.
pub(crate) fn list_state(symbol: Symbol, title: &'static str, detail: &'static str) -> Div {
	centered()
		.flex_1()
		.px(px(12.))
		.py(px(12.))
		.gap(px(3.))
		.child(
			div()
				.mb(px(3.))
				.text_color(ui_theme::ColorScheme::current().navigation_heading())
				.child(workspace_symbols::icon_sized(symbol, 24.)),
		)
		.child(
			div()
				.id("empty-list-title")
				.debug_selector(|| "empty-list-title".into())
				.role(Role::Heading)
				.aria_level(3)
				.aria_label(title)
				.text_size(typography::text_size(ui_theme::BODY_SIZE + 1.))
				.line_height(typography::text_size(18.))
				.font_weight(FontWeight::MEDIUM)
				.text_color(ui_theme::rgb(ui_theme::TEXT))
				.child(title),
		)
		.child(
			div()
				.id("empty-list-detail")
				.role(Role::Label)
				.aria_label(detail)
				.max_w(px(340.))
				.text_size(typography::text_size(ui_theme::COMPACT_BODY_SIZE))
				.line_height(typography::text_size(17.))
				.text_color(ui_theme::rgb(ui_theme::TEXT_MUTED))
				.child(detail),
		)
}

pub(crate) fn catalog_heading(symbol: Symbol, title: impl Into<SharedString>) -> Div {
	let title = title.into();
	div()
		.flex_none()
		.flex()
		.items_center()
		.gap(px(7.))
		.pl(px(3.))
		.h(px(24.))
		.child(
			div()
				.text_color(ui_theme::ColorScheme::current().navigation_heading())
				.child(workspace_symbols::icon_sized(symbol, 16.)),
		)
		.child(
			div()
				.id("catalog-heading")
				.role(Role::Heading)
				.aria_level(2)
				.aria_label(title.clone())
				.text_size(typography::text_size(ui_theme::BODY_SIZE))
				.font_weight(FontWeight::MEDIUM)
				.child(title),
		)
}
