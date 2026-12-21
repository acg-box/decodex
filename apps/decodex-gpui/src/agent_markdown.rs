//! Native Markdown presentation; HTML is text and remote images are not fetched.
#[path = "agent_markdown_cache.rs"] mod cache;
#[path = "agent_clipboard.rs"] mod clipboard;
#[path = "agent_markdown_code.rs"] mod code;
#[path = "agent_code_comments.rs"] mod code_comments;
#[path = "agent_markdown_scroll.rs"] mod markdown_scroll;
#[path = "agent_math.rs"] mod math;
#[path = "agent_mermaid.rs"] mod mermaid;
#[path = "agent_mermaid_view.rs"] mod mermaid_view;

use std::{
	cell::{OnceCell, RefCell},
	collections::HashMap,
	mem,
	ops::Range,
	path::PathBuf,
	rc::Rc,
	slice,
	sync::{Arc, OnceLock},
	time::Duration,
};

use NodeContent::Block;
use gpui::{
	AnyElement, App, Div, FontStyle, HighlightStyle, KeyDownEvent, Pixels, RenderOnce, Role,
	ScrollHandle, StrikethroughStyle, TextStyle, WindowTextSystem,
};
use pulldown_cmark::{Alignment, CodeBlockKind, Event, Options, Parser, Tag, TagEnd};
use ui_theme::{
	BLUE, LINE_STRONG, TEXT_MUTED,
	foreground::{BODY, PRIMARY, READING_LINE_HEIGHT, READING_SIZE},
	material::Surface,
	typography,
};
use unicode_segmentation::UnicodeSegmentation;

#[cfg(test)] use crate::shell::agent_surface::ClipboardItem;
use crate::{
	shell::{
		agent_surface::{
			FluentBuilder, FontWeight, InteractiveElement, IntoElement, ParentElement,
			SharedString, StatefulInteractiveElement, Styled, Window, selectable_text,
			selectable_text::{AskSelection, SelectableText},
			ui_theme,
			ui_theme::{ACCENT, ColorScheme},
		},
		workspace_symbols::{self, Symbol},
	},
	ui_motion::{self, HoverHint as _, SmoothControl as _},
};
use markdown_scroll::OVERFLOW_THRESHOLD;
use math::MathMarkdown;

type Highlights = Vec<(Range<usize>, HighlightStyle)>;

const SURFACE_RADIUS: Pixels = gpui::px(9.);
const TABLE_PANE_INSET: Pixels = gpui::px(4.);
const TABLE_CELL_INSET: Pixels = gpui::px(9.);
const TABLE_EDGE_INSET: Pixels = gpui::px(8.);
const CODE_BLOCK_GAP: Pixels = gpui::px(18.);

#[derive(Clone, Debug)]
enum Kind {
	Paragraph,
	Heading(u8),
	List(Option<u64>),
	Item,
	Quote,
	Code { language: Option<String>, closed: bool },
	Mermaid { fence: Range<usize>, content_end: usize, geometry: Arc<OnceLock<(f32, f32)>> },
	Table(Vec<Alignment>),
	Row(bool),
	Cell,
	Strong,
	Emphasis,
	Strike,
	InlineCode,
	Math { source: String, display: bool },
	Link(String),
	Group,
}

#[derive(Clone, Debug)]
enum NodeContent {
	Text(String),
	Block(Kind, Vec<Node>),
	Rule,
}

#[derive(Clone, Copy, Eq, PartialEq)]
enum FenceRole {
	Code,
	Plain,
	Output,
}

enum MessageKind {
	Reply,
	User,
	Other,
}

#[derive(Clone, Debug)]
struct Node {
	content: NodeContent,
	source: Option<Range<usize>>,
}
impl Node {
	fn text(text: String) -> Self {
		Self { content: NodeContent::Text(text), source: None }
	}

	fn block(kind: Kind, children: Vec<Self>) -> Self {
		Self { content: NodeContent::Block(kind, children), source: None }
	}

	fn located(mut self, source: Range<usize>) -> Self {
		self.source = Some(source);

		self
	}
}

#[derive(Default)]
struct Inline {
	text: String,
	highlights: Highlights,
	code_spans: Vec<Range<usize>>,
	links: Vec<(Range<usize>, String)>,
	sources: Vec<(Range<usize>, Range<usize>)>,
}

#[derive(gpui::IntoElement)]
struct CopyButton {
	key: String,
	label: &'static str,
	text: String,
}
impl RenderOnce for CopyButton {
	fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
		let state = window.use_keyed_state(
			SharedString::from(format!("copy-state-{}", self.key)),
			cx,
			|_, _| None::<std::time::Instant>,
		);
		let copied = state.read(cx).is_some_and(|at| at.elapsed() < Duration::from_millis(1_200));

		if copied {
			ui_motion::request_frame(window, cx);
		}

		let click_state = state.clone();
		let click_text = self.text.clone();
		let label = if copied { "Copied" } else { self.label };

		ui_theme::inline_icon_button(self.key, label)
			.hover_hint(label)
			.on_click(move |_, _, cx| {
				clipboard::copy(click_text.clone(), false, cx);

				click_state.update(cx, |s, cx| {
					*s = Some(std::time::Instant::now());

					cx.notify();
				});
			})
			.on_key_down(move |event: &KeyDownEvent, _, cx| {
				if ["enter", "space"].contains(&event.keystroke.key.as_str()) {
					clipboard::copy(self.text.clone(), false, cx);

					state.update(cx, |s, cx| {
						*s = Some(std::time::Instant::now());

						cx.notify();
					});

					cx.stop_propagation();
				}
			})
			.child(
				gpui::div()
					.flex()
					.when(copied, |glyph| glyph.text_color(ui_theme::rgb(BLUE)))
					.child(workspace_symbols::icon_sized(
						if copied { Symbol::Confirm } else { Symbol::Copy },
						14.,
					)),
			)
			.smooth()
	}
}

struct TableRow {
	key: String,
	header: bool,
	cells: Vec<TableCell>,
}

struct TableCell {
	text: SharedString,
	code_spans: Vec<Range<usize>>,
	element: AnyElement,
}
impl TableCell {
	fn widths(
		&self,
		style: &TextStyle,
		system: &WindowTextSystem,
		size: Pixels,
		code_family: &SharedString,
		padding: Pixels,
	) -> (Pixels, Pixels) {
		let mut runs = Vec::new();
		let mut longest = gpui::px(0.);
		let mut measure = |text: &str, code: bool| {
			if text.is_empty() {
				return;
			}

			let mut run = style.to_run(text.len());

			if code {
				run.font.family = code_family.clone();
			}

			let mut measure_word = |word: &str| {
				let mut word_run = run.clone();

				word_run.len = word.len();

				let width = system.shape_line(word.into(), size, &[word_run], None).width;

				longest = longest.max(width);
			};

			if code {
				text.split_whitespace().for_each(&mut measure_word);
			} else {
				text.unicode_words().for_each(&mut measure_word);
			}

			runs.push(run);
		};
		let mut start = 0;

		for span in &self.code_spans {
			measure(&self.text[start..span.start], false);
			measure(&self.text[span.clone()], true);

			start = span.end;
		}

		measure(&self.text[start..], false);

		// Long unbroken text can wrap without setting the width of the entire table.
		let minimum = longest.min(size * 12.).ceil() + padding + gpui::px(1.);
		let measured = system.shape_line(self.text.clone(), size, &runs, None).width.ceil();
		let preferred = (measured.min(size * 34.) + padding).max(minimum);

		(minimum, preferred)
	}
}

#[derive(IntoElement)]
struct MarkdownTable {
	key: String,
	alignments: Vec<Alignment>,
	rows: Vec<TableRow>,
}
impl MarkdownTable {
	fn column_widths(&self, window: &Window) -> Vec<(Pixels, Pixels)> {
		let column_count = self.alignments.len();
		let mut widths: Vec<_> = (0..column_count)
			.map(|i| {
				let (leading, trailing) = table_cell_insets(i, column_count);
				let empty = leading + trailing;

				(empty, empty)
			})
			.collect();
		let style = window.text_style();
		let size = style.font_size.to_pixels(window.rem_size());
		let system = window.text_system();
		let code_family = typography::code_family();

		for row in &self.rows {
			let mut cell_style = style.clone();

			if row.header {
				cell_style.font_weight = FontWeight::SEMIBOLD;
			}

			for (i, (cell, (minimum, preferred))) in row.cells.iter().zip(&mut widths).enumerate() {
				if cell.text.is_empty() {
					continue;
				}

				let (leading, trailing) = table_cell_insets(i, column_count);
				let (cell_min, cell_preferred) =
					cell.widths(&cell_style, system, size, &code_family, leading + trailing);

				*minimum = (*minimum).max(cell_min);
				*preferred = (*preferred).max(cell_preferred);
			}
		}

		widths
	}
}

impl RenderOnce for MarkdownTable {
	fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
		let widths = self.column_widths(window);
		let column_count = widths.len();
		let minimum_width: Pixels = widths.iter().map(|(minimum, _)| *minimum).sum();
		let preferred_width: Pixels = widths.iter().map(|(_, preferred)| *preferred).sum();
		let row_count = self.rows.len();
		let rule = ui_theme::rgb(TEXT_MUTED);
		let table_id = format!("table-{}", self.key);
		let viewport_id = SharedString::from(format!("table-viewport-{}", self.key));
		let scroll = window
			.use_keyed_state(viewport_id.clone(), cx, |_, _| ScrollHandle::new())
			.read(cx)
			.clone();
		let overflows = scroll.max_offset().x > OVERFLOW_THRESHOLD;
		let rows = gpui::div()
			.id(viewport_id)
			.w_full()
			.min_w_0()
			.flex()
			.flex_col()
			.overflow_x_scroll()
			.restrict_scroll_to_axis()
			.track_scroll(&scroll)
			.children(self.rows.into_iter().enumerate().map(
				|(index, TableRow { key, header, cells })| {
					gpui::div()
						.id(format!("row-{key}"))
						.role(Role::Row)
						.aria_row_index(index)
						.flex()
						.w_full()
						.min_w(minimum_width)
						.items_stretch()
						.when(!header && index > 1, |row| {
							row.border_t_1().border_color(rule.opacity(0.11))
						})
						.when(header, |row| {
							row.rounded(gpui::px(5.))
								.bg(rule.opacity(0.09))
								.font_weight(FontWeight::SEMIBOLD)
								.text_color(ui_theme::rgb(PRIMARY))
						})
						.children(cells.into_iter().zip(&widths).enumerate().map(
							|(i, (cell, (minimum, preferred)))| {
								let cell_id = format!("cell-{key}-{i}");
								let (leading, trailing) = table_cell_insets(i, column_count);

								gpui::div()
									.id(cell_id.clone())
									.debug_selector(move || cell_id.clone())
									.role(if header { Role::ColumnHeader } else { Role::Cell })
									.aria_column_index(i)
									.w(*preferred)
									.when(i + 1 == column_count, |cell| cell.flex_grow(1.))
									.flex_shrink_1()
									.min_w(*minimum)
									.flex()
									.items_start()
									.pl(leading)
									.pr(trailing)
									.py(gpui::px(5.))
									.map(|column| match self.alignments.get(i) {
										Some(Alignment::Center) => column.justify_center(),
										Some(Alignment::Right) => column.justify_end(),
										_ => column,
									})
									// Move the text bounds so hit testing follows the painted text.
									.child(gpui::div().min_w_0().max_w_full().child(cell.element))
							},
						))
				},
			));

		gpui::div()
			.w(preferred_width + TABLE_PANE_INSET * 2. + gpui::px(2.))
			.max_w_full()
			.min_w_0()
			.relative()
			.rounded(SURFACE_RADIUS)
			.border_1()
			.border_color(rule.opacity(0.16))
			.bg(rule.opacity(0.025))
			.p(TABLE_PANE_INSET)
			.child(rows)
			.when(overflows, |table| {
				table.pb(TABLE_PANE_INSET + gpui::px(7.)).child(
					markdown_scroll::horizontal_scrollbar(
						format!("table-scrollbar-{}", self.key),
						scroll.clone(),
						TABLE_PANE_INSET + TABLE_EDGE_INSET,
						"Scroll table horizontally",
						window.current_view(),
					),
				)
			})
			.on_children_prepainted(move |_, window, _| {
				if overflows != (scroll.max_offset().x > OVERFLOW_THRESHOLD) {
					window.request_animation_frame();
				}
			})
			.id(table_id.clone())
			.debug_selector(move || table_id.clone())
			.role(Role::Table)
			.aria_row_count(row_count)
			.aria_column_count(column_count)
	}
}

/// A linked thumbnail uses its enclosing link for both navigation and citations.
pub(super) fn referenced_files(source: &str) -> impl Iterator<Item = PathBuf> {
	fn collect(nodes: &[Node], files: &mut Vec<PathBuf>) {
		for node in nodes {
			match &node.content {
				NodeContent::Block(Kind::Link(target), _) =>
					files.extend(decodex_protocol::local_markdown_path(target)),
				NodeContent::Block(_, children) => collect(children, files),
				_ => {},
			}
		}
	}

	let document = cache::document(source);
	let mut files = Vec::new();

	collect(message_nodes(&document, false), &mut files);

	files.into_iter()
}

pub(super) fn copy_button(key: &str, label: &'static str, text: String) -> AnyElement {
	CopyButton { key: key.into(), label, text }.into_any_element()
}

/// Keep the first content paragraph, skipping headings and introductory labels.
pub(super) fn first_paragraph(source: &str) -> String {
	let mut paragraph = String::new();
	let mut fallback = String::new();

	for event in Parser::new_ext(source, Options::ENABLE_TABLES) {
		match event {
			Event::Text(text) | Event::Code(text) => paragraph.push_str(&text),
			Event::SoftBreak | Event::HardBreak => paragraph.push(' '),
			Event::End(TagEnd::Heading(_)) => {
				fallback = mem::take(&mut paragraph);
			},
			Event::End(TagEnd::Paragraph | TagEnd::Item | TagEnd::CodeBlock) => {
				if paragraph.trim().is_empty() {
					continue;
				}
				if paragraph.trim_end().ends_with(':') {
					fallback = mem::take(&mut paragraph);
				} else {
					break;
				}
			},
			_ => {},
		}
	}

	if paragraph.trim().is_empty() {
		paragraph = fallback;
	}

	paragraph.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Omit a plain opening line already displayed as the conversation heading.
pub(super) fn after_repeated_title<'a>(source: &'a str, title: &str) -> &'a str {
	let mut events =
		Parser::new_ext(source, Options::ENABLE_TABLES | Options::ENABLE_STRIKETHROUGH)
			.into_offset_iter();

	if matches!(events.next(), Some((Event::Start(Tag::Paragraph | Tag::Heading { .. }), _)))
		&& let Some((Event::Text(line), _)) = events.next()
		&& (line.as_ref() == title || source.lines().next() == Some(title))
		&& let Some((
			Event::SoftBreak
			| Event::HardBreak
			| Event::End(TagEnd::Paragraph | TagEnd::Heading(_)),
			end,
		)) = events.next()
	{
		return source[end.end..].trim_start_matches(['\r', '\n']);
	}

	source
}

pub(super) fn report_excerpt(text: &str) -> String {
	let plain = first_paragraph(text);
	let mut chars = plain.chars();
	let excerpt: String = chars.by_ref().take(240).collect();

	if chars.next().is_none() {
		return excerpt;
	}

	// Prefer a complete sentence when the next one would not fit.
	let end = UnicodeSegmentation::split_sentence_bound_indices(plain.as_str())
		.map(|(start, sentence)| start + sentence.len())
		.take_while(|end| *end <= excerpt.len())
		.last();
	let visible = end.map_or(excerpt.as_str(), |end| &plain[..end]);

	format!("{}…", visible.trim_end())
}

pub(super) fn plain_text(text: &str) -> String {
	cache::document(text).plain.get_or_init(|| parse_plain_text(text)).clone()
}

/// Render excerpt text from its complete Markdown context before clipping it.
pub(super) fn match_prose(text: &str, matched: &Range<usize>) -> Option<(String, Highlights)> {
	let document = cache::document(text);
	let nodes = document.nodes.get_or_init(|| parse(text));
	let mut inline = Inline::default();

	append_prose(
		match_inline_nodes(nodes, matched)?,
		HighlightStyle::default(),
		None,
		false,
		&mut inline,
	);

	Some((inline.text, inline.highlights))
}

/// Text fallback for the observed weather widget. Keep the stored source intact.
/// Full snapshots are parsed, including incomplete streaming/reveal prefixes.
pub(super) fn response_text(text: &str) -> String {
	const PREFIXES: [&str; 2] = ["\u{e200}weather\u{e202}", "\u{e200}forecast\u{e202}"];

	if !text.contains('\u{e200}') {
		return text.into();
	}

	let mut code = Vec::new();

	for (event, range) in Parser::new(text).into_offset_iter() {
		if matches!(event, Event::Code(_) | Event::Start(Tag::CodeBlock(_))) {
			code.push(range);
		}
	}

	let mut out = String::with_capacity(text.len());
	let mut cursor = 0;

	for (start, _) in text.match_indices('\u{e200}') {
		if start < cursor || code.iter().any(|range| range.contains(&start)) {
			continue;
		}

		let tail = &text[start..];
		let end = if let Some(prefix) = PREFIXES.iter().find(|prefix| tail.starts_with(**prefix)) {
			let payload = &tail[prefix.len()..];

			if let Some(end) = payload.find('\u{e201}') {
				let reference = &payload[..end];

				if reference.is_empty()
					|| !reference.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
				{
					continue;
				}

				start + prefix.len() + end + '\u{e201}'.len_utf8()
			} else if payload.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
				text.len()
			} else {
				continue;
			}
		} else if PREFIXES.iter().any(|prefix| prefix.starts_with(tail)) {
			text.len()
		} else {
			continue;
		};

		out.push_str(&text[cursor..start]);

		cursor = end;
	}

	out.push_str(&text[cursor..]);

	out.trim_end().into()
}

pub(super) fn render_process(text: &str, key: &str) -> AnyElement {
	let document = cache::document(text);
	let mut selection = selectable_text::Document::markdown(document.source.clone());
	let nodes = document.nodes.get_or_init(|| parse(text));
	let content = gpui::div()
		.w_full()
		.min_w_0()
		.flex()
		.flex_col()
		.font_family(typography::text_family())
		.text_size(typography::text_size(12.))
		.font_weight(FontWeight::NORMAL)
		.line_height(typography::text_size(19.))
		.text_color(crate::ui_theme::rgb(TEXT_MUTED))
		.children(render_units(
			nodes,
			key,
			|_| gpui::px(4.),
			|i, context| {
				let node = &nodes[i];
				let key = format!("{key}-{i}");

				if let NodeContent::Block(kind @ (Kind::Heading(_) | Kind::Paragraph), children) =
					&node.content
				{
					let heading = match kind {
						Kind::Heading(level) => Some(*level),
						_ => None,
					};

					gpui::div()
						.id(format!("process-block-{key}"))
						.when_some(heading, |row, level| {
							row.role(Role::Heading)
								.aria_level(usize::from(level))
								.font_weight(FontWeight::SEMIBOLD)
								.text_color(ui_theme::rgb(BODY))
						})
						.child({
							let mut out = Inline::default();

							append_inline(children, HighlightStyle::default(), None, &mut out);

							let start = selection.checkpoint();
							let element = selectable(out, &key, &mut selection);

							selection.mark(start, node.source.clone());

							element
						})
						.into_any_element()
				} else {
					render_node_with_context(node, &key, &mut selection, context)
				}
			},
		));

	selection.finish(key, content).into_any_element()
}

pub(super) fn render(text: &str, key: &str) -> AnyElement {
	render_message(text, key, None, MessageKind::Other)
}

pub(super) fn render_reply(text: &str, key: &str, ask: Option<AskSelection>) -> AnyElement {
	render_message(text, key, ask, MessageKind::Reply)
}

pub(super) fn render_user_message(text: &str, key: &str, ask: Option<AskSelection>) -> AnyElement {
	render_message(text, key, ask, MessageKind::User)
}

fn match_inline_nodes<'a>(nodes: &'a [Node], matched: &Range<usize>) -> Option<&'a [Node]> {
	nodes.iter().find_map(|node| {
		let source = node.source.as_ref()?;

		if source.start > matched.start || source.end < matched.end {
			return None;
		}

		let NodeContent::Block(kind, children) = &node.content else { return None };

		match kind {
			Kind::Paragraph | Kind::Heading(_) | Kind::Cell => Some(children.as_slice()),
			Kind::Code { .. } | Kind::Mermaid { .. } => None,
			Kind::Item => match_inline_nodes(children, matched).or_else(|| {
				children
					.iter()
					.all(|child| {
						matches!(
							&child.content,
							NodeContent::Text(_)
								| NodeContent::Block(
									Kind::Strong
										| Kind::Emphasis
										| Kind::Strike
										| Kind::InlineCode
										| Kind::Link(_),
									_,
								),
						)
					})
					.then_some(children.as_slice())
			}),
			_ => match_inline_nodes(children, matched),
		}
	})
}

fn message_nodes(document: &cache::Document, preserve_line_breaks: bool) -> &[Node] {
	if preserve_line_breaks {
		document.user_nodes.get_or_init(|| parse_markdown(&document.source, true))
	} else {
		document.nodes.get_or_init(|| parse(&document.source))
	}
}

fn render_message(
	text: &str,
	key: &str,
	ask: Option<AskSelection>,
	kind: MessageKind,
) -> AnyElement {
	let preserve_line_breaks = matches!(kind, MessageKind::User);
	let document = cache::document(text);
	let mut selection = selectable_text::Document::markdown(document.source.clone()).on_ask(ask);

	selection.preview_link_hosts = matches!(kind, MessageKind::Reply);

	let nodes = message_nodes(&document, preserve_line_breaks);
	let content = gpui::div()
		.flex()
		.flex_col()
		.min_w_0()
		.when(!preserve_line_breaks, |body| body.w_full())
		.font_family(typography::text_family())
		.text_size(typography::text_size(READING_SIZE))
		.font_weight(FontWeight::NORMAL)
		.line_height(typography::text_size(READING_LINE_HEIGHT))
		.text_color(crate::ui_theme::rgb(PRIMARY))
		.children(render_units(
			nodes,
			key,
			|i| {
				if i == 0 || preserve_line_breaks {
					gpui::px(8.)
				} else {
					message_block_spacing(&nodes[i - 1], &nodes[i])
				}
			},
			|i, context| {
				render_node_with_context(&nodes[i], &format!("{key}-{i}"), &mut selection, context)
			},
		));

	selection.finish(key, content).into_any_element()
}

fn message_block_spacing(previous: &Node, node: &Node) -> Pixels {
	gpui::px(match (&previous.content, &node.content) {
		(_, Block(Kind::Heading(_), _)) => 24.,
		(Block(Kind::Heading(_), _), _) => 8.,
		_ => 14.,
	})
}

fn with_block_gap(block: AnyElement, gap: Pixels) -> AnyElement {
	if gap == gpui::px(0.) {
		block
	} else {
		gpui::div().min_w_0().pt(gap).child(block).into_any_element()
	}
}

fn fence_role(node: &Node) -> Option<FenceRole> {
	let NodeContent::Block(Kind::Code { language, .. }, _) = &node.content else { return None };

	Some(match language.as_deref() {
		Some(language) if language.eq_ignore_ascii_case("output") => FenceRole::Output,
		None => FenceRole::Plain,
		Some(language)
			if ["text", "txt", "plaintext"]
				.iter()
				.any(|name| language.eq_ignore_ascii_case(name)) =>
			FenceRole::Plain,
		Some(_) => FenceRole::Code,
	})
}

fn output_label(node: &Node) -> bool {
	let NodeContent::Block(Kind::Paragraph, children) = &node.content else { return false };
	let mut label = Inline::default();

	append_inline(children, HighlightStyle::default(), None, &mut label);

	let label = label.text.trim().trim_end_matches([':', '：']).trim_end();

	label.eq_ignore_ascii_case("output") || label == "输出"
}

fn block_gap(nodes: &[Node], index: usize, normal_gap: Pixels) -> Pixels {
	if index == 0 {
		gpui::px(0.)
	} else if fence_role(&nodes[index - 1]).is_some() && fence_role(&nodes[index]).is_some() {
		CODE_BLOCK_GAP
	} else {
		normal_gap
	}
}

fn code_frame() -> Div {
	let fill = code::background(ColorScheme::current(), Surface::Window.material());

	gpui::div()
		.w_full()
		.min_w_0()
		.flex()
		.flex_col()
		.rounded(SURFACE_RADIUS)
		.border_1()
		.border_color(ui_theme::rgb(TEXT_MUTED).opacity(0.19))
		.when_some(fill, |frame, fill| frame.bg(fill))
}

fn render_unit(
	nodes: &[Node],
	index: usize,
	key: &str,
	mut render: impl FnMut(usize, code::Context) -> AnyElement,
) -> (AnyElement, usize) {
	let Some(role) = fence_role(&nodes[index]) else {
		return (render(index, code::Context::Independent), index);
	};

	if role != FenceRole::Output {
		let next = nodes.get(index + 1);
		let output = if next.and_then(fence_role) == Some(FenceRole::Output) {
			Some((index + 1, code::Context::ExampleOutput))
		} else if matches!(
			nodes.get(index + 2).and_then(fence_role),
			Some(FenceRole::Plain | FenceRole::Output)
		) && next.is_some_and(output_label)
		{
			Some((index + 2, code::Context::LabeledOutput))
		} else {
			None
		};

		if let Some((last, context)) = output {
			let id = format!("markdown-code-example-{key}-{index}");
			let mut frame = code_frame().child(render(index, code::Context::ExampleSource)).child(
				gpui::div()
					.mx(gpui::px(12.))
					.h(gpui::px(1.))
					.bg(ui_theme::rgb(TEXT_MUTED).opacity(0.18)),
			);

			if last == index + 2 {
				frame = frame.child(
					gpui::div()
						.px(gpui::px(12.))
						.pt(gpui::px(4.))
						.child(render(index + 1, code::Context::Independent)),
				);
			}

			let example = frame
				.child(render(last, context))
				.id(id.clone())
				.debug_selector(move || id.clone())
				.role(Role::Group)
				.aria_label("Code and output")
				.into_any_element();

			return (example, last);
		}
	}

	(code_frame().child(render(index, code::Context::Independent)).into_any_element(), index)
}

fn render_units(
	nodes: &[Node],
	key: &str,
	normal_gap: impl Fn(usize) -> Pixels,
	mut render: impl FnMut(usize, code::Context) -> AnyElement,
) -> Vec<AnyElement> {
	let mut blocks = Vec::with_capacity(nodes.len());
	let mut index = 0;

	while index < nodes.len() {
		let (block, last) = render_unit(nodes, index, key, &mut render);

		blocks.push(with_block_gap(block, block_gap(nodes, index, normal_gap(index))));

		index = last + 1;
	}

	blocks
}

fn tag_kind(tag: Tag<'_>, range: Range<usize>) -> Kind {
	match tag {
		Tag::Paragraph => Kind::Paragraph,
		Tag::Heading { level, .. } => Kind::Heading(level as u8),
		Tag::List(start) => Kind::List(start),
		Tag::Item => Kind::Item,
		Tag::BlockQuote(_) => Kind::Quote,
		Tag::CodeBlock(CodeBlockKind::Fenced(info))
			if info.split([',', ' ', '\t']).next() == Some("mermaid") =>
			Kind::Mermaid { content_end: range.start, fence: range, geometry: Arc::default() },
		Tag::CodeBlock(CodeBlockKind::Fenced(info)) => Kind::Code {
			language: info
				.split([',', ' ', '\t'])
				.next()
				.filter(|s| !s.is_empty())
				.map(str::to_owned),
			closed: false,
		},
		Tag::CodeBlock(CodeBlockKind::Indented) => Kind::Code { language: None, closed: false },
		Tag::Table(alignments) => Kind::Table(alignments),
		Tag::TableHead => Kind::Row(true),
		Tag::TableRow => Kind::Row(false),
		Tag::TableCell => Kind::Cell,
		Tag::Strong => Kind::Strong,
		Tag::Emphasis => Kind::Emphasis,
		Tag::Strikethrough => Kind::Strike,
		Tag::Link { dest_url, .. } => Kind::Link(dest_url.into_string()),
		Tag::Image { dest_url, .. }
			if decodex_protocol::local_markdown_path(&dest_url).is_some() =>
			Kind::Link(dest_url.into_string()),
		_ => Kind::Group,
	}
}

fn parse(text: &str) -> Vec<Node> {
	parse_markdown(text, false)
}

fn parse_markdown(text: &str, preserve_line_breaks: bool) -> Vec<Node> {
	let options =
		Options::ENABLE_TABLES | Options::ENABLE_STRIKETHROUGH | Options::ENABLE_TASKLISTS;
	let math = MathMarkdown::new(text, options, None);
	let events = math.events(Parser::new_ext(&math.markdown, options).into_offset_iter());
	let mut stack = vec![(Kind::Group, Vec::new(), 0..text.len())];
	let mut flattened = 0;

	for (event, range) in events {
		match event {
			Event::Start(tag) =>
				if stack.len() < 64 && flattened == 0 {
					stack.push((tag_kind(tag, range.clone()), Vec::new(), range));
				} else {
					flattened += 1;
				},
			Event::End(tag) =>
				if flattened > 0 {
					flattened -= 1;
				} else if stack.len() > 1 {
					let (mut kind, mut children, source) = stack.pop().expect("open block");

					if tag == TagEnd::Image
						&& children.is_empty()
						&& let Kind::Link(target) = &kind
						&& let Some(path) = decodex_protocol::local_markdown_path(target)
						&& let Some(name) = path.file_name()
					{
						children.push(Node::text(name.to_string_lossy().into_owned()));
					}
					if matches!(kind, Kind::Paragraph)
						&& let Some(comments) = code_comments::nodes(&text[range.clone()])
					{
						stack
							.last_mut()
							.expect("root")
							.1
							.push(Node::block(Kind::Group, comments).located(range.clone()));

						continue;
					}

					if let Kind::Mermaid { fence, content_end, .. } = &kind
						&& !mermaid_view::has_closing_fence(text, fence.clone(), *content_end)
					{
						kind = Kind::Code { language: Some("mermaid".into()), closed: false };
					}
					if let Kind::Code { language: Some(_), closed } = &mut kind
						&& let Some(content) = children.last().and_then(|node| node.source.as_ref())
					{
						*closed =
							mermaid_view::has_closing_fence(text, source.clone(), content.end);
					}

					stack
						.last_mut()
						.expect("root")
						.1
						.push(Node::block(kind, children).located(source));
				},
			event => {
				let node = match event {
					Event::Text(value) | Event::Html(value) | Event::InlineHtml(value) => {
						if let Some((Kind::Mermaid { content_end, .. }, _, _)) = stack.last_mut() {
							*content_end = range.end;
						}
						if let Some(display) = math.span(&range) {
							stack.last_mut().expect("root").1.push(
								Node::block(
									Kind::Math { source: text[range.clone()].to_owned(), display },
									vec![Node::text(value.into_string()).located(range.clone())],
								)
								.located(range.clone()),
							);

							continue;
						}

						let crlf = matches!(
							stack.last(),
							Some((Kind::Code { .. } | Kind::Mermaid { .. }, _, _))
						) && value.starts_with('\n')
							&& range.start > 0
							&& text.as_bytes()[range.start - 1] == b'\r';

						Node::text(if crlf { format!("\r{value}") } else { value.into_string() })
					},
					Event::Code(text) =>
						Node::block(Kind::InlineCode, vec![Node::text(text.into_string())]),
					Event::SoftBreak if !preserve_line_breaks => Node::text(" ".into()),
					Event::SoftBreak | Event::HardBreak => Node::text("\n".into()),
					Event::Rule => Node { content: NodeContent::Rule, source: None },
					Event::TaskListMarker(done) =>
						Node::text(if done { "☑ " } else { "☐ " }.into()),
					Event::FootnoteReference(text) => Node::text(format!("[{text}]")),
					_ => continue,
				};
				let siblings = &mut stack.last_mut().expect("root").1;

				if let Some(previous) = siblings.last_mut()
					&& let (NodeContent::Text(before), NodeContent::Text(after)) =
						(&mut previous.content, &node.content)
					&& let Some(source) = &mut previous.source
					&& source.end == range.start
				{
					before.push_str(after);

					source.end = range.end;
				} else {
					siblings.push(node.located(range));
				}
			},
		}
	}

	stack.pop().expect("root").1
}

fn append_inline(nodes: &[Node], style: HighlightStyle, link: Option<&str>, out: &mut Inline) {
	append_prose(nodes, style, link, true, out);
}

fn append_prose(
	nodes: &[Node],
	style: HighlightStyle,
	link: Option<&str>,
	prose: bool,
	out: &mut Inline,
) {
	for node in nodes {
		let start = out.text.len();

		match &node.content {
			NodeContent::Text(text) => {
				let start = out.text.len();

				out.text.push_str(text);

				let range = start..out.text.len();

				if link.is_none() && prose {
					let mut cursor = start;

					for (range, url) in selectable_text::web_links(text) {
						let range = start + range.start..start + range.end;

						if cursor < range.start {
							out.highlights.push((cursor..range.start, style));
						}

						out.highlights.push((
							range.clone(),
							HighlightStyle {
								color: Some(crate::ui_theme::rgb(BLUE).into()),
								..style
							},
						));

						cursor = range.end;

						out.links.push((range, url));
					}

					if cursor < out.text.len() {
						out.highlights.push((cursor..out.text.len(), style));
					}
				} else {
					out.highlights.push((range, style));
				}
			},
			NodeContent::Block(kind, children) => {
				let mut next = style;

				match kind {
					Kind::Strong => next.font_weight = Some(FontWeight::MEDIUM),
					Kind::Emphasis => next.font_style = Some(FontStyle::Italic),
					Kind::Link(_) => next.color = Some(crate::ui_theme::rgb(BLUE).into()),
					Kind::Strike =>
						next.strikethrough =
							Some(StrikethroughStyle { thickness: gpui::px(1.0), color: None }),
					_ => {},
				}

				let target = match (link, kind) {
					(None, Kind::Link(url)) => Some(url.as_str()),
					_ => link,
				};

				append_prose(
					children,
					next,
					target,
					prose && !matches!(kind, Kind::InlineCode | Kind::Math { .. }),
					out,
				);

				// A formatted label can contain several text runs. It has one click
				// and hover target, including when it wraps or contains an image.
				if start < out.text.len() {
					match kind {
						Kind::Link(url) if link.is_none() =>
							out.links.push((start..out.text.len(), url.clone())),
						Kind::InlineCode => out.code_spans.push(start..out.text.len()),
						_ => {},
					}
				}
			},
			NodeContent::Rule => {},
		}

		if let Some(source) = &node.source {
			out.sources.push((start..out.text.len(), source.clone()));
		}
	}
}

fn inline(nodes: &[Node], key: &str, selection: &mut selectable_text::Document) -> AnyElement {
	let mut out = Inline::default();

	append_inline(nodes, HighlightStyle::default(), None, &mut out);

	selectable(out, key, selection)
}

fn selectable(out: Inline, key: &str, selection: &mut selectable_text::Document) -> AnyElement {
	selection
		.push_mapped(
			SelectableText {
				key: key.into(),
				text: out.text,
				highlights: out.highlights,
				links: out.links,
			},
			out.sources,
			out.code_spans,
		)
		.into_any_element()
}

fn render_math_paragraph(
	nodes: &[Node],
	key: &str,
	selection: &mut selectable_text::Document,
) -> AnyElement {
	let mut elements = Vec::new();
	let mut start = 0;

	for (index, node) in nodes.iter().enumerate() {
		if matches!(&node.content, NodeContent::Block(Kind::Math { display: true, .. }, _)) {
			if start < index {
				elements.push(inline(
					&nodes[start..index],
					&format!("{key}-before-{index}"),
					selection,
				));
			}

			elements.push(render_node(node, &format!("{key}-formula-{index}"), selection));

			start = index + 1;
		}
	}

	if start < nodes.len() {
		elements.push(inline(&nodes[start..], &format!("{key}-after"), selection));
	}

	gpui::div().w_full().min_w_0().flex().flex_col().gap_2().children(elements).into_any_element()
}

fn render_node(node: &Node, key: &str, selection: &mut selectable_text::Document) -> AnyElement {
	render_node_with_context(node, key, selection, code::Context::Independent)
}

fn render_node_with_context(
	node: &Node,
	key: &str,
	selection: &mut selectable_text::Document,
	context: code::Context,
) -> AnyElement {
	let start = selection.checkpoint();
	let result = render_node_content(node, key, selection, context);

	selection.mark(start, node.source.clone());

	result
}

fn render_node_content(
	node: &Node,
	key: &str,
	selection: &mut selectable_text::Document,
	context: code::Context,
) -> AnyElement {
	let NodeContent::Block(kind, children) = &node.content else {
		return match &node.content {
			NodeContent::Rule => gpui::div()
				.h(gpui::px(1.0))
				.my_1()
				.bg(ui_theme::rgb(LINE_STRONG).opacity(0.75))
				.into_any_element(),
			_ =>
				gpui::div().child(inline(slice::from_ref(node), key, selection)).into_any_element(),
		};
	};

	if matches!(kind, Kind::Paragraph)
		&& children.iter().any(|node| {
			matches!(&node.content, NodeContent::Block(Kind::Math { display: true, .. }, _))
		}) {
		return render_math_paragraph(children, key, selection);
	}

	if let Kind::Mermaid { geometry, .. } = kind {
		return mermaid_view::render(children, key, geometry.clone(), selection);
	}

	match kind {
		Kind::Math { source, display: true } => gpui::div()
			.id(SharedString::from(format!("math-{key}")))
			.debug_selector({
				let key = key.to_owned();

				move || format!("math-{key}")
			})
			.flex()
			.flex_col()
			.items_start()
			.w_full()
			.min_w_0()
			.overflow_x_scroll()
			.font_family(typography::code_family())
			.text_size(typography::code_size(READING_SIZE))
			.line_height(typography::code_size(READING_LINE_HEIGHT))
			.whitespace_nowrap()
			.child(inline(children, &format!("math-text-{key}"), selection))
			.child(copy_button(&format!("math-copy-{key}"), "Copy formula", source.clone()))
			.into_any_element(),
		Kind::Paragraph | Kind::Cell =>
			gpui::div().child(inline(children, key, selection)).into_any_element(),
		Kind::Heading(level) => {
			let (size, line_height) = match level {
				1 => (20., 27.),
				2 => (16., 23.),
				3 => (14., READING_LINE_HEIGHT),
				_ => (READING_SIZE, READING_LINE_HEIGHT),
			};

			gpui::div()
				.id(format!("heading-{key}"))
				.role(Role::Heading)
				.aria_level(usize::from(*level))
				.font_weight(FontWeight::SEMIBOLD)
				.text_size(typography::text_size(size))
				.line_height(typography::text_size(line_height))
				.child(inline(children, key, selection))
				.into_any_element()
		},
		Kind::Code { language, closed } =>
			code::render(children, language.as_deref(), *closed, key, selection, context),
		Kind::Mermaid { .. } =>
			code::render(children, Some("mermaid"), false, key, selection, context),
		Kind::List(start) => render_list(start, children, key, selection),

		Kind::Table(alignments) => render_table(alignments, children, key, selection),
		Kind::Item => gpui::div()
			.w_full()
			.min_w_0()
			.flex()
			.flex_col()
			.children(render_item(children, key, selection))
			.into_any_element(),
		_ => gpui::div()
			.flex()
			.flex_col()
			.when(matches!(kind, Kind::Quote), |d| {
				d.relative()
					.pl(gpui::px(13.))
					.py(gpui::px(2.))
					.text_color(ui_theme::rgb(BODY))
					.child(
						gpui::div()
							.absolute()
							.left_0()
							.top(gpui::px(3.))
							.bottom(gpui::px(3.))
							.w(gpui::px(3.))
							.rounded(gpui::px(2.))
							.bg(ui_theme::rgb(ACCENT).opacity(0.43)),
					)
			})
			.children(render_units(
				children,
				key,
				|_| gpui::px(8.),
				|i, context| {
					render_node_with_context(
						&children[i],
						&format!("{key}-{i}"),
						selection,
						context,
					)
				},
			))
			.into_any_element(),
	}
}

fn render_table(
	alignments: &[Alignment],
	rows: &[Node],
	key: &str,
	selection: &mut selectable_text::Document,
) -> AnyElement {
	let rows = rows.iter().filter_map(|row| {
		let NodeContent::Block(Kind::Row(header), cells) = &row.content else { return None };

		Some((row, *header, cells))
	});
	let rows = rows
		.enumerate()
		.map(|(index, (row, header, cells))| {
			if index > 0 {
				selection.separate("\n");
			}

			let start = selection.checkpoint();
			let key = format!("{key}-{index}");
			let cells = cells
				.iter()
				.enumerate()
				.map(|(i, cell)| {
					if i > 0 {
						selection.separate("\t");
					}

					let NodeContent::Block(Kind::Cell, children) = &cell.content else {
						return TableCell {
							text: SharedString::default(),
							code_spans: Vec::new(),
							element: render_node(cell, &format!("{key}-{i}"), selection),
						};
					};
					let start = selection.checkpoint();
					let mut out = Inline::default();

					append_inline(children, HighlightStyle::default(), None, &mut out);

					let text = out.text.replace('\n', " ").into();
					let code_spans = out.code_spans.clone();
					let element = selectable(out, &format!("{key}-{i}"), selection);

					selection.mark(start, cell.source.clone());

					TableCell { text, code_spans, element }
				})
				.collect();

			selection.mark(start, row.source.clone());

			TableRow { key, header, cells }
		})
		.collect();

	MarkdownTable { key: key.into(), alignments: alignments.to_vec(), rows }.into_any_element()
}

fn table_cell_insets(index: usize, count: usize) -> (Pixels, Pixels) {
	let leading = if index == 0 { TABLE_EDGE_INSET } else { TABLE_CELL_INSET };
	let trailing = if index + 1 == count { TABLE_EDGE_INSET } else { TABLE_CELL_INSET };

	(leading, trailing)
}

fn render_list(
	start: &Option<u64>,
	children: &[Node],
	key: &str,
	selection: &mut selectable_text::Document,
) -> AnyElement {
	// Keep a short hanging indent. Numbered markers share a right edge even
	// when the list crosses a digit boundary; bullets need no number gutter.
	let reading_size = f32::from(typography::text_size(READING_SIZE));
	let marker_width = start.map_or(8. * reading_size / READING_SIZE, |start| {
		let last = start + children.len().saturating_sub(1) as u64;

		last.to_string().len() as f32 * reading_size * 0.65 + 4.
	});

	gpui::div()
		.w_full()
		.min_w_0()
		.flex()
		.flex_col()
		.gap(gpui::px(3.))
		.children(children.iter().enumerate().map(|(index, child)| {
			if index > 0 {
				selection.separate("\n");
			}

			gpui::div()
				.w_full()
				.flex()
				.gap(gpui::px(6.))
				.child(
					gpui::div()
						.debug_selector({
							let key = format!("markdown-list-marker-{key}-{index}");

							move || key.clone()
						})
						.w(gpui::px(marker_width))
						.flex_shrink_0()
						.text_right()
						.text_color(crate::ui_theme::rgb(TEXT_MUTED))
						.child(start.map_or_else(
							|| "•".into(),
							|start| format!("{}.", start + index as u64),
						)),
				)
				.child(
					gpui::div()
						.debug_selector({
							let key = format!("markdown-list-content-{key}-{index}");

							move || key.clone()
						})
						.flex_1()
						.min_w_0()
						.child(render_node(child, &format!("{key}-{index}"), selection)),
				)
		}))
		.into_any_element()
}

fn code_text(children: &[Node]) -> String {
	children
		.iter()
		.filter_map(|node| match &node.content {
			NodeContent::Text(text) => Some(text.as_str()),
			_ => None,
		})
		.collect()
}

fn render_item(
	nodes: &[Node],
	key: &str,
	selection: &mut selectable_text::Document,
) -> Vec<AnyElement> {
	let mut result = Vec::new();
	let mut start = 0;
	let mut index = 0;

	while let Some(node) = nodes.get(index) {
		if matches!(
			&node.content,
			NodeContent::Block(
				Kind::Paragraph
					| Kind::List(_)
					| Kind::Code { .. }
					| Kind::Mermaid { .. }
					| Kind::Quote
					| Kind::Table(_),
				_
			) | NodeContent::Rule
		) {
			if start < index {
				let text = inline(&nodes[start..index], &format!("{key}-text-{start}"), selection);

				result.push(with_block_gap(
					text,
					if result.is_empty() { gpui::px(0.) } else { gpui::px(8.) },
				));
			}

			let (block, last) = render_unit(nodes, index, key, |i, context| {
				render_node_with_context(&nodes[i], &format!("{key}-block-{i}"), selection, context)
			});

			result.push(with_block_gap(block, block_gap(nodes, index, gpui::px(8.))));

			start = last + 1;
			index = start;
		} else {
			index += 1;
		}
	}

	if start < nodes.len() {
		let text = inline(&nodes[start..], &format!("{key}-text-{start}"), selection);

		result.push(with_block_gap(
			text,
			if result.is_empty() { gpui::px(0.) } else { gpui::px(8.) },
		));
	}

	result
}

fn parse_plain_text(text: &str) -> String {
	Parser::new_ext(text, Options::ENABLE_TABLES)
		.filter_map(|event| match event {
			Event::Text(text) | Event::Code(text) => Some(text.into_string()),
			Event::SoftBreak | Event::HardBreak | Event::End(_) => Some(" ".into()),
			_ => None,
		})
		.collect::<String>()
		.split_whitespace()
		.collect::<Vec<_>>()
		.join(" ")
}

#[cfg(test)]
mod tests {

	use crate::shell::agent_surface::markdown::{
		self, ClipboardItem, FontWeight, HighlightStyle, Inline, Kind, Node, NodeContent, cache,
	};

	struct CopyPreview {
		text: String,
	}
	impl gpui::Render for CopyPreview {
		fn render(
			&mut self,
			_: &mut gpui::Window,
			_: &mut gpui::Context<Self>,
		) -> impl gpui::IntoElement {
			super::super::history_entry(&decodex_protocol::AgentHistoryEntryDto {
				native_source: None,
				turn_id: None,
				weather: if self.text.contains("\u{e200}weather\u{e202}") {
					vec![
						decodex_protocol::WeatherForecast::parse(include_str!(
							"../examples/fixtures/singapore-weather.txt"
						))
						.unwrap(),
					]
				} else {
					Vec::new()
				},
				receipt: None,
				id: 42,
				kind: "assistant".into(),
				text: self.text.clone(),
				created_at_micros: 0,
				activity: None,
				usage: None,
				duration_ms: None,
			})
		}
	}

	#[test]
	fn user_messages_keep_line_breaks_with_markdown_and_source_ranges() {
		let source = "**Review** this\n[Next](https://example.test)\n中文";
		let document = cache::document(source);

		for (preserve, expected) in
			[(true, "Review this\nNext\n中文"), (false, "Review this Next 中文")]
		{
			let mut rendered = Inline::default();

			markdown::append_inline(
				markdown::message_nodes(&document, preserve),
				HighlightStyle::default(),
				None,
				&mut rendered,
			);

			assert_eq!(rendered.text, expected);

			let [(range, target)] = rendered.links.as_slice() else { panic!("one link") };

			assert_eq!(&rendered.text[range.clone()], "Next");
			assert_eq!(target, "https://example.test");

			if preserve {
				assert!(rendered.sources.iter().any(|(view, original)| {
					&rendered.text[view.clone()] == "\n中文"
						&& &source[original.clone()] == "\n中文"
				}));
			}
		}
	}

	#[test]
	fn conversation_preview_keeps_markdown_after_its_title() {
		for (source, title, expected) in [
			("Review", "Review", ""),
			("Review\r\nDetails", "Review", "Details"),
			("# Review\n\n    code", "Review", "    code"),
			("# Review\n\n- First", "# Review", "- First"),
			("Review the plan", "Review…", "Review the plan"),
			("[Review](a.md)\n\nDetails", "Review", "[Review](a.md)\n\nDetails"),
			("```sh\nls\n```", "```sh", "```sh\nls\n```"),
		] {
			assert_eq!(markdown::after_repeated_title(source, title), expected);
		}
	}

	#[test]
	fn weather_fallback_preserves_markdown_and_hides_every_stream_prefix() {
		let marker = "\u{e200}weather\u{e202}turn0forecast0\u{e201}";
		let body = "Singapore: **32°C**, cloudy.";

		assert_eq!(markdown::response_text(&format!("{body}\n\n{marker}")), body);

		for end in marker.char_indices().map(|(i, _)| i).chain([marker.len()]) {
			assert_eq!(
				markdown::response_text(&format!("{body}\n\n{}", &marker[..end])).trim_end(),
				body
			);
		}

		assert_eq!(
			markdown::response_text(&format!("Before {marker} after {marker}!")),
			"Before  after !"
		);

		for source in [
			format!("`{marker}`"),
			format!("```text\n{marker}\n```"),
			"\u{e200}unknown\u{e202}data\u{e201}".into(),
		] {
			assert_eq!(markdown::response_text(&source), source);
		}
	}

	#[test]
	fn forecast_marker_and_stream_prefixes_are_hidden_without_changing_code() {
		let marker = "\u{e200}forecast\u{e202}turn0forecast0\u{e201}";

		for end in marker.char_indices().map(|(i, _)| i).chain([marker.len()]) {
			assert_eq!(
				markdown::response_text(&format!("Cloudy.\n{}", &marker[..end])).trim_end(),
				"Cloudy."
			);
		}

		assert_eq!(markdown::response_text(&format!("`{marker}`")), format!("`{marker}`"));
	}

	#[test]
	fn deep_markdown_preserves_text_and_following_blocks() {
		for depth in [63, 64, 65, 128] {
			let source = format!("{}Deep 中文\n\nAfter **limit**\n", "> ".repeat(depth));
			let nodes = markdown::parse(&source);
			let mut out = Inline::default();

			markdown::append_inline(&nodes, HighlightStyle::default(), None, &mut out);

			assert_eq!(out.text, "Deep 中文After limit", "depth {depth}");
			assert!(out.highlights.iter().any(|(range, style)| {
				&out.text[range.clone()] == "limit" && style.font_weight == Some(FontWeight::MEDIUM)
			}));
		}
	}

	#[test]
	fn local_link_locations_do_not_become_part_of_the_revealed_filename() {
		for (target, expected) in [
			("/tmp/中文.rs:12:3", "/tmp/中文.rs"),
			("/tmp/a.rs:12", "/tmp/a.rs"),
			("/tmp/a:b.rs:12:3", "/tmp/a:b.rs"),
			("/tmp/a:b.rs", "/tmp/a:b.rs"),
			("/tmp/a.rs:", "/tmp/a.rs:"),
			("/tmp/a.rs:12x", "/tmp/a.rs:12x"),
		] {
			assert_eq!(
				decodex_protocol::local_markdown_path(target).unwrap(),
				std::path::Path::new(expected)
			);
		}

		let mut out = Inline::default();

		markdown::append_inline(
			&markdown::parse("| Source |\n|---|\n| [**Read** `parser`](/tmp/中文.rs:12:3) |"),
			HighlightStyle::default(),
			None,
			&mut out,
		);

		let labels: String = out.links.iter().map(|(range, _)| &out.text[range.clone()]).collect();

		assert_eq!(labels, "Read parser");
		assert!(out.links.iter().all(|(_, target)| target == "/tmp/中文.rs:12:3"));
	}

	#[test]
	fn local_image_labels_and_citations_share_the_visible_link_target() {
		let source = "![**图**](</tmp/Photo 1.png>) ![](/tmp/地图.jpg) \
			[![Play](/tmp/poster.png)](/tmp/demo.mp4)";
		let mut out = Inline::default();

		markdown::append_inline(
			&markdown::parse(source),
			HighlightStyle::default(),
			None,
			&mut out,
		);

		assert_eq!(out.text, "图 地图.jpg Play");

		let links: Vec<_> =
			out.links.iter().map(|(range, url)| (&out.text[range.clone()], url.as_str())).collect();

		assert_eq!(
			links,
			[("图", "/tmp/Photo 1.png"), ("地图.jpg", "/tmp/地图.jpg"), ("Play", "/tmp/demo.mp4"),]
		);
		assert!(
			markdown::referenced_files(source)
				.eq(links.iter().map(|(_, target)| std::path::PathBuf::from(*target)))
		);
	}

	#[test]
	fn remote_relative_and_literal_images_do_not_become_local_links() {
		let source = "![Remote](https://example.com/image.jpg) ![Host](//host/image.jpg) \
			![Relative](image.jpg) `![Literal](/tmp/image.jpg)`";
		let mut out = Inline::default();

		markdown::append_inline(
			&markdown::parse(source),
			HighlightStyle::default(),
			None,
			&mut out,
		);

		assert_eq!(out.text, "Remote Host Relative ![Literal](/tmp/image.jpg)");
		assert!(out.links.is_empty());
		assert!(markdown::referenced_files(source).next().is_none());
	}

	#[test]
	fn copied_code_preserves_source_content() {
		for (source, expected) in [
			(
				"```rust\r\nlet 中文 = 1;  \r\n\tprintln!(\"{}\", 中文);\r\n```",
				"let 中文 = 1;  \r\n\tprintln!(\"{}\", 中文);\r\n",
			),
			("> ```sh\n> printf 'a'  \n> ```", "printf 'a'  \n"),
			("```\n<tool>not executable</tool>\n", "<tool>not executable</tool>\n"),
		] {
			fn blocks(nodes: &[Node]) -> Vec<String> {
				nodes
					.iter()
					.flat_map(|n| match &n.content {
						NodeContent::Block(Kind::Code { .. }, children) =>
							vec![markdown::code_text(children)],
						NodeContent::Block(_, children) => blocks(children),
						_ => Vec::new(),
					})
					.collect()
			}

			assert_eq!(blocks(&markdown::parse(source)), vec![expected]);
		}
	}

	#[gpui::test]
	fn weather_card_renders_and_response_copy_includes_forecast(cx: &mut gpui::TestAppContext) {
		let (_, visual) = cx.add_window_view(|_, _| CopyPreview {
			text: "Cloudy.\n\n\u{e200}weather\u{e202}turn0forecast0\u{e201}".into(),
		});

		visual.update(|window, cx| {
			window.resize(gpui::size(gpui::px(700.), gpui::px(500.)));
			window.draw(cx).clear(cx);
		});

		assert!(visual.debug_bounds("weather-card-42-0").is_some(), "inline weather card");

		let copy = visual.debug_bounds("copy-response-42").unwrap();

		visual.simulate_click(copy.center(), gpui::Modifiers::default());

		visual.update(|_, cx| {
			let text = cx.read_from_clipboard().and_then(|item| item.text()).unwrap();

			assert!(text.contains("| 02:00 AM | Showers | 28 |"));
			assert!(!text.contains('\u{e200}'));
		});
	}

	#[gpui::test]
	fn response_and_code_copy_use_the_displayed_message(cx: &mut gpui::TestAppContext) {
		let original = "Answer **中文**\n\n```sh\r\nprintf 'hello'  \r\n```";
		let (preview, visual) = cx.add_window_view(|_, _| CopyPreview { text: original.into() });

		visual.update(|window, cx| {
			window.resize(gpui::size(gpui::px(700.), gpui::px(500.)));
			window.draw(cx).clear(cx);
		});

		let bounds = visual.debug_bounds("copy-code-message-42-1").expect("code copy control");

		visual.simulate_click(bounds.center(), gpui::Modifiers::default());
		visual.update(|_, cx| {
			assert_eq!(
				cx.read_from_clipboard().and_then(|item| item.text()),
				Some("printf 'hello'  \r\n".into())
			)
		});

		let bounds = visual.debug_bounds("copy-response-42").expect("response copy control");

		visual.simulate_click(bounds.center(), gpui::Modifiers::default());
		visual.update(|_, cx| {
			assert_eq!(cx.read_from_clipboard().and_then(|item| item.text()), Some(original.into()))
		});

		preview.update(visual, |s, cx| {
			s.text = "Next response".into();

			cx.notify();
		});

		visual.update(|window, cx| {
			window.draw(cx).clear(cx);
			cx.write_to_clipboard(ClipboardItem::new_string("sentinel".into()));
		});

		assert!(visual.debug_bounds("copy-code-message-42-1").is_none());

		visual.simulate_keystrokes("space");
		visual.update(|_, cx| {
			assert_eq!(
				cx.read_from_clipboard().and_then(|item| item.text()),
				Some("Next response".into())
			)
		});
	}

	#[gpui::test]
	fn message_text_can_be_selected_and_copied_without_editing(cx: &mut gpui::TestAppContext) {
		cx.update(crate::composer_input::bind_keys);

		let (_, visual) =
			cx.add_window_view(|_, _| CopyPreview { text: "Read **中文** text".into() });

		visual.update(|window, cx| {
			window.resize(gpui::size(gpui::px(700.), gpui::px(300.)));
			window.draw(cx).clear(cx);
		});

		let bounds = visual.debug_bounds("message-42-0").expect("selectable paragraph");

		visual.simulate_click(bounds.center(), gpui::Modifiers::default());
		visual.simulate_keystrokes("cmd-a cmd-c");
		visual.update(|_, cx| {
			assert_eq!(
				cx.read_from_clipboard().and_then(|item| item.text()),
				Some("Read **中文** text".into())
			)
		});
	}

	#[test]
	fn markdown_retains_unicode_styles_and_link_ranges() {
		let nodes = markdown::parse("**中文** and [source](/tmp/a.rs:12) with `code`");
		let mut out = Inline::default();

		markdown::append_inline(&nodes, HighlightStyle::default(), None, &mut out);

		assert_eq!(out.text, "中文 and source with code");
		assert!(
			out.highlights.iter().any(|(r, s)| &out.text[r.clone()] == "中文"
				&& s.font_weight == Some(FontWeight::MEDIUM))
		);
		assert_eq!(&out.text[out.links[0].0.clone()], "source");
	}

	#[test]
	fn tables_lists_and_code_are_structural_blocks() {
		let nodes = markdown::parse(
			"# Heading\n\n- item\n\n```rust\nlet x = 1;\n```\n\n| A | B | C |\n|:---|:---:|---:|\n| one | two | three |\n",
		);

		assert!(nodes.iter().any(|n| {
			matches!(&n.content, NodeContent::Block(Kind::Table(columns), _)
				if columns == &[pulldown_cmark::Alignment::Left, pulldown_cmark::Alignment::Center, pulldown_cmark::Alignment::Right])
		}));
		assert!(
			nodes.iter().any(|n| matches!(&n.content, NodeContent::Block(Kind::Code { .. }, _)))
		);
		assert!(nodes.iter().any(|n| matches!(&n.content, NodeContent::Block(Kind::List(_), _))));
	}
}
#[cfg(test)]
#[path = "agent_math_tests.rs"]
mod math_tests;
#[cfg(test)]
#[path = "agent_markdown_selection_tests.rs"]
mod selection_tests;
#[cfg(test)]
#[path = "agent_markdown_task_lists_tests.rs"]
mod task_lists_tests;
