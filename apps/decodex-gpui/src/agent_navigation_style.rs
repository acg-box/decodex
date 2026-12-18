//! Semantic ink for global navigation destinations.
use gpui::Rgba;

use crate::shell::agent_surface::navigation_sidebar::{model::Section, ui_theme::ColorScheme};

pub(super) fn section_color(section: Section) -> Rgba {
	let slot = match section {
		Section::Pin => 3,
		Section::Assistant => 0,
		Section::Projects => 1,
		Section::Chats => 2,
	};

	ColorScheme::current().navigation_slot(slot)
}
