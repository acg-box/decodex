//! Shared row selection for the conversation catalogs.
use std::collections::BTreeSet;

use gpui::{
	App, Context, Div, FontWeight, RenderOnce, Role, SharedString, Stateful, Toggled, Window,
	prelude::{
		InteractiveElement as _, ParentElement as _, StatefulInteractiveElement as _, Styled as _,
	},
};

use crate::{
	shell::{
		agent_surface::catalog_browser::{AgentSurface, ROW_GAP},
		workspace_symbols::{self, Symbol},
	},
	ui_motion,
	ui_theme::{
		self, ACCENT, BODY_SIZE, CHROME_CONTROL_SIZE, CONTROL_LABEL_SIZE, HOVER_FILL, PRESSED_FILL,
		TEXT_MUTED, typography,
	},
};

const CHECK_SIZE: f32 = 14.;

#[derive(Default)]
pub(in crate::shell::agent_surface) struct Selection {
	pub(in crate::shell::agent_surface) ids: BTreeSet<String>,
	pub(in crate::shell::agent_surface) editing: bool,
	anchor: Option<String>,
}
impl Selection {
	pub(in crate::shell::agent_surface) fn set(&mut self, ids: BTreeSet<String>) {
		self.editing = true;
		self.ids = ids;
		self.anchor = None;
	}

	pub(in crate::shell::agent_surface) fn toggle<'a>(
		&mut self,
		order: impl Iterator<Item = &'a str> + Clone,
		id: &str,
		extend: bool,
	) {
		self.editing = true;

		if extend
			&& !self.ids.is_empty()
			&& let Some(from) =
				self.anchor.as_deref().and_then(|a| order.clone().position(|i| i == a))
			&& let Some(to) = order.clone().position(|i| i == id)
		{
			self.ids
				.extend(order.skip(from.min(to)).take(from.abs_diff(to) + 1).map(str::to_owned));

			return;
		}

		self.anchor = Some(id.to_owned());

		if !self.ids.remove(id) {
			self.ids.insert(id.to_owned());
		}
	}
}

#[derive(gpui::IntoElement)]
pub(in crate::shell::agent_surface) struct LeadingCheck {
	pub(in crate::shell::agent_surface) id: String,
	pub(in crate::shell::agent_surface) selecting: bool,
	pub(in crate::shell::agent_surface) checked: bool,
}
impl RenderOnce for LeadingCheck {
	fn render(self, window: &mut Window, cx: &mut App) -> impl gpui::prelude::IntoElement {
		let progress =
			ui_motion::value("catalog-selection-mode", f32::from(self.selecting), window, cx);

		gpui::div()
			.flex_none()
			.w(gpui::px((CHECK_SIZE + ROW_GAP) * progress))
			.h(gpui::px(CHECK_SIZE))
			.overflow_hidden()
			.opacity(progress)
			.child(SelectionMark { id: self.id, selected: self.checked, symbol: Symbol::Confirm })
	}
}

#[derive(gpui::IntoElement)]
struct SelectAllLabel {
	id: &'static str,
	all: bool,
}
impl RenderOnce for SelectAllLabel {
	fn render(self, window: &mut Window, cx: &mut App) -> impl gpui::IntoElement {
		let blend = ui_motion::value(
			SharedString::from(format!("{}-label", self.id)),
			f32::from(self.all),
			window,
			cx,
		);

		// The longer label always supplies the intrinsic width. Both share the same baseline.
		gpui::div()
			.relative()
			.flex_none()
			.child(gpui::div().opacity(blend).child("Deselect all"))
			.child(gpui::div().absolute().top_0().left_0().opacity(1. - blend).child("Select all"))
	}
}

#[derive(gpui::IntoElement)]
struct SelectionMark {
	id: String,
	selected: bool,
	symbol: Symbol,
}
impl RenderOnce for SelectionMark {
	fn render(self, window: &mut Window, cx: &mut App) -> impl gpui::prelude::IntoElement {
		let progress = ui_motion::value(
			SharedString::from(format!("{}-check", self.id)),
			f32::from(self.selected),
			window,
			cx,
		);

		gpui::div()
			.flex_none()
			.size(gpui::px(CHECK_SIZE))
			.rounded(gpui::px(3.))
			.border_1()
			.border_color(
				ui_theme::rgb(TEXT_MUTED)
					.opacity(0.65)
					.blend(ui_theme::rgb(ACCENT).opacity(progress)),
			)
			.bg(ui_theme::rgb(ACCENT).opacity(0.17 * progress))
			.flex()
			.items_center()
			.justify_center()
			.child(
				gpui::div()
					.opacity(progress)
					.text_color(ui_theme::rgb(ACCENT))
					.child(workspace_symbols::icon_sized(self.symbol, 11.)),
			)
	}
}

pub(in crate::shell::agent_surface) fn checkbox(
	id: String,
	label: String,
	checked: bool,
	mixed: bool,
) -> Stateful<Div> {
	gpui::div()
		.id(SharedString::from(id.clone()))
		.debug_selector({
			let id = id.clone();

			move || id.clone()
		})
		.role(Role::CheckBox)
		.aria_label(label)
		.tab_index(0)
		.aria_toggled(if mixed {
			Toggled::Mixed
		} else if checked {
			Toggled::True
		} else {
			Toggled::False
		})
		.flex_none()
		.size(gpui::px(CHROME_CONTROL_SIZE))
		.flex()
		.items_center()
		.justify_center()
		.cursor_pointer()
		.rounded(gpui::px(4.))
		.focus_visible(|d| d.bg(ui_theme::rgba(HOVER_FILL)))
		.child(SelectionMark {
			id,
			selected: checked || mixed,
			symbol: if mixed { Symbol::Minus } else { Symbol::Confirm },
		})
}

pub(in crate::shell::agent_surface) fn select_all_button(
	id: &'static str,
	all: bool,
	mixed: bool,
) -> Stateful<Div> {
	checkbox(
		id.into(),
		if all { "Deselect all" } else { "Select all matching conversations" }.into(),
		all,
		mixed,
	)
	.w_auto()
	.gap_1()
	.px_1()
	.hover(|d| d.bg(ui_theme::rgba(HOVER_FILL)))
	.active(|d| d.bg(ui_theme::rgba(PRESSED_FILL)))
	.text_size(typography::text_size(CONTROL_LABEL_SIZE))
	.child(SelectAllLabel { id, all })
}

pub(in crate::shell::agent_surface) fn heading(
	id: &'static str,
	title: String,
	cx: &Context<AgentSurface>,
	exit: impl Fn(&mut AgentSurface, &mut Window, &mut Context<AgentSurface>) + 'static,
) -> Div {
	gpui::div()
		.flex()
		.min_w_0()
		.items_center()
		.gap_1()
		.child(super::quick_action(
			id.into(),
			Symbol::ChevronLeft,
			"Exit selection".into(),
			cx,
			exit,
		))
		.child(
			gpui::div()
				.id(SharedString::from(format!("{id}-count")))
				.role(Role::Heading)
				.aria_label(title.clone())
				.min_w_0()
				.truncate()
				.text_size(typography::text_size(BODY_SIZE))
				.font_weight(FontWeight::MEDIUM)
				.child(title),
		)
}
