//! A single status initial anchors the sidebar title while the panel reveals its suffix.
use gpui::{
	App, FontWeight, IntoElement, RenderOnce, Rgba, SharedString, TextRun, Window,
	prelude::{FluentBuilder as _, InteractiveElement as _, ParentElement as _, Styled as _},
};
use unicode_segmentation::UnicodeSegmentation as _;

use crate::{
	ui_motion::{self, AgentStatusStyle, OverflowLabel, PanelReveal},
	ui_theme::{
		self, CHROME_CONTROL_SIZE, CONTROL_SIZE, NAVIGATION_TITLE_SIZE, SIDEBAR_INSET,
		SMALL_CONTROL_RADIUS, foreground::BODY, typography,
	},
};

pub(crate) enum RailIdentity {
	Project(Rgba),
	Conversation(AgentStatusStyle),
}

#[derive(IntoElement)]
pub(crate) struct RailLabel {
	pub id: String,
	pub title: String,
	pub identity: RailIdentity,
	pub reveal: PanelReveal,
	pub scroll: bool,
}
impl RenderOnce for RailLabel {
	fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
		let name = self.title.replace(['\n', '\r'], " ");
		let (initial, suffix) = split_title(&name);
		let (weight, initial_weight, ink) = match self.identity {
			RailIdentity::Project(ink) => (FontWeight::MEDIUM, FontWeight::MEDIUM, ink),
			RailIdentity::Conversation(status) => {
				let status = if status == AgentStatusStyle::Completed {
					AgentStatusStyle::Quiet
				} else {
					status
				};

				(
					FontWeight::NORMAL,
					FontWeight::SEMIBOLD,
					ui_motion::agent_state_ink(&self.id, status, window, cx),
				)
			},
		};
		let initial: SharedString = initial.to_owned().into();
		let size = typography::text_size(NAVIGATION_TITLE_SIZE);
		let mut font = window.text_style().font();

		font.weight = initial_weight;

		let run = TextRun {
			len: initial.len(),
			font,
			color: window.text_style().color,
			background_color: None,
			underline: None,
			strikethrough: None,
		};
		let width =
			f32::from(window.text_system().shape_line(initial.clone(), size, &[run], None).width);
		let centered = ((CONTROL_SIZE - width) * 0.5).max(0.);
		let rail = 1. - self.reveal.progress;
		let root_id = format!("label-{}", self.id);
		let glyph_id = format!("initial-{}", self.id);

		gpui::div()
			.debug_selector(move || root_id.clone())
			.relative()
			.flex_1()
			.min_w_0()
			.h_full()
			.ml(gpui::px(centered))
			.flex()
			.items_center()
			.text_size(size)
			.font_weight(weight)
			.text_color(ui_theme::rgb(BODY))
			.when(matches!(self.identity, RailIdentity::Project(_)) && rail > 0., |row| {
				row.child(
					gpui::div()
						.absolute()
						.left(gpui::px((width - CHROME_CONTROL_SIZE) * 0.5))
						.top(gpui::px((CONTROL_SIZE - CHROME_CONTROL_SIZE) * 0.5))
						.size(gpui::px(CHROME_CONTROL_SIZE))
						.rounded(gpui::px(SMALL_CONTROL_RADIUS))
						.bg(ink.opacity(0.12 * rail)),
				)
			})
			.child(
				gpui::div()
					.debug_selector(move || glyph_id.clone())
					.w(gpui::px(width))
					.flex_none()
					.whitespace_nowrap()
					.text_color(ink)
					.font_weight(initial_weight)
					.child(initial),
			)
			.when(self.reveal.expanded && !suffix.is_empty(), |row| {
				let text: SharedString = suffix.to_owned().into();
				let suffix = if self.scroll && self.reveal.progress == 1. && !super::reduced() {
					OverflowLabel {
						id: SharedString::from(format!("suffix-{}", self.id)).into(),
						text,
					}
					.into_any_element()
				} else {
					gpui::div().w_full().truncate().child(text).into_any_element()
				};
				let suffix_id = format!("suffix-{}", self.id);

				row.child(
					gpui::div()
						.debug_selector(move || suffix_id.clone())
						.flex_1()
						.min_w_0()
						.overflow_hidden()
						.child(self.reveal.viewport.clip(SIDEBAR_INSET + centered * rail, suffix)),
				)
			})
	}
}

fn split_title(label: &str) -> (&str, &str) {
	let text = label.trim_start();

	text.graphemes(true).next().map_or(("?", ""), |g| text.split_at(g.len()))
}

#[cfg(test)]
mod tests {
	#[test]
	fn compact_initial_preserves_complete_unicode_characters() {
		for (label, split) in [
			("  Decodex", ("D", "ecodex")),
			("研发计划", ("研", "发计划")),
			("e\u{301}lan", ("e\u{301}", "lan")),
			("👨‍👩‍👧‍👦 Family", ("👨‍👩‍👧‍👦", " Family")),
			("A", ("A", "")),
			("", ("?", "")),
		] {
			assert_eq!(super::split_title(label), split);
		}
	}
}
