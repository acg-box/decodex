//! Shared catalog list, selection, and preview layout.
#[path = "agent_catalog_selection.rs"] pub(super) mod selection;

pub(super) use crate::ui_motion::Viewport;

use gpui::{
	AnyElement, App, Context, Div, Entity, FontWeight, KeyBinding, Pixels, Role, ScrollHandle,
	SharedString, Stateful, Window,
	prelude::{
		FluentBuilder, InteractiveElement, IntoElement, ParentElement, StatefulInteractiveElement,
		Styled,
	},
};

use crate::{
	shell::{
		agent_surface::{AgentSurface, ComposerInput, markdown, navigation_sidebar},
		workspace_symbols::{self, Symbol},
	},
	ui_motion::{self, HoverHint as _},
	ui_scroll::SmoothScrollArea as _,
	ui_theme::{
		self, BODY_LINE_HEIGHT, BODY_SIZE, CAPTION_LINE_HEIGHT, CAPTION_SIZE, CONTROL_LABEL_SIZE,
		CONTROL_SIZE, ColorScheme, NAVIGATION_ACTION_SIZE, NAVIGATION_SECTION_SIZE,
		NAVIGATION_TITLE_SIZE, PANEL_DIVIDER, TEXT, TEXT_MUTED, typography,
	},
};
use decodex_protocol::NativeThreadProject;

gpui::actions!(conversation_catalog, [PreviousConversation, NextConversation]);

pub(super) const ROW_INSET: f32 = 8.;
pub(super) const ROW_GAP: f32 = 4.;
pub(super) const LIST_FRACTION: f32 = 0.36;
pub(super) const DELETE_CONVERSATION_QUESTION: &str =
	"Permanently delete this conversation and any subagents?";

/// Keep each heading with its first row so scrolling indexes always count entries.
#[derive(Default)]
pub(super) struct Sections {
	previous: Option<String>,
}
impl Sections {
	pub(super) fn row(
		&mut self,
		id: &str,
		section: Option<Section<'_>>,
		row: impl IntoElement,
	) -> Div {
		let mut item = gpui::div().w_full().min_w_0().flex_none().flex().flex_col();
		let Some(section) = section else { return item.child(row) };
		let is_project_group = matches!(section, Section::Project(_) | Section::Chats);
		let (key, label, kind) = match section {
			Section::Date(day) => (day, day, "date"),
			Section::Named(label) => (label, label, "section"),
			Section::Project(p) => (
				p.id.as_str(),
				if p.name == "Chats" { "Chats (project)" } else { p.name.as_str() },
				"project",
			),
			Section::Chats => ("", "Chats", "chats"),
		};

		if self.previous.as_deref() != Some(key) {
			let heading = format!("catalog-{kind}-{id}");

			item = item.child(
				gpui::div()
					.id(SharedString::from(heading.clone()))
					.debug_selector(move || heading)
					.role(Role::Heading)
					.aria_label(label.to_owned())
					.ml(gpui::px(ROW_INSET))
					.when(self.previous.is_some(), |h| h.pt(gpui::px(8.)))
					.pb(gpui::px(3.))
					.min_w_0()
					.text_size(typography::text_size(CAPTION_SIZE))
					.line_height(typography::text_size(CAPTION_LINE_HEIGHT))
					.text_color(ui_theme::rgb(TEXT_MUTED))
					.when(is_project_group, |h| {
						h.text_size(typography::text_size(NAVIGATION_SECTION_SIZE))
							.line_height(typography::text_size(BODY_LINE_HEIGHT))
							.font_weight(FontWeight::SEMIBOLD)
							.text_color(ColorScheme::current().navigation_heading())
					})
					.child(gpui::div().min_w_0().truncate().child(label.to_owned())),
			);
			self.previous = Some(key.to_owned());
		}

		item.child(row)
	}
}

#[derive(Clone, Copy)]
pub(super) enum Section<'a> {
	Date(&'a str),
	Named(&'a str),
	Project(&'a NativeThreadProject),
	Chats,
}

pub(super) fn wide(width: Pixels) -> bool {
	width >= gpui::px(760.)
}

pub(super) fn frame(id: &'static str, viewport: &Viewport) -> Stateful<Div> {
	gpui::div()
		.id(id)
		.debug_selector(move || id.into())
		.size_full()
		.min_h_0()
		.min_w_0()
		.flex()
		.flex_col()
		.p_3()
		.gap_2()
		.relative()
		.child(gpui::div().absolute().inset_0().child(viewport.anchor()))
}

pub(super) fn conversation_row(id: String, previewed: bool) -> Stateful<Div> {
	let row = gpui::div()
		.id(SharedString::from(id.clone()))
		.debug_selector(move || id)
		.tab_index(0)
		.w_full()
		.min_w_0()
		.flex_none()
		.flex()
		.items_center()
		.px(gpui::px(ROW_INSET))
		.gap(gpui::px(ROW_GAP))
		.rounded(gpui::px(4.))
		.text_color(ui_theme::rgb(TEXT))
		.cursor_pointer();

	navigation_sidebar::conversation_row_feedback(row, false)
		.h(gpui::px(CONTROL_SIZE))
		.when(previewed, |row| row.font_weight(FontWeight::MEDIUM))
}

/// Row titles take the available width and leave actions aligned at the trailing edge.
pub(super) fn row_title() -> Div {
	gpui::div().flex_1().min_w_0().text_size(typography::text_size(NAVIGATION_TITLE_SIZE))
}

pub(super) fn scrollable_list(
	id: &'static str,
	scrollbar: &'static str,
	label: &'static str,
	content: Stateful<Div>,
	handle: &ScrollHandle,
) -> AnyElement {
	gpui::div()
		.id(id)
		.debug_selector(move || id.into())
		.size_full()
		.min_h_0()
		.min_w_0()
		.relative()
		.overflow_hidden()
		.child(
			content
				.smooth_scroll(id)
				.with_handle(handle)
				.with_overflow_hint()
				.contain_scroll()
				.with_scrollbar(scrollbar, label),
		)
		.into_any_element()
}

pub(super) fn search_toolbar(
	wide: bool,
	id: &'static str,
	field: Option<&Entity<ComposerInput>>,
) -> Div {
	gpui::div().flex_none().flex().flex_wrap().items_center().gap_2().child(
		gpui::div()
			.id(id)
			.debug_selector(move || id.into())
			.flex_1()
			.flex_basis(gpui::px(160.))
			.when(wide, |field| field.flex_none().w(gpui::relative(LIST_FRACTION)))
			.min_w_0()
			.h(gpui::px(CONTROL_SIZE))
			.children(field.cloned()),
	)
}

pub(super) fn back(
	id: &'static str,
	label: &'static str,
	cx: &mut Context<AgentSurface>,
	action: impl Fn(&mut AgentSurface, &mut Window, &mut Context<AgentSurface>) + 'static,
) -> Div {
	gpui::div().flex().child(super::catalog_action(
		ui_theme::settings_button(id, "‹ Back to list").aria_label(label),
		cx,
		action,
	))
}

pub(super) fn panes(list: Option<AnyElement>, detail: Option<AnyElement>) -> Div {
	let split = list.is_some() && detail.is_some();
	let pane = || gpui::div().h_full().min_w_0().min_h_0().flex().flex_col();

	gpui::div()
		.w_full()
		.flex_1()
		.min_h_0()
		.min_w_0()
		.flex()
		.overflow_hidden()
		.children(list.map(|content| {
			pane()
				.when(split, |p| p.flex_none().w(gpui::relative(LIST_FRACTION)))
				.when(!split, |p| p.flex_1())
				.child(content)
		}))
		.children(detail.map(|content| {
			pane()
				.flex_1()
				.when(split, |p| {
					p.ml_3().border_l_1().border_color(ui_theme::rgba(PANEL_DIVIDER)).pl_3()
				})
				.child(content)
		}))
}

pub(super) fn footer(width: Pixels) -> Div {
	gpui::div()
		.w_full()
		.min_w_0()
		.flex_none()
		.flex()
		.gap_2()
		.pt_2()
		.border_t_1()
		.border_color(ui_theme::rgba(PANEL_DIVIDER))
		.when(width >= gpui::px(550.), |bar| bar.items_center().justify_between())
		.when(width < gpui::px(550.), |bar| bar.flex_col())
}

pub(super) fn article(wide: bool, title: &str, metadata: Option<String>) -> Div {
	gpui::div()
		.debug_selector(|| "catalog-preview-article".into())
		.w_full()
		.min_w_0()
		.flex_none()
		.my_auto()
		.py_2()
		.flex()
		.flex_col()
		.gap_3()
		.when(wide, |p| p.pl_2().pr(gpui::px(CONTROL_SIZE)))
		.child(
			gpui::div()
				.id("conversation-title")
				.debug_selector(|| "catalog-preview-title".into())
				.role(Role::Heading)
				.aria_label(title.to_owned())
				.min_w_0()
				.flex_none()
				.text_size(typography::text_size(BODY_SIZE + 2.))
				.font_weight(FontWeight::SEMIBOLD)
				.child(title.to_owned()),
		)
		.children(metadata.map(super::muted))
}

pub(super) fn reader(
	id: &'static str,
	scroll_label: &'static str,
	key: String,
	article: Div,
	viewport: &Viewport,
) -> AnyElement {
	reader_content(id, scroll_label, key, viewport.center_short_content(article), None)
}

pub(super) fn top_reader(
	id: &'static str,
	scroll_label: &'static str,
	key: String,
	article: Div,
	handle: &ScrollHandle,
) -> AnyElement {
	reader_content(id, scroll_label, key, article.my_0().into_any_element(), Some(handle))
}

pub(super) fn selection_deletion_notice(count: usize) -> Stateful<Div> {
	let message = if count == 1 {
		"Permanently delete the selected conversation and any subagents?".to_owned()
	} else {
		format!("Permanently delete {count} selected conversations and any subagents?")
	};

	ui_theme::settings_description(message.clone())
		.id("selection-deletion-notice")
		.debug_selector(|| "selection-deletion-notice".into())
		.role(Role::Label)
		.aria_label(message)
}

pub(super) fn quick_action(
	id: String,
	symbol: Symbol,
	label: String,
	cx: &Context<AgentSurface>,
	action: impl Fn(&mut AgentSurface, &mut Window, &mut Context<AgentSurface>) + 'static,
) -> AnyElement {
	super::catalog_action(
		ui_theme::inline_icon_button(id, label.clone())
			.hover_hint(label)
			.child(workspace_symbols::icon_sized(symbol, NAVIGATION_ACTION_SIZE)),
		cx,
		action,
	)
}

/// Use scoped actions so that the search editor can pass arrow keys to its result list.
pub(super) fn navigation(
	view: Stateful<Div>,
	cx: &Context<AgentSurface>,
	step: fn(&mut AgentSurface, bool, &mut Window, &mut Context<AgentSurface>),
) -> Stateful<Div> {
	view.key_context("CatalogResults")
		.on_action(
			cx.listener(move |s, _: &PreviousConversation, window, cx| step(s, false, window, cx)),
		)
		.on_action(
			cx.listener(move |s, _: &NextConversation, window, cx| step(s, true, window, cx)),
		)
}

pub(super) fn adjacent(forward: bool, current: Option<usize>, count: usize) -> Option<usize> {
	(count > 0).then(|| match (current, forward) {
		(None, _) => 0,
		(Some(i), true) => (i + 1).min(count - 1),
		(Some(i), false) => i.saturating_sub(1),
	})
}

pub(super) fn thread_identifier(thread: &str) -> impl IntoElement {
	gpui::div()
		.id(SharedString::from(format!("catalog-meta-{thread}")))
		.min_w_0()
		.flex()
		.items_center()
		.gap_1()
		.text_size(typography::text_size(CONTROL_LABEL_SIZE))
		.text_color(ui_theme::rgb(TEXT_MUTED))
		.child(gpui::div().flex_none().child("Thread ID"))
		.child(
			gpui::div()
				.id("thread-id-value")
				.debug_selector(|| "catalog-thread-id".into())
				.role(Role::Label)
				.aria_label(format!("Thread ID {thread}"))
				.min_w_0()
				.font_family(typography::code_family())
				.text_size(typography::code_size(CONTROL_LABEL_SIZE))
				.child(thread.to_owned()),
		)
		.child(markdown::copy_button("catalog-copy-id", "Copy thread ID", thread.to_owned()))
}

pub(crate) fn bind_keys(cx: &mut App) {
	for context in [Some("CatalogResults"), Some("CatalogResults > ComposerInput")] {
		cx.bind_keys([
			KeyBinding::new("up", PreviousConversation, context),
			KeyBinding::new("down", NextConversation, context),
		]);
	}
}

fn reader_content(
	id: &'static str,
	scroll_label: &'static str,
	key: String,
	content: AnyElement,
	handle: Option<&ScrollHandle>,
) -> AnyElement {
	let reader = gpui::div()
		.id("catalog-reader")
		.size_full()
		.min_h_0()
		.min_w_0()
		.flex()
		.flex_col()
		.child(content)
		.smooth_scroll(format!("catalog-detail-{key}"))
		.when_some(handle, |scroll, handle| scroll.with_handle(handle))
		.contain_scroll()
		.with_scrollbar("catalog-detail-scrollbar", scroll_label);

	gpui::div()
		.id(id)
		.debug_selector(move || id.into())
		.flex_1()
		.min_h_0()
		.min_w_0()
		.child(ui_motion::arrival(key, reader).starting_opacity(0.7))
		.into_any_element()
}
