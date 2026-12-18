//! Color completed, bounded snippets. Keep the cache keyed by source during streaming.
use std::{cell::RefCell, collections::VecDeque, ops::Range, sync::OnceLock};

use gpui::{HighlightStyle, Rgba};
use syntect::{
	easy::HighlightLines, highlighting::ThemeSet, parsing::SyntaxSet, util::LinesWithEndings,
};

thread_local! {
	static SNIPPETS: RefCell<VecDeque<Snippet>> = const { RefCell::new(VecDeque::new()) };
}

type Styles = Vec<(Range<usize>, HighlightStyle)>;

const MAX_CODE_BYTES: usize = 8 * 1_024;
const MAX_LINE_BYTES: usize = 2 * 1_024;
const MAX_SNIPPETS: usize = 64;

#[derive(Clone, Copy, PartialEq)]
pub(super) struct Palette {
	pub light: bool,
	pub foreground: Rgba,
	pub background: Rgba,
}

struct Snippet {
	language: String,
	source: String,
	palette: Palette,
	styles: Styles,
}

pub(super) fn styles(language: &str, source: &str, palette: Palette) -> Styles {
	if source.len() > MAX_CODE_BYTES || source.lines().any(|line| line.len() > MAX_LINE_BYTES) {
		return Vec::new();
	}

	SNIPPETS.with_borrow_mut(|cache| {
		let cached = cache.iter().position(|snippet| {
			snippet.language == language && snippet.source == source && snippet.palette == palette
		});

		if let Some(index) = cached
			&& let Some(snippet) = cache.remove(index)
		{
			let styles = snippet.styles.clone();

			cache.push_back(snippet);

			return styles;
		}

		let styles = highlight(language, source, palette).unwrap_or_default();

		if cache.len() >= MAX_SNIPPETS {
			cache.pop_front();
		}

		cache.push_back(Snippet {
			language: language.into(),
			source: source.into(),
			palette,
			styles: styles.clone(),
		});

		styles
	})
}

fn highlight(language: &str, source: &str, palette: Palette) -> Option<Styles> {
	static SYNTAX: OnceLock<SyntaxSet> = OnceLock::new();
	static THEMES: OnceLock<ThemeSet> = OnceLock::new();

	let syntax_set = SYNTAX.get_or_init(SyntaxSet::load_defaults_newlines);
	let token = match language.to_ascii_lowercase().as_str() {
		"shell" | "bash" | "shellscript" => "sh",
		"typescript" | "ts" | "tsx" | "jsx" => "js",
		_ => language,
	};
	let syntax = syntax_set.find_syntax_by_token(token)?;
	let theme_name = if palette.light { "InspiredGitHub" } else { "base16-ocean.dark" };
	let theme = THEMES.get_or_init(ThemeSet::load_defaults).themes.get(theme_name)?;
	let mut highlighter = HighlightLines::new(syntax, theme);
	let mut offset = 0;
	let mut styles = Vec::new();

	for line in LinesWithEndings::from(source) {
		for (style, span) in highlighter.highlight_line(line, syntax_set).ok()? {
			let end = offset + span.len();
			let color = style.foreground;

			if offset < end && Some(color) != theme.settings.foreground {
				let rgb = u32::from_be_bytes([0, color.r, color.g, color.b]);

				styles.push((
					offset..end,
					HighlightStyle {
						color: Some(readable_ink(gpui::rgb(rgb), palette).into()),
						..Default::default()
					},
				));
			}

			offset = end;
		}
	}

	Some(styles)
}

fn readable_ink(ink: Rgba, palette: Palette) -> Rgba {
	// Built-in syntax colors target their own backgrounds. Adjust only colors
	// that would be hard to read on the current Decodex code surface.
	let background = luminance(palette.background);

	for weight in [0., 0.25, 0.5, 0.75] {
		let candidate = ink.blend(palette.foreground.opacity(weight));
		let ink = luminance(candidate);

		if (ink.max(background) + 0.05) / (ink.min(background) + 0.05) >= 4.5 {
			return candidate;
		}
	}

	palette.foreground
}

fn luminance(color: Rgba) -> f32 {
	let linear = |value: f32| {
		if value <= 0.04045 { value / 12.92 } else { ((value + 0.055) / 1.055).powf(2.4) }
	};

	0.2126 * linear(color.r) + 0.7152 * linear(color.g) + 0.0722 * linear(color.b)
}

#[cfg(test)]
mod tests {
	use crate::shell::agent_surface::markdown::code::highlight::{self, Palette};

	#[test]
	fn syntax_ink_keeps_subtle_light_theme_colors_readable() {
		let background = gpui::rgb(0xeaecef);
		let foreground = gpui::rgb(0x252c39);
		let green = gpui::rgb(0x63a35c);
		let ink = highlight::readable_ink(green, Palette { light: true, foreground, background });
		let ratio = (highlight::luminance(background) + 0.05) / (highlight::luminance(ink) + 0.05);

		assert!(ratio >= 4.5);
		assert_ne!(ink, foreground);
	}
}
